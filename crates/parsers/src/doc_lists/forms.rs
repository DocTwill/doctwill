//! The boxes to tick and the lists to choose from in the forms of Word 97 files. Such a field has
//! no result in the text, `\x13 FORMCHECKBOX \x01\x15`: the data of the last character tells what
//! Word shows ([MS-DOC] §2.9.78, FFData), and the shared reader shows nothing. So a stand-in takes
//! the room of the name in the stream. It leaves with hidden text like any other word, and what
//! the field shows takes its place in the finished document.
use super::{
    records::{Runs, Text, long, part, properties, take, word},
    symbols::free,
    texts,
};
use office_oxide::DocumentIR;

const NAMES: [&[u8]; 4] = [
    b"FORMCHECKBOX",
    b"FORMDROPDOWN",
    b"F\0O\0R\0M\0C\0H\0E\0C\0K\0B\0O\0X\0",
    b"F\0O\0R\0M\0D\0R\0O\0P\0D\0O\0W\0N\0",
];
/// How many characters may stand between the name of a field and its marks.
const NEAR: usize = 32;
/// An optional hyphen disappears without moving the text after it.
const NOTHING: u8 = 31;

/// What the fields show, and the control character on both sides of their numbers in the stream.
#[derive(Default)]
pub(super) struct Forms(char, Vec<String>);

impl Forms {
    pub fn mark(doc: &mut [u8], table: &[u8], data: &[u8]) -> Option<Self> {
        // What a field shows stands there. Most files have no such stream.
        if data.is_empty() {
            return None;
        }
        let text = Text::read(doc, table)?;
        let finders = NAMES.map(memchr::memmem::Finder::new);
        let mut names = Vec::new();
        for piece in &text.pieces {
            let bytes = doc.get(piece.at..)?.get(..piece.len * piece.width)?;
            for name in &finders[2 * piece.width - 2..2 * piece.width] {
                let places = name.find_iter(bytes);
                let places = places.filter(|at| at % piece.width == 0);
                names.extend(places.map(|at| piece.cp + at / piece.width));
            }
        }
        if names.is_empty() {
            return None;
        }
        let stand = free(doc, &text)?.pop()?;
        let runs = Runs::read(doc, part(doc, table, 0xfa)?, &[], false, properties)?;
        let mut forms = Self(stand.into(), Vec::new());
        let mut room = doc.len() + data.len();
        for name in names {
            let Some(shown) = forms.stand_in(doc, data, &text, &runs, name) else {
                continue;
            };
            let Some(left) = room.checked_sub(shown.len()) else {
                break;
            };
            room = left;
            forms.1.push(shown);
        }
        Some(forms)
    }

    /// Make the stand-in the result of the field whose name begins at `name`. Gives what it shows.
    fn stand_in(
        &self,
        doc: &mut [u8],
        data: &[u8],
        text: &Text,
        runs: &Runs,
        name: usize,
    ) -> Option<String> {
        let unit = |cp| text.unit(doc, cp);
        let mut before = (name.saturating_sub(NEAR)..name).rev();
        let start = before.find(|&cp| unit(cp) != Some(32))?;
        let mark = (name..name + NEAR).find(|&cp| unit(cp).is_none_or(|unit| unit < 32))?;
        let end = mark + 1 + usize::from(unit(mark + 1) == Some(20));
        if [start, mark, end].map(unit) != [Some(19), Some(1), Some(21)] {
            return None;
        }
        let at = text.alone(doc, mark)?.start as u32;
        let shown = result(data, runs.place(at)?).filter(|shown| !shown.is_empty())?;
        let mut bytes = vec![20, self.0 as u8];
        bytes.extend(self.1.len().to_string().bytes());
        bytes.push(self.0 as u8);
        // The number must stay in one piece, so its characters have the same properties.
        let first = if start + 1 < name { name - 1 } else { name };
        let places = (first..end).map(|cp| text.alone(doc, cp));
        let places: Vec<_> = places.collect::<Option<_>>()?;
        let number = places.get(1..bytes.len())?;
        let (from, to) = (number.first()?.start, number.last()?.end);
        let run = runs.rest(from as u32);
        if number.len() + first > name + NAMES[0].len() || run < to - from {
            return None;
        }
        bytes.resize(places.len(), NOTHING);
        bytes[mark - first] = 1;
        for (place, byte) in places.into_iter().zip(bytes) {
            let width = place.len();
            doc[place].copy_from_slice(&[byte, 0][..width]);
        }
        Some(shown)
    }

    pub fn any(&self) -> bool {
        !self.1.is_empty()
    }

    /// Put what the fields show into the finished document.
    pub fn show(&self, ir: &mut DocumentIR) {
        if !self.any() {
            return;
        }
        texts(ir, &mut |text| {
            if text.contains(self.0) {
                let shown = |number: &str| self.1.get(number.parse::<usize>().ok()?);
                let parts = text.split(self.0).enumerate().map(|(i, part)| match i % 2 {
                    0 => part,
                    _ => shown(part).map_or("", String::as_str),
                });
                *text = parts.collect();
            }
        });
    }
}

/// What a field shows by its data at this place of the Data stream.
fn result(data: &[u8], at: u32) -> Option<String> {
    let data = data.get(at as usize..)?;
    let size = long(data, 0)? as usize;
    let mut field = data.get(usize::from(word(data, 4)?)..size)?;
    let head = take(&mut field, 10)?;
    if long(head, 0)? != u32::MAX {
        return None;
    }
    let bits = word(head, 4)?;
    // The name of the field.
    string(&mut field, 2)?;
    let start = word(take(&mut field, 2)?, 0)?;
    // 25 stands for a field that nobody changed.
    let state = Some(bits >> 2 & 31).filter(|&state| state != 25);
    let state = state.unwrap_or(start);
    match bits & 3 {
        1 => Some(if state == 0 { "☐" } else { "☒" }.into()),
        2 => {
            // The format, two texts of help and two macros come before the entries.
            for _ in 0..5 {
                string(&mut field, 2)?;
            }
            let head = take(&mut field, 6)?;
            let (count, extra) = (word(head, 2)?, word(head, 4)?);
            if word(head, 0)? != u16::MAX || state >= count {
                return None;
            }
            for _ in 0..state {
                string(&mut field, extra.into())?;
            }
            string(&mut field, 0)
        }
        _ => None,
    }
}

/// The next string, with its length before it and `after` bytes behind it.
fn string(field: &mut &[u8], after: usize) -> Option<String> {
    let len = word(take(field, 2)?, 0)?;
    let units = take(field, 2 * usize::from(len))?.as_chunks::<2>().0;
    take(field, after)?;
    let units = units.iter().map(|&unit| u16::from_le_bytes(unit));
    let shown = char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
    Some(shown.filter(|c| !c.is_control()).collect())
}
