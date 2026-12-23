//! Bold and italic letters. The shared reader takes for it only what a run says about its letters,
//! and Word says there how they differ from their style: "the opposite" makes the letters of a plain
//! paragraph bold, and those of a bold one plain. What the style of the paragraph or of the letters
//! says is not asked at all. So the runs that read otherwise say themselves how they look in the
//! private copy of the stream. Their page of properties is written anew where it stands. Only where it
//! has no room for them, new pages stand at the end of the stream. No character moves.
use super::{
    heads::{Place, Says, Weights, switch},
    lighter::{self, Old, PAGE},
    records::{each, long, pages, part, record, word},
};
use memchr::memmem::Finder;
use office_oxide::cfb::CfbReader;
use std::{
    collections::HashMap,
    io::{Cursor, Error, Read, Result, Seek, SeekFrom, Write},
    mem::{replace, take},
    ops::Range,
};

/// sprmCFBold, sprmCFItalic and sprmCIstd ([MS-DOC] §2.6.1).
pub(super) const BOLD: u16 = 0x0835;
pub(super) const SLANTED: u16 = 0x0836;
const STYLE: u16 = 0x4a30;
/// Neither the shared reader nor a module beside this one asks for these: who wrote it and when, the
/// languages, and how letters look that are written from right to left or are East Asian.
const UNREAD: [u16; 13] = [
    0x6815, 0x6816, 0x6817, 0x486d, 0x486e, 0x4873, 0x4874, 0x485f, 0x085c, 0x085d, 0x4a50, 0x4a5e,
    0x4a61,
];
/// The most runs on a page that the shared reader takes.
const RUNS: usize = 63;
/// The most bytes that a run says about itself.
const RECORD: usize = 255;
/// The new pages of a file that is not made to fill the memory take far less room than its text.
const GROWTH: usize = 2;
const SPARE: usize = 1 << 16;

/// Whether letters are bold, and whether they are italic.
type Look = [bool; 2];
const PLAIN: Look = [false; 2];

/// A paragraph whose style is bold or italic.
struct Paragraph {
    place: Range<u32>,
    look: Look,
    heading: bool,
}

/// What a run says about its letters.
struct Own {
    /// How the shared reader takes it
    read: Look,
    says: [Option<u8>; 2],
    /// What the style of the letters says
    style: Says,
}

impl Own {
    /// How the letters look in a paragraph that looks so.
    fn on(&self, paragraph: Look) -> Look {
        [0, 1].map(|i| {
            let style = self.style[i].map_or(paragraph[i], |says| switch(says, paragraph[i]));
            self.says[i].map_or(style, |says| switch(says, style))
        })
    }
}

/// The place of a record on its old page, and the look that it has to say itself.
type Key = (u8, Option<Look>);

/// Lets every run say itself how it looks. Gives the pages that changed where they stand, as they were.
/// Nothing changes if a page cannot be read.
pub(super) fn settle(doc: &mut Vec<u8>, table: &mut Vec<u8>, weights: Weights) -> Option<Vec<Old>> {
    let pages = Pages::read(doc, table, weights)?;
    let change = |(number, page): &Old| {
        let place = doc.get_mut(number * PAGE..)?.first_chunk_mut()?;
        Some((*number, replace(place, *page)))
    };
    let old = pages.inside.iter().map(change).collect::<Option<_>>()?;
    if !pages.extra.is_empty() {
        pages.append(doc, table)?;
    }
    Some(old)
}

/// The pages of runs that change.
struct Pages {
    /// Those that stay where they are, with their numbers
    inside: Vec<Old>,
    /// New ones, and the list of all pages with them
    extra: Vec<u8>,
    index: Vec<u8>,
}

impl Pages {
    fn read(doc: &[u8], table: &[u8], weights: Weights) -> Option<Self> {
        let index = part(doc, table, 0xfa)?;
        let count = index.len().checked_sub(4)? / 8;
        if count > doc.len() / PAGE || index.len() != 8 * count + 4 {
            return None;
        }
        let mut reader = Reader {
            paragraphs: paragraphs(doc, &weights),
            accents: weights.letters,
            room: doc.len(),
        };
        (reader.accents).retain(|_, says| says[..2] != [None; 2]);
        reader.uneven(doc, index)?;
        if reader.accents.is_empty() && reader.paragraphs.is_empty() {
            return None;
        }
        let accented = Finder::new(&STYLE.to_le_bytes()).into_owned();
        let first = doc.len().next_multiple_of(PAGE);
        let (mut starts, mut numbers, mut extra) = (Vec::new(), Vec::new(), Vec::new());
        let (mut inside, mut single) = (Vec::new(), None);
        for (i, page) in pages(doc, index).enumerate() {
            let start = &index[4 * i..4 * i + 4];
            let runs = page.filter(|page| {
                !reader.over(page).is_empty()
                    || !reader.accents.is_empty() && accented.find(page).is_some()
            });
            let runs = match runs {
                Some(page) => reader.runs(page)?.map(|runs| (page, runs)),
                None => None,
            };
            let number = &index[4 * (count + 1 + i)..][..4];
            let mut new = match runs {
                Some((page, runs)) => fresh(page, &runs)?,
                None => Vec::new(),
            };
            if let [(_, page)] = new[..] {
                let single = single.get_or_insert_with(|| lighter::single(doc, table));
                let number = (long(number, 0)? & 0x3f_ffff) as usize;
                if single.as_ref().is_some_and(|single| single[number]) {
                    inside.push((number, page));
                    new.clear();
                }
            }
            if new.is_empty() {
                starts.extend_from_slice(start);
                numbers.extend_from_slice(number);
            }
            for (n, (from, fresh)) in new.into_iter().enumerate() {
                match n {
                    0 => starts.extend_from_slice(start),
                    _ => starts.extend(from.to_le_bytes()),
                }
                let number = u32::try_from((first + extra.len()) / PAGE).ok()?;
                numbers.extend(
                    Some(number)
                        .filter(|number| *number < 1 << 22)?
                        .to_le_bytes(),
                );
                extra.extend_from_slice(&fresh);
            }
            if extra.len() > GROWTH * doc.len() + SPARE {
                return None;
            }
        }
        starts.extend_from_slice(&index[4 * count..4 * count + 4]);
        starts.append(&mut numbers);
        Some(Self {
            inside,
            extra,
            index: starts,
        })
    }

    /// Puts the new pages behind the text, and the list behind the other tables.
    fn append(self, doc: &mut Vec<u8>, table: &mut Vec<u8>) -> Option<()> {
        let place = [table.len(), self.index.len()].map(|n| u32::try_from(n).ok());
        let [place, size] = [place[0]?, place[1]?].map(u32::to_le_bytes);
        doc.get_mut(0xfa..0x102)?
            .copy_from_slice(&[place, size].concat());
        doc.resize(doc.len().next_multiple_of(PAGE), 0);
        doc.extend(self.extra);
        table.extend(self.index);
        Some(())
    }
}

/// The stream with the tables where it became longer.
pub(super) struct Tables {
    name: &'static str,
    /// Its length in the file
    length: usize,
    bytes: Vec<u8>,
}

impl Tables {
    /// Nothing if it is as long as in the file.
    pub fn of(name: &'static str, length: usize, bytes: &[u8]) -> Option<Self> {
        (bytes.len() > length).then(|| Self {
            name,
            length,
            bytes: bytes.to_vec(),
        })
    }

    /// Adds what is new to a file.
    pub fn put(&self, file: &mut cfb::CompoundFile<impl Read + Write + Seek>) -> Result<()> {
        let mut table = file.open_stream(self.name)?;
        if table.len() != self.length as u64 {
            return Err(Error::other("inconsistent Word table length"));
        }
        table.seek(SeekFrom::End(0))?;
        table.write_all(&self.bytes[self.length..])?;
        table.flush()
    }

    /// Whether the shared reader finds in the file what was put there. A damaged container can call a
    /// part free that belongs to one of the streams, and what is new is written over it.
    pub fn stand(&self, file: &[u8], doc: &[u8]) -> bool {
        CfbReader::new(Cursor::new(file)).is_ok_and(|mut file| {
            let mut holds = |name, bytes| file.open_stream(name).is_ok_and(|found| found == bytes);
            holds("WordDocument", doc) && holds(self.name, &self.bytes)
        })
    }
}

struct Reader {
    /// The styles for letters that say something about it
    accents: HashMap<u16, Says>,
    paragraphs: Vec<Paragraph>,
    /// How often a run may still be looked at beside a paragraph. In a damaged file each can stand
    /// beside all others.
    room: usize,
}

impl Reader {
    /// The paragraphs that stand on a page of runs.
    fn over(&self, page: &[u8]) -> Range<usize> {
        let ends = [0, usize::from(page[PAGE - 1])].map(|run| long(page, 4 * run));
        match ends {
            [Some(start), Some(end)] => self.among(start, end),
            _ => 0..0,
        }
    }

    /// The paragraphs that reach into a part of the stream.
    fn among(&self, start: u32, end: u32) -> Range<usize> {
        let paragraphs = &self.paragraphs;
        let first = paragraphs.partition_point(|paragraph| paragraph.place.end <= start);
        let rest = paragraphs[first..].partition_point(|paragraph| paragraph.place.start < end);
        first..first + rest
    }

    /// Headings are bold in print, and the text shows it only where a part of one differs from the
    /// rest. All other headings are left as they are.
    fn uneven(&mut self, doc: &[u8], index: &[u8]) -> Option<()> {
        if !self.paragraphs.iter().any(|paragraph| paragraph.heading) {
            return Some(());
        }
        let mut uneven = vec![false; self.paragraphs.len()];
        for page in pages(doc, index).flatten() {
            let (runs, mut first) = (usize::from(page[PAGE - 1]), 0);
            for i in self.over(page) {
                let paragraph = &self.paragraphs[i];
                if !paragraph.heading {
                    continue;
                }
                while first < runs && long(page, 4 * first + 4)? <= paragraph.place.start {
                    first += 1;
                }
                for run in first..runs {
                    if long(page, 4 * run)? >= paragraph.place.end {
                        break;
                    }
                    self.room = self.room.checked_sub(1)?;
                    uneven[i] |= self.own(page, run).is_some_and(|own| {
                        [own.read, own.on(PLAIN)] != [PLAIN; 2]
                            || own.on(paragraph.look) != paragraph.look
                    });
                }
            }
        }
        let mut uneven = uneven.into_iter();
        self.paragraphs
            .retain(|paragraph| uneven.next() == Some(true) || !paragraph.heading);
        Some(())
    }

    /// What a run says about itself. Nothing for one that breaks off.
    fn own(&self, page: &[u8], run: usize) -> Option<Own> {
        let (mut read, mut says, mut style) = (PLAIN, [None; 2], None);
        let record = record(page, run, false)?;
        each(record, |code, value| match code {
            BOLD | SLANTED => {
                let (i, value) = (usize::from(code - BOLD), record[value.start]);
                read[i] = switch(value, read[i]);
                says[i] = Some(value);
            }
            STYLE => style = word(record, value.start),
            _ => {}
        })?;
        let style = style.and_then(|style| self.accents.get(&style));
        let style = style.copied().unwrap_or_default();
        Some(Own { read, says, style })
    }

    /// The runs of a page, cut where the look of their style changes. None if all of them read right.
    fn runs(&mut self, page: &[u8]) -> Option<Option<Vec<(u32, Key)>>> {
        let count = usize::from(page[PAGE - 1]);
        let mut runs = Vec::with_capacity(count);
        let mut changed = false;
        for run in 0..count {
            let (start, end) = (long(page, 4 * run)?, long(page, 4 * run + 4)?);
            let place = *page.get(4 * (count + 1) + run)?;
            let Some(own) = self.own(page, run).filter(|_| start < end) else {
                runs.push((start, (place, None)));
                continue;
            };
            let first = runs.len();
            let mut put = |at: u32, base: Look| {
                let look = own.on(base);
                let look = Some(look).filter(|look| *look != own.read);
                changed |= look.is_some();
                if runs[first..]
                    .last()
                    .is_none_or(|(_, (_, last))| *last != look)
                {
                    runs.push((at, (place, look)));
                }
            };
            let mut at = start;
            let among = self.among(start, end);
            for paragraph in &self.paragraphs[among.clone()] {
                if at < paragraph.place.start {
                    put(at, PLAIN);
                    at = paragraph.place.start;
                }
                if at < paragraph.place.end.min(end) {
                    put(at, paragraph.look);
                    at = paragraph.place.end;
                }
            }
            if at < end {
                put(at, PLAIN);
            }
            self.room = self.room.checked_sub(1 + among.len())?;
        }
        Some(changed.then_some(runs))
    }
}

/// The paragraphs whose style is bold or italic, in the order of the stream.
fn paragraphs(doc: &[u8], weights: &Weights) -> Vec<Paragraph> {
    if weights.styles.iter().all(|(look, _)| *look == PLAIN) {
        return Vec::new();
    }
    let paragraphs = weights.paragraphs.iter().filter_map(|paragraph| {
        let &Place {
            start,
            end,
            style,
            cell,
        } = paragraph;
        let &(look, heading) = weights.styles.get(usize::from(style))?;
        // One without a letter is only its end, in one byte or in two.
        let mark = matches!(doc.get(start as usize), None | Some(7 | 13));
        let place = start..end;
        let letters = place.len() > if mark { 2 } else { 0 };
        (look != PLAIN && letters).then_some(Paragraph {
            place,
            look,
            // A cell shows no heading, and bold letters tell which rows name the columns.
            heading: heading && !cell,
        })
    });
    paragraphs.collect()
}

/// The list of a run, and how long it is. There is room for its look behind the longest one.
type List = ([u8; RECORD + 6], usize);

/// What a run says on its new page: how it looks, and nothing that nobody reads. A list that breaks off
/// stays as it is. Nothing if it leaves its page or becomes too long.
fn said(old: &[u8], (place, look): Key) -> Option<List> {
    let at = 2 * usize::from(place);
    let own = match at {
        0 => &[],
        _ => old[at + 1..].get(..usize::from(old[at]))?,
    };
    let (mut new, mut size, mut from) = ([0; RECORD + 6], 0, 0);
    let mut stated = [false; 2];
    let whole = each(own, |code, value| {
        let property = &own[from..value.end];
        from = value.end;
        if UNREAD.contains(&code) {
            return;
        }
        let to = size + property.len();
        new[size..to].copy_from_slice(property);
        if let (BOLD | SLANTED, Some(look)) = (code, look) {
            let i = usize::from(code - BOLD);
            new[to - 1] = look[i].into();
            stated[i] = true;
        }
        size = to;
    });
    if whole.is_none() {
        new[..own.len()].copy_from_slice(own);
        return Some((new, own.len()));
    }
    for (i, code) in [BOLD, SLANTED].into_iter().enumerate() {
        if look.is_some_and(|look| look[i]) && !stated[i] {
            let [low, high] = code.to_le_bytes();
            new[size..size + 3].copy_from_slice(&[low, high, 1]);
            size += 3;
        }
    }
    (size <= RECORD).then_some((new, size))
}

/// New pages with the runs of an old one, and where each begins in the stream.
fn fresh(old: &[u8], runs: &[(u32, Key)]) -> Option<Vec<(u32, [u8; PAGE])>> {
    // Without the number of its runs.
    let (old, end) = (&old[..PAGE - 1], long(old, 4 * usize::from(old[PAGE - 1]))?);
    let (mut pages, mut page) = (Vec::new(), Page::default());
    for &(start, key) in runs {
        if !page.add(old, start, key)? {
            pages.push(take(&mut page).finish(start));
            page.add(old, start, key)?.then_some(())?;
        }
    }
    pages.push(page.finish(end));
    Some(pages)
}

/// A new page while it fills: runs from its start, and what they say from its end.
struct Page {
    starts: Vec<u32>,
    places: Vec<u8>,
    /// Where it holds what runs say. Those that say the same share it.
    known: Vec<(Key, u8)>,
    bytes: [u8; PAGE],
    low: usize,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            starts: Vec::new(),
            places: Vec::new(),
            known: Vec::new(),
            bytes: [0; PAGE],
            low: PAGE - 1,
        }
    }
}

impl Page {
    /// Adds a run of an old page. Gives whether there was room for it.
    fn add(&mut self, old: &[u8], start: u32, key: Key) -> Option<bool> {
        let known = self.known.iter().find(|(known, _)| *known == key);
        let known = known.map(|(_, place)| *place);
        let (list, size) = match known {
            Some(_) => ([0; RECORD + 6], 0),
            None => said(old, key)?,
        };
        let low = match size {
            0 => self.low,
            // Its size stands before it, at an even place.
            _ => self.low.saturating_sub(size + 1) & !1,
        };
        // The start of each run and the end of the last one, and the place of what each says.
        let runs = self.starts.len() + 1;
        if runs > RUNS || low < 5 * runs + 4 {
            return Some(false);
        }
        if size > 0 {
            self.bytes[low] = size as u8;
            self.bytes[low + 1..=low + size].copy_from_slice(&list[..size]);
            self.low = low;
        }
        let place = known.unwrap_or(if size > 0 { (low / 2) as u8 } else { 0 });
        if known.is_none() {
            self.known.push((key, place));
        }
        self.starts.push(start);
        self.places.push(place);
        Some(true)
    }

    fn finish(mut self, end: u32) -> (u32, [u8; PAGE]) {
        let start = self.starts.first().copied().unwrap_or(end);
        self.bytes[PAGE - 1] = self.starts.len() as u8;
        self.starts.push(end);
        let (words, _) = self.bytes.as_chunks_mut::<4>();
        for (word, start) in words.iter_mut().zip(&self.starts) {
            *word = start.to_le_bytes();
        }
        self.bytes[4 * self.starts.len()..][..self.places.len()].copy_from_slice(&self.places);
        (start, self.bytes)
    }
}
