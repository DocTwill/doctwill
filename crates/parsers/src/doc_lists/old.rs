//! Text that Word 2, 6 and 95 do not show. The shared reader hands on the words of such files
//! without a look at the character formatting that hides or deletes them.
use super::records::{
    Fields, Props, Runs, State, Withheld, long, piece_props, styles, take, uses, word,
};

/// Files of Word 6 and 95 for Windows, and of the same versions for the Macintosh.
pub(super) fn wrote(magic: u16) -> bool {
    matches!(magic, 0xa5dc | 0xa697..=0xa699)
}

/// Files of Word 1 and 2, which are no containers: the text and its formatting are the file.
pub(super) fn flat(file: &[u8]) -> bool {
    matches!(word(file, 0), Some(0xa59b | 0xa5db))
}

/// Calls `f` with each property of a list. A code has one byte here, and its number alone tells
/// how long its value is. Gives what could not be read.
pub(super) fn each<'a>(
    mut list: &'a [u8],
    macintosh: bool,
    mut f: impl FnMut(u8, &'a [u8]),
) -> &'a [u8] {
    while let Some((&code, mut rest)) = list.split_first() {
        let size = match code {
            0 | 52 | 83 => 0,
            4..=11 | 13 | 14 | 24 | 25 | 29 | 37 | 44 | 50 | 51 => 1,
            65..=67 | 71 | 75 | 85..=92 | 94 | 98 | 100 | 102 | 104 | 117..=119 => 1,
            2 | 16..=19 | 21 | 22 | 26..=28 | 30..=36 | 38..=43 | 45..=49 => 2,
            69 | 72 | 80 | 93 | 96 | 97 | 99 | 101 | 107 | 109 | 110 | 121..=124 => 2,
            111..=113 if macintosh => 2,
            73 | 95 => 3,
            20 | 70 => 4,
            3 | 12 | 15 | 23 | 64 | 68 | 74 | 77 | 79 | 81 | 82 | 103 | 105 | 106 | 108 => {
                take(&mut rest, 1).map_or(usize::MAX, |n| n[0].into())
            }
            111..=116 | 120 => take(&mut rest, 1).map_or(usize::MAX, |n| n[0].into()),
            _ => usize::MAX,
        };
        let Some(value) = take(&mut rest, size) else {
            break;
        };
        f(code, value);
        list = rest;
    }
    list
}

/// Whether a list may hide text, by its bytes alone.
fn veils(list: &[u8]) -> bool {
    list.windows(2).any(|w| matches!(w, [0x5c, 1 | 0x81]))
}

/// The bytes that a pair of the file header points to.
fn part(doc: &[u8], pair: usize) -> Option<&[u8]> {
    let size = if flat(doc) {
        word(doc, pair + 4)?.into()
    } else {
        long(doc, pair + 4)? as usize
    };
    doc.get(long(doc, pair)? as usize..)?.get(..size)
}

/// Where the header names the index of the pages with formatting, and the first page.
struct Index {
    pair: usize,
    first: Option<usize>,
    /// How many bytes a page has for each run, and in what unit it gives the size of a record.
    step: usize,
    unit: usize,
}

const CHARACTERS: Index = Index {
    pair: 0xb8,
    first: Some(0x18a),
    step: 1,
    unit: 1,
};
const PARAGRAPHS: Index = Index {
    pair: 0xc0,
    first: Some(0x18c),
    step: 7,
    unit: 2,
};
const FLAT: Index = Index {
    pair: 0xa0,
    first: None,
    ..CHARACTERS
};

/// The runs of characters or of paragraphs, from the pages that an index names.
fn runs(doc: &[u8], from: &Index, read: impl Fn(&[u8]) -> Props) -> Option<Runs> {
    let index = part(doc, from.pair)?;
    let listed = index.len().saturating_sub(4) / 6;
    // The index can name fewer pages than there are. The others follow the first one in order.
    let (first, pages) = match from.first {
        Some(at) => (word(doc, at)?, listed.max(word(doc, at + 4)?.into())),
        None => (0, listed),
    };
    let mut runs = Vec::new();
    for i in 0..pages.min(doc.len() / 512) {
        let page = if i < listed {
            word(index, (listed + 1) * 4 + 2 * i)?.into()
        } else {
            usize::from(first) + i
        };
        let page = doc.get(page * 512..)?.get(..512)?;
        let count = usize::from(page[511]);
        for i in 0..count {
            let (start, end) = (long(page, 4 * i)?, long(page, 4 * i + 4)?);
            let at = 2 * usize::from(*page.get(4 * (count + 1) + i * from.step)?);
            let mut props = Props::default();
            if at != 0 {
                let size = usize::from(page[at]) * from.unit;
                props = read(page.get(at + 1..)?.get(..size)?);
            }
            runs.push((start, end, props));
        }
    }
    runs.sort_by_key(|&(start, end, _)| (start, end));
    runs.dedup_by(|next, last| {
        // Two runs of a damaged file cover the same text. It is hidden when one of them hides it.
        let shared = next.0 < last.1;
        if shared {
            last.1 = last.1.max(next.1);
            if next.2.hidden() {
                last.2 = next.2;
            }
        }
        shared
    });
    Some(Runs(runs))
}

/// Where the characters stand in the stream, with the properties that a fast save added.
fn pieces(doc: &[u8], read: impl Fn(&[u8]) -> Props) -> Option<Vec<(usize, usize, Props)>> {
    let len = (0..8).try_fold(0, |n: usize, i| {
        n.checked_add(long(doc, 0x34 + 4 * i)? as usize)
    })?;
    let mut clx = part(doc, 0x160).unwrap_or_default();
    if flat(doc) || word(doc, 10)? & 4 == 0 || clx.is_empty() {
        return Some(vec![(long(doc, 0x18)? as usize, len, Props::default())]);
    }
    let mut groups = Vec::new();
    while clx.first() == Some(&1) {
        let size = word(take(&mut clx, 3)?, 1)?;
        groups.push(read(take(&mut clx, size.into())?));
    }
    let size = long(take(&mut clx, 5)?, 1)? as usize;
    let table = take(&mut clx, size)?;
    let count = size.checked_sub(4)? / 12;
    let piece = |i: usize| {
        let (start, end) = (long(table, 4 * i)?, long(table, 4 * i + 4)?);
        let at = 4 * (count + 1) + 8 * i;
        let props = piece_props(word(table, at + 6)?, &groups)?;
        let end = len.min(end as usize);
        Some((
            long(table, at + 2)? as usize,
            end.saturating_sub(start as usize),
            props,
        ))
    };
    (0..count).map(piece).collect()
}

/// Shows the text of buttons and equations, which stands in the code of their fields. Gives whether
/// something has changed.
pub(super) fn expand(doc: &mut [u8]) -> bool {
    if !crate::office::fields::has_doc_keyword(doc) {
        return false;
    }
    let width = width(doc);
    let places = pieces(doc, |_| Props::default()).and_then(|pieces| {
        let place = |(start, len, _): (usize, usize, Props)| {
            Some(start..start.checked_add(len.checked_mul(width?)?)?)
        };
        pieces.into_iter().map(place).collect::<Option<Vec<_>>>()
    });
    let (Some(places), Some(width)) = (places, width) else {
        return false;
    };
    let len = doc.len();
    // No character of a sound file is read twice.
    let sum = places
        .iter()
        .try_fold(0, |sum: usize, place| sum.checked_add(place.len()));
    if sum.is_none_or(|sum| sum > len) {
        return false;
    }
    let mut fields = Fields::new(|| uses(places.clone(), len));
    for at in places.iter().flat_map(|place| place.clone().step_by(width)) {
        let letter = width == 2 && doc.get(at + 1) != Some(&0);
        match doc.get(at) {
            // As below, no field without a result goes on into the next paragraph.
            Some(7 | 12 | 13) if !letter => fields.end_story(),
            Some(19) => {}
            _ if fields.is_empty() => continue,
            _ => {}
        }
        if fields.take(doc, at, width).is_none() {
            break;
        }
    }
    fields.modified
}

/// How many bytes a character takes.
fn width(doc: &[u8]) -> Option<usize> {
    let wide = !flat(doc) && word(doc, 10)? & 0x1000 != 0;
    Some(1 + usize::from(wide))
}

/// Puts optional hyphens, which the shared reader leaves out, in the place of all text that is
/// hidden or deleted. `None` means that the formatting could not be read.
pub(super) fn conceal(doc: &mut [u8]) -> Option<Withheld> {
    let flat = flat(doc);
    let macintosh = matches!(word(doc, 0)?, 0xa697..=0xa699);
    let width = width(doc)?;
    let read = |list: &[u8]| {
        let mut props = Props::default();
        if flat {
            // A record begins with flags: bold, italic, deleted, and so on up to hidden.
            let flags = list.first().copied().unwrap_or_default();
            props.set(0x41, &[flags & 4]);
            props.set(0x5c, &[flags >> 7]);
        } else if veils(each(list, macintosh, |code, value| props.set(code, value))) {
            props.set(0x5c, &[1]);
        }
        props
    };
    let mut withheld = Withheld::default();
    let chars = runs(doc, if flat { &FLAT } else { &CHARACTERS }, read)?;
    let sheet = if flat { &[] } else { part(doc, 0x60)? };
    let styles = styles(sheet, false, |list| Some(read(list)))?;
    let pieces = pieces(doc, read)?;
    let known = chars
        .0
        .iter()
        .map(|run| run.2)
        .chain(styles.iter().copied());
    if !known.chain(pieces.iter().map(|p| p.2)).any(Props::hidden) {
        return Some(withheld);
    }
    let mut paragraphs = Runs(Vec::new());
    if !styles.is_empty() {
        paragraphs = runs(doc, &PARAGRAPHS, |record| {
            // It begins with the number of the style.
            let mut props = Props::default();
            props.set(2, record);
            props
        })?;
    }
    // The characters of a paragraph take the properties of its style, which its end names.
    let mut settle = |doc: &mut [u8], open: &mut Vec<(usize, Props)>, end: usize, piece: Props| {
        let style = piece.style.or(paragraphs.at(end as u32).style);
        let style = styles.get(usize::from(style.unwrap_or_default()));
        let style = style.copied().unwrap_or_default();
        let mut stretch = false;
        for (at, piece) in open.drain(..) {
            let state = chars.at(at as u32).resolve(piece, style, &styles).state();
            let hidden = state == State::Hidden;
            withheld.count += usize::from(hidden && !stretch);
            stretch = hidden;
            if state != State::Shown {
                withheld.any = true;
                doc[at..at + width].copy_from_slice(&[31, 0][..width]);
            }
        }
    };
    let mut open = Vec::new();
    let mut fields = Vec::new();
    let mut instructions = 0;
    let mut last = (0, Props::default());
    // No character of a sound file is read twice.
    let mut left = doc.len();
    for (start, len, piece) in pieces {
        let end = start.checked_add(len.checked_mul(width)?)?.min(doc.len());
        left = left.checked_sub(end.saturating_sub(start))?;
        for at in (start..end).step_by(width) {
            let unit = match doc.get(at..at + width)? {
                &[low, high] => u16::from_le_bytes([low, high]),
                one => one[0].into(),
            };
            last = (at, piece);
            match unit {
                7 | 12 | 13 => {
                    settle(doc, &mut open, at, piece);
                    fields.clear();
                    instructions = 0;
                }
                19 => {
                    fields.push(true);
                    instructions += 1;
                }
                20 if fields.last() == Some(&true) => {
                    *fields.last_mut()? = false;
                    instructions -= 1;
                }
                21 => instructions -= usize::from(fields.pop() == Some(true)),
                // Nobody sees the instruction of a field.
                6 | 9 | 11 | 15..=18 | 22..=30 | 32.. if instructions == 0 => {
                    open.push((at, piece));
                }
                _ => {}
            }
        }
    }
    settle(doc, &mut open, last.0, last.1);
    Some(withheld)
}

/// Whether the file may hide text at all, for one whose formatting could not be read.
pub(super) fn may_hide(doc: &[u8]) -> bool {
    flat(doc) || veils(doc) || doc.windows(2).any(|w| matches!(w, [0xb8, 1 | 0x81]))
}
