//! Paragraphs in which the letters change their look very often, and texts with very many fields.
//!
//! For each line of a paragraph and for each stretch of letters with one look, the shared reader goes
//! over all looks and links of the paragraph, and for each letter over all fields that are open there.
//! The largest of a thousand public files makes it go three million steps. One paragraph with 100,000
//! looks, made for it, takes ten thousand million. Such a paragraph loses its looks, or the file its
//! links. The words stay, and so does what hides them.
use super::records::{Text, each, letters, long, pages, part, record};
use doctwill_core::{Error, Result};
use memchr::{memchr_iter, memchr2_iter};
use std::{collections::HashMap, ops::Range};

/// How far the shared reader may go for one file, which takes it a quarter of a second. The public
/// files need an eightieth of that.
const STEPS: u64 = 1 << 28;
/// A paragraph with so few looks and links takes about as long as one without.
const FEW: u64 = 64;
/// So does a letter with so few open fields around it. The public files have up to four.
const OPEN: u64 = 16;
/// The size of a page of runs ([MS-DOC] §2.9.33).
const PAGE: usize = 512;
/// A sign that shows nowhere. The shared reader leaves it out.
const NOTHING: u8 = 31;

/// A part of the text whose characters follow each other in the stream.
#[derive(Clone)]
pub(super) struct Place {
    pub at: Range<usize>,
    /// How many bytes each character takes.
    pub width: usize,
    /// Whether it says nothing about the look of its characters itself, but leaves that to the pages.
    pub plain: bool,
}

/// What a paragraph makes the shared reader go over.
#[derive(Clone, Copy, Default)]
struct Load {
    lines: u64,
    links: u64,
    /// How often the runs of the pages change the look of the letters.
    turns: u64,
    /// Where a part of the text says itself how its letters look.
    fixed: u64,
    /// How many more fields than a few are open at each letter, added up.
    open: u64,
}

impl Load {
    fn steps(self) -> u64 {
        let looks = self.links + self.turns + self.fixed;
        let steps = match looks {
            0..=FEW => 0,
            _ => (self.lines + looks).saturating_mul(looks),
        };
        steps.saturating_add(self.open)
    }
}

/// What the shared reader must not see of a text, because it would take too long.
#[derive(Default)]
struct Busy {
    /// The letters of some paragraphs that lose their look, and how many paragraphs those are.
    looks: Vec<Range<usize>>,
    count: usize,
    /// Whether the whole text loses its fields.
    fields: bool,
}

/// What the shared reader did not get to see, for the reader of the text.
#[derive(Default)]
pub(super) struct Calmed {
    /// That the letters of some paragraphs have lost their looks. Nobody has to know if they get them
    /// back in the finished document.
    pub looks: Option<String>,
    pub links: Option<String>,
}

impl Calmed {
    pub fn any(&self) -> bool {
        self.looks.is_some() || self.links.is_some()
    }
}

/// Why the shared reader must not see a file.
pub(super) fn limit() -> Error {
    Error::Limit("looks in the paragraphs of a DOC file", STEPS as usize)
}

/// Takes looks and fields out of the stream with the text where the shared reader would go over them
/// for too long. No character moves. Gives what the reader of the text has to know, and nothing where
/// the stream stays as it is, as nearly always. An error if the file is too much without them. `keep`
/// gets the stream before and the places of the letters that lose their looks.
pub(super) fn calm(
    doc: &mut [u8],
    table: &[u8],
    keep: impl FnOnce(&[u8], &[Range<usize>], bool),
) -> Result<Calmed> {
    let (Some(text), Some(index)) = (Text::read(doc, table), part(doc, table, 0xfa)) else {
        return Ok(Calmed::default());
    };
    let places = text.pieces.iter().map(|piece| Place {
        at: piece.bytes(),
        width: piece.width,
        plain: piece.plain(),
    });
    calm_places(doc, index, places.collect(), text.shares(), true, keep)
}

/// The same for the places of a text, whose looks stand on the pages that `index` names. `shared` tells
/// that some letters stand in several places, `parts` that no field goes on behind its paragraph.
pub(super) fn calm_places(
    doc: &mut [u8],
    index: &[u8],
    mut places: Vec<Place>,
    shared: bool,
    parts: bool,
    keep: impl FnOnce(&[u8], &[Range<usize>], bool),
) -> Result<Calmed> {
    for Place { at, .. } in &mut places {
        *at = at.start.min(doc.len())..at.end.min(doc.len());
    }
    if !shared && fits(doc, index, &places) {
        return Ok(Calmed::default());
    }
    let Some(busy) = Busy::find(doc, index, &places)? else {
        return Ok(Calmed::default());
    };
    // Letters in several places can be the code of a field in one of them.
    if busy.fields && shared {
        return Err(limit());
    }
    // Read the fields before losing their target instructions. A link
    // is only restored if we can match its visible result afterwards.
    keep(doc, &busy.looks, busy.fields);
    if busy.fields {
        flatten(doc, &places, parts);
    }
    plain_pages(doc, index, &busy.looks);
    match Busy::find(doc, index, &places)? {
        // A damaged record keeps its look.
        Some(_) => Err(limit()),
        None => Ok(busy.said()),
    }
}

/// The pages of runs. In a damaged file the index can name one of them very often.
fn sheets<'a>(doc: &'a [u8], index: &[u8]) -> impl Iterator<Item = &'a [u8]> {
    pages(doc, index).take(doc.len() / PAGE).flatten()
}

/// Whether the shared reader can take a text even if all of it was one paragraph and each run had
/// another look.
fn fits(doc: &[u8], index: &[u8], places: &[Place]) -> bool {
    let mut load = Load {
        turns: sheets(doc, index)
            .map(|page| u64::from(page[PAGE - 1]))
            .sum(),
        ..Load::default()
    };
    for place in places {
        let text = &doc[place.at.clone()];
        load.lines += memchr2_iter(11, 12, text).count() as u64;
        load.links += memchr_iter(19, text).count() as u64;
        load.fixed += if place.plain { 0 } else { 2 };
    }
    load.steps() <= STEPS && !deep(doc, places)
}

impl Busy {
    fn find(doc: &[u8], index: &[u8], places: &[Place]) -> Result<Option<Self>> {
        let (parts, paragraphs) = paragraphs(doc, places, &Looks::read(doc, index))?;
        let weigh = |links: bool| {
            let mut busy = Self {
                fields: !links,
                ..Self::default()
            };
            let mut room = STEPS;
            for &(mut load, ref own) in &paragraphs {
                if !links {
                    (load.links, load.open) = (0, 0);
                }
                if load.steps() > room {
                    load.turns = 0;
                    busy.count += 1;
                    busy.looks.extend_from_slice(&parts[own.clone()]);
                }
                room = room.checked_sub(load.steps())?;
            }
            Some(busy)
        };
        let busy = match weigh(true).filter(|_| !deep(doc, places)) {
            Some(busy) => busy,
            None => weigh(false).ok_or_else(limit)?,
        };
        Ok((busy.fields || busy.count > 0).then_some(busy))
    }

    fn said(&self) -> Calmed {
        let paragraphs = match self.count {
            1 => "1 paragraph".into(),
            count => format!("{count} paragraphs"),
        };
        let looks = format!(
            "Raised letters and other looks in {paragraphs} were not read: the letters there change \
             too often."
        );
        let links = "Links were not read: too many fields stand in one paragraph or inside each \
                     other.";
        Calmed {
            looks: (self.count > 0).then_some(looks),
            links: self.fields.then(|| links.into()),
        }
    }
}

/// The parts of all paragraphs, and what each paragraph weighs with the numbers of its parts.
type Paragraphs = (Vec<Range<usize>>, Vec<(Load, Range<usize>)>);

fn paragraphs(doc: &[u8], places: &[Place], looks: &Looks) -> Result<Paragraphs> {
    let (mut parts, mut paragraphs) = (Vec::new(), Vec::new());
    let (mut load, mut depth, mut first) = (Load::default(), 0u64, 0);
    // Runs of a damaged file can stand in many places of the text.
    let mut left = STEPS as usize;
    for place in places {
        let (width, end) = (place.width, place.at.end);
        let (mut start, mut at) = (place.at.start, place.at.start);
        while start < end {
            let count = letters(&doc[at..end], width, end - at);
            let open = (count as u64).saturating_mul(depth.saturating_sub(OPEN));
            load.open = load.open.saturating_add(open);
            at += count * width;
            let sign = doc[..end].get(at).copied();
            at = end.min(at + width);
            match sign {
                Some(11 | 12) => load.lines += 1,
                Some(19) => {
                    load.links += u64::from(may_link(&doc[at..end], width));
                    depth += 1;
                }
                Some(21) => depth = depth.saturating_sub(1),
                None | Some(7 | 13) => {
                    load.turns += looks.turns(start..at, &mut left).ok_or_else(limit)?;
                    load.fixed += if place.plain { 0 } else { 2 };
                    parts.push(start..at);
                    start = at;
                    // Without a sign the paragraph goes on in the next place.
                    if sign.is_some() {
                        let own = std::mem::replace(&mut first, parts.len())..parts.len();
                        paragraphs.push((std::mem::take(&mut load), own));
                        depth = 0;
                    }
                }
                _ => {}
            }
        }
    }
    paragraphs.push((load, first..parts.len()));
    Ok((parts, paragraphs))
}

/// Whether a field can be a link, by the first letter of its code. Behind another mark it can.
fn may_link(code: &[u8], width: usize) -> bool {
    let units = code.chunks_exact(width).map(|unit| match *unit {
        [low, high] => u16::from_le_bytes([low, high]),
        ref one => one[0].into(),
    });
    let mut units = units.skip_while(|unit| matches!(unit, 9..=13 | 32));
    let named = |unit| matches!(unit, 0..32 | 0x48 | 0x68 | 0x80..);
    units.next().is_none_or(named)
}

/// Where each run of the stream begins and ends, in order, and the number of its look. Letters without
/// a look have the number 0.
struct Looks(Vec<(u32, u32, usize)>);

impl Looks {
    fn read(doc: &[u8], index: &[u8]) -> Self {
        let (mut runs, mut known) = (Vec::new(), HashMap::from([(Vec::new(), 0)]));
        for page in sheets(doc, index) {
            for i in 0..usize::from(page[PAGE - 1]) {
                let (Some(start), Some(end)) = (long(page, 4 * i), long(page, 4 * i + 4)) else {
                    break;
                };
                let mut list = Vec::new();
                let whole = record(page, i, false).and_then(|record| {
                    each(record, |code, value| {
                        if name(code).is_some() {
                            list.extend_from_slice(&record[value.start - 2..value.end]);
                        }
                    })
                });
                // One that breaks off may have any look.
                let next = known.len() + runs.len();
                let look = match whole {
                    Some(()) => *known.entry(list).or_insert(next),
                    None => next,
                };
                runs.push((start, end, look));
            }
        }
        if !runs.is_sorted() {
            runs.sort_unstable();
        }
        Self(runs)
    }

    /// How often the look changes in a part of the stream, or more. `left` is how many runs may be
    /// looked at.
    fn turns(&self, part: Range<usize>, left: &mut usize) -> Option<u64> {
        // The shared reader begins with the last run that begins before the part.
        let first = self.0.partition_point(|run| run.0 as usize <= part.start);
        let (mut turns, mut last, mut to) = (1, None, 0);
        for &(start, end, look) in &self.0[first.saturating_sub(1)..] {
            if start as usize >= part.end {
                break;
            }
            *left = left.checked_sub(1)?;
            // Between two runs there is no look.
            for look in [(start > to).then_some(0), Some(look)]
                .into_iter()
                .flatten()
            {
                turns += u64::from(last.replace(look).is_some_and(|last| last != look));
            }
            to = to.max(end);
        }
        Some(turns)
    }
}

/// The name that takes the place of that of a property of which the look of letters is made. Nobody
/// reads that one, and its value has the same length ([MS-DOC] §2.6.1).
fn name(code: u16) -> Option<u16> {
    Some(match code {
        // Inserted, bold, italic, struck out, small capitals, capitals: a shadow.
        0x0801 | 0x0835..=0x0837 | 0x083a | 0x083b => 0x0839,
        // Marked with a pen, underlined, colour, raised, struck out twice: a movement.
        0x2a0c | 0x2a3e | 0x2a42 | 0x2a48 | 0x2a53 => 0x2859,
        // Size, shifted: the width of the letters.
        0x4a43 | 0x4845 => 0x4852,
        // Colour: that of the line below.
        0x6870 => 0x6877,
        _ => return None,
    })
}

/// Takes the look from all runs that reach into some parts of the stream.
fn plain_pages(doc: &mut [u8], index: &[u8], looks: &[Range<usize>]) {
    let mut looks = looks.to_vec();
    looks.sort_unstable_by_key(|place| place.start);
    looks.dedup_by(|next, last| {
        let joins = next.start <= last.end;
        if joins {
            last.end = last.end.max(next.end);
        }
        joins
    });
    let count = index.len().saturating_sub(4) / 8;
    let numbers = (0..count.min(doc.len() / PAGE)).filter_map(|i| long(index, 4 * (count + 1 + i)));
    for number in numbers {
        let at = PAGE * (number & 0x3f_ffff) as usize;
        let Some(page) = doc.get_mut(at..).and_then(|rest| rest.first_chunk_mut()) else {
            continue;
        };
        plain(page, |start, end| {
            let next = looks.partition_point(|place| place.end <= start as usize);
            let reaches = |place: &Range<usize>| place.start < end as usize;
            looks.get(next).is_some_and(reaches)
        });
    }
}

/// Takes the look from the runs of a page that are `inside`. Runs share their records.
fn plain(page: &mut [u8; PAGE], inside: impl Fn(u32, u32) -> bool) {
    let count = usize::from(page[PAGE - 1]);
    let place = |i: usize| 4 * (count + 1) + i;
    let own = |page: &[u8; PAGE], i: usize| {
        let offset = |i| long(page, 4 * i);
        offset(i)
            .zip(offset(i + 1))
            .is_some_and(|(start, end)| inside(start, end))
    };
    let own: Vec<_> = (0..count).map(|i| own(page, i)).collect();
    let mut others = [false; 256];
    for i in (0..count).filter(|&i| !own[i]) {
        others[usize::from(page.get(place(i)).copied().unwrap_or_default())] = true;
    }
    for i in (0..count).filter(|&i| own[i]) {
        let (mut names, mut rest) = (Vec::new(), false);
        let whole = record(page, i, false).and_then(|record| {
            each(record, |code, value| match name(code) {
                Some(name) => names.push((value.start - 2, name)),
                // The languages of the letters say nothing here.
                None => rest |= !matches!(code, 0x486d | 0x486e | 0x4873 | 0x4874 | 0x485f),
            })
        });
        let Some(at) = page.get(place(i)).copied().map(usize::from) else {
            break;
        };
        if whole.is_some() && !rest && others[at] {
            page[place(i)] = 0;
            continue;
        }
        // The list stands behind its length.
        for (from, name) in names {
            page[2 * at + 1 + from..][..2].copy_from_slice(&name.to_le_bytes());
        }
    }
}

/// Whether so many fields are open in a text that the look at each of them for each letter takes too
/// long. Where they end in another paragraph, they add up from one to the next.
fn deep(doc: &[u8], places: &[Place]) -> bool {
    let (mut depth, mut deepest, mut signs) = (0u64, 0u64, 0u64);
    for place in places {
        let bytes = &doc[place.at.clone()];
        signs += (bytes.len() / place.width) as u64;
        for at in memchr2_iter(19, 21, bytes) {
            if place.width == 1 || at % 2 == 0 && bytes.get(at + 1) == Some(&0) {
                depth = match bytes[at] {
                    19 => depth + 1,
                    _ => depth.saturating_sub(1),
                };
                deepest = deepest.max(depth);
            }
        }
    }
    signs.saturating_mul(deepest.saturating_sub(OPEN)) > STEPS
}

/// Takes the marks and the codes of fields out of a text. Their results stay.
fn flatten(doc: &mut [u8], places: &[Place], parts: bool) {
    // Whether each open field shows its result, and how many show nothing yet.
    let (mut open, mut codes) = (Vec::new(), 0usize);
    for place in places {
        for at in place.at.clone().step_by(place.width) {
            let Some(unit) = doc.get_mut(at..at + place.width) else {
                continue;
            };
            let sign = match *unit {
                [sign] | [sign, 0] => sign,
                _ => b' ',
            };
            let hidden = match sign {
                7 | 12 | 13 => {
                    if parts && sign != 12 {
                        (open, codes) = (Vec::new(), 0);
                    }
                    false
                }
                19 => {
                    open.push(false);
                    codes += 1;
                    true
                }
                20 => {
                    if let Some(shows @ false) = open.last_mut() {
                        *shows = true;
                        codes -= 1;
                    }
                    true
                }
                21 => {
                    codes -= usize::from(open.pop() == Some(false));
                    true
                }
                _ => codes > 0,
            };
            if hidden {
                unit.fill(0);
                unit[0] = NOTHING;
            }
        }
    }
}
