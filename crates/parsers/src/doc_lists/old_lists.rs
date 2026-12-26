//! The numbers and bullets of Word 6 and 95. These files have no definitions of lists. Each paragraph
//! says how its own mark looks, and Word counts as long as paragraphs with the same look follow each
//! other, whatever number a later one names as the first. The shared reader knows nothing of it.
use super::{
    Story, levels,
    records::{Props, word},
};
use crate::office::{
    bullets::{self, is_label},
    numbering::{self, BULLET, CLOSE, OPEN},
};
use office_oxide::{
    DocumentIR,
    ir::{Element, InlineContent, ListItem, Paragraph},
};
use std::cell::RefCell;

/// The levels of headings are 1 to 9. A paragraph of another one has a number or a bullet, or it stands
/// in a list without a mark, and the count goes on behind it.
const HEADINGS: std::ops::RangeInclusive<u8> = 1..=9;
const NUMBER: u8 = 10;
const SIGN: u8 = 11;
const PAUSE: u8 = 12;
/// The format of a mark without a number.
const NONE: u8 = 0xff;

/// How the mark of a paragraph looks.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    format: u8,
    start: u16,
    /// The mark of the level above stands in front of the number, and a blank behind that.
    above: bool,
    spaced: bool,
    /// Headings count anew in each section.
    restarts: bool,
    /// ANLD fNumber1 and fNumberAcross.
    once: bool,
    across: bool,
    /// The letters in front of the number and those behind it.
    letters: [u8; 32],
    sizes: [u8; 2],
}

impl Look {
    /// Whether the numbers of both belong to one list.
    fn like(self, other: Self) -> bool {
        Self { start: 0, ..self } == Self { start: 0, ..other }
    }

    /// Whether none of its letters shows.
    fn blank(&self) -> bool {
        let size: usize = self.sizes.iter().map(|&n| usize::from(n)).sum();
        (self.letters[..size].iter()).all(|letter| matches!(letter, b' ' | 0xa0))
    }

    fn read(record: &[u8]) -> Option<Self> {
        let record: &[u8; 52] = record.try_into().ok()?;
        let size = usize::from(record[1]) + usize::from(record[2]);
        let mut letters = [0; 32];
        letters
            .get_mut(..size)?
            .copy_from_slice(&record[20..20 + size]);
        Some(Self {
            format: record[0],
            start: word(record, 10)?,
            above: record[3] & 4 != 0,
            spaced: record[4] & 2 != 0,
            once: record[16] != 0,
            across: record[17] != 0,
            restarts: record[18] != 0,
            letters,
            sizes: [record[1], record[2]],
        })
    }

    /// Writes a number as the look has it. `None` if nobody can tell a part of it.
    fn write(&self, value: u32, into: &mut String) -> Option<()> {
        let [before, after] = self.sizes.map(usize::from);
        let mut letters = self.letters[..before + after].iter().map(|&b| match b {
            b' '..=b'~' => Some(b.into()),
            b'\t' => Some(' '),
            _ => None,
        });
        for letter in letters.by_ref().take(before) {
            into.push(letter?);
        }
        if self.format != NONE {
            into.push_str(&numbering::written(value, levels::format(self.format)?)?);
        }
        for letter in letters {
            into.push(letter?);
        }
        Some(())
    }
}

/// The looks that the paragraphs and styles of a file name, `None` for one that cannot be read.
#[derive(Default)]
pub(super) struct Looks(RefCell<Vec<Option<Look>>>);

impl Looks {
    /// Takes the two properties that say something about the mark of a paragraph.
    pub fn set(&self, props: &mut Props, code: u8, value: &[u8]) {
        match code {
            12 => {
                let (look, mut looks) = (Look::read(value), self.0.borrow_mut());
                // Most paragraphs have the look of the one before.
                if looks.last() != Some(&look) {
                    looks.push(look);
                }
                props.location = u32::try_from(looks.len() - 1).ok();
            }
            13 => props.depth = value.first().copied(),
            _ => {}
        }
    }

    fn get(&self, number: Option<u32>) -> Option<Look> {
        *self.0.borrow().get(number? as usize)?
    }
}

/// The number of a paragraph.
struct Count {
    look: Look,
    value: u32,
    /// Each paragraph names its own number, as Word 97 writes it into such files.
    own: bool,
}

#[derive(Default)]
struct Track {
    count: Option<Count>,
    waiting: Option<usize>,
}

/// The marks of the paragraphs of a file, counted in their order.
#[derive(Default)]
pub(super) struct Marks {
    /// Each with the place of its paragraph among all lines with text, and among all paragraphs.
    items: Vec<([usize; 2], String)>,
    counts: [usize; 2],
    /// The first line with text of the paragraph that is open.
    open: Option<[usize; 2]>,
    /// The number before.
    last: Option<Count>,
    tracks: Vec<Track>,
    column: usize,
    numbered: bool,
    /// The last look and number of each level of headings, and the looks that the styles give to them.
    levels: [Option<(Look, u32)>; 9],
    styles: [Option<Look>; 9],
    pub skipped: bool,
}

impl Marks {
    pub fn new(looks: &Looks, styles: &[Props]) -> Self {
        let mut marks = Self::default();
        for style in styles.iter().filter(|style| style.heading) {
            let level = style
                .outline
                .and_then(|level| marks.styles.get_mut(usize::from(level)));
            if let Some(level) = level {
                *level = looks.get(style.location);
            }
        }
        marks
    }

    /// The next line with text. `first` says whether a paragraph begins with it.
    pub fn line(&mut self, first: bool) {
        let place = self.counts;
        self.counts[0] += 1;
        self.counts[1] += usize::from(first);
        self.open.get_or_insert(place);
    }

    /// End a list that only named an isolated cell. A single marker may
    /// belong to a field, so keep the omission notice until a second
    /// matching item confirms the direction and the series.
    fn end_track(&mut self, i: usize) {
        if let Some(track) = self.tracks.get_mut(i) {
            track.count = None;
            if let Some(place) = track.waiting.take() {
                self.items[place].1.clear();
                self.skipped = true;
            }
        }
    }

    pub fn end_table(&mut self) {
        for i in 0..self.tracks.len() {
            self.end_track(i);
        }
        self.tracks.clear();
        self.column = 0;
        self.numbered = false;
    }

    /// The end of a paragraph with these properties, of which the style
    /// gave some. Table rows have their own end mark, after the last cell.
    pub fn end(
        &mut self,
        looks: &Looks,
        props: &Props,
        style: &Props,
        available: &mut usize,
        cell_end: bool,
    ) {
        let place = self.open.take();
        let mut waiting = None;
        let mark = if props.table {
            self.last = None;
            if props.row_end {
                self.column = 0;
                self.numbered = false;
                return;
            }
            let column = self.column;
            let numbered = self.numbered;
            if cell_end {
                self.column += 1;
                self.numbered = false;
            }
            if column >= super::rows::OLD_CELLS {
                self.skipped |= props.depth == Some(NUMBER);
                return;
            }
            if props.depth == Some(NUMBER)
                && let Some(look) = looks.get(props.location)
            {
                if numbered && look.once {
                    return;
                }
                self.numbered = !cell_end;
                // One track in reading order, or one for each column.
                let lane = if look.across { 0 } else { column + 1 };
                if lane >= self.tracks.len() {
                    self.tracks.resize_with(lane + 1, Track::default);
                }
                let continues = self.tracks[lane]
                    .count
                    .as_ref()
                    .is_some_and(|last| last.look.like(look));
                if continues {
                    self.tracks[lane].waiting = None;
                } else {
                    self.end_track(lane);
                    waiting = Some(lane);
                }
                self.last = self.tracks[lane].count.take();
                let mark = self.next(looks, props, style);
                self.tracks[lane].count = self.last.take();
                mark
            } else {
                if props.depth != Some(PAUSE) {
                    self.end_track(0);
                    self.end_track(column + 1);
                }
                self.next(looks, props, style)
            }
        } else {
            if !self.tracks.is_empty() || self.column > 0 {
                self.end_table();
            }
            self.next(looks, props, style)
        };
        self.skipped |= mark == Some(None);
        let Some((place, label)) = place.zip(mark.flatten()) else {
            return;
        };
        match available.checked_sub(label.len() + size_of::<([usize; 2], String)>()) {
            Some(left) => {
                *available = left;
                if let Some(lane) = waiting {
                    self.tracks[lane].waiting = Some(self.items.len());
                }
                self.items.push((place, label));
            }
            None => {
                *available = 0;
                self.skipped = true;
            }
        }
    }

    /// The mark of the next paragraph, or `None` for one that has none. Where nobody can tell it, there
    /// is one without a text.
    fn next(&mut self, looks: &Looks, props: &Props, style: &Props) -> Option<Option<String>> {
        let depth = props.depth.unwrap_or_default();
        let last = match depth {
            PAUSE => return None,
            _ => self.last.take(),
        };
        if HEADINGS.contains(&depth) {
            // Styles for titles are made from those of headings, but Word does not number them.
            if style.heading {
                return Some(self.heading(usize::from(depth) - 1, looks.get(props.location)));
            }
            return (style.depth != props.depth).then_some(None);
        }
        let label = match depth {
            NUMBER => {
                let look = looks.get(props.location);
                let Some(look) = look else {
                    return Some(None);
                };
                let start = look.start.into();
                let (value, own) = match last {
                    Some(last) if last.look.like(look) => {
                        let next = last.value.saturating_add(1);
                        let names = last.look.start != look.start && (last.own || start == next);
                        (if names { start } else { next }, last.own || names)
                    }
                    _ => (start, false),
                };
                self.last = Some(Count { look, value, own });
                match (look.format, look.sizes) {
                    (NONE, _) if look.blank() => return None,
                    // The same sign for each of them, mostly one of a symbol font
                    (NONE, [0, 1] | [1, 0]) => BULLET.to_owned(),
                    _ => {
                        let mut label = String::new();
                        if look.write(value, &mut label).is_none() {
                            return Some(None);
                        }
                        ended(label)
                    }
                }
            }
            SIGN if looks.get(props.location).is_some_and(|look| look.blank()) => return None,
            SIGN => BULLET.to_owned(),
            _ => return None,
        };
        Some(Some(label))
    }

    fn heading(&mut self, level: usize, look: Option<Look>) -> Option<String> {
        self.levels[level + 1..].fill(None);
        // As in later files, a jump down the outline begins the levels between.
        for (known, style) in self.levels[..level].iter_mut().zip(&self.styles) {
            if known.is_none() {
                *known = style.map(|look| (look, look.start.into()));
            }
        }
        let look = look?;
        let value = match self.levels[level] {
            Some((_, value)) => value.saturating_add(1),
            None => look.start.into(),
        };
        self.levels[level] = Some((look, value));
        // The levels above that stand in front, one because of the other
        let shown = self.levels[..=level]
            .iter()
            .rposition(|known| known.is_none_or(|(look, _)| !look.above));
        let mut label = String::new();
        for (i, known) in self.levels[..=level]
            .iter()
            .enumerate()
            .skip(shown.unwrap_or(0))
        {
            let (look, value) = (*known)?;
            if look.restarts {
                return None;
            }
            if look.spaced && !label.is_empty() && i > 0 {
                label.push(' ');
            }
            look.write(value, &mut label)?;
        }
        Some(ended(label))
    }

    /// The marks for a text that the shared reader cut into so many paragraphs. It makes one of each
    /// line where the file has no table.
    pub fn story(self, paragraphs: usize) -> Story {
        let way = usize::from(self.counts[0] != paragraphs);
        let items = self
            .items
            .into_iter()
            .filter(|(_, label)| !label.is_empty());
        Story {
            items: items.map(|(place, label)| (place[way], label)).collect(),
            count: self.counts[way],
            ..Story::default()
        }
    }
}

/// A mark and the blank behind it.
fn ended(mut label: String) -> String {
    if !label.is_empty() && !label.ends_with(' ') {
        label.push(' ');
    }
    label
}

/// Makes lists of the paragraphs with a mark that follow each other. Headings keep their numbers.
pub(super) fn gather(ir: &mut DocumentIR) {
    let bullet = format!("{OPEN}{BULLET}{CLOSE}");
    for section in &mut ir.sections {
        if !section.elements.iter().any(is_item) {
            continue;
        }
        let mut items = Vec::new();
        let mut elements = Vec::with_capacity(section.elements.len());
        for mut element in std::mem::take(&mut section.elements) {
            if !is_item(&element) {
                elements.extend(bullets::list(std::mem::take(&mut items)));
                elements.push(element);
                continue;
            }
            // The list itself gives each item its bullet.
            if let Element::Paragraph(Paragraph { content, .. }) = &mut element
                && matches!(content.first(), Some(InlineContent::Text(mark)) if mark.text == bullet)
            {
                content.remove(0);
            }
            let item = ListItem {
                content: vec![element],
                nested: None,
            };
            items.push((0, item));
        }
        elements.extend(bullets::list(items));
        section.elements = elements;
    }
}

fn is_item(element: &Element) -> bool {
    matches!(element, Element::Paragraph(p) if matches!(p.content.first(), Some(InlineContent::Text(mark)) if is_label(mark)))
}
