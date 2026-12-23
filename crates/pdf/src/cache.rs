// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! General-purpose caching utilities.
//!
//! This module contains cache types and helper traits that are used across
//! multiple modules (e.g., `document`, `fonts::cmap`).

use crate::object::{Object, ObjectRef};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

/// A map with short keys that is asked for each word, run or glyph of a page,
/// where the hash of the standard library costs more than all the rest. Its
/// seed is another one in each process.
pub type QuickMap<K, V> = HashMap<K, V, foldhash::fast::RandomState>;

/// See [`QuickMap`].
pub type QuickSet<K> = HashSet<K, foldhash::fast::RandomState>;

/// A map by character codes or glyph numbers.
pub type NumberMap<K, V> = QuickMap<K, V>;

/// Extension trait for Mutex to recover from poisoned locks.
///
/// When a thread panics while holding a Mutex, the lock becomes "poisoned"
/// and the standard `.lock().unwrap()` would cascade panics. This trait
/// provides `.lock_or_recover()` which discards the poison flag and returns
/// the inner data, since the Mutexes in PdfDocument protect caches and
/// bookkeeping (not safety-critical invariants).
pub(crate) trait MutexExt<T> {
    /// Lock the mutex, recovering from poison if needed.
    fn lock_or_recover(&self) -> std::sync::MutexGuard<'_, T>;
}

impl<T> MutexExt<T> for Mutex<T> {
    fn lock_or_recover(&self) -> std::sync::MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|poisoned| {
            log::debug!("Mutex was poisoned, recovering");
            poisoned.into_inner()
        })
    }
}

/// Entry-count-bounded cache with LRU-style eviction.
///
/// Used for caches where estimating per-entry byte size is impractical
/// (e.g., `Vec<TextSpan>`, `Vec<PdfImage>`). On insert, when at capacity,
/// the least-recently-used entry is evicted. `get()` promotes the accessed
/// key to the most-recently-used position so hot entries survive eviction.
pub(crate) struct BoundedEntryCache<K: Eq + std::hash::Hash + Copy, V> {
    map: HashMap<K, V>,
    insertion_order: std::collections::VecDeque<K>,
    max_entries: usize,
}

impl<K: Eq + std::hash::Hash + Copy, V> BoundedEntryCache<K, V> {
    pub(crate) fn new(max_entries: usize) -> Self {
        Self {
            map: HashMap::new(),
            insertion_order: std::collections::VecDeque::new(),
            max_entries,
        }
    }

    pub(crate) fn get(&mut self, key: &K) -> Option<&V> {
        if self.map.contains_key(key) {
            if let Some(pos) = self.insertion_order.iter().position(|k| k == key) {
                self.insertion_order.remove(pos);
            }
            self.insertion_order.push_back(*key);
        }
        self.map.get(key)
    }

    pub(crate) fn insert(&mut self, key: K, value: V) {
        use std::collections::hash_map::Entry;
        // On re-insert: replace value and promote to most-recently-used position
        // so LRU eviction order stays accurate.
        if let Entry::Occupied(mut e) = self.map.entry(key) {
            e.insert(value);
            if let Some(pos) = self.insertion_order.iter().position(|k| k == &key) {
                self.insertion_order.remove(pos);
            }
            self.insertion_order.push_back(key);
            return;
        }
        // Evict oldest entries if at capacity
        while self.map.len() >= self.max_entries && !self.insertion_order.is_empty() {
            if let Some(old_key) = self.insertion_order.pop_front() {
                self.map.remove(&old_key);
            }
        }
        self.map.insert(key, value);
        self.insertion_order.push_back(key);
    }
}

/// The decoded content of pages. Several passes read the pages of a document
/// one after the other, so all pages stay while they are small together.
pub(crate) struct PageContents {
    cache: BoundedEntryCache<usize, (Object, Arc<Vec<u8>>)>,
    bytes: usize,
}

impl PageContents {
    /// So many pages stay if all pages so far have no more bytes than this,
    /// and so many otherwise.
    const SMALL: (usize, usize) = (4096, 16 << 20);
    const LARGE: usize = 64;

    pub(crate) fn new() -> Self {
        Self {
            cache: BoundedEntryCache::new(Self::LARGE),
            bytes: 0,
        }
    }

    pub(crate) fn get(&mut self, page: usize) -> Option<Arc<Vec<u8>>> {
        self.cache
            .get(&page)
            .map(|(_, content)| Arc::clone(content))
    }

    /// `entry` is what the page names as its content.
    pub(crate) fn insert(&mut self, page: usize, entry: Object, content: Arc<Vec<u8>>) {
        self.bytes += content.len();
        let (pages, bytes) = Self::SMALL;
        self.cache.max_entries = match self.bytes <= bytes {
            true => pages,
            false => Self::LARGE,
        };
        self.cache.insert(page, (entry, content));
    }

    /// All contents by their pages, with what the pages name.
    pub(crate) fn into_pages(self) -> HashMap<usize, (Object, Arc<Vec<u8>>)> {
        self.cache.map
    }
}

/// Lets one thread at a time load each font. The pages of a document name the
/// same fonts, and the threads that read them start together.
#[derive(Default)]
pub(crate) struct Turns {
    taken: Mutex<HashSet<ObjectRef>>,
    free: Condvar,
}

pub(crate) struct Turn<'a>(&'a Turns, ObjectRef);

impl Turns {
    pub(crate) fn take(&self, font: ObjectRef) -> Turn<'_> {
        let mut taken = self.taken.lock_or_recover();
        while !taken.insert(font) {
            let woken = self.free.wait(taken);
            taken = woken.unwrap_or_else(PoisonError::into_inner);
        }
        Turn(self, font)
    }

    #[cfg(test)]
    pub(crate) fn nobody(&self) -> bool {
        self.taken.lock_or_recover().is_empty()
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.taken.lock_or_recover().remove(&self.1);
        self.0.free.notify_all();
    }
}

/// Modified by DocTwill: the paths of pages that were read for one reason and are asked for again for
/// the next one. The page that was kept first goes first.
#[derive(Default)]
pub(crate) struct PagePaths(std::collections::VecDeque<(usize, Vec<crate::elements::PathContent>)>);

impl PagePaths {
    /// Pages, and paths of all these pages together. A drawing can have a million of them.
    const PAGES: usize = 16;
    const PATHS: usize = 1 << 16;

    pub(crate) fn take(&mut self, page: usize) -> Option<Vec<crate::elements::PathContent>> {
        let at = self.0.iter().position(|(own, _)| *own == page)?;
        self.0.remove(at).map(|(_, paths)| paths)
    }

    pub(crate) fn keep(&mut self, page: usize, paths: Vec<crate::elements::PathContent>) {
        self.0.push_back((page, paths));
        let all = |pages: &Self| pages.0.iter().map(|(_, paths)| paths.len()).sum::<usize>();
        while self.0.len() > 1 && (self.0.len() > Self::PAGES || all(self) > Self::PATHS) {
            self.0.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_pages_stay_and_of_large_ones_the_last() {
        let kept = |size: usize| {
            let mut pages = PageContents::new();
            let content = || Arc::new(vec![0; size]);
            (0..100).for_each(|page| pages.insert(page, Object::Null, content()));
            let kept: Vec<_> = (0..100).filter(|page| pages.get(*page).is_some()).collect();
            kept
        };
        assert_eq!(kept(1 << 10), Vec::from_iter(0..100));
        let large = PageContents::SMALL.1 / 50;
        assert_eq!(kept(large), Vec::from_iter(100 - PageContents::LARGE..100));
    }

    #[test]
    fn the_threads_of_a_document_load_a_font_once() {
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>";
        let doc =
            crate::document::tree_tests::from_objects(&["<</Type/Catalog>>".into(), font.into()]);
        let resources = |name: &str| {
            let font = Object::Reference(ObjectRef::new(2, 0));
            let fonts = Object::Dictionary([(name.to_owned(), font)].into());
            Object::Dictionary([("Font".to_owned(), fonts)].into())
        };
        let loaded = std::thread::scope(|scope| {
            let read = |name| {
                let mut reader = crate::extractors::TextExtractor::new();
                doc.load_fonts(&resources(name), &mut reader).unwrap();
                Arc::clone(&reader.font_list()[name])
            };
            let threads = ["A", "B", "C", "D"].map(|name| scope.spawn(move || read(name)));
            threads.map(|thread| thread.join().unwrap())
        });
        assert!(loaded.iter().all(|font| Arc::ptr_eq(font, &loaded[0])));
        assert!(doc.font_turns.nobody());
    }
}
