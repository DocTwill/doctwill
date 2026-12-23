//! The digest of a file, for those who ask for it.
//!
//! It takes as long as the file is large, while a file full of pictures may give its text at once. Who
//! wants no more than the text does not wait for it: a file is kept until somebody asks. A very large
//! one with a dear reader gets its digest on a thread of its own beside that reader, and so does a large
//! one whose caller is going to ask.
use crate::pdf_ahead::Helpers;
use bytes::Bytes;
use doctwill_core::{sha256, sha256_from};
use std::{
    process,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    thread::{Builder, JoinHandle},
};

/// Below this size a thread takes almost as long to begin.
const ALONE: usize = 512 << 10;
/// What is read between two questions whether anybody still wants the digest.
const PIECE: usize = 1 << 20;
/// A larger file is not kept for its digest.
const KEPT: usize = 4 << 20;
/// So many bytes of files may wait in this process, for who keeps many documents. The digest of a
/// further file is made at once.
const WAITING: usize = 16 << 20;

/// Whether a digest is on its way. It takes no place among the helpers: a PDF asks for all of them
/// for a whole pass over its pages, long before a large file has its digest.
static MAKING: AtomicBool = AtomicBool::new(false);

struct Making;

impl Making {
    fn claim() -> Option<Self> {
        (Helpers::free() && !MAKING.swap(true, Relaxed)).then(|| Self)
    }
}

impl Drop for Making {
    fn drop(&mut self) {
        MAKING.store(false, Relaxed);
    }
}

/// The bytes of all files that wait.
static NOW: AtomicUsize = AtomicUsize::new(0);

/// A file that waits for somebody who asks for its digest.
struct Kept(Bytes);

impl Kept {
    fn keep(file: &Bytes) -> Option<Self> {
        if file.len() > KEPT {
            return None;
        }
        let others = NOW.fetch_add(file.len(), Relaxed);
        let kept = Self(file.clone());
        (others + file.len() <= WAITING).then_some(kept)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        NOW.fetch_sub(self.0.len(), Relaxed);
    }
}

/// A digest that is still to come.
pub struct Digest(Way);

enum Way {
    Asked(Kept),
    Beside(Begun),
}

impl Digest {
    /// With `beside` a thread makes that of a large file, unless enough are at work already. Where perhaps
    /// nobody asks, not `surely` somebody, that thread is only for a file that is too large to wait. Nothing
    /// for a very large file without one, nor while many files wait: the caller makes it at once.
    pub(crate) fn begin(file: &Bytes, beside: bool, surely: bool) -> Option<Self> {
        if !surely && let Some(file) = Kept::keep(file) {
            return Some(Self(Way::Asked(file)));
        }
        let begun = (beside && file.len() >= ALONE).then(|| Begun::begin(file));
        let way = match begun.flatten() {
            Some(begun) => Way::Beside(begun),
            None => Way::Asked(Kept::keep(file)?),
        };
        Some(Self(way))
    }

    /// Makes it, or waits for it.
    pub fn finish(self) -> String {
        match self.0 {
            Way::Asked(file) => sha256(&file.0),
            Way::Beside(way) => way.finish(),
        }
    }
}

/// A digest that is on its way.
struct Begun {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    process: u32,
}

struct Shared {
    /// Kept until the digest stands.
    file: Mutex<Option<Bytes>>,
    digest: OnceLock<String>,
    /// Nobody will ask for it.
    unwanted: AtomicBool,
}

impl Shared {
    fn make(&self, file: Bytes) {
        let wanted = |_: &&[u8]| !self.unwanted.load(Relaxed);
        let digest = sha256_from(file.chunks(PIECE).take_while(wanted));
        drop(file);
        if !self.unwanted.load(Relaxed) {
            let _ = self.digest.set(digest);
        }
        self.take();
    }

    fn take(&self) -> Option<Bytes> {
        let file = self.file.lock();
        file.unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl Begun {
    fn begin(file: &Bytes) -> Option<Self> {
        let making = Making::claim()?;
        let shared = Arc::new(Shared {
            file: Mutex::new(Some(file.clone())),
            digest: OnceLock::new(),
            unwanted: AtomicBool::new(false),
        });
        let (own, file) = (shared.clone(), file.clone());
        let work = move || {
            let _making = making;
            own.make(file);
        };
        Some(Self {
            shared,
            thread: Some(Builder::new().spawn(work).ok()?),
            process: process::id(),
        })
    }

    fn finish(mut self) -> String {
        // A forked child has the file, but not the thread.
        if process::id() == self.process
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
        match self.shared.digest.get() {
            Some(digest) => digest.clone(),
            None => sha256(&self.shared.take().unwrap_or_default()),
        }
    }
}

impl Drop for Begun {
    fn drop(&mut self) {
        self.shared.unwanted.store(true, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Services;
    use doctwill_core::Options;
    use std::path::Path;

    /// Other tests of this process may be at work for a moment.
    fn begun(file: &Bytes) -> Begun {
        loop {
            match Begun::begin(file) {
                Some(digest) => return digest,
                None => std::thread::yield_now(),
            }
        }
    }

    #[test]
    fn a_large_file_gets_its_digest_beside_the_reader() {
        let file: Vec<u8> = (0..3 * PIECE + 7).map(|n| (n % 251) as u8).collect();
        let known = sha256(&file);
        let file = Bytes::from(file);
        assert_eq!(begun(&file).finish(), known);
        // In a forked child no thread ever makes it.
        let mut lost = begun(&file);
        lost.process ^= 1;
        assert_eq!(lost.finish(), known);
    }

    #[test]
    fn a_file_waits_until_somebody_asks() {
        for (size, beside, surely) in [
            (ALONE - 1, true, true),
            (ALONE - 1, false, true),
            (KEPT, false, true),
            (KEPT, true, false),
            (KEPT, false, false),
        ] {
            let file = Bytes::from(vec![7; size]);
            // Other tests of this process may keep files for a moment.
            let digest = loop {
                match Digest::begin(&file, beside, surely) {
                    Some(digest) => break digest,
                    None => std::thread::yield_now(),
                }
            };
            assert!(matches!(digest.0, Way::Asked(_)) && !file.is_unique());
            assert_eq!(digest.finish(), sha256(&file));
            assert!(file.is_unique());
        }
        let file = Bytes::from(vec![7; KEPT + 1]);
        assert!(Digest::begin(&file, false, true).is_none() && file.is_unique());
        // One thread at a time makes a digest, and other tests may have it.
        for (size, surely) in [(ALONE, true), (KEPT + 1, true), (KEPT + 1, false)] {
            let file = Bytes::from(vec![7; size]);
            let begun = loop {
                match Digest::begin(&file, true, surely) {
                    Some(Digest(Way::Beside(begun))) => break begun,
                    _ => std::thread::yield_now(),
                }
            };
            assert_eq!(begun.finish(), sha256(&file));
        }
    }

    #[test]
    fn only_so_many_bytes_wait() {
        let file = Bytes::from(vec![7; WAITING / 32]);
        let mut kept: Vec<_> = (0..64).map(|_| Kept::keep(&file)).collect();
        let waiting = kept.iter().flatten().count();
        // Other tests of this process may keep a file for a moment.
        assert!((16..=32).contains(&waiting), "{waiting}");
        assert!(kept[40..].iter().all(Option::is_none));
        kept.clear();
        assert!(file.is_unique() && Kept::keep(&file).is_some());
    }

    #[test]
    fn who_gets_no_place_takes_it_from_nobody() {
        let claimed = || {
            loop {
                match Making::claim() {
                    Some(making) => return making,
                    None => std::thread::yield_now(),
                }
            }
        };
        let making = claimed();
        assert!((0..3).all(|_| Making::claim().is_none()));
        drop(making);
        drop(claimed());
    }

    #[test]
    fn the_file_is_let_go_as_soon_as_nobody_needs_it() {
        let file = Bytes::from(vec![7; 40 << 20]);
        let digest = begun(&file);
        let shared = digest.shared.clone();
        drop(digest);
        while !file.is_unique() {
            std::thread::yield_now();
        }
        assert!(shared.digest.get().is_none(), "made for nobody");
        let digest = begun(&file);
        while !file.is_unique() {
            std::thread::yield_now();
        }
        assert_eq!(digest.finish(), sha256(&file));
    }

    /// A very large text file is hashed at once, a large package beside its reader.
    #[test]
    fn a_document_comes_before_its_digest() {
        let services = Services::default();
        let begin = |name: &str, file: &[u8]| {
            let begun = services.begin(Path::new(name), file.to_vec(), Options::default(), true);
            begun.unwrap()
        };
        let package = package();
        let known = sha256(&package);
        let (mut doc, mut digest) = begin("a.docx", &package);
        while digest.is_none() {
            (doc, digest) = begin("a.docx", &package);
        }
        assert_eq!((doc.content.trim(), &*doc.metadata.sha256), ("Words", ""));
        assert_eq!(digest.unwrap().finish(), known);
        let whole = services.load(Path::new("a.docx"), package, Options::default());
        assert_eq!(whole.unwrap().metadata.sha256, known);
        // The reader of a PDF shares the bytes of the file with it.
        let page = (String::new(), "%".repeat(2 * ALONE));
        let pdf = crate::pdf_update::sample::file(&[page], &[]);
        let known = sha256(&pdf);
        let (mut doc, mut digest) = begin("a.pdf", &pdf);
        while digest.is_none() {
            (doc, digest) = begin("a.pdf", &pdf);
        }
        assert_eq!(
            (doc.metadata.size_bytes, &*doc.metadata.sha256),
            (pdf.len(), "")
        );
        assert_eq!(digest.unwrap().finish(), known);
        let whole = services.load(Path::new("a.pdf"), pdf, Options::default());
        assert_eq!(whole.unwrap().metadata.sha256, known);
        let (doc, digest) = begin("a.txt", &vec![b'a'; KEPT + 1]);
        assert!(digest.is_none());
        assert_eq!(doc.metadata.sha256, sha256(&vec![b'a'; KEPT + 1]));
        let (doc, digest) = begin("a.txt", b"Words");
        assert_eq!((doc.content.trim(), &*doc.metadata.sha256), ("Words", ""));
        assert_eq!(digest.unwrap().finish(), sha256(b"Words"));
        let whole = services.load(Path::new("a.txt"), b"Words".to_vec(), Options::default());
        assert_eq!(whole.unwrap().metadata.sha256, sha256(b"Words"));
        // The cache finds a document by it.
        let folder = tempfile::tempdir().unwrap();
        let cached = Services {
            cache_dir: Some(folder.path().into()),
            ..Services::default()
        };
        let name = Path::new("a.txt");
        let begun = cached.begin(name, b"Words".to_vec(), Options::default(), false);
        let (doc, digest) = begun.unwrap();
        assert!(digest.is_none() && doc.metadata.sha256 == sha256(b"Words"));
    }

    fn package() -> Vec<u8> {
        use std::io::{Cursor, Write};
        use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};
        const OPEN: &str = "http://schemas.openxmlformats.org/";
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let main = "wordprocessingml.document.main+xml";
        for (name, body) in [
            (
                "[Content_Types].xml",
                format!(
                    "<Types xmlns='{OPEN}package/2006/content-types'><Override PartName='/word/document.xml' \
                     ContentType='application/vnd.openxmlformats-officedocument.{main}'/></Types>"
                ),
            ),
            (
                "_rels/.rels",
                format!(
                    "<Relationships xmlns='{OPEN}package/2006/relationships'><Relationship Id='a' \
                     Type='{OPEN}officeDocument/2006/relationships/officeDocument' Target='word/document.xml'/>\
                     </Relationships>"
                ),
            ),
            (
                "word/document.xml",
                format!(
                    "<w:document xmlns:w='{OPEN}wordprocessingml/2006/main'><w:body><w:p><w:r><w:t>Words</w:t>\
                     </w:r></w:p></w:body></w:document>"
                ),
            ),
            ("word/media/clip.bin", "x".repeat(2 * ALONE)),
        ] {
            zip.start_file(name, stored).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }
}
