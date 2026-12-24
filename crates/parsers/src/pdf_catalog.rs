//! Navigation and form evidence, kept separate from the page text and its search projection.
use super::{compose::Links, links::Annotations};
use crate::{pdf_linked, pdf_marks};
use doctwill_core::{Builder, Limits, silent};
use doctwill_pdf::{Bookmark, PdfDocument};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The three lists share one allowance for the whole file. A page and a
/// destination are one-based, like the page sources of the text.
pub(super) struct Catalog {
    bookmarks: Vec<Value>,
    links: Vec<Value>,
    fields: Vec<Value>,
    room: Room,
}

struct Room {
    entries: usize,
    bytes: usize,
    full: bool,
}

impl Room {
    fn put(&mut self, into: &mut Vec<Value>, mut item: Value) -> bool {
        silent::clear_json(&mut item);
        let size = serde_json::to_vec(&item).expect("a JSON value").len() + 1;
        if self.entries == 0 || size > self.bytes {
            self.full = true;
            return false;
        }
        self.entries -= 1;
        self.bytes -= size;
        into.push(item);
        true
    }
}

impl Catalog {
    pub fn new(limits: &Limits, marks: Vec<Bookmark>, pages: usize) -> Self {
        let mut found = Self {
            bookmarks: vec![],
            links: vec![],
            fields: vec![],
            room: Room {
                entries: limits.max_blocks,
                bytes: limits.max_output_bytes.saturating_sub(6),
                full: false,
            },
        };
        for mark in marks {
            let title = mark.title.trim();
            if title.is_empty() || mark.page >= pages {
                continue;
            }
            let entry = json!({"title":title,"level":mark.depth + 1,"page":mark.page + 1});
            if !found.room.put(&mut found.bookmarks, entry) {
                break;
            }
        }
        found
    }

    pub fn fields(&mut self, pdf: &PdfDocument, index: usize, notes: &Annotations) {
        if !self.room.full && notes.page(index).is_some() {
            pdf.visible_fields(index, |name, value| {
                self.room.put(
                    &mut self.fields,
                    json!({"page":index+1,"name":name,"value":value}),
                )
            });
        }
    }

    /// A typed string that looks like a link is not an annotation. Require
    /// an actual URI on this page and use only its visible words for a label.
    pub fn links(&mut self, page: usize, links: &Links, text: &str, bounds: (f32, f32, f32, f32)) {
        if self.room.full || links.addresses().is_empty() {
            return;
        }
        let known: HashSet<_> = links.visible(bounds).collect();
        let length = |s: &str, at: usize| {
            let address = pdf_linked::address(&s[at..])?;
            known.contains(address).then_some(address.len() + 3)
        };
        let mut labels = HashMap::new();
        for (words, len) in pdf_marks::links_of(text, length, |_| false) {
            let target = &text[words.end + 2..words.end + len - 1];
            labels.entry(target).or_insert(&text[words]);
        }
        for address in links.addresses() {
            if !known.contains(address.as_str()) {
                continue;
            }
            let label = labels.get(address.as_str()).copied().unwrap_or("");
            if !self.room.put(
                &mut self.links,
                json!({"page":page,"address":address,"text":label}),
            ) {
                break;
            }
        }
    }

    pub fn finish(self, out: &mut Builder) {
        for (key, items) in [
            ("links", self.links),
            ("bookmarks", self.bookmarks),
            ("form_fields", self.fields),
        ] {
            if !items.is_empty() {
                out.field(key, Value::Array(items));
            }
        }
        if self.room.full {
            out.field("references_truncated", true);
            out.warn(
                "PDF navigation or form metadata was cut at max_blocks or max_output_bytes."
                    .to_owned(),
            );
        }
    }
}
