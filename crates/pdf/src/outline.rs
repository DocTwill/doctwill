// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! PDF document outline (bookmarks) support.
//!
//! Provides access to the PDF document outline, also known as bookmarks,
//! which allow users to navigate a PDF document.

use crate::document::PdfDocument;
use crate::object::{Object, ObjectRef};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Modified by DocTwill: the words of a bookmark and the page (0-based) that it leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub title: String,
    pub page: usize,
    /// How many bookmarks it stands under.
    pub depth: usize,
}

/// Where a bookmark leads to.
enum Goal {
    Page(usize),
    Name(Vec<u8>),
}

/// The pages of the places that bookmarks name.
type Places = BTreeMap<Vec<u8>, Option<usize>>;
type Seen = HashSet<ObjectRef>;

/// The bytes of the longest title and of the longest name of a place. A file can give one long string to all
/// of its bookmarks.
const MAX_WORDS: usize = 1024;
/// The longest chain of references that is followed.
const MAX_CHAIN: usize = 8;
/// The deepest part of the tree of names that is read.
const MAX_TREE: u8 = 32;
/// How many objects are read that are broken, or too large to be kept.
const MAX_LOST: usize = 16;

/// Modified by DocTwill.
impl PdfDocument {
    /// The first `most` bookmarks in the order of the file, without those that lead to none of its pages. One
    /// with very many words has none here. The pages and the names of places are read once for all of them.
    pub fn bookmarks(&self, most: usize) -> Vec<Bookmark> {
        let read = || {
            let catalog = self.catalog().ok()?;
            let catalog = catalog.as_dict()?;
            let mut reader = Reader {
                doc: self,
                pages: HashMap::new(),
                lost: Cell::new(MAX_LOST),
            };
            let first = reader.behind(catalog.get("Outlines")?, |top| {
                top.as_dict()?.get("First")?.as_reference()
            })?;
            let pages = self.all_page_refs().ok()?.into_iter().enumerate();
            reader.pages = pages.map(|(at, page)| (page, at)).collect();
            Some(reader.bookmarks(catalog, first, most))
        };
        read().unwrap_or_default()
    }
}

/// Reads the bookmarks of a file.
struct Reader<'a> {
    doc: &'a PdfDocument,
    /// The pages by their objects.
    pages: HashMap<ObjectRef, usize>,
    /// How many more objects are read that the cache does not keep: each bookmark can refer to one of them.
    lost: Cell<usize>,
}

impl Reader<'_> {
    fn bookmarks(
        &self,
        catalog: &HashMap<String, Object>,
        first: ObjectRef,
        most: usize,
    ) -> Vec<Bookmark> {
        let (mut found, mut places) = (Vec::new(), Places::new());
        let (mut next, mut seen) = (vec![(first, 0)], Seen::new());
        while let Some((at, depth)) = next.pop().filter(|_| seen.len() < most) {
            if !seen.insert(at) {
                continue;
            }
            let Ok(item) = self.doc.shared_object(at) else {
                continue;
            };
            let Some(item) = item.as_dict() else {
                continue;
            };
            let link = |key: &str| item.get(key).and_then(Object::as_reference);
            // Those that stand under it come before its neighbour.
            next.extend(link("Next").map(|at| (at, depth)));
            next.extend(link("First").map(|at| (at, depth + 1)));
            let words = |words: &Object| {
                let words = words.as_string()?;
                let words = if words.len() > MAX_WORDS { b"" } else { words };
                Some(crate::optional_content::decode_pdf_text_string(words))
            };
            let title = item
                .get("Title")
                .and_then(|title| self.behind(title, words));
            let Some((title, goal)) = title.zip(self.goal(item)) else {
                continue;
            };
            if let Goal::Name(name) = &goal {
                places.entry(name.clone()).or_default();
            }
            found.push((title, goal, depth));
        }
        if !places.is_empty() {
            self.find_places(catalog, &mut places);
        }
        let found = found.into_iter().filter_map(|(title, goal, depth)| {
            let page = match goal {
                Goal::Page(page) => page,
                Goal::Name(name) => places.get(&name).copied().flatten()?,
            };
            Some(Bookmark { title, page, depth })
        });
        found.collect()
    }

    /// Read what an object is or refers to, without a copy of it.
    fn behind<T>(&self, object: &Object, read: impl FnOnce(&Object) -> Option<T>) -> Option<T> {
        self.once(object, &mut Seen::new(), |object, _| read(object))
    }

    /// The same for an object that was not seen before: the parts of a tree can share one long list.
    fn once<T>(
        &self,
        object: &Object,
        seen: &mut Seen,
        read: impl FnOnce(&Object, &mut Seen) -> Option<T>,
    ) -> Option<T> {
        let Object::Reference(mut at) = object else {
            return read(object, seen);
        };
        for _ in 0..MAX_CHAIN {
            let lost = self.lost.get();
            if lost == 0 || !seen.insert(at) {
                return None;
            }
            let next = self.doc.shared_object(at);
            if self.doc.cached_object(at).is_none() {
                self.lost.set(lost - 1);
            }
            match &*next.ok()? {
                Object::Reference(further) => at = *further,
                found => return read(found, seen),
            }
        }
        None
    }

    /// Where a bookmark leads to: a page, or a place with a name.
    fn goal(&self, item: &HashMap<String, Object>) -> Option<Goal> {
        let name = |name: &[u8]| (name.len() <= MAX_WORDS).then(|| Goal::Name(name.to_vec()));
        let goal = |place: &Object| match place {
            Object::Name(place) => name(place.as_bytes()),
            Object::String(place) => name(place),
            place => self.page_of(place).map(Goal::Page),
        };
        if let Some(place) = item.get("Dest") {
            return self.behind(place, goal);
        }
        self.behind(item.get("A")?, |action| {
            let action = action.as_dict()?;
            // Other actions lead to another file or do something.
            let here = action.get("S").and_then(Object::as_name) == Some("GoTo");
            self.behind(action.get("D").filter(|_| here)?, goal)
        })
    }

    /// Find the pages of places by their names: in the dictionary of PDF 1.1 and in the tree of PDF 1.2.
    fn find_places(&self, catalog: &HashMap<String, Object>, places: &mut Places) {
        if let Some(known) = catalog.get("Dests") {
            self.behind(known, |known| {
                let known = known.as_dict()?;
                for (name, page) in places.iter_mut() {
                    let place = known.get(&*String::from_utf8_lossy(name));
                    *page = place.and_then(|place| self.place(place));
                }
                Some(())
            });
        }
        if let Some(names) = catalog.get("Names") {
            self.behind(names, |names| {
                let tree = names.as_dict()?.get("Dests")?;
                self.find_names(tree, places, 0, &mut Seen::new())
            });
        }
    }

    /// The same for a part of the tree. The names stand in their order, so that a part without any of those
    /// that are looked for can be left out.
    fn find_names(
        &self,
        node: &Object,
        places: &mut Places,
        depth: u8,
        seen: &mut Seen,
    ) -> Option<()> {
        if depth > MAX_TREE {
            return None;
        }
        self.once(node, seen, |node, seen| {
            let node = node.as_dict()?;
            let limits = node.get("Limits").and_then(|limits| {
                self.once(limits, seen, |limits, _| {
                    let end = |at: usize| {
                        let end = limits.as_array()?.get(at)?.as_string()?;
                        // No name that is looked for is longer.
                        Some(end[..end.len().min(MAX_WORDS + 1)].to_vec())
                    };
                    end(0).zip(end(1)).filter(|(first, last)| first <= last)
                })
            });
            if limits.is_some_and(|(first, last)| places.range(first..=last).next().is_none()) {
                return None;
            }
            if let Some(names) = node.get("Names") {
                self.once(names, seen, |names, _| {
                    for [name, place] in names.as_array()?.as_chunks::<2>().0 {
                        let known = name.as_string().and_then(|name| places.get_mut(name));
                        if let Some(page) = known.filter(|page| page.is_none()) {
                            *page = self.place(place);
                        }
                    }
                    Some(())
                });
            }
            self.once(node.get("Kids")?, seen, |kids, seen| {
                for kid in kids.as_array()? {
                    self.find_names(kid, places, depth + 1, seen);
                }
                Some(())
            })
        })
    }

    /// The page of a place that has a name: an array, or a dictionary that holds one.
    fn place(&self, place: &Object) -> Option<usize> {
        self.behind(place, |place| {
            let inner = place.as_dict().and_then(|place| place.get("D"));
            match inner {
                Some(place) => self.behind(place, |place| self.page_of(place)),
                None => self.page_of(place),
            }
        })
    }

    /// The page of a place, `[page /XYZ left top zoom]`. Some writers give its number.
    fn page_of(&self, place: &Object) -> Option<usize> {
        match place.as_array()?.first()? {
            Object::Reference(page) => self.pages.get(page).copied(),
            page => usize::try_from(page.as_integer()?)
                .ok()
                .filter(|page| *page < self.pages.len()),
        }
    }
}
