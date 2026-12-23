//! How the paragraphs of a Word 97 file look by their styles. The shared reader says how letters look by
//! themselves, and neither what their styles add nor what the letters switch off.
use super::{
    super::unstyled::{Old, Own},
    records::{
        each, long, page_places, pages, part, properties, record, record_place, styles, take, word,
    },
};
use crate::looks::Run;
use memchr::memmem;
use std::{collections::HashMap, iter::successors};

/// So many styles are followed, each based on the next.
const CHAIN: usize = 20;
/// So many bytes of a paragraph are looked at for letters that are not as its style says.
const FIRST: u32 = 1024;
/// The size of letters where nothing gives one, in half points ([MS-DOC] §2.6.1, `sprmCHps`).
const SIZE: u32 = 20;
/// `sprmCFBold`, `sprmCFItalic`, `sprmCFCaps` and `sprmCIstd`
const BOLD: u16 = 0x0835;
const SLANTED: u16 = 0x0836;
const CAPITALS: u16 = 0x083b;
const STYLE: u16 = 0x4a30;
const SWITCHES: [u16; 3] = [BOLD, SLANTED, CAPITALS];
/// `sprmPIstd` and `sprmPFInTable`
const NAMED: u16 = 0x4600;
const IN_TABLE: u16 = 0x2416;
/// The colours with a number ([MS-DOC] §2.9.119), from 2 on. Number 1 is black.
const COLORS: [[u8; 3]; 15] = [
    [0, 0, 255],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [255, 255, 0],
    [255, 255, 255],
    [0, 0, 128],
    [0, 128, 128],
    [0, 128, 0],
    [128, 0, 128],
    [128, 0, 0],
    [128, 128, 0],
    [128, 128, 128],
    [192, 192, 192],
];

/// Whether letters are bold, whether they are slanted, and whether they are capitals.
type Shows = [bool; 3];

/// What letters say about it ([MS-DOC] §2.9.327, `ToggleOperand`).
pub(super) type Says = [Option<u8>; 3];

/// The opposite of what the style says.
const OPPOSITE: u8 = 0x81;

pub(super) fn switch(value: u8, style: bool) -> bool {
    match value {
        0 => false,
        0x80 => style,
        OPPOSITE => !style,
        _ => true,
    }
}

/// What a style says that is based on another one.
fn based(own: Option<u8>, below: Option<u8>) -> Option<u8> {
    match (own, below) {
        (None | Some(0x80), below) => below,
        (Some(OPPOSITE), None | Some(0x80)) => own,
        (Some(OPPOSITE), Some(OPPOSITE)) => Some(0x80),
        (Some(OPPOSITE), Some(below)) => Some(u8::from(below == 0)),
        _ => own,
    }
}

fn says(letters: &[u8]) -> Says {
    let mut says = [None; 3];
    each(letters, |code, place| {
        if let Some(at) = SWITCHES.iter().position(|own| *own == code) {
            says[at] = Some(letters[place.start]);
        }
    });
    says
}

fn shows(look: &Run) -> Shows {
    [look.bold, look.italic, look.capitals]
}

fn with(own: Own, [bold, italic, capitals]: Shows) -> Own {
    let letters = Run {
        bold,
        italic,
        capitals,
        ..own.letters
    };
    Own { letters, ..own }
}

/// What a file says about the looks of its paragraphs.
#[derive(Default)]
pub(super) struct Looks {
    pub styles: Old,
    /// The names of the styles that are for no headings, by their numbers. In the tree of the shared
    /// reader, the style that paragraphs have without a choice has none.
    pub names: HashMap<u16, String>,
    pub weights: Weights,
    /// In the order of their places
    apart: Vec<Apart>,
    /// The stream changed.
    pub settled: bool,
}

/// What tells whether letters are bold and whether they are italic, beside what they say themselves.
#[derive(Default)]
pub(super) struct Weights {
    /// In the order of their places
    pub paragraphs: Vec<Place>,
    /// How a paragraph with each style looks, and whether the style is for headings. One that no
    /// paragraph has is plain here, and so is one that is not for paragraphs.
    pub styles: Vec<([bool; 2], bool)>,
    /// The styles for letters that say something
    pub letters: HashMap<u16, Says>,
}

/// A paragraph in the stream.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Place {
    pub start: u32,
    pub end: u32,
    /// The number of its style
    pub style: u16,
    /// It stands in a table.
    pub cell: bool,
}

/// A paragraph that does not look as its style says, or whose style has such paragraphs.
struct Apart {
    start: u32,
    end: u32,
    style: u16,
    shows: Shows,
}

/// The name under which the look of such a paragraph stands. The shared reader hands on no name with a
/// control character.
fn variant(name: &str, shows: Shows) -> String {
    let [bold, slanted, capitals] = shows.map(u8::from);
    format!("{name}\u{1}{bold}{slanted}{capitals}")
}

/// Whether the name of a style tells more than a look: that of a title, a caption or an entry of a
/// table of contents.
fn tells(name: &str) -> bool {
    let is = |other: &str| name.eq_ignore_ascii_case(other);
    let entry = |name: &[u8]| name.eq_ignore_ascii_case(b"toc ");
    is("title")
        || is("caption")
        || is("table of figures")
        || name
            .as_bytes()
            .first_chunk::<4>()
            .is_some_and(|name| entry(name))
}

impl Looks {
    /// Of several styles for one level of headings, that of most paragraphs counts. In the private
    /// copy of the stream, letters that are the opposite of a style that is bold become plain ones. The
    /// shared reader would take them for bold.
    pub fn read(doc: &mut [u8], table: &[u8]) -> Option<Self> {
        let sheet = part(doc, table, 0xa2)?;
        let known = styles(sheet, true, properties)?;
        let sheet = Sheet::read(sheet)?;
        let paragraphs = paragraphs(doc, table)?;
        let mut uses = vec![0usize; known.len()];
        for Place { style, .. } in &paragraphs {
            if let Some(uses) = uses.get_mut(usize::from(*style)) {
                *uses += 1;
            }
        }
        // The number that a paragraph has can be that of a style for letters, which is none for it.
        let used = known.iter().enumerate().map(|(id, style)| {
            (uses[id] > 0 && sheet.kind(id) == Some(1)).then(|| Own {
                letters: sheet.look(id),
                centred: style.place == Some(1),
            })
        });
        let used: Vec<_> = used.collect();
        let mut most = HashMap::<u8, usize>::new();
        let mut looks = Self::default();
        looks.styles.usual = sheet.look(0).size;
        // Of two styles with one name, nothing is known unless they look alike.
        let unknown = Own {
            letters: Run {
                size: looks.styles.usual,
                ..Run::default()
            },
            centred: false,
        };
        let mut plain = vec![false; known.len()];
        for (id, style) in known.iter().enumerate() {
            let Some(own) = used[id] else { continue };
            if let Some(level) = style.outline.filter(|level| *level < 9) {
                // The tree has six levels.
                let known = most.entry(level.min(5) + 1).or_insert(id);
                if uses[*known] < uses[id] {
                    *known = id;
                }
            } else if let Some(name) = sheet.name(id) {
                let known = looks.styles.others.entry(name.clone()).or_insert(own);
                if *known != own {
                    *known = unknown;
                }
                plain[id] = !tells(&name);
                looks.names.insert(u16::try_from(id).ok()?, name);
            }
        }
        looks.styles.levels = (most.into_iter())
            .filter_map(|(level, id)| Some((level, used[id]?)))
            .collect();
        for (id, name) in &looks.names {
            let id = usize::from(*id);
            plain[id] &= used[id] == Some(looks.styles.others[name]);
        }
        let used = used
            .iter()
            .map(|own| own.as_ref().map(|own| shows(&own.letters)));
        let used: Vec<_> = used.collect();
        let letters = sheet.letterings();
        let edits = match runs(doc, table, &letters, &used) {
            Some(runs) => looks.compare(doc, &paragraphs, &runs, &used, &plain),
            None => {
                // What cannot be read is not known.
                for (_, name) in looks
                    .names
                    .iter()
                    .filter(|(id, _)| plain[usize::from(**id)])
                {
                    let own = looks.styles.others.get_mut(name)?;
                    *own = with(*own, [false; 3]);
                }
                Vec::new()
            }
        };
        looks.settled = !edits.is_empty();
        for at in edits {
            doc[at] = 0;
        }
        let styles = known.iter().zip(&used).map(|(style, used)| {
            let [bold, slanted, _] = used.unwrap_or_default();
            (
                [bold, slanted],
                style.outline.is_some_and(|level| level < 9),
            )
        });
        looks.weights = Weights {
            styles: styles.collect(),
            paragraphs,
            letters,
        };
        Some(looks)
    }

    /// Finds the paragraphs that are apart. `used` are the looks of the styles, and `plain` tells for
    /// which of them this counts. Gives the places of the switches that have to become plain.
    fn compare(
        &mut self,
        doc: &[u8],
        paragraphs: &[Place],
        runs: &[Letters],
        used: &[Option<Shows>],
        plain: &[bool],
    ) -> Vec<usize> {
        // How many bytes of a part show something.
        let shown = |start: u32, end: u32| {
            let text = doc.get(start as usize..end as usize).unwrap_or_default();
            text.iter()
                .filter(|byte| !matches!(byte, 0..=32 | 0xa0))
                .count()
        };
        // What the paragraphs of a style have in common, and whether some differ from it.
        let mut common: Vec<_> = used.iter().map(|own| own.unwrap_or_default()).collect();
        let mut differ = vec![false; used.len()];
        // Of each switch: whether all of its letters are the opposite of a style that shows it.
        let mut opposite = HashMap::<usize, bool>::new();
        for &Place {
            start, end, style, ..
        } in paragraphs
        {
            let id = usize::from(style);
            let Some(own) = used.get(id).copied().flatten() else {
                continue;
            };
            let parts = &runs[runs.partition_point(|run| run.end <= start)..];
            let parts = || parts.iter().take_while(|run| run.start < end);
            for run in parts().filter(|run| run.opposite()) {
                let blank = shown(start.max(run.start), end.min(run.end)) == 0;
                for at in (0..3).filter(|at| !blank && run.own[*at] == Some(OPPOSITE)) {
                    let all = opposite.entry(run.places[at]).or_insert(true);
                    *all &= own[at] && run.style[at].is_none();
                }
            }
            if !plain[id] || own == [false; 3] && parts().all(|run| run.style == [None; 3]) {
                continue;
            }
            // The first letters of a long paragraph tell enough.
            let last = end.min(start.saturating_add(FIRST));
            let all = shown(start, last);
            let mut counts = own.map(|own| if own { all } else { 0 });
            for run in parts().take_while(|run| run.start < last) {
                let count = shown(start.max(run.start), last.min(run.end));
                let shows = run.shows(own);
                for at in (0..3).filter(|at| shows[*at] != own[*at]) {
                    match own[at] {
                        true => counts[at] -= count,
                        false => counts[at] += count,
                    }
                }
            }
            // As in every line, one letter in twenty may differ.
            let shows = counts.map(|count| all > 0 && count * 20 >= all * 19);
            if all > 0 {
                differ[id] |= shows != own;
                common[id] = [0, 1, 2].map(|at| common[id][at] && shows[at]);
            }
            self.apart.push(Apart {
                start,
                end,
                style,
                shows,
            });
        }
        self.apart
            .retain(|paragraph| differ[usize::from(paragraph.style)]);
        let mut kinds: Vec<_> = (self.apart.iter())
            .map(|paragraph| (paragraph.style, paragraph.shows))
            .collect();
        kinds.sort_unstable();
        kinds.dedup();
        let others = &mut self.styles.others;
        for (id, shows) in kinds {
            let name = &self.names[&id];
            others.insert(variant(name, shows), with(others[name], shows));
        }
        // Where a paragraph is not found again, its style says no more than what all have in common.
        for (id, name) in &self.names {
            let id = usize::from(*id);
            if plain[id] && differ[id] {
                others.insert(name.clone(), with(others[name], common[id]));
            }
        }
        let opposite = opposite.into_iter().filter(|(_, all)| *all);
        opposite.map(|(place, _)| place).collect()
    }

    /// Whether some paragraphs do not look as their style says.
    pub fn differ(&self) -> bool {
        !self.apart.is_empty()
    }

    /// The names of the style of the paragraph with its mark at `at`, and of its look, where that is
    /// another one.
    pub fn own(&self, at: u32) -> Option<(&str, String)> {
        let next = (self.apart).partition_point(|paragraph| paragraph.start <= at);
        let found = self.apart[..next].last().filter(|found| at < found.end)?;
        let name = self.names.get(&found.style)?;
        Some((name, variant(name, found.shows)))
    }
}

/// Puts parts of the text in their order, none above another. Damaged files can name a place twice.
fn part_by_part<T: Ord>(parts: &mut Vec<T>, place: impl Fn(&mut T) -> [&mut u32; 2]) {
    parts.sort_unstable();
    let mut last = 0;
    parts.retain_mut(|part| {
        let [start, end] = place(part);
        *start = last.max(*start);
        last = last.max(*end);
        *start < *end
    });
}

fn paragraphs(doc: &[u8], table: &[u8]) -> Option<Vec<Place>> {
    let mut all = Vec::new();
    let pages = pages(doc, part(doc, table, 0x102)?).take(doc.len() / 512);
    let finders =
        [NAMED, IN_TABLE].map(|code| memmem::Finder::new(&code.to_le_bytes()).into_owned());
    for page in pages.flatten() {
        // What a paragraph says about itself can name another style than its record does.
        let says = finders.iter().any(|finder| finder.find(page).is_some());
        for run in 0..usize::from(page[511]) {
            let record = record(page, run, true).unwrap_or_default();
            let (mut style, mut cell) = (word(record, 0).unwrap_or_default(), false);
            if says && let Some(own) = record.get(2..) {
                each(own, |code, place| match code {
                    NAMED => style = word(own, place.start).unwrap_or(style),
                    IN_TABLE => cell = own[place.start] != 0,
                    _ => {}
                });
            }
            all.push(Place {
                start: long(page, 4 * run)?,
                end: long(page, 4 * run + 4)?,
                style,
                cell,
            });
        }
    }
    part_by_part(&mut all, |place| [&mut place.start, &mut place.end]);
    Some(all)
}

/// Letters that say something.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Letters {
    start: u32,
    end: u32,
    own: Says,
    /// Where that stands in the stream.
    places: [usize; 3],
    /// What their style says.
    style: Says,
}

impl Letters {
    fn opposite(&self) -> bool {
        self.own.contains(&Some(OPPOSITE))
    }

    fn shows(&self, paragraph: Shows) -> Shows {
        [0, 1, 2].map(|at| {
            let style = self.style[at].map_or(paragraph[at], |says| switch(says, paragraph[at]));
            self.own[at].map_or(style, |says| switch(says, style))
        })
    }
}

/// All letters that say something about what a style shows. `styles` are those for letters that say
/// something, and `used` are the looks of those for paragraphs. What no style shows, the shared reader
/// knows without this.
fn runs(
    doc: &[u8],
    table: &[u8],
    styles: &HashMap<u16, Says>,
    used: &[Option<Shows>],
) -> Option<Vec<Letters>> {
    let shown = [0, 1, 2].map(|at| {
        let own = used.iter().flatten().any(|own| own[at]);
        own || styles.values().any(|says| says[at].is_some())
    });
    let codes = SWITCHES.iter().zip(shown).filter(|(_, shown)| *shown);
    let codes = codes
        .map(|(code, _)| code)
        .chain((!styles.is_empty()).then_some(&STYLE));
    let codes: Vec<_> = codes
        .map(|code| memmem::Finder::new(&code.to_le_bytes()).into_owned())
        .collect();
    let mut all = Vec::new();
    let index = part(doc, table, 0xfa)?;
    for first in page_places(index).take(doc.len() / 512).flatten() {
        let page = doc.get(first..).and_then(|page| page.get(..512));
        let says = |page: &&[u8]| codes.iter().any(|code| code.find(page).is_some());
        let Some(page) = page.filter(says) else {
            continue;
        };
        for run in 0..usize::from(page[511]) {
            let Some(place) = record_place(page, run, false) else {
                continue;
            };
            let (letters, first) = (&page[place.clone()], first + place.start);
            let (mut own, mut places, mut style) = ([None; 3], [0; 3], [None; 3]);
            each(letters, |code, place| {
                let switch = SWITCHES.iter().position(|own| *own == code);
                if let Some(at) = switch.filter(|at| shown[*at]) {
                    own[at] = Some(letters[place.start]);
                    places[at] = first + place.start;
                } else if code == STYLE {
                    let id = word(letters, place.start).unwrap_or_default();
                    style = styles.get(&id).copied().unwrap_or_default();
                }
            });
            if own != [None; 3] || style != [None; 3] {
                let (start, end) = (long(page, 4 * run)?, long(page, 4 * run + 4)?);
                all.push(Letters {
                    start,
                    end,
                    own,
                    places,
                    style,
                });
            }
        }
    }
    part_by_part(&mut all, |run| [&mut run.start, &mut run.end]);
    Some(all)
}

/// The styles of a file as it holds them ([MS-DOC] §2.4.6.5), and where the name begins in each.
struct Sheet<'a>(Vec<&'a [u8]>, usize);

impl<'a> Sheet<'a> {
    fn read(mut bytes: &'a [u8]) -> Option<Self> {
        let mut next = || {
            let size = word(take(&mut bytes, 2)?, 0)?;
            take(&mut bytes, size.into())
        };
        let header = next()?;
        let styles = (0..word(header, 0)?).map(|_| next());
        Some(Self(
            styles.collect::<Option<_>>()?,
            word(header, 2)?.into(),
        ))
    }

    /// The style that this one is based on.
    fn base(&self, id: usize) -> Option<usize> {
        let base = word(self.0.get(id)?, 2)? >> 4;
        (base != 0xfff).then_some(base.into())
    }

    /// The style with those that it is based on, the last of them first.
    fn chain(&self, id: usize) -> impl Iterator<Item = usize> {
        let chain = successors(Some(id), |id| self.base(*id)).take(CHAIN);
        chain.collect::<Vec<_>>().into_iter().rev()
    }

    /// Whether a style is for paragraphs (1) or for letters (2).
    fn kind(&self, id: usize) -> Option<u16> {
        Some(word(self.0.get(id)?, 2)? & 15)
    }

    /// The name that the shared reader gives a style for paragraphs: the first one, without the others
    /// behind a comma. It has English names for the heads and feet of pages, and none for the style
    /// that paragraphs have without a choice.
    fn name(&self, id: usize) -> Option<String> {
        let style = self.0.get(id)?;
        if self.kind(id)? != 1 {
            return None;
        }
        if id == 0 {
            return Some(String::new());
        }
        match word(style, 0)? & 0xfff {
            31 => return Some("Header".into()),
            32 => return Some("Footer".into()),
            _ => {}
        }
        let count = 2 * usize::from(word(style, self.1)?);
        let name = style.get(self.1 + 2..)?.get(..count)?;
        let units = name
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit));
        let name = char::decode_utf16(units.take_while(|unit| *unit != u16::from(b',')));
        let name: String = name
            .map(|sign| sign.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        Some(name.trim().to_owned()).filter(|name| !name.is_empty())
    }

    /// What a style says about letters. In a style for paragraphs, it stands behind what that says about
    /// them.
    fn letters(&self, id: usize) -> Option<&'a [u8]> {
        let style = self.0.get(id)?;
        let name = usize::from(word(style, self.1)?);
        let mut rest = style.get(self.1 + 4 + 2 * name..)?;
        let mut next = || {
            let size = usize::from(word(take(&mut rest, 2)?, 0)?);
            let own = rest.get(..size)?;
            rest = rest.get(size.next_multiple_of(2)..).unwrap_or_default();
            Some(own)
        };
        match self.kind(id)? {
            1 => next().and_then(|_| next()),
            2 => next(),
            _ => None,
        }
    }

    fn look(&self, id: usize) -> Run {
        let mut look = Run {
            size: SIZE,
            ..Run::default()
        };
        for id in self.chain(id) {
            if let Some(letters) = self.letters(id) {
                add(&mut look, letters);
            }
        }
        look
    }

    /// The styles for letters that say something, with what they say.
    fn letterings(&self) -> HashMap<u16, Says> {
        let own = |id| {
            let own = self.letters(id).filter(|_| self.kind(id) == Some(2));
            own.map(says)
        };
        let own: Vec<_> = (0..self.0.len()).map(own).collect();
        let whole = |(id, says): (u16, &Option<Says>)| {
            (*says)?;
            let chain = self.chain(id.into());
            let chain = chain.filter_map(|id| *own.get(id)?);
            let says = chain.fold([None; 3], |below: Says, own| {
                [0, 1, 2].map(|at| based(own[at], below[at]))
            });
            (says != [None; 3]).then_some((id, says))
        };
        (0..=u16::MAX).zip(&own).filter_map(whole).collect()
    }
}

/// What a style adds to the look of the one below it.
fn add(look: &mut Run, letters: &[u8]) {
    each(letters, |code, place| {
        let value = &letters[place];
        match code {
            BOLD => look.bold = switch(value[0], look.bold),
            SLANTED => look.italic = switch(value[0], look.italic),
            CAPITALS => look.capitals = switch(value[0], look.capitals),
            0x2a3e => look.underlined = value[0] != 0,
            0x2a42 => look.color = COLORS.get(usize::from(value[0]).wrapping_sub(2)).copied(),
            0x4a43 => look.size = word(value, 0).unwrap_or_default().into(),
            0x6870 => {
                let color = [value[0], value[1], value[2]];
                look.color = Some(color).filter(|color| value[3] == 0 && *color != [0; 3]);
            }
            _ => {}
        }
    });
}
