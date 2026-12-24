//! Anchor visibility for Word 97+ pictures. office_oxide scans Data for
//! BLIPs independently of the text. Mask only complete pictures proved
//! hidden, in the reader's private copy, before that scan or any OCR.
//! Unknown offsets, incomplete records and shared visible images stay.
use super::{
    boxes::Boxes,
    records::{Part, State, long, part, take, word},
};
use crate::ppt_pictures::{fill, pib, records, shape, shape_cropped, shape_zero_size};
use doctwill_core::Builder;
use office_oxide::{
    cfb::{CfbReader, blip::BlipFormat},
    doc::{DocDocument, images::extract_images},
    ir::{Element, Image, ImageFormat},
};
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
    /// The text places a shape with it, and nothing hides that shape.
    placed: bool,
}

#[derive(Default)]
pub(super) struct Anchors {
    inline: HashMap<u32, Uses>,
    floating: [HashMap<usize, State>; 2],
    pub boxes: Boxes,
}

#[derive(Default)]
pub(super) struct Hidden {
    ranges: Vec<Range<usize>>,
    filtered: Vec<u8>,
    count: usize,
    blocked: bool,
    safe_digests: HashSet<String>,
    cut_complete: bool,
    /// The pictures of shapes beside the text that show: their places in the stream of the text,
    /// each with its UID. The shared reader looks for pictures in another stream only.
    floating: Vec<(Range<usize>, Vec<u8>)>,
}

impl Anchors {
    pub fn add(&mut self, anchor: Anchor, state: State) {
        let hidden = state != State::Shown;
        match anchor {
            Anchor::Inline(at) => {
                let uses = self.inline.entry(at).or_default();
                uses.hidden += usize::from(hidden);
                uses.shown |= !hidden;
            }
            Anchor::Floating(kind @ (Part::Body | Part::Header), cp) => {
                self.floating[usize::from(kind == Part::Header)].insert(cp, state);
            }
            Anchor::Floating(..) => {}
        }
    }

    /// What Word does with the text of a box, or of any other story.
    pub fn state(&mut self, streams: (&[u8], &[u8]), kind: Part, number: usize) -> State {
        self.boxes.state(streams, &self.floating, kind, number)
    }

    pub fn resolve(self, doc: &[u8], table: &[u8], data: &[u8]) -> Hidden {
        let mut result = Hidden::default();
        let mut inline: Vec<_> = self.inline.into_iter().collect();
        inline.sort_unstable_by_key(|&(offset, _)| offset);
        let mut previous_end = 0;
        let mut protected = Vec::new();
        let mut safe_ranges = Vec::new();
        let mut unsafe_ranges = Vec::new();
        for (i, (offset, uses)) in inline.iter().enumerate() {
            let at = *offset as usize;
            let next = inline.get(i + 1).map_or(data.len(), |(n, _)| *n as usize);
            let Some((range, own, clipped)) = picture(data, at, next) else {
                continue;
            };
            if at < previous_end {
                continue;
            }
            previous_end = range.end;
            result.count += uses.hidden + usize::from(own && uses.shown);
            if uses.shown && !own {
                if clipped {
                    unsafe_ranges.push(range.clone());
                } else {
                    safe_ranges.push(range.clone());
                }
                protected.push(range);
            } else {
                result.ranges.push(range);
            }
        }
        if self.floating.iter().any(|part| !part.is_empty()) || long(doc, 0x22e).unwrap_or(0) != 0 {
            floating(doc, table, &self.floating, data, &protected, &mut result);
        }
        let floating_ok = floating_cut(
            doc,
            table,
            &self.floating,
            data,
            &mut safe_ranges,
            &mut unsafe_ranges,
        );
        if floating_ok {
            result.cut_complete = true;
            if safe_ranges.iter().any(|r| maybe_metafile(&data[r.clone()])) {
                let mut unsafe_digests = HashSet::new();
                for r in &unsafe_ranges {
                    if maybe_metafile(&data[r.clone()]) {
                        for img in extract_images(&data[r.clone()]) {
                            if matches!(img.format, BlipFormat::Emf | BlipFormat::Wmf) {
                                unsafe_digests.insert(doctwill_core::sha256(&img.data));
                            }
                        }
                    }
                }
                for r in &safe_ranges {
                    if maybe_metafile(&data[r.clone()])
                        && !unsafe_ranges
                            .iter()
                            .any(|u| r.start < u.end && u.start < r.end)
                    {
                        for img in extract_images(&data[r.clone()]) {
                            if matches!(img.format, BlipFormat::Emf | BlipFormat::Wmf) {
                                let digest = doctwill_core::sha256(&img.data);
                                if !unsafe_digests.contains(&digest) {
                                    result.safe_digests.insert(digest);
                                }
                            }
                        }
                    }
                }
            }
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

/// Fast pre-check: whether a `Data` slice could contain an EMF/WMF BLIP or a raw `PICF` WMF.
fn maybe_metafile(slice: &[u8]) -> bool {
    if word(slice, 4) == Some(68) && !matches!(word(slice, 6), Some(0x64 | 0x66)) {
        return true;
    }
    slice
        .windows(2)
        .any(|w| w == [0x1a, 0xf0] || w == [0x1b, 0xf0])
}

/// [MS-DOC] §§2.9.190–192. The optional name is a byte count followed
/// by that many bytes. It names no file for this reader to open.
/// Returns `(byte_range, own_hidden, cropped_or_zero_size)`.
fn picture(data: &[u8], at: usize, next: usize) -> Option<(Range<usize>, bool, bool)> {
    let raw = data.get(at..)?;
    let size = long(raw, 0)? as usize;
    let end = at.checked_add(size)?;
    if word(raw, 4)? != 68 || size <= 68 || end > next {
        return None;
    }
    let dxa_goal = word(raw, 28)? as i16;
    let dya_goal = word(raw, 30)? as i16;
    let mx = word(raw, 32)?;
    let my = word(raw, 34)?;
    let crop_left = word(raw, 36)? as i16;
    let crop_top = word(raw, 38)? as i16;
    let crop_right = word(raw, 40)? as i16;
    let crop_bottom = word(raw, 42)? as i16;
    // Rendered size under 1 pt (20 twips) is invisible / clamped 0x0 (e.g. LibreOffice export).
    let width_twips = (i64::from(dxa_goal) * i64::from(mx)) / 1000;
    let height_twips = (i64::from(dya_goal) * i64::from(my)) / 1000;
    let mut clipped = dxa_goal <= 0
        || dya_goal <= 0
        || mx == 0
        || my == 0
        || width_twips < 20
        || height_twips < 20
        || crop_left > 0
        || crop_top > 0
        || crop_right > 0
        || crop_bottom > 0;
    let mut content = raw.get(68..size)?;
    let kind = word(raw, 6)?;
    if kind == 0x66 {
        let len = usize::from(*content.first()?);
        take(&mut content, len + 1)?;
    }
    let mut own = false;
    if matches!(kind, 0x64 | 0x66) {
        if let Some(declared) = long(content, 4).and_then(|n| (n as usize).checked_add(8))
            && declared <= content.len()
            && word(content, 2) == Some(0xf004)
        {
            let body = &content[8..declared];
            own = shape(body).1;
            clipped |= shape_cropped(body);
        } else {
            clipped = true;
        }
    }
    Some((at..end, own, clipped))
}

/// Map each FSPA `spid` in a `PlcfSpa` ([MS-DOC] §§2.8.27, 2.9.104) to whether its
/// bounding rectangle (`xaLeft`, `yaTop`, `xaRight`, `yaBottom`) has zero or negative area.
fn fspa_bounds(plc: &[u8]) -> HashMap<u32, bool> {
    let count = plc.len().saturating_sub(4) / 30;
    let mut zero = HashMap::new();
    for i in 0..count {
        let base = 4 * (count + 1) + 26 * i;
        if let (Some(id), Some(left), Some(top), Some(right), Some(bottom)) = (
            long(plc, base),
            long(plc, base + 4).map(|v| v as i32),
            long(plc, base + 8).map(|v| v as i32),
            long(plc, base + 12).map(|v| v as i32),
            long(plc, base + 16).map(|v| v as i32),
        ) {
            let z = right.saturating_sub(left) < 20 || bottom.saturating_sub(top) < 20;
            zero.entry(id).and_modify(|prev| *prev |= z).or_insert(z);
        }
    }
    zero
}

/// Check that every sequential Escher record in `buf` fits cleanly without truncation.
pub(super) fn escher_complete(buf: &[u8]) -> bool {
    let mut at = 0;
    while at < buf.len() {
        let Some(len) = long(buf, at + 4).and_then(|n| (at + 8).checked_add(n as usize)) else {
            return false;
        };
        if len > buf.len() {
            return false;
        }
        at = len;
    }
    true
}

/// Walk `DggInfo` ([MS-DOC] §§2.9.171–172) to classify floating BLIP references in `Data` as
/// safe (uncropped, non-zero-size, visible) or unsafe (cropped or zero-size). Returns `false`
/// when drawing records are truncated or malformed so callers fail closed.
fn floating_cut(
    doc: &[u8],
    table: &[u8],
    anchors: &[HashMap<usize, State>; 2],
    data: &[u8],
    safe_ranges: &mut Vec<Range<usize>>,
    unsafe_ranges: &mut Vec<Range<usize>>,
) -> bool {
    if long(doc, 0x22e).unwrap_or(0) == 0 {
        return true;
    }
    let Some(raw) = part(doc, table, 0x22a) else {
        return false;
    };
    let Some(dgg_end) = long(raw, 4)
        .and_then(|n| (n as usize).checked_add(8))
        .filter(|&end| end <= raw.len() && word(raw, 2) == Some(0xf000))
    else {
        return false;
    };
    let group = &raw[8..dgg_end];
    if !escher_complete(group) {
        return false;
    }
    let mut rest = &raw[dgg_end..];
    let mut named = HashSet::new();
    let mut clipped_fbse = HashSet::new();
    for _ in 0..2 {
        let Some((&kind, more)) = rest.split_first() else {
            break;
        };
        if kind > 1 {
            return false;
        }
        let Some(dg_end) = long(more, 4)
            .and_then(|n| (n as usize).checked_add(8))
            .filter(|&end| end <= more.len() && word(more, 2) == Some(0xf002))
        else {
            return false;
        };
        let dg_body = &more[8..dg_end];
        let plc = part(doc, table, 0x1da + kind as usize * 8).unwrap_or_default();
        let fspa = fspa_bounds(plc);
        let hidden_ids = placements(plc, &anchors[kind as usize]);
        let mut stack = vec![(dg_body, 0usize, false, false)];
        while let Some((buf, depth, parent_zero, parent_hidden)) = stack.pop() {
            if !escher_complete(buf) {
                return false;
            }
            for (_, _, tag, body) in records(buf) {
                match tag {
                    0xf003 => {
                        let mut zero = parent_zero;
                        let mut hidden = parent_hidden;
                        if depth >= 1
                            && let Some(head) = records(body).find(|r| r.2 == 0xf004)
                        {
                            let patriarch = records(head.3)
                                .find(|r| r.2 == 0xf00a)
                                .and_then(|r| r.3.get(4).copied())
                                .is_some_and(|flags| flags & 0x04 != 0);
                            if !patriarch {
                                hidden |= shape(head.3).1;
                                zero |= shape_zero_size(head.3);
                                if depth == 1 {
                                    let id = records(head.3)
                                        .find(|r| r.2 == 0xf00a)
                                        .and_then(|r| long(r.3, 0));
                                    if id.and_then(|id| fspa.get(&id).copied()).unwrap_or(true) {
                                        zero = true;
                                    }
                                    if id.and_then(|id| hidden_ids.get(&id).copied()) != Some(false)
                                    {
                                        hidden = true;
                                    }
                                }
                            }
                        }
                        stack.push((body, depth + 1, zero, hidden));
                    }
                    0xf004 => {
                        let (images, own, _) = shape(body);
                        if images.is_empty() {
                            continue;
                        }
                        let id = records(body)
                            .find(|r| r.2 == 0xf00a)
                            .and_then(|r| long(r.3, 0));
                        let anchor_hidden = if depth <= 1 {
                            id.and_then(|id| hidden_ids.get(&id).copied()) != Some(false)
                        } else {
                            false
                        };
                        let anchor_zero = if depth <= 1 {
                            id.and_then(|id| fspa.get(&id).copied()).unwrap_or(true)
                        } else {
                            !records(body).any(|r| r.2 == 0xf00f) || shape_zero_size(body)
                        };
                        let clipped = parent_zero
                            || parent_hidden
                            || own
                            || anchor_hidden
                            || shape_cropped(body)
                            || shape_zero_size(body)
                            || anchor_zero;
                        for index in images {
                            named.insert(index);
                            if clipped {
                                clipped_fbse.insert(index);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        rest = &more[dg_end..];
    }
    if !rest.is_empty() {
        return false;
    }
    let Some((_, _, _, store)) = records(group).find(|r| r.2 == 0xf001) else {
        return named.is_empty();
    };
    if !escher_complete(store) {
        return false;
    }
    for (i, (_, _, tag, entry)) in records(store).enumerate() {
        if !named.contains(&i) {
            continue;
        }
        if tag != 0xf007 || entry.len() < 36 {
            return false;
        }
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
        if clipped_fbse.contains(&i) {
            unsafe_ranges.push(at..at + size);
        } else {
            safe_ranges.push(at..at + size);
        }
    }
    true
}

/// A PlcfSpa maps anchor CPs to OfficeArt shape ids (§2.8.27). A
/// malformed drawing with two anchors must not hide a visible use.
fn placements(plc: &[u8], anchors: &HashMap<usize, State>) -> HashMap<u32, bool> {
    let count = plc.len().saturating_sub(4) / 30;
    let mut ids = HashMap::new();
    for i in 0..count {
        if let Some(cp) = long(plc, 4 * i)
            && let Some(&state) = anchors.get(&(cp as usize))
            && let Some(id) = long(plc, 4 * (count + 1) + 26 * i)
        {
            let hidden = state != State::Shown;
            ids.entry(id).and_modify(|h| *h &= hidden).or_insert(hidden);
        }
    }
    ids
}

fn drawing(body: &[u8], ids: &HashMap<u32, bool>, uses: &mut HashMap<usize, Uses>) {
    let mut stack = vec![(body, false, false)];
    while let Some((group, mut hidden, mut placed)) = stack.pop() {
        for (_, _, tag, body) in records(group) {
            match tag {
                0xf003 => stack.push((body, hidden, placed)),
                0xf004 => {
                    let id = records(body)
                        .find(|r| r.2 == 0xf00a)
                        .and_then(|r| long(r.3, 0));
                    let anchor = id.and_then(|id| ids.get(&id)).copied();
                    let (images, own, parent) = shape(body);
                    let concealed = hidden || own || anchor == Some(true);
                    // The text places a group by the shape that stands for it.
                    let stands = placed || anchor == Some(false);
                    if parent {
                        (hidden, placed) = (concealed, stands);
                    }
                    if stands && !concealed {
                        let fill = fill(body).filter(|(_, page)| !page);
                        for index in pib(body).into_iter().chain(fill.map(|fill| fill.0)) {
                            uses.entry(index).or_default().placed = true;
                        }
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

/// Where a stream holds the picture that an entry of the store names. Its position alone proves
/// nothing: the picture there must have the 16-byte UID of the entry.
fn stored(stream: &[u8], entry: &[u8]) -> Option<Range<usize>> {
    let at = long(entry, 28)? as usize;
    let raw = stream.get(at..)?;
    let known = matches!(word(raw, 2)?, 0xf01a..=0xf01f | 0xf029 | 0xf02a);
    if !known || raw.get(8..24)? != entry.get(2..18)? {
        return None;
    }
    let size = (long(raw, 4)? as usize).checked_add(8)?;
    (size <= raw.len()).then(|| at..at + size)
}

fn floating(
    doc: &[u8],
    table: &[u8],
    anchors: &[HashMap<usize, State>; 2],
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
        let Some(place) = stored(data, entry) else {
            if usage.placed
                && let Some(place) = stored(doc, entry)
            {
                result.floating.push((place, entry[2..18].to_vec()));
            }
            continue;
        };
        if usage.shown {
            visible.insert(place.start);
        } else {
            hidden.insert(place.start, place.end);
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
    pub fn fail_closed(&mut self) {
        self.cut_complete = false;
        self.safe_digests.clear();
    }

    /// Digests of DOC EMF/WMF metafiles that are cropped, drawn at zero size, or not backed by
    /// a verified visible placement. `None` when drawing records could not be verified completely.
    pub fn cut(&self, doc: Option<&DocDocument>) -> Option<HashSet<String>> {
        if !self.cut_complete || self.blocked {
            return None;
        }
        let doc = doc?;
        let mut digests = HashSet::new();
        for image in doc.images() {
            if matches!(image.format, BlipFormat::Emf | BlipFormat::Wmf) {
                let digest = doctwill_core::sha256(&image.data);
                if !self.safe_digests.contains(&digest) {
                    digests.insert(digest);
                }
            }
        }
        Some(digests)
    }

    /// The pictures that stand beside the text and show, as the shared reader gives the others.
    pub fn floating(&self, bytes: &[u8]) -> Vec<Element> {
        if self.floating.is_empty() || self.blocked {
            return Vec::new();
        }
        let file = CfbReader::new(Cursor::new(bytes)).ok();
        let text = file.and_then(|mut file| file.open_stream("WordDocument").ok());
        let text = text.unwrap_or_default();
        let places = self.floating.iter().filter_map(|(place, uid)| {
            let raw = text.get(place.clone())?;
            (raw.get(8..24)? == uid).then_some(raw)
        });
        let images = places.flat_map(extract_images);
        images
            .map(|image| {
                Element::Image(Image {
                    format: ImageFormat::from_blip(&image.format),
                    data: Some(image.data),
                    ..Default::default()
                })
            })
            .collect()
    }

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
        let mut objects = crate::properties::Embedded::default();
        // The shared reader puts the pictures of Data at the end, and behind them a name of its own
        // for each embedded object, such as "Embedded OLE Object". Nobody wrote it, and it stands at
        // no place of the page, so the metadata tells of the object. Keep every paragraph.
        for section in &mut ir.sections {
            section.elements.retain(|element| {
                let office_oxide::ir::Element::Image(image) = element else {
                    return true;
                };
                let picture = image.data.is_some();
                if !picture {
                    objects.add("OLE object");
                }
                removed += usize::from(picture && self.blocked);
                picture && !self.blocked
            });
        }
        objects.publish(out);
        if self.blocked {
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
        ir::{Paragraph, Section},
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
