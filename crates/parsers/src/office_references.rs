//! Evidence from the visible Office elements. Parts that happen to occur in
//! the ZIP directory do not themselves establish a placement on the page.
use super::{held, text::target};
use crate::picture_signs::File;
use doctwill_core::{Builder, Limits, Source, scripts, silent};
use office_oxide::ir::{Element, InlineContent, List};
use serde_json::{Value, json};
use std::collections::HashMap;

pub(crate) struct References {
    pub short: held::ShortPictures,
    files: HashMap<File, Option<String>>,
    links: Vec<Value>,
    pictures: Vec<Value>,
    bytes: usize,
    count: usize,
    media: usize,
    full: bool,
}

impl References {
    pub fn new(limits: &Limits) -> Self {
        Self {
            files: HashMap::new(),
            short: Default::default(),
            links: vec![],
            pictures: vec![],
            bytes: limits.max_output_bytes.saturating_sub(4),
            count: limits.max_blocks,
            media: limits.max_archive_bytes,
            full: false,
        }
    }

    /// Relationships can put an image anywhere in the package. Only its
    /// visible placement can publish a name, and only for a unique member.
    /// Even an invalid name or a non-picture can make a match ambiguous.
    pub fn part(&mut self, path: &[u8], key: File) {
        self.files
            .entry(key)
            .and_modify(|value| *value = None)
            .or_insert_with(|| {
                let path = std::str::from_utf8(path).ok()?;
                if path.ends_with(".xml") || path.ends_with(".rels") {
                    return None;
                }
                Self::name(path).map(str::to_owned)
            });
    }

    fn name(name: &str) -> Option<&str> {
        let name = name.rsplit('/').next()?;
        if name.is_empty()
            || name.len() > 1024
            || matches!(name, "." | "..")
            || name.contains(['\\', ':'])
            || name.contains(char::is_control)
        {
            return None;
        }
        Some(name)
    }

    pub fn on_sheet(&mut self, sheet: &str, cell: Option<(u32, u32)>, path: &str) {
        let Some(name) = Self::name(path) else { return };
        if self.full {
            return;
        }
        let mut item = json!({"sheet":sheet,"name":name});
        if let Some((row, column)) = cell {
            item["cell"] = crate::spreadsheet::address(row, column).into();
        }
        self.push(item, true);
    }

    fn add(&mut self, source: &Source, mut item: Value, picture: bool) {
        match source {
            Source::Element { element } => item["element"] = (*element).into(),
            Source::Slide { slide } => item["slide"] = (*slide).into(),
            _ => return,
        }
        self.push(item, picture);
    }

    fn push(&mut self, mut item: Value, picture: bool) {
        silent::clear_json(&mut item);
        let size = serde_json::to_vec(&item).expect("a JSON value").len() + 1;
        if self.count == 0 || size > self.bytes {
            self.full = true;
            return;
        }
        self.bytes -= size;
        self.count -= 1;
        if picture {
            self.pictures.push(item);
        } else {
            self.links.push(item);
        }
    }

    fn link(&mut self, source: &Source, href: &str, text: &str) {
        if let Some(address) = target(href)
            && !crate::folders::local(&address)
            && !address
                .get(..5)
                .is_some_and(|s| s.eq_ignore_ascii_case("file:"))
        {
            self.add(
                source,
                json!({"address":address,"text":scripts::plain(text.trim())}),
                false,
            );
        }
    }

    pub fn visit(&mut self, source: &Source, item: &Element) {
        if self.full {
            return;
        }
        enum Part<'a> {
            Item(&'a Element),
            List(&'a List),
        }
        // Paragraphs need no stack allocation. Nested lists and tables
        // visit their elements in reading order without recursion.
        let mut first = Some(Part::Item(item));
        let mut stack = Vec::new();
        while !self.full {
            let Some(part) = first.take().or_else(|| stack.pop()) else {
                break;
            };
            let item = match part {
                Part::Item(element) => element,
                Part::List(list) => {
                    for item in list.items.iter().rev() {
                        stack.extend(item.nested.iter().map(Part::List));
                        stack.extend(item.content.iter().rev().map(Part::Item));
                    }
                    continue;
                }
            };
            let line = match item {
                Element::Paragraph(p) => &p.content,
                Element::Heading(h) => &h.content,
                Element::TextBox(frame) => {
                    stack.extend(frame.content.iter().rev().map(Part::Item));
                    continue;
                }
                Element::List(list) => {
                    stack.push(Part::List(list));
                    continue;
                }
                Element::Table(table) => {
                    for row in table.rows.iter().rev() {
                        for cell in row.cells.iter().rev() {
                            stack.extend(cell.content.iter().rev().map(Part::Item));
                        }
                    }
                    continue;
                }
                Element::Image(image) => {
                    if let Some(address) = &image.hyperlink {
                        self.link(source, address, image.alt_text.as_deref().unwrap_or(""));
                    }
                    if let Some(data) = image.data.as_deref() {
                        self.image(source, data);
                    }
                    continue;
                }
                _ => continue,
            };
            let mut spans = line.iter().peekable();
            while let Some(piece) = spans.next() {
                let InlineContent::Text(first) = piece else {
                    continue;
                };
                let Some(url) = first.hyperlink.as_deref() else {
                    continue;
                };
                let mut label = first.text.clone();
                let same = |v: &&InlineContent| matches!(v,InlineContent::Text(span) if span.hyperlink.as_deref()==Some(url));
                while let Some(InlineContent::Text(more)) = spans.next_if(same) {
                    label.push_str(&more.text);
                }
                if !label.trim().is_empty() {
                    self.link(source, url, &label);
                }
                if self.full {
                    return;
                }
            }
        }
    }

    fn image(&mut self, source: &Source, data: &[u8]) {
        if data.is_empty() || self.files.is_empty() {
            return;
        }
        let key = if let Some(key) = self.short.original(data) {
            if self
                .files
                .contains_key(&(crc32fast::hash(data), data.len() as u64))
            {
                return;
            }
            key
        } else {
            let Some(left) = self.media.checked_sub(data.len()) else {
                self.full = true;
                return;
            };
            self.media = left;
            (crc32fast::hash(data), data.len() as u64)
        };
        if let Some(Some(file)) = self.files.get(&key) {
            self.add(source, json!({"name":file}), true);
        }
    }

    pub fn finish(self, out: &mut Builder) {
        if !self.links.is_empty() {
            out.field("links", self.links);
        }
        if !self.pictures.is_empty() {
            out.field("pictures", self.pictures);
        }
        if self.full {
            out.field("references_truncated", true);
            out.warn(
                "The Office link and picture inventory reached the reading limits.".to_owned(),
            );
        }
    }
}
