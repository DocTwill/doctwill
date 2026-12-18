//! Anchor visibility for Word 97+ pictures. office_oxide scans Data for
//! BLIPs independently of the text. Mask only complete pictures proved
//! hidden, in the reader's private copy, before that scan or any OCR.
//! Unknown offsets, incomplete records and shared visible images stay.
use super::records::{Part, long, part, take, word};
use crate::ppt_pictures::{records, shape};
use doctwill_core::Builder;
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Write},
    ops::Range,
};

pub(super) enum Anchor {
    Inline(u32),
    Floating(Part, usize),
}

#[derive(Default)]
struct Uses {
    hidden: usize,
    shown: bool,
}

#[derive(Default)]
pub(super) struct Anchors {
    inline: HashMap<u32, Uses>,
    floating: [HashMap<usize, bool>; 2],
}

#[derive(Default)]
pub(super) struct Hidden {
    ranges: Vec<Range<usize>>,
    filtered: Vec<u8>,
    count: usize,
    blocked: bool,
}

impl Anchors {
    pub fn add(&mut self, anchor: Anchor, hidden: bool) {
        match anchor {
            Anchor::Inline(at) => {
                let uses = self.inline.entry(at).or_default();
                uses.hidden += usize::from(hidden);
                uses.shown |= !hidden;
            }
            Anchor::Floating(kind @ (Part::Body | Part::Header), cp) => {
                self.floating[usize::from(kind == Part::Header)].insert(cp, hidden);
            }
            Anchor::Floating(..) => {}
        }
    }

    pub fn resolve(self, doc: &[u8], table: &[u8], data: &[u8]) -> Hidden {
        let mut result = Hidden::default();
        let mut inline: Vec<_> = self.inline.into_iter().collect();
        inline.sort_unstable_by_key(|&(offset, _)| offset);
        let mut previous_end = 0;
        let mut protected = Vec::new();
        for (i, (offset, uses)) in inline.iter().enumerate() {
            let at = *offset as usize;
            let next = inline.get(i + 1).map_or(data.len(), |(n, _)| *n as usize);
            let Some((range, own)) = picture(data, at, next) else {
                continue;
            };
            if at < previous_end {
                continue;
            }
            previous_end = range.end;
            result.count += uses.hidden + usize::from(own && uses.shown);
            if uses.shown && !own {
                protected.push(range);
            } else {
                result.ranges.push(range);
            }
        }
        if self.floating.iter().any(|part| !part.is_empty()) {
            floating(doc, table, &self.floating, data, &protected, &mut result);
        }
        if !result.ranges.is_empty() {
            // Merge overlapping ranges before clearing. One write of
            // the stream avoids walking the sector chain per picture.
            result.filtered = data.to_vec();
            result.ranges.sort_unstable_by_key(|r| r.start);
            let mut previous = 0;
            for range in result.ranges.drain(..) {
                if previous < range.end {
                    result.filtered[range.start.max(previous)..range.end].fill(0);
                    previous = range.end;
                }
            }
        }
        result
    }
}

/// [MS-DOC] §§2.9.190–192. The optional name is a byte count followed
/// by that many bytes. It names no file for this reader to open.
fn picture(data: &[u8], at: usize, next: usize) -> Option<(Range<usize>, bool)> {
    let raw = data.get(at..)?;
    let size = long(raw, 0)? as usize;
    let end = at.checked_add(size)?;
    if word(raw, 4)? != 68 || size <= 68 || end > next {
        return None;
    }
    let mut content = raw.get(68..size)?;
    let kind = word(raw, 6)?;
    if kind == 0x66 {
        let len = usize::from(*content.first()?);
        take(&mut content, len + 1)?;
    }
    let own = matches!(kind, 0x64 | 0x66)
        && records(content)
            .next()
            .is_some_and(|(_, _, tag, body)| tag == 0xf004 && shape(body).1);
    Some((at..end, own))
}

/// A PlcfSpa maps anchor CPs to OfficeArt shape ids (§2.8.27). A
/// malformed drawing with two anchors must not hide a visible use.
fn placements(plc: &[u8], anchors: &HashMap<usize, bool>) -> HashMap<u32, bool> {
    let count = plc.len().saturating_sub(4) / 30;
    let mut ids = HashMap::new();
    for i in 0..count {
        if let Some(cp) = long(plc, 4 * i)
            && let Some(&hidden) = anchors.get(&(cp as usize))
            && let Some(id) = long(plc, 4 * (count + 1) + 26 * i)
        {
            ids.entry(id).and_modify(|h| *h &= hidden).or_insert(hidden);
        }
    }
    ids
}

fn drawing(body: &[u8], ids: &HashMap<u32, bool>, uses: &mut HashMap<usize, Uses>) {
    let mut stack = vec![(body, false)];
    while let Some((group, mut hidden)) = stack.pop() {
        for (_, _, tag, body) in records(group) {
            match tag {
                0xf003 => stack.push((body, hidden)),
                0xf004 => {
                    let id = records(body)
                        .find(|r| r.2 == 0xf00a)
                        .and_then(|r| long(r.3, 0));
                    let anchor = id.and_then(|id| ids.get(&id)).copied();
                    let (images, own, parent) = shape(body);
                    let concealed = hidden || own || anchor == Some(true);
                    if parent {
                        hidden = concealed;
                    }
                    for index in images {
                        let item = uses.entry(index).or_default();
                        item.shown |= !concealed;
                        item.hidden += usize::from(concealed);
                    }
                }
                _ => {}
            }
        }
    }
}

fn floating(
    doc: &[u8],
    table: &[u8],
    anchors: &[HashMap<usize, bool>; 2],
    data: &[u8],
    protected: &[Range<usize>],
    result: &mut Hidden,
) {
    // [MS-DOC] §§2.9.171–172: one DggContainer followed by tagged
    // drawings of the main document and its headers.
    let Some(raw) = part(doc, table, 0x22a) else {
        return;
    };
    let Some((_, _, 0xf000, group)) = records(raw).next() else {
        return;
    };
    let mut rest = &raw[group.len() + 8..];
    let mut uses = HashMap::new();
    for _ in 0..2 {
        let Some((&kind, more)) = rest.split_first() else {
            break;
        };
        let Some((_, _, 0xf002, body)) = records(more).next() else {
            return;
        };
        let Some(locations) = anchors.get(kind as usize) else {
            return;
        };
        let plc = part(doc, table, 0x1da + kind as usize * 8).unwrap_or_default();
        drawing(body, &placements(plc, locations), &mut uses);
        rest = &more[8 + body.len()..];
    }
    let Some((_, _, _, store)) = records(group).find(|r| r.2 == 0xf001) else {
        return;
    };
    let mut visible = HashSet::new();
    let mut hidden = HashMap::new();
    for (i, (_, _, tag, entry)) in records(store).enumerate() {
        let Some(usage) = uses.get(&i) else { continue };
        if tag != 0xf007 || entry.len() < 36 {
            continue;
        }
        result.count += usage.hidden;
        // A delay offset normally names WordDocument, which the Data
        // scanner never extracts. Only mask a BLIP in Data if both the
        // position and its 16-byte OfficeArt UID prove it is the same.
        let Some(at) = long(entry, 28).map(|v| v as usize) else {
            continue;
        };
        let Some(raw) = data.get(at..) else { continue };
        if !matches!(word(raw, 2), Some(0xf01a..=0xf01f | 0xf029 | 0xf02a))
            || raw.get(8..24) != entry.get(2..18)
        {
            continue;
        }
        let Some(size) = long(raw, 4)
            .and_then(|v| (v as usize).checked_add(8))
            .filter(|&n| n <= raw.len())
        else {
            continue;
        };
        if usage.shown {
            visible.insert(at);
        } else {
            hidden.insert(at, at + size);
        }
    }
    for (start, end) in hidden {
        let i = protected.partition_point(|r| r.end <= start);
        if !visible.contains(&start) && protected.get(i).is_none_or(|r| r.start >= end) {
            result.ranges.push(start..end);
        }
    }
}

impl Hidden {
    pub fn mask(&mut self, bytes: &mut Vec<u8>) {
        if self.filtered.is_empty() {
            return;
        }
        // A permissive compound reader can recover text even when the
        // stricter writer rejects the directory or its chain of sectors.
        // Commit edits only when the complete stream was written.
        let mut copy = bytes.clone();
        if self.clear(&mut copy) {
            *bytes = copy;
        } else {
            self.blocked = true;
        }
        self.filtered = Vec::new();
    }

    pub fn strip(&self, ir: &mut office_oxide::DocumentIR, out: &mut Builder) {
        let mut removed = 0;
        if self.blocked {
            // DOC emits Data pictures as top-level images at the end.
            // Keep every paragraph and embedded-object description.
            for section in &mut ir.sections {
                section.elements.retain(|element| {
                    let image = matches!(element, office_oxide::ir::Element::Image(im) if im.data.is_some());
                    removed += usize::from(image);
                    !image
                });
            }
            out.warn(
                "All DOC pictures were omitted because hidden pictures could not be isolated."
                    .into(),
            );
        }
        crate::visibility::left_out(out, "pictures", self.count.max(removed));
    }

    fn clear(&self, bytes: &mut [u8]) -> bool {
        let Ok(mut file) = cfb::CompoundFile::open(Cursor::new(bytes)) else {
            return false;
        };
        let Ok(mut stream) = file.open_stream("/Data") else {
            return false;
        };
        stream.len() == self.filtered.len() as u64
            && stream.write_all(&self.filtered).is_ok()
            && stream.flush().is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Format, Limits};
    use office_oxide::{
        DocumentIR,
        ir::{Element, Image, Paragraph, Section},
    };

    #[test]
    fn an_unwritable_copy_keeps_prose_and_withholds_every_extracted_image() {
        let mut bytes = b"broken directory".to_vec();
        let mut out =
            Builder::new("file.doc".as_ref(), Format::Doc, &bytes, Limits::default()).unwrap();
        let mut mask = Hidden {
            filtered: vec![0; 20],
            count: 1,
            ..Default::default()
        };
        mask.mask(&mut bytes);
        assert_eq!(bytes, b"broken directory");
        let image = || {
            Element::Image(Image {
                data: Some(vec![1; 12]),
                ..Default::default()
            })
        };
        let mut ir = DocumentIR {
            sections: vec![Section {
                elements: vec![image(), Element::Paragraph(Paragraph::default()), image()],
                ..Default::default()
            }],
            ..Default::default()
        };
        mask.strip(&mut ir, &mut out);
        assert!(matches!(
            ir.sections[0].elements.as_slice(),
            [Element::Paragraph(_)]
        ));
        assert_eq!(out.doc.metadata.fields["hidden_content"]["pictures"], 2);
        assert!(
            out.doc
                .warnings
                .iter()
                .any(|s| s.contains("All DOC pictures"))
        );
    }
}
