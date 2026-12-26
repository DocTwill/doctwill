//! The words that a binary deck hides.
//!
//! The shared reader takes the text of every shape, also of one that a flag of its own or of a group
//! around it hides ([MS-ODRAW] 2.3.4.44, `fHidden`), and of one that stands wholly beside the slide.
//! `ppt_pictures` walks the shapes of a deck and tells these here. They lose their words in place, so that
//! every offset of the deck stays.
//!
//! A text becomes blank and does not go away. Where the shared reader finds no text on the slides, it
//! takes the outline and all slides of earlier saves for the deck: hidden words would come back, deleted
//! ones would appear, and all pictures would stand on one slide. So a deck without a text gets a blank one.
use crate::ppt_pictures::{
    CLIENT_ANCHOR, DeckStreams, FLAGS, FSP, GROUP_SPACE, is_table, properties, record, records,
    sides_on_slide, tables,
};
use doctwill_core::Builder;
use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
    ops::Range,
};

pub(crate) const COLOR_SCHEME: u16 = 0x07F0;
const ROUND_TRIP_PLACEHOLDER: u16 = 0x0420;
const OBJECT_REFERENCE: u16 = 0x0BC1;
const PLACEHOLDER: u16 = 0x0BC3;
pub(crate) const OUTLINE_REFERENCE: u16 = 0x0F9E;
pub(crate) const TEXT_CHARS: u16 = 0x0FA0;
pub(crate) const TEXT_BYTES: u16 = 0x0FA8;
const GROUP: u16 = 0xF003;
const CHILD_ANCHOR: u16 = 0xF00F;
const CLIENT_DATA: u16 = 0xF011;
/// The words of WordArt, and a whole shape as a package: `gtextUNICODE` and `metroBlob`.
const WORDED: [u16; 2] = [0x00C0, 0x03A9];
/// What hides a shape whose flags cannot be read.
pub(crate) const UNREAD: usize = usize::MAX - 1;

const TEXT_BOX: u16 = 0xF00D;
const TEXT_HEADER: u16 = 0x0F9F;
const NOTES: u32 = 2;
const OTHER: u32 = 4;
/// What makes a shape move: in its own data, and the one that an animation of its page names.
const ANIMATION: u16 = 0x1014;
const MOVED: u16 = 0x2AFB;
/// Records of a page that hold others without saying so.
const TAGGED: u16 = 0x138B;
/// The placeholders for titles, on masters and on slides.
const TITLES: [u8; 5] = [0x01, 0x03, 0x0D, 0x0F, 0x11];
/// How wide a letter is and how high a line, in units of a slide, of which 576 are an inch: those of letters of
/// 18 points.
const LETTER: i64 = 72;
const LINE: i64 = 173;

/// A slide or a master with the size of all slides, to tell which shapes stand beside it.
pub(crate) struct Page<'a> {
    records: &'a [u8],
    size: [i32; 2],
    /// The shapes that its animations name.
    moving: OnceCell<HashSet<u32>>,
}

impl<'a> Page<'a> {
    pub(crate) fn new(records: &'a [u8], size: [i32; 2]) -> Self {
        Self {
            records,
            size,
            moving: OnceCell::new(),
        }
    }

    /// Whether a shape stands wholly beside the page, and so do its words. People name a slide with a title
    /// that does not show, and what an animation names can come to show.
    pub(crate) fn beside(&self, shape: &[u8]) -> bool {
        let part = |kind| {
            let mut parts = records(shape);
            parts.find(|record| record.2 == kind).map(|own| own.3)
        };
        let anchor = part(CLIENT_ANCHOR);
        let sides = anchor.and_then(|anchor| sides_on_slide(anchor, part(GROUP_SPACE)));
        let Some([left, top, right, bottom]) = sides.map(|sides| sides.map(i64::from)) else {
            return false;
        };
        // Words that a frame is too small for show above it or below it.
        let mut letters = 0;
        for (_, _, kind, body) in records(part(TEXT_BOX).unwrap_or_default()) {
            letters += match kind {
                TEXT_CHARS => body.len() as i64 / 2,
                TEXT_BYTES => body.len() as i64,
                // They stand in the outline.
                OUTLINE_REFERENCE => return false,
                _ => 0,
            };
        }
        let rows = letters * LETTER / (right - left).max(LETTER) + 1;
        let more = (rows * LINE - (bottom - top)).max(0);
        let [width, height] = self.size.map(i64::from);
        let beside = left >= width
            || right <= 0 && left < 0
            || top - more >= height
            || bottom + more <= 0 && top < 0;
        let data = part(CLIENT_DATA).unwrap_or_default();
        let titled = |(_, _, kind, body): (u16, u16, u16, &[u8])| {
            kind == PLACEHOLDER && body.get(4).is_some_and(|own| TITLES.contains(own))
        };
        beside
            && !records(data).any(|own| own.2 == ANIMATION || titled(own))
            && !part(FSP)
                .and_then(number)
                .is_some_and(|own| self.moving().contains(&own))
    }

    /// A saved page number can be a literal in an ordinary box where the
    /// notes master puts a page number. Require a narrow corner of the page,
    /// a single decimal number, and no explicit role for the box.
    fn corner_number(&self, shape: &[u8]) -> bool {
        let Some(anchor) = records(shape).find(|r| r.2 == CLIENT_ANCHOR) else {
            return false;
        };
        let Some([left, top, right, bottom]) = sides_on_slide(anchor.3, None) else {
            return false;
        };
        let [width, height] = self.size;
        // Boxes may run past the edge of the page. Only their intersection
        // with the page determines whether they are in a margin.
        let (left, right) = (left.max(0), right.min(width));
        let (top, bottom) = (top.max(0), bottom.min(height));
        let corner = right <= width / 2 || left >= width / 2;
        let margin = bottom <= height / 12 || top >= height - height / 12;
        if !corner || !margin || left >= right || top >= bottom || placeholder(shape) {
            return false;
        }
        let mut digits = false;
        for (_, _, kind, data) in records(shape)
            .filter(|r| r.2 == TEXT_BOX)
            .flat_map(|r| records(r.3))
        {
            match kind {
                TEXT_HEADER if number(data) != Some(OTHER) => return false,
                TEXT_BYTES | TEXT_CHARS => {
                    if digits || data.len() > 16 {
                        return false;
                    }
                    let text = decode(kind, data);
                    let text = text.trim();
                    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
                        return false;
                    }
                    digits = true;
                }
                _ => {}
            }
        }
        digits
    }

    fn moving(&self) -> &HashSet<u32> {
        self.moving.get_or_init(|| {
            let (mut named, mut open) = (HashSet::new(), vec![self.records]);
            while let Some(data) = open.pop() {
                for (version, _, kind, body) in records(data) {
                    match kind {
                        MOVED => named.extend(body.get(8..).and_then(number)),
                        _ if version == 0xF || kind == TAGGED => open.push(body),
                        _ => {}
                    }
                }
            }
            named
        })
    }
}

/// Whether a shape has a text box.
pub(crate) fn worded(shape: &[u8]) -> bool {
    records(shape).any(|record| record.2 == TEXT_BOX)
}

fn number(data: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(..4)?.try_into().ok()?))
}

/// Where a shape stands.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Place {
    /// On a slide that shows.
    Slide,
    /// On a master of such a slide.
    Master,
    /// On a page of notes, a hidden slide or one that is no longer in the deck.
    Aside,
}

/// The records of a deck that hold hidden words.
#[derive(Default)]
pub(crate) struct Covered {
    records: Vec<Range<usize>>,
    /// References to another ID for the identical master.
    pub(crate) masters: Vec<(usize, u32)>,
    /// TextHeaderAtoms on notes pages that need a different type in the copy for the reader.
    notes: Vec<(usize, u32)>,
    /// Stars in notes that stand for the date, slide number, header or footer.
    fields: Vec<usize>,
    /// The hidden shapes and groups with words on slides.
    shapes: HashSet<usize>,
    /// The words of those on masters. A deck has a copy of them for each layout.
    fixed: HashMap<usize, String>,
    /// Whether a shape is covered because its flags cannot be read.
    unread: bool,
    /// Whether the last save names every slide.
    pub(crate) complete: bool,
    /// Whether one of these has a text.
    pub(crate) spoken: bool,
    /// The first color scheme of a slide.
    pub(crate) scheme: Option<Range<usize>>,
}

/// Whether nothing of a shape is cut, so that all its flags can be read.
pub(crate) fn whole(shape: &[u8]) -> bool {
    let mut at = 0;
    while let Some((_, count, kind, body, next)) = record(shape, at) {
        let length = shape[at + 4..at + 8]
            .try_into()
            .map_or(0, u32::from_le_bytes);
        if length as usize != body.len() || is_table(kind) && body.len() < 6 * usize::from(count) {
            return false;
        }
        at = next;
    }
    !properties(tables(shape)).any(|(id, complex, _)| id == FLAGS && complex)
}

/// Whether the shared reader finds a text on a slide. It does not count the text of tables, which are
/// groups. `outline` says whether the outline of the deck has a text of the slide.
pub(crate) fn speaks(slide: &[u8], outline: bool) -> bool {
    let mut open = vec![(slide, false)];
    while let Some((data, grouped)) = open.pop() {
        for (version, _, kind, body) in records(data) {
            match kind {
                TEXT_CHARS | TEXT_BYTES if !body.is_empty() => return true,
                OUTLINE_REFERENCE if outline => return true,
                GROUP if grouped => {}
                _ if version == 0xF => open.push((body, grouped || kind == GROUP)),
                _ => {}
            }
        }
    }
    false
}

impl Covered {
    /// The shared reader keeps only Tx_TYPE_NOTES on a notes page. A plain text box there is
    /// often Tx_TYPE_OTHER. Tell the reader the role of each box, preserving its runs and order.
    pub(crate) fn note(&mut self, shape: &[u8], base: usize, page: Option<&Page<'_>>) {
        if page.is_some_and(|page| page.corner_number(shape)) {
            return;
        }
        // [MS-PPT] PlaceholderEnum: the slide image on a master or a page, date, number, foot
        // and head. RoundTripHFPlaceholder12Atom also stands for a header or footer.
        let data = records(shape).filter(|r| r.2 == CLIENT_DATA);
        let aside = data.flat_map(|r| records(r.3)).any(|(_, _, kind, body)| {
            kind == ROUND_TRIP_PLACEHOLDER
                || kind == PLACEHOLDER && matches!(body.get(4), Some(5 | 7..=11))
        });
        let mut at = 0;
        while let Some((_, _, kind, text, next)) = record(shape, at) {
            if kind == TEXT_BOX {
                let role = if aside { OTHER } else { NOTES };
                let start = base + at + 8;
                let mut pos = 0;
                let mut words = None;
                while let Some((_, _, kind, body, end)) = record(text, pos) {
                    let offset = start + pos + 8;
                    match kind {
                        TEXT_HEADER => {
                            words = None;
                            if number(body).is_some_and(|own| own != role) {
                                self.notes.push((offset, role));
                            }
                        }
                        TEXT_CHARS | TEXT_BYTES => words = Some((offset, body, kind == TEXT_CHARS)),
                        0x0FD8 | 0x0FF7..=0x0FFA | 0x1015 if !aside => {
                            // Field offsets count UTF-16 units, or bytes for a TextBytesAtom.
                            if let (Some((from, text, wide)), Some(index)) = (words, number(body)) {
                                let star: &[u8] = if wide { b"*\0" } else { b"*" };
                                let at = (index as usize).saturating_mul(star.len());
                                if text.get(at..).is_some_and(|s| s.starts_with(star)) {
                                    self.fields.push(from + at);
                                }
                            }
                        }
                        _ => {}
                    }
                    pos = end;
                }
            }
            at = next;
        }
    }

    /// Cover a shape whose body begins at `base`. `unit` is the shape that hides it, or the group if it
    /// stands in a hidden one.
    pub(crate) fn hide(
        &mut self,
        shape: &[u8],
        base: usize,
        unit: usize,
        grouped: bool,
        place: Place,
    ) {
        // The words of a placeholder of a master only prompt for those of a slide.
        if place == Place::Master && placeholder(shape) {
            return;
        }
        let (mut words, mut worded) = (String::new(), false);
        let mut open = vec![(shape, base)];
        while let Some((data, base)) = open.pop() {
            let mut at = 0;
            while let Some((version, count, kind, body, next)) = record(data, at) {
                let covers = match kind {
                    TEXT_CHARS | TEXT_BYTES => {
                        words.push_str(&decode(kind, body));
                        true
                    }
                    OUTLINE_REFERENCE => {
                        worded = true;
                        true
                    }
                    OBJECT_REFERENCE => true,
                    // A table is told by the places of its cells.
                    CHILD_ANCHOR => grouped,
                    _ if is_table(kind) => {
                        let table = std::iter::once((version, count, kind, body));
                        let holds = properties(table)
                            .any(|(id, complex, _)| complex && WORDED.contains(&id));
                        worded |= holds;
                        holds
                    }
                    _ => {
                        if version == 0xF {
                            open.push((body, base + at + 8));
                        }
                        false
                    }
                };
                if covers {
                    self.records.push(base + at..base + next);
                }
                at = next;
            }
        }
        // The sign for a date or a number is no word.
        if !worded && words.chars().all(|c| c.is_whitespace() || c == '*') {
            return;
        }
        match place {
            Place::Aside => {}
            _ if unit == UNREAD => self.unread = true,
            Place::Slide => drop(self.shapes.insert(unit)),
            Place::Master => drop(self.fixed.entry(unit).or_insert(words)),
        }
    }
}

pub(crate) fn placeholder(shape: &[u8]) -> bool {
    let data = records(shape).filter(|record| record.2 == CLIENT_DATA);
    data.flat_map(|record| records(record.3))
        .any(|record| matches!(record.2, PLACEHOLDER | ROUND_TRIP_PLACEHOLDER))
}

pub(crate) fn decode(kind: u16, body: &[u8]) -> String {
    if kind == TEXT_BYTES {
        return body.iter().map(|&byte| char::from(byte)).collect();
    }
    let units = body.as_chunks::<2>().0.iter();
    char::decode_utf16(units.map(|&unit| u16::from_le_bytes(unit)))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// Take the words out of a record: a text becomes blank, what stands for a text becomes a blank one, and
/// any other record becomes one that no reader knows.
fn blank(stream: &mut [u8], own: Range<usize>) {
    let (head, body) = stream[own].split_at_mut(8);
    match u16::from_le_bytes([head[2], head[3]]) {
        TEXT_CHARS => (body.as_chunks_mut::<2>().0.iter_mut()).for_each(|unit| *unit = [b' ', 0]),
        TEXT_BYTES => body.fill(b' '),
        OUTLINE_REFERENCE | COLOR_SCHEME => {
            head[2..4].copy_from_slice(&TEXT_BYTES.to_le_bytes());
            body.fill(b' ');
        }
        _ => head[..4].fill(0),
    }
}

/// Take the hidden words out of a deck. Says whether its text may be given.
pub(crate) fn conceal(
    bytes: &mut bytes::Bytes,
    deck: &mut DeckStreams,
    mut covered: Covered,
    out: &mut Builder,
) -> bool {
    let hides = !covered.records.is_empty();
    if covered.complete && (hides || !covered.spoken) {
        covered.records.extend(covered.scheme.take());
    }
    let notes = !covered.notes.is_empty() || !covered.fields.is_empty();
    if deck.encrypted() || covered.records.is_empty() && !notes && covered.masters.is_empty() {
        return true;
    }
    let fixed: HashSet<_> = covered.fixed.into_values().collect();
    crate::visibility::left_out(out, "shapes", covered.shapes.len() + fixed.len());
    if covered.unread {
        out.field("incomplete", true);
        out.warn("Left out shapes of a slide that are damaged: they may be hidden.".into());
    }
    // An older slide may show what the last save hides.
    let told = covered.complete || covered.shapes.is_empty();
    for (at, value) in covered.notes.into_iter().chain(covered.masters) {
        deck.main[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    for at in covered.fields {
        deck.main[at] = b' ';
    }
    for own in covered.records {
        blank(&mut deck.main, own);
    }
    if let Some(changed) = told
        .then(|| crate::ppt_outline::replaced(bytes, &deck.main))
        .flatten()
    {
        *bytes = changed.into();
    } else if hides {
        out.field("incomplete", true);
        out.warn("Left out the text: the file is damaged and hides some of it.".into());
        return false;
    } else if notes {
        out.field("incomplete", true);
        out.warn("Some text boxes on notes pages could not be read.".into());
    }
    true
}
