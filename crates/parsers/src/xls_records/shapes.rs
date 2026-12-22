//! Worksheet drawing text. BIFF interleaves Obj and TxO with the OfficeArt stream. The two
//! empty client records identify where to attach them (MS-XLS 2.4.170, 2.5.194–195).
use super::{
    Biff, CONTINUE, Drawing, Note, Object, Records, Shown, characters, entry, long, place, record,
    whole, word,
};
use crate::{
    sheet_shapes::{Shape, alternative, paragraph},
    xls_texts::{Fonts, Run},
};
use doctwill_core::scripts;
use std::collections::{HashMap, HashSet};

pub(super) const TXO: u16 = 0x01b6;
pub(super) const TEXTBOX: &[u8] = &[0, 0, 0x0d, 0xf0, 0, 0, 0, 0];
/// A shape is a picture or is filled with one. Its three tables can say that once each.
const PICTURES: usize = 6;

/// Reads only successive Continue records. A broken text cannot consume the next Obj or drawing.
fn more<'a>(stream: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    if word(stream, *at)? != CONTINUE {
        return None;
    }
    let mut end = *at;
    let (_, data) = record(stream, &mut end)?;
    if word(stream, end) == Some(0x005d) && data.ends_with(&[0, 0, 0x11, 0xf0, 0, 0, 0, 0]) {
        // Excel can resume the OfficeArt stream in a Continue after the last formatting run.
        return None;
    }
    *at = end;
    Some(data)
}

/// TxO (MS-XLS 2.4.329). The first set of continuations supplies exactly cchText UTF-16 units,
/// with a fresh compression flag in each. The second set holds only formatting, even if it
/// looks like text: eight bytes for each run, which begin with the place of its first letter and
/// the number of its font. Never reserve or iterate over bytes that the file only claims to have.
/// The text has marks around raised and lowered letters.
fn textbox(data: &[u8], stream: &[u8], at: &mut usize, fonts: &Fonts) -> Option<String> {
    let count = usize::from(word(data, 10)?);
    let runs = usize::from(word(data, 12)?);
    let formula = usize::from(word(data, 16)?);
    if data.len() != 18 + formula || !formula.is_multiple_of(2) {
        return None;
    }
    if count == 0 {
        return (runs == 0).then(String::new);
    }
    if runs < 16 || !runs.is_multiple_of(8) {
        return None;
    }
    let mut units = Vec::new();
    while units.len() < count {
        let (&flag, bytes) = more(stream, at)?.split_first()?;
        match flag {
            0 => units.extend(bytes.iter().copied().map(u16::from)),
            1 if bytes.len().is_multiple_of(2) => {
                units.extend(
                    bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .copied()
                        .map(u16::from_le_bytes),
                );
            }
            _ => return None,
        }
    }
    if units.len() != count {
        return None;
    }
    let mut looks = Vec::new();
    while looks.len() < runs {
        looks.extend_from_slice(more(stream, at)?);
    }
    if looks.len() != runs {
        return None;
    }
    let text = String::from_utf16(&units).ok()?;
    // The last one only says where the text ends.
    let looks = looks.as_chunks::<8>().0.split_last()?.1.iter();
    let looks: Vec<Run> = looks
        .map(|run| [0, 2].map(|at| u16::from_le_bytes([run[at], run[at + 1]])))
        .collect();
    Some(fonts.marked(&text, &looks).unwrap_or(text))
}

/// The letters of a note, as far as they are there. What its records say of the looks of the text
/// does not matter for them.
fn letters(data: &[u8], stream: &[u8], at: &mut usize) -> String {
    let size = |at| usize::from(word(data, at).unwrap_or(0));
    let (count, mut runs) = (size(10), size(12));
    let mut units = Vec::new();
    while units.len() < count
        && let Some((&flag, bytes)) = more(stream, at).and_then(<[u8]>::split_first)
    {
        if flag & 1 == 0 {
            units.extend(bytes.iter().copied().map(u16::from));
        } else {
            let pairs = bytes.as_chunks::<2>().0.iter().copied();
            units.extend(pairs.map(u16::from_le_bytes));
        }
    }
    units.truncate(count);
    while runs > 0
        && let Some(looks) = more(stream, at)
    {
        runs = runs.saturating_sub(looks.len().max(1));
    }
    String::from_utf16_lossy(&units)
}

/// One OfficeArt stream and its client records. Each worksheet and each chart has its own
/// coordinate system and its own object id namespace.
#[derive(Default)]
pub(super) struct Art {
    drawing: Drawing,
    chart: bool,
    wide: bool,
    pub current: Object,
    drawn: Object,
    /// Where the last drawing record ended. Only an adjacent record can continue it.
    next: usize,
    previous: u16,
    linked: bool,
    objects: Vec<Object>,
    /// FtCmo ids must be unique within this substream. True for a note.
    ids: HashMap<u16, bool>,
    duplicates: HashSet<u16>,
    notes: Vec<(u16, Note)>,
    /// The texts of the notes, by the numbers of their drawings.
    said: HashMap<u16, String>,
}

impl Art {
    pub fn new(chart: bool, biff: Biff) -> Self {
        Self {
            chart,
            // Only the workbooks since Excel 97 have the records that are read here.
            wide: biff == Biff::Unicode,
            ..Self::default()
        }
    }

    fn keep(&mut self) {
        let object = std::mem::take(&mut self.current);
        if let (true, Some(id)) = (object.caption.note, object.caption.id)
            && let Some(text) = object.caption.text
        {
            self.said.insert(id, text);
        } else if !object.pictures.is_empty()
            || object.own.is_some()
            || !object.texts.is_empty()
            || object.chart.is_some()
            || object.caption.present()
        {
            self.objects.push(object);
        }
    }

    /// A drawing with its own text but no following Obj is not the drawing of the next Obj.
    fn unclaimed(&mut self) {
        if self.drawn.caption.present() {
            self.drawn.caption.broken = true;
            self.objects.push(std::mem::take(&mut self.drawn));
        }
    }

    pub fn record(
        &mut self,
        tag: u16,
        data: &[u8],
        stream: &[u8],
        start: usize,
        at: &mut usize,
        fonts: &Fonts,
    ) {
        let previous = if start == self.next { self.previous } else { 0 };
        match tag {
            // Excel resumes the drawing in either MSODRAWING or CONTINUE between
            // objects. The marker before TxO continues the shape before Obj. Before Excel 97
            // there is no such drawing, and what continues an Obj is the text of a text box.
            0x00ec | CONTINUE
                if self.wide && (tag == 0x00ec || matches!(previous, 0x005d | TXO)) =>
            {
                self.unclaimed();
                let data = whole(stream, at, data);
                self.linked = previous == 0x005d && data.as_ref() == TEXTBOX;
                self.drawn = self.drawing.read(&data, self.chart);
            }
            0x005d => {
                self.keep();
                self.current = std::mem::take(&mut self.drawn);
                let caption = &mut self.current.caption;
                if self.wide {
                    caption.identify(data);
                    caption.broken |= !matches!(previous, 0x00ec | CONTINUE);
                    if let Some(id) = caption.id
                        && self.ids.insert(id, caption.note).is_some()
                    {
                        self.duplicates.insert(id);
                    }
                } else {
                    self.current.stands(data);
                }
            }
            // IMDATA, the picture of the object before it
            0x007f if !self.wide && previous == 0x005d => {
                self.current.own = entry(&whole(stream, at, data));
            }
            TXO if self.wide => {
                let linked = self.linked && matches!(previous, 0x00ec | CONTINUE);
                (self.current.caption).read(data, stream, at, linked, fonts);
            }
            0x001c if self.wide => {
                if let (Some(id), Some(cell)) = (word(data, 6), word(data, 0).zip(word(data, 2))) {
                    let author = word(data, 8).zip(data.get(10)).and_then(|(count, &flags)| {
                        characters(&data[11..], count.into(), flags & 1 != 0)
                    });
                    let text = String::new();
                    self.notes.push((id, Note { cell, author, text }));
                }
            }
            _ => {}
        }
        self.previous = tag;
        self.next = *at;
    }

    /// Chart text boxes have no sheet coordinates of their own. Use the enclosing chart's
    /// anchor and visibility. Do not associate its local object numbers with notes on the sheet.
    pub fn include(&mut self, mut chart: Self) {
        chart.keep();
        chart.unclaimed();
        let parent = &self.current;
        for mut child in chart.objects {
            if !child.caption.present() {
                continue;
            }
            child.caption.broken |= !parent.caption.chart
                || parent.caption.broken
                || parent.corner.is_none()
                || child
                    .caption
                    .id
                    .is_some_and(|id| chart.duplicates.contains(&id));
            child.caption.id = parent.caption.id;
            child.whole = parent.whole;
            child.corner = parent.corner;
            child.place = parent.place;
            // A chart has shape ids of its own. Keep them distinct from those of the
            // worksheet and of the next embedded chart.
            child.hider = parent
                .hider
                .or(child.hider.map(|id| self.drawing.shapes + id));
            child.pictures.clear();
            self.objects.push(child);
        }
        self.drawing.shapes += chart.drawing.shapes;
    }

    pub fn finish(mut self, sheet: &mut Shown) {
        self.keep();
        self.unclaimed();
        for (id, mut note) in self.notes {
            if self.ids.get(&id) == Some(&false) || self.duplicates.contains(&id) {
                sheet.disputed.insert(note.cell);
                self.duplicates.insert(id);
            } else if let Some(text) = self.said.remove(&id) {
                note.text = text;
                sheet.notes.push(note);
            }
        }
        for object in &mut self.objects {
            object.caption.broken |= object
                .caption
                .id
                .is_some_and(|id| self.duplicates.contains(&id))
                || (!self.chart && object.corner.is_none());
        }
        sheet.objects = self.objects;
    }
}

/// A shape's own text, separate from the series labels of a chart and the note on a cell.
#[derive(Default)]
pub(super) struct Caption {
    id: Option<u16>,
    pub broken: bool,
    pub expects_text: bool,
    note: bool,
    chart: bool,
    secret: bool,
    pub description: Option<String>,
    word_art: Option<String>,
    geometry: bool,
    description_expected: bool,
    text: Option<String>,
}

impl Caption {
    /// The common object header (FtCmo). A note uses the same text records as a text box,
    /// but it is already told with its cell. Its drawing is normally hidden.
    fn identify(&mut self, data: &[u8]) {
        self.id = word(data, 6);
        let kind = word(data, 4);
        self.note = kind == Some(0x19);
        self.chart = kind == Some(5);
        self.broken |= !matches!(kind, Some(0..=9 | 11..=20 | 25 | 30));
        self.broken |= data.len() < 22 || word(data, 0) != Some(0x15) || word(data, 2) != Some(18);
    }

    fn read(&mut self, data: &[u8], stream: &[u8], at: &mut usize, linked: bool, fonts: &Fonts) {
        self.secret = word(data, 0).is_some_and(|flags| flags & 0x8000 != 0);
        self.broken |= !linked || !self.expects_text || self.text.is_some();
        self.expects_text = false;
        let mut from = *at;
        let text = textbox(data, stream, at, fonts);
        self.broken |= text.is_none();
        let text = text.or_else(|| {
            let text = self.note.then(|| letters(data, stream, &mut from))?;
            *at = from.max(*at);
            Some(text)
        });
        self.text = Some(text.unwrap_or_default());
    }

    fn present(&self) -> bool {
        !self.note
            && (self.expects_text
                || self.text.is_some()
                || self.description_expected
                || self.geometry)
    }

    fn lines(&self) -> Option<Vec<String>> {
        if self.broken || self.expects_text {
            return None;
        }
        let mut lines = Vec::new();
        if self.geometry {
            lines.extend(paragraph(self.word_art.as_deref()?));
        }
        if let Some(text) = self.text.as_deref().and_then(paragraph)
            && lines.iter().all(|line| *line != scripts::bare(&text))
        {
            lines.push(text);
        }
        if let Some(description) = self
            .description
            .as_deref()
            .and_then(|s| alternative(s, &lines))
        {
            lines.insert(0, description);
        }
        Some(lines)
    }
}

/// MS-ODRAW 2.3.4.4 and 2.3.22.2. A complex string includes its terminating UTF-16 zero.
fn terminated(bytes: &[u8]) -> Option<String> {
    let bytes = bytes.strip_suffix(&[0, 0])?;
    let (pairs, tail) = bytes.as_chunks::<2>();
    if !tail.is_empty() {
        return None;
    }
    let units = pairs.iter().copied().map(u16::from_le_bytes);
    String::from_utf16(&units.collect::<Vec<_>>())
        .ok()
        .filter(|s| !s.contains('\0'))
}

impl Object {
    /// Before Excel 97 the record of an object says itself where it stands and whether it shows.
    fn stands(&mut self, data: &[u8]) {
        let flags = word(data, 8).unwrap_or(0);
        // There is a flag for hidden and one for visible.
        self.hider = (flags & 0x0300 != 0x0200).then_some(0);
        let cell = |row, column| Some((word(data, row)?.into(), word(data, column)?.into()));
        self.corner = cell(14, 10);
        self.last = cell(22, 18);
        let sizes = flags & 2 != 0;
        self.place = data.get(10..26).and_then(|corners| place(corners, !sizes));
    }

    /// An OfficeArt property table stores all six-byte entries first, then the complex values
    /// in the same order. An overrun can hide a visibility flag or change a description's owner.
    pub(super) fn properties(&mut self, number: usize, count: usize, data: &[u8]) -> Option<()> {
        let (entries, mut extra) = data.split_at_checked(count * 6)?;
        for entry in entries.as_chunks::<6>().0 {
            let key = word(entry, 0)?;
            let value = long(entry, 2)?;
            if key & 0x8000 != 0 {
                self.caption.description_expected |= key & 0x3fff == 0x0381;
                let (bytes, rest) = extra.split_at_checked(value as usize)?;
                extra = rest;
                let slot = match key & 0x3fff {
                    0x0381 => &mut self.caption.description,
                    0x00c0 => &mut self.caption.word_art,
                    _ => continue,
                };
                if slot.replace(terminated(bytes)?).is_some() {
                    return None;
                }
                continue;
            }
            match key & 0x3fff {
                0x0104 | 0x0186
                    if key & 0x4000 != 0 && value > 0 && self.pictures.len() < PICTURES =>
                {
                    self.pictures.push(value);
                }
                0x03bf if value & 0x0002_0002 == 0x0002_0002 => {
                    self.hider.get_or_insert(number);
                }
                0x00ff if value & 0x4000_4000 == 0x4000_4000 => self.caption.geometry = true,
                _ => {}
            }
        }
        Some(())
    }
}

#[derive(Default)]
pub(crate) struct Captions {
    pub visible: Vec<Shape>,
    pub hidden: usize,
    pub lost: usize,
}

impl Records {
    pub(crate) fn captions(&self, index: usize) -> Captions {
        let mut found = Captions::default();
        let Some(sheet) = self.sheets.get(index) else {
            return found;
        };
        let mut hidden = HashSet::new();
        for object in &sheet.objects {
            let caption = &object.caption;
            if !caption.present() {
                continue;
            }
            let Some(lines) = caption.lines() else {
                found.lost += 1;
                continue;
            };
            if lines.is_empty() {
                continue;
            }
            let hider = if self.undrawn {
                Some(object.whole)
            } else {
                sheet.hider(object)
            };
            if let Some(hider) = hider {
                hidden.insert(hider);
            } else if caption.secret {
                found.hidden += 1;
            } else {
                found.visible.push(Shape {
                    at: object.corner,
                    lines,
                    ..Shape::default()
                });
            }
        }
        found.hidden += hidden.len();
        found.visible.sort_by_key(|shape| shape.at);
        found
    }
}
