//! Reconstruct binary PowerPoint (`.ppt` / `.pps`) tables marked with `[MS-ODRAW]`
//! `fIsTable` (`0x039F`) in `OfficeArtTertiaryFOPT` (`0xF122`).
//!
//! PowerPoint 2000+ stores every table as an `OfficeArtSpgrContainer` (`0xF003`) whose
//! leading placeholder shape sets `fIsTable = 1` and whose children include both cell
//! shapes and zero-area `msosptLine` border shapes. `office_oxide`'s heuristic table
//! detector includes those border shapes and requires an unmerged `rows * cols` count,
//! causing almost all real PowerPoint tables (and all merged tables) to fall back to
//! flat paragraphs in exact shape order.
//!
//! This module reconstructs the exact `(row, col, rowspan, colspan)` grid from each
//! table group's cell `OfficeArtChildAnchor` rectangles (excluding `msosptLine` and
//! zero-area border shapes), then wraps the matching contiguous IR elements (preserving
//! `office_oxide`'s rich formatting, lists, and hyperlinks) into `Element::Table`.
use crate::{
    office::bullets::is_label,
    picture_signs::Picture,
    ppt_charts::Charts,
    ppt_pictures::{DeckStreams, records},
};
use office_oxide::{
    DocumentIR,
    ir::{Element, InlineContent, List, Paragraph, Table, TableCell, TableRow, TextSpan},
    ppt::PptDocument,
};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

const DOCUMENT: u16 = 0x03E8;
pub(crate) const SLIDE: u16 = 0x03EE;
const SLIDE_PERSIST: u16 = 0x03F3;
const SLIDE_SHOW_INFO: u16 = 0x03F9;
const TEXT_CHARS: u16 = 0x0FA0;
const TEXT_BYTES: u16 = 0x0FA8;
const SLIDE_LIST: u16 = 0x0FF0;
const USER_EDIT: u16 = 0x0FF5;
const CURRENT_USER: u16 = 0x0FF6;
const PERSIST_DIRECTORY: u16 = 0x1772;
const GROUP: u16 = 0xF003;
const SHAPE: u16 = 0xF004;
const FSP: u16 = 0xF00A;
const FOPT: u16 = 0xF00B;
const CLIENT_TEXTBOX: u16 = 0xF00D;
const CHILD_ANCHOR: u16 = 0xF00F;
const TERTIARY_FOPT: u16 = 0xF122;
const IS_TABLE: u16 = 0x039F;
/// `[MS-ODRAW]` §2.3.21.1 `gtextUNICODE` (WordArt UTF-16LE text) and §2.3.21.16 `fGtext` flags.
const GTEXT_UNICODE: u16 = 0x00C0;
const GTEXT_FLAGS: u16 = 0x00FF;
const MSOSPT_LINE: u16 = 20;
/// Headers and footers of a deck or of a slide, their flags, and the strings beside them.
const HEADERS_FOOTERS: u16 = 0x0FD9;
const HEADERS_FOOTERS_ATOM: u16 = 0x0FDA;
const STRING: u16 = 0x0FBA;
/// Those for slides. Pages of notes have others.
const OF_SLIDES: u16 = 3;
const MAX_EDITS: usize = 1024;
const MAX_GRID_CELLS: usize = 100_000;

struct CellSpec {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    norm: String,
}

struct TableSpec {
    rows: usize,
    cols: usize,
    /// Cells in exact stream shape order, each paired with its `(r0, c0, r1, c1)` grid rect.
    cells: Vec<(String, usize, usize, usize, usize)>,
}

/// Reconstruct `fIsTable` tables and extract visible Escher WordArt (`gtextUNICODE`)
/// on each slide of `ir` from the raw `.ppt`/`.pps` bytes, after the lists of its texts and of its
/// notes, if `spoken` has them. A chart gets its mark for a name, see [`Charts`]. Gives the pictures of
/// the shapes of each slide, if the slides are known.
pub(crate) fn apply(
    streams: &DeckStreams,
    deck: Option<&PptDocument>,
    ir: &mut DocumentIR,
    spoken: &mut [Rc<str>],
    charts: &mut Charts<'_>,
) -> Vec<Vec<Picture>> {
    let (main, current_user) = (&streams.main, streams.current_user.as_deref());
    if streams.encrypted() {
        return Vec::new();
    }
    let has_tables = memchr::memmem::find(main, &[0x9F, 0x03]).is_some();
    let mut has_wordart = memchr::memmem::find(main, &[0xC0, 0xC0]).is_some()
        || memchr::memmem::find(main, &[0xC0, 0x80]).is_some();
    let live = Live::read(main, current_user);
    let mut pictures = Vec::new();
    if let (Some(live), Some(deck)) = (&live, deck) {
        pictures = crate::ppt_lists::apply(live, deck, ir, spoken, has_wordart, charts);
        feet(live, ir);
        // It has come to its place.
        has_wordart = false;
    }
    if !has_tables && !has_wordart {
        return pictures;
    }
    // A minimal deck without an edit chain holds its slides at the top of the stream.
    let slides = match &live {
        Some(live) => live.slides().into_iter().map(|slide| slide.body).collect(),
        None => (records(main).filter(|record| record.2 == SLIDE))
            .map(|record| record.3)
            .collect::<Vec<_>>(),
    };
    for (slide_body, section) in slides.into_iter().zip(ir.sections.iter_mut()) {
        if section.hidden || slide_hidden(slide_body) {
            continue;
        }
        let (specs, wordart) = slide_extras(slide_body, has_tables, has_wordart);
        if !specs.is_empty() {
            apply_tables(&mut section.elements, &specs);
        }
        if !wordart.is_empty() {
            let insert_at = section
                .elements
                .iter()
                .position(|el| matches!(el, Element::Image(_) | Element::Endnote(_)))
                .unwrap_or(section.elements.len());
            let extra = wordart.into_iter().map(wordart_paragraph);
            section.elements.splice(insert_at..insert_at, extra);
        }
    }
    pictures
}

/// The date and the foot that a deck or a slide sets for the edge of the slide, with their roles, if
/// it sets any ([MS-PPT] 2.4.15.2).
fn margins(body: &[u8]) -> Option<Vec<(String, &'static str)>> {
    let own = records(body)
        .find(|record| record.2 == HEADERS_FOOTERS && record.1 == OF_SLIDES)?
        .3;
    let mut flags = 0;
    let (mut date, mut foot) = (None, None);
    for (_, place, kind, body) in records(own) {
        match (kind, place) {
            (HEADERS_FOOTERS_ATOM, _) => flags = read_u16(body, 2).unwrap_or(0),
            (STRING, 0) => date = Some(body),
            (STRING, 2) => foot = Some(body),
            _ => {}
        }
    }
    let foot = foot.filter(|_| flags & 0x20 != 0).map(|text| (text, "ftr"));
    let date = date.filter(|_| flags & 5 == 5).map(|text| (text, "dt"));
    let shown = [foot, date].into_iter().flatten();
    Some(
        shown
            .map(|(text, role)| (crate::ppt_hidden::decode(TEXT_CHARS, text), role))
            .collect(),
    )
}

/// Name the lines that stand at the foot of a slide without a shape. The shared reader puts them behind
/// the texts of the slide, as if they were its own.
fn feet(live: &Live, ir: &mut DocumentIR) {
    let common = margins(live.document);
    for (slide, section) in live.slides().into_iter().zip(&mut ir.sections) {
        let own = margins(slide.body);
        let mut lines = section
            .elements
            .iter_mut()
            .rev()
            .filter_map(|element| match element {
                Element::Paragraph(p) => Some(p),
                _ => None,
            });
        for (text, role) in own.iter().chain(&common).next().into_iter().flatten().rev() {
            let same = |line: &&mut Paragraph| matches!(line.content.as_slice(), [InlineContent::Text(own)] if own.text.trim() == text.trim());
            if !text.trim().is_empty()
                && let Some(line) = lines.find(same)
            {
                line.placeholder_role = Some((*role).to_owned());
            }
        }
    }
}

pub(crate) fn read_u16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

pub(crate) fn read_u32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

pub(crate) fn read_i32(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn next_record(data: &[u8], at: usize) -> Option<(u16, u16, u16, &[u8], usize)> {
    let head = data.get(at..at.checked_add(8)?)?;
    let word = u16::from_le_bytes([head[0], head[1]]);
    let kind = u16::from_le_bytes([head[2], head[3]]);
    let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    let end = (at + 8).saturating_add(length).min(data.len());
    Some((word & 0xF, word >> 4, kind, &data[at + 8..end], end))
}

fn slide_hidden(body: &[u8]) -> bool {
    let mut at = 0;
    while let Some((_, _, kind, data, next)) = next_record(body, at) {
        at = next;
        if kind == SLIDE_SHOW_INFO {
            return data.get(10).is_some_and(|flags| flags & 0x04 != 0);
        }
    }
    false
}

/// The records that the last save of a deck names. Older copies stand beside them in the stream.
pub(crate) struct Live<'a> {
    stream: &'a [u8],
    /// Where each persist object stands.
    places: HashMap<u32, usize>,
    /// The body of the `DocumentContainer`.
    pub(crate) document: &'a [u8],
}

/// An entry of a `SlideListWithTextContainer`: a slide or a master.
pub(crate) struct Listed<'a> {
    pub(crate) id: u32,
    /// The type of its container and its records; nothing if the deck does not hold it.
    pub(crate) kind: u16,
    pub(crate) body: &'a [u8],
    /// The records of its texts in the outline.
    pub(crate) outline: &'a [u8],
    place: Option<usize>,
}

impl<'a> Live<'a> {
    /// Follow `CurrentUserAtom` -> `UserEditAtom` -> `PersistDirectoryAtom` -> `DocumentContainer`.
    fn read(stream: &'a [u8], current_user: Option<&[u8]>) -> Option<Self> {
        let cu = current_user?;
        if cu.len() < 20 || read_u16(cu, 2)? != CURRENT_USER {
            return None;
        }
        let mut off = read_u32(cu, 16)? as usize;
        let mut seen = HashSet::new();
        let mut pdirs = Vec::new();
        let mut doc_ref = None;
        while off != 0 && pdirs.len() < MAX_EDITS && seen.insert(off) {
            let (_, _, kind, body, _) = next_record(stream, off)?;
            if kind != USER_EDIT || body.len() < 20 {
                break;
            }
            let off_last = read_u32(body, 8)? as usize;
            let off_pdir = read_u32(body, 12)? as usize;
            let dref = read_u32(body, 16)?;
            if doc_ref.is_none() {
                doc_ref = Some(dref);
            }
            pdirs.push(off_pdir);
            off = off_last;
        }
        let doc_ref = doc_ref?;
        let mut places = HashMap::new();
        for pdir_off in pdirs.into_iter().rev() {
            let Some((_, _, kind, body, _)) = next_record(stream, pdir_off) else {
                continue;
            };
            if kind != PERSIST_DIRECTORY {
                continue;
            }
            let mut at = 0;
            while at + 4 <= body.len() {
                let hdr = read_u32(body, at)?;
                let pid = hdr & 0x000F_FFFF;
                let count = (hdr >> 20) as usize;
                at += 4;
                if at.checked_add(count.checked_mul(4)?)? > body.len() {
                    break;
                }
                for j in 0..count {
                    let entry_off = read_u32(body, at + 4 * j)? as usize;
                    places.insert(pid.wrapping_add(j as u32), entry_off);
                }
                at += 4 * count;
            }
        }
        let doc_off = *places.get(&doc_ref)?;
        let (_, _, kind, document, _) = next_record(stream, doc_off)?;
        (kind == DOCUMENT).then_some(Self {
            stream,
            places,
            document,
        })
    }

    /// What stands under a number in the deck: the type of its record, the instance and the body.
    pub(crate) fn saved(&self, number: u32) -> Option<(u16, u16, &'a [u8])> {
        let (_, instance, kind, body, _) = next_record(self.stream, *self.places.get(&number)?)?;
        Some((kind, instance, body))
    }

    /// The entries of the list of slides (instance 0) or of masters (instance 1).
    pub(crate) fn list(&self, instance: u16) -> Vec<Listed<'a>> {
        let mut found: Vec<Listed<'a>> = Vec::new();
        let list = records(self.document)
            .find(|record| record.2 == SLIDE_LIST && record.1 == instance)
            .map_or(&[][..], |record| record.3);
        let (mut at, mut texts) = (0, 0);
        while let Some((_, _, kind, body, next)) = next_record(list, at) {
            if kind == SLIDE_PERSIST
                && let Some(object) = read_u32(body, 0)
            {
                if let Some(last) = found.last_mut() {
                    last.outline = &list[texts..at];
                }
                let place = self.places.get(&object).copied();
                let record = place.and_then(|place| next_record(self.stream, place));
                found.push(Listed {
                    id: read_u32(body, 12).unwrap_or(0),
                    kind: record.map_or(0, |record| record.2),
                    body: record.map_or(&[], |record| record.3),
                    outline: &[],
                    place,
                });
                texts = next;
            }
            at = next;
        }
        if let Some(last) = found.last_mut() {
            last.outline = &list[texts..at];
        }
        found
    }

    /// The slides in their order. An entry that names the container of an earlier one, or none as
    /// an earlier one does, is no slide: the shared reader leaves it out too.
    pub(crate) fn slides(&self) -> Vec<Listed<'a>> {
        let mut seen = HashSet::new();
        let mut slides = self.list(0);
        slides.retain(|slide| seen.insert(slide.place));
        for slide in slides.iter_mut().filter(|slide| slide.kind != SLIDE) {
            slide.body = &[];
        }
        slides
    }
}

fn shape_is_hidden(body: &[u8]) -> bool {
    crate::ppt_pictures::shape(body).1
}

pub(crate) fn shape_is_table(body: &[u8]) -> bool {
    let mut at = 0;
    while let Some((_, inst, kind, data, next)) = next_record(body, at) {
        at = next;
        if kind == TERTIARY_FOPT {
            for entry in data.as_chunks::<6>().0.iter().take(usize::from(inst)) {
                let raw = u16::from_le_bytes([entry[0], entry[1]]);
                let id = raw & 0x3FFF;
                let complex = raw & 0x8000 != 0;
                let val = u32::from_le_bytes([entry[2], entry[3], entry[4], entry[5]]);
                if id == IS_TABLE && !complex && (val & 1) != 0 {
                    return true;
                }
            }
        }
    }
    false
}

fn push_norm(out: &mut String, text: &str) {
    for c in text.chars() {
        if !c.is_whitespace() && !c.is_control() {
            out.push(c);
        }
    }
}

fn extract_shape_norm(shape_body: &[u8]) -> String {
    let mut out = String::new();
    let mut stack = vec![shape_body];
    while let Some(buf) = stack.pop() {
        // Walk children in forward order; push containers onto a local list then reverse onto stack.
        let mut at = 0;
        let mut nested = Vec::new();
        while let Some((ver, _, kind, body, next)) = next_record(buf, at) {
            at = next;
            match kind {
                TEXT_CHARS => {
                    let (pairs, _) = body.as_chunks::<2>();
                    let units: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
                    push_norm(&mut out, &String::from_utf16_lossy(&units));
                }
                TEXT_BYTES => {
                    let s: String = body.iter().map(|&b| b as char).collect();
                    push_norm(&mut out, &s);
                }
                CLIENT_TEXTBOX => {
                    nested.push(body);
                }
                _ if ver == 0xF && kind != GROUP && kind != SHAPE => {
                    nested.push(body);
                }
                _ => {}
            }
        }
        for sub in nested.into_iter().rev() {
            stack.push(sub);
        }
    }
    out
}

fn parse_cell_shape(body: &[u8]) -> Option<CellSpec> {
    if shape_is_hidden(body) {
        return None;
    }
    let mut at = 0;
    let mut fsp_type = None;
    let mut anchor = None;
    while let Some((_, inst, kind, data, next)) = next_record(body, at) {
        at = next;
        match kind {
            FSP => fsp_type = Some(inst),
            CHILD_ANCHOR if data.len() >= 16 => {
                anchor = Some((
                    read_i32(data, 0)?,
                    read_i32(data, 4)?,
                    read_i32(data, 8)?,
                    read_i32(data, 12)?,
                ));
            }
            _ => {}
        }
    }
    if fsp_type == Some(MSOSPT_LINE) {
        return None;
    }
    let (left, top, right, bottom) = anchor?;
    if right <= left || bottom <= top {
        return None;
    }
    Some(CellSpec {
        left,
        top,
        right,
        bottom,
        norm: extract_shape_norm(body),
    })
}

/// The edges of cells that begin and end at `sides`. Edges that lie a little apart are one: up to a
/// hundredth of the table, or, if it has `thin` cells, up to a third of the thinnest.
fn cluster_edges(sides: impl Iterator<Item = (i32, i32)> + Clone, thin: bool) -> Vec<i32> {
    let least = sides
        .clone()
        .map(|(from, to)| i64::from(to) - i64::from(from));
    let least = least.min().unwrap_or(0);
    let mut values: Vec<i32> = sides.flat_map(|(from, to)| [from, to]).collect();
    if values.is_empty() {
        return Vec::new();
    }
    values.sort_unstable();
    let span = i64::from(*values.last().unwrap()) - i64::from(values[0]);
    let tol = if thin {
        (span / 100).min(least / 3)
    } else {
        span / 100
    };
    let tol = tol.max(1);
    let mut clusters: Vec<Vec<i32>> = vec![vec![values[0]]];
    for &v in &values[1..] {
        let last = clusters.last_mut().unwrap();
        if i64::from(v) - i64::from(*last.last().unwrap()) <= tol {
            last.push(v);
        } else {
            clusters.push(vec![v]);
        }
    }
    clusters
        .into_iter()
        .map(|c| {
            let sum: i64 = c.iter().map(|&v| i64::from(v)).sum();
            (sum / c.len() as i64) as i32
        })
        .collect()
}

/// The place of the edge that lies nearest to `v`, the first of two.
fn nearest_edge(edges: &[i32], v: i32) -> usize {
    let after = edges.partition_point(|&edge| edge < v);
    let far = |at: usize| (edges.get(at)).map(|&edge| (i64::from(edge) - i64::from(v)).abs());
    match after.checked_sub(1) {
        Some(before) if far(after).is_none_or(|far_after| far(before) <= Some(far_after)) => before,
        _ => after,
    }
}

fn build_table_spec(cells: Vec<CellSpec>) -> Option<TableSpec> {
    if cells.len() < 2 || cells.len() > MAX_GRID_CELLS {
        return None;
    }
    if cells.iter().all(|c| c.norm.is_empty()) {
        return None;
    }
    // In a table of more than a hundred rows each one is as thin as the usual distance.
    let (rows, cols, places) = grid_of(&cells, false).or_else(|| grid_of(&cells, true))?;
    let cells = (cells.into_iter().zip(places))
        .map(|(cell, (r0, c0, r1, c1))| (cell.norm, r0, c0, r1, c1))
        .collect();
    Some(TableSpec { rows, cols, cells })
}

/// How many rows and columns the cells of a table make, and where each of them begins and ends.
/// Nothing if a cell takes no room in the grid or two take the same.
#[allow(clippy::type_complexity)]
fn grid_of(
    cells: &[CellSpec],
    thin: bool,
) -> Option<(usize, usize, Vec<(usize, usize, usize, usize)>)> {
    let xs = cluster_edges(cells.iter().map(|cell| (cell.left, cell.right)), thin);
    let ys = cluster_edges(cells.iter().map(|cell| (cell.top, cell.bottom)), thin);
    let cols = xs.len().checked_sub(1)?;
    let rows = ys.len().checked_sub(1)?;
    if cols == 0 || rows == 0 || rows.checked_mul(cols)? < 2 || rows * cols > MAX_GRID_CELLS {
        return None;
    }
    let mut occupied = vec![false; rows * cols];
    let mut placed = Vec::with_capacity(cells.len());
    for cell in cells {
        let c0 = nearest_edge(&xs, cell.left);
        let c1 = nearest_edge(&xs, cell.right);
        let r0 = nearest_edge(&ys, cell.top);
        let r1 = nearest_edge(&ys, cell.bottom);
        if !(r0 < r1 && r1 <= rows && c0 < c1 && c1 <= cols) {
            return None;
        }
        for r in r0..r1 {
            for c in c0..c1 {
                let slot = r * cols + c;
                if occupied[slot] {
                    return None;
                }
                occupied[slot] = true;
            }
        }
        placed.push((r0, c0, r1, c1));
    }
    Some((rows, cols, placed))
}

/// Extract visible `[MS-ODRAW]` `gtextUNICODE` (`0x00C0`) WordArt text from a shape,
/// skipping hidden/zero-size shapes, shapes with `fGtext = 0`, and shapes that already
/// carry `ClientTextbox` prose.
pub(crate) fn shape_wordart(body: &[u8]) -> Option<String> {
    if shape_is_hidden(body) || crate::ppt_pictures::shape_zero_size(body) {
        return None;
    }
    let mut disabled = false;
    let mut raw: Option<&[u8]> = None;
    let mut at = 0;
    while let Some((_, inst, kind, data, next)) = next_record(body, at) {
        at = next;
        if !matches!(kind, FOPT | 0xF121 | TERTIARY_FOPT) {
            continue;
        }
        let entries = usize::from(inst);
        let Some(mut extra_off) = entries.checked_mul(6) else {
            continue;
        };
        if extra_off > data.len() {
            continue;
        }
        for entry in data.as_chunks::<6>().0.iter().take(entries) {
            let pid_raw = u16::from_le_bytes([entry[0], entry[1]]);
            let pid = pid_raw & 0x3FFF;
            let complex = pid_raw & 0x8000 != 0;
            let val = u32::from_le_bytes([entry[2], entry[3], entry[4], entry[5]]);
            // [MS-ODRAW] §2.3.21.16 GeometryTextBooleanProperties (0x00FF):
            // fGtext = bit 14 (0x0000_4000), fUsefGtext = bit 30 (0x4000_0000).
            if pid == GTEXT_FLAGS
                && !complex
                && (val & 0x4000_0000) != 0
                && (val & 0x0000_4000) == 0
            {
                disabled = true;
            }
            if complex {
                let len = val as usize;
                let Some(end) = extra_off.checked_add(len) else {
                    break;
                };
                if end > data.len() {
                    break;
                }
                if pid == GTEXT_UNICODE {
                    raw = Some(&data[extra_off..end]);
                }
                extra_off = end;
            }
        }
    }
    if disabled {
        return None;
    }
    let raw = raw?;
    if !extract_shape_norm(body).is_empty() {
        return None;
    }
    let (pairs, _) = raw.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
    let decoded = String::from_utf16_lossy(&units);
    let cleaned = decoded.trim_end_matches('\0');
    let lines: Vec<&str> = cleaned
        .split(['\r', '\n', '\u{000B}'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub(crate) fn wordart_paragraph(text: String) -> Element {
    let mut content = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            content.push(InlineContent::LineBreak);
        }
        content.push(InlineContent::Text(TextSpan::plain(line)));
    }
    Element::Paragraph(Paragraph {
        content,
        ..Paragraph::default()
    })
}

/// Walk a slide container in exact depth-first stream order and return every visible
/// `fIsTable` grid and every visible Escher WordArt text string.
fn slide_extras(
    slide_body: &[u8],
    want_tables: bool,
    want_wordart: bool,
) -> (Vec<TableSpec>, Vec<String>) {
    let mut tables = Vec::new();
    let mut wordart = Vec::new();
    let mut stack = vec![(slide_body, 0usize)];
    while let Some((buf, at)) = stack.pop() {
        let Some((ver, _, kind, body, next)) = next_record(buf, at) else {
            continue;
        };
        stack.push((buf, next));
        match kind {
            GROUP => {
                // Check group header shape (first SHAPE child): skip hidden/zero-size groups, check fIsTable.
                let mut gat = 0;
                let mut first = true;
                let mut skip_group = false;
                let mut is_table = false;
                let mut cells = Vec::new();
                while let Some((_, _, ckind, cbody, cnext)) = next_record(body, gat) {
                    gat = cnext;
                    if ckind == SHAPE {
                        if first {
                            first = false;
                            if shape_is_hidden(cbody) || crate::ppt_pictures::shape_zero_size(cbody)
                            {
                                skip_group = true;
                                break;
                            }
                            is_table = want_tables && shape_is_table(cbody);
                            if !is_table {
                                break;
                            }
                        } else if let Some(cell) = parse_cell_shape(cbody) {
                            cells.push(cell);
                        }
                    }
                }
                if skip_group {
                    continue;
                }
                if is_table {
                    if let Some(spec) = build_table_spec(cells) {
                        tables.push(spec);
                    }
                    continue;
                }
                stack.push((body, 0));
            }
            SHAPE => {
                if want_wordart && let Some(text) = shape_wordart(body) {
                    wordart.push(text);
                }
            }
            _ if ver == 0xF => stack.push((body, 0)),
            _ => {}
        }
    }
    (tables, wordart)
}

fn push_inlines_norm(out: &mut String, inlines: &[InlineContent]) {
    for item in inlines {
        if let InlineContent::Text(span) = item
            && !is_label(span)
        {
            push_norm(out, &span.text);
        }
    }
}

fn push_list_norm(out: &mut String, list: &List) {
    for item in &list.items {
        for el in &item.content {
            match el {
                Element::Paragraph(p) => push_inlines_norm(out, &p.content),
                Element::Heading(h) => push_inlines_norm(out, &h.content),
                Element::List(sub) => push_list_norm(out, sub),
                _ => {}
            }
        }
        if let Some(nested) = &item.nested {
            push_list_norm(out, nested);
        }
    }
}

fn element_norm(el: &Element) -> Option<String> {
    let mut out = String::new();
    match el {
        Element::Paragraph(p) => push_inlines_norm(&mut out, &p.content),
        Element::Heading(h) => push_inlines_norm(&mut out, &h.content),
        Element::List(list) => push_list_norm(&mut out, list),
        _ => return None,
    }
    Some(out)
}

/// How many comparisons a slide may take to find its tables. No real one comes near.
const LOOKS: usize = 1 << 20;

/// Which elements from `start` on hold the words of the cells of `spec`, one cell after the other.
fn cells_at(
    norms: &[Option<String>],
    start: usize,
    spec: &TableSpec,
    looks: &mut usize,
) -> Option<Vec<(usize, usize)>> {
    let mut at = start;
    let mut spans = Vec::new();
    for (words, ..) in &spec.cells {
        let (from, mut rest) = (at, words.as_str());
        while !rest.is_empty() {
            let part = norms.get(at)?.as_deref()?;
            *looks = looks.checked_sub(1 + part.len() / 16)?;
            rest = rest.strip_prefix(part)?;
            at += 1;
        }
        spans.push((from, at));
    }
    (at > start).then_some(spans)
}

/// Make tables of the elements of a slide that hold the words of the cells of `specs`. The tables stand
/// in the order of the file, the elements where one reads them.
fn apply_tables(elements: &mut Vec<Element>, specs: &[TableSpec]) {
    let mut norms: Vec<Option<String>> = elements.iter().map(element_norm).collect();
    let mut parts: Vec<Option<Element>> = elements.drain(..).map(Some).collect();
    let (mut next, mut looks) = (0, LOOKS);
    for spec in specs {
        let mut starts = (next..parts.len()).chain(0..next);
        let found = starts.find_map(|start| {
            looks = looks.checked_sub(1)?;
            Some((start, cells_at(&norms, start, spec, &mut looks)?))
        });
        let Some((start, spans)) = found else {
            continue;
        };
        next = spans.last().map_or(start, |span| span.1);
        norms[start..next].fill(None);
        let table = grid(spec, spans, &mut parts);
        parts[start] = Some(table);
    }
    elements.extend(parts.into_iter().flatten());
}

/// The table of `spec`, whose cells hold the elements in `spans` of `parts`.
fn grid(spec: &TableSpec, spans: Vec<(usize, usize)>, parts: &mut [Option<Element>]) -> Element {
    let mut grid_cells: HashMap<(usize, usize), (usize, usize, Vec<Element>)> =
        HashMap::with_capacity(spec.cells.len());
    let mut covered = vec![false; spec.rows * spec.cols];
    for ((_, r0, c0, r1, c1), (start, end)) in spec.cells.iter().zip(spans) {
        let content = parts[start..end].iter_mut().filter_map(Option::take);
        for r in *r0..*r1 {
            for c in *c0..*c1 {
                if r != *r0 || c != *c0 {
                    covered[r * spec.cols + c] = true;
                }
            }
        }
        grid_cells.insert((*r0, *c0), (*r1 - *r0, *c1 - *c0, content.collect()));
    }
    let mut rows = Vec::with_capacity(spec.rows);
    for r in 0..spec.rows {
        let mut row_cells = Vec::new();
        for c in 0..spec.cols {
            if covered[r * spec.cols + c] {
                continue;
            }
            if let Some((rowspan, colspan, content)) = grid_cells.remove(&(r, c)) {
                row_cells.push(TableCell {
                    content,
                    col_span: colspan as u32,
                    row_span: rowspan as u32,
                    ..Default::default()
                });
            } else {
                row_cells.push(TableCell {
                    content: Vec::new(),
                    col_span: 1,
                    row_span: 1,
                    ..Default::default()
                });
            }
        }
        rows.push(TableRow {
            cells: row_cells,
            is_header: r == 0,
            ..Default::default()
        });
    }
    Element::Table(Table {
        rows,
        ..Default::default()
    })
}
