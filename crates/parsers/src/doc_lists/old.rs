//! Text that Word 2, 6 and 95 do not show, and the styles of its paragraphs. The shared reader hands
//! on the words of such files without a look at the formatting that hides or deletes them, or that
//! makes them headings.
use super::{
    old_lists::{Looks, Marks},
    pale,
    records::{Fields, Piece, Props, Runs, State, Withheld, blank, long, styles, take, uses, word},
    turns::{Calmed, Place, calm_places},
};
use doctwill_core::Result;
use std::ops::Range;

/// Files of Word 6 and 95 for Windows, and of the Japanese, Korean and Chinese ones of these versions.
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
            // Those of the rows of tables
            185 | 186 => 1,
            182..=184 | 189 | 195 | 197 | 198 => 2,
            192 | 194 | 196 | 200 => 4,
            193 | 199 => 5,
            187 => 12,
            // The size counts its own second byte.
            188 | 190 => take(&mut rest, 2)
                .and_then(|n| word(n, 0)?.checked_sub(1))
                .map_or(usize::MAX, usize::from),
            3 | 12 | 15 | 23 | 64 | 68 | 74 | 77 | 79 | 81 | 82 | 103 | 105 | 106 | 108 => {
                take(&mut rest, 1).map_or(usize::MAX, |n| n[0].into())
            }
            111..=116 | 120 | 179 | 181 | 191 | 207 => {
                take(&mut rest, 1).map_or(usize::MAX, |n| n[0].into())
            }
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
const FLAT_PARAGRAPHS: Index = Index {
    pair: 0xa6,
    first: None,
    step: 1,
    ..PARAGRAPHS
};

/// The runs of characters or of paragraphs, from the pages that an index names: where each begins
/// and ends, and what `read` makes of its record.
fn listed<T: Default>(
    doc: &[u8],
    from: &Index,
    read: impl Fn(&[u8]) -> T,
) -> Option<Vec<(u32, u32, T)>> {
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
            let mut props = T::default();
            if at != 0 {
                let size = usize::from(page[at]) * from.unit;
                props = read(page.get(at + 1..)?.get(..size)?);
            }
            runs.push((start, end, props));
        }
    }
    runs.sort_by_key(|run| (run.0, run.1));
    Some(runs)
}

fn runs(doc: &[u8], from: &Index, read: impl Fn(&[u8]) -> Props) -> Option<Runs> {
    let mut runs = listed(doc, from, read)?;
    runs.dedup_by(|next, last| {
        // Two runs of a damaged file cover the same text. It is hidden when one of them hides it.
        let shared = next.0 < last.1;
        if shared {
            last.1 = last.1.max(next.1);
            if next.2.hidden() {
                last.2 = next.2;
            }
            last.2.lost = true;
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
        let prm = word(table, at + 6)?;
        let props = match prm & 1 {
            // One property with a value of one byte
            0 => read(&[prm as u8 >> 1, (prm >> 8) as u8]),
            _ => *groups.get(usize::from(prm >> 1))?,
        };
        let end = len.min(end as usize);
        Some((
            long(table, at + 2)? as usize,
            end.saturating_sub(start as usize),
            props,
        ))
    };
    (0..count).map(piece).collect()
}

/// What `read` makes of the properties of each paragraph of a file of Word 6 or 95, in the order of
/// the stream. It gets their list, and whether the file is one of the Macintosh.
pub(super) fn paragraph_lists<T: Default>(
    doc: &[u8],
    read: impl Fn(&[u8], bool) -> T,
) -> Option<Vec<(u32, u32, T)>> {
    let macintosh = macintosh(doc)?;
    listed(doc, &PARAGRAPHS, |record| {
        read(record.get(2..).unwrap_or_default(), macintosh)
    })
}

/// The pieces of the text of such a file, and how many characters its body has.
pub(super) fn text(doc: &[u8]) -> Option<(Vec<Piece>, usize)> {
    let width = width(doc)?;
    let mut cp = 0_usize;
    let mut piece = |(at, len, _): (usize, usize, Props)| {
        let piece = Piece::new(cp, at, len, width);
        cp = cp.checked_add(len)?;
        Some(piece)
    };
    let pieces = pieces(doc, |_| Props::default())?;
    let pieces = pieces.into_iter().map(&mut piece).collect::<Option<_>>()?;
    Some((pieces, long(doc, 0x34)? as usize))
}

/// Shows the text of buttons and equations, which stands in the code of their fields. Gives whether
/// something has changed.
pub(super) fn expand(doc: &mut [u8]) -> bool {
    if !crate::office::fields::has_doc_keyword(doc) {
        return false;
    }
    let (Some(places), Some(width)) = (places(doc), width(doc)) else {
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

/// Takes the fields out of a text that has too many of them for the shared reader, which knows no
/// looks of letters here. Gives what there is to say then.
pub(super) fn calm(doc: &mut [u8]) -> Result<Calmed> {
    let Some((pieces, width)) = pieces(doc, |_| Props::default()).zip(width(doc)) else {
        return Ok(Calmed::default());
    };
    let places = pieces.into_iter().map(|(start, len, _)| Place {
        at: start..start.saturating_add(len.saturating_mul(width)),
        width,
        plain: true,
    });
    let places: Vec<_> = places.collect();
    // No character of a sound file is read twice.
    let sum = places.iter().map(|place| place.at.len());
    let shared = sum.fold(0, usize::saturating_add) > doc.len();
    calm_places(doc, &[], places, shared, false, |_, _, _| ())
}

/// The places of the text in the stream.
pub(super) fn places(doc: &[u8]) -> Option<Vec<Range<usize>>> {
    let width = width(doc)?;
    let place = |(start, len, _): (usize, usize, Props)| {
        Some(start..start.checked_add(len.checked_mul(width)?)?)
    };
    let pieces = pieces(doc, |_| Props::default())?;
    pieces.into_iter().map(place).collect()
}

/// Whether a file was written by one of the East Asian versions, where some codes, those of the fonts for each
/// script, have values of another size. The shared reader takes their numbers for the ones of the Macintosh.
fn macintosh(doc: &[u8]) -> Option<bool> {
    Some(matches!(word(doc, 0)?, 0xa697..=0xa699))
}

/// How many bytes a character takes.
fn width(doc: &[u8]) -> Option<usize> {
    let wide = !flat(doc) && word(doc, 10)? & 0x1000 != 0;
    Some(1 + usize::from(wide))
}

/// Properties of Word 6 and 95 that can change the background or let
/// letters stand outside their paragraph. Character colors and effects
/// use the same one-byte codes as a short property on a text piece.
fn paper(props: &mut Props, code: u8, value: &[u8]) {
    match code {
        20 => props.moved |= pale::tight(value),
        24 | 25 | 191 | 200 => props.ground |= value.iter().any(|b| *b != 0),
        26..=29 | 37 | 45 | 46 | 95 | 101 | 102 | 104 => {
            props.moved |= value.iter().any(|b| *b != 0)
        }
        47 => props.ground |= word(value, 0).is_none_or(pale::shaded_80),
        _ => {}
    }
}

/// Look only at a complete, unshared body without drawing anchors.
/// A style that was not stored cannot prove the color of its paper.
fn plain_body(doc: &[u8], pieces: &[(usize, usize, Props)], width: usize) -> bool {
    let mut previous = 0;
    for &(start, length, _) in pieces {
        let end = start.saturating_add(length.saturating_mul(width));
        let Some(bytes) = doc.get(start..end) else {
            return false;
        };
        if start < previous
            || bytes
                .chunks_exact(width)
                .any(|unit| matches!(unit, [1 | 8] | [1 | 8, 0]))
        {
            return false;
        }
        previous = end;
    }
    true
}

/// Puts optional hyphens, which the shared reader leaves out, in the place of all text that is
/// hidden or deleted. `None` means that the formatting could not be read.
pub(super) fn conceal(doc: &mut [u8]) -> Option<Withheld> {
    let flat = flat(doc);
    let macintosh = macintosh(doc)?;
    let width = width(doc)?;
    let read = |list: &[u8]| {
        let mut props = Props::default();
        if flat {
            // A record begins with flags: bold, italic, deleted, and so on up to hidden.
            let flags = list.first().copied().unwrap_or_default();
            props.set(0x41, &[flags & 4]);
            props.set(0x5c, &[flags >> 7]);
        } else {
            let rest = each(list, macintosh, |code, value| {
                props.set(code, value);
                paper(&mut props, code, value);
            });
            props.lost |= !rest.is_empty();
            if veils(rest) {
                props.set(0x5c, &[1]);
            }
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
    let known = known.chain(pieces.iter().map(|piece| piece.2));
    let pale = !flat && !styles.is_empty() && known.clone().any(|p| p.pale == Some(true));
    if !pale && !known.clone().any(Props::hidden) {
        return Some(withheld);
    }
    let mut paragraphs = Runs(Vec::new());
    if !styles.is_empty() {
        paragraphs = self::paragraphs(doc, macintosh, paper)?;
    }
    let all = known.chain(paragraphs.0.iter().map(|run| run.2));
    let paper = pale
        && plain_body(doc, &pieces, width)
        && !(all.clone().any(|p| p.moved) && all.clone().any(|p| p.ground || p.table));
    let body = long(doc, 0x34)? as usize;
    // The characters of a paragraph take the properties of its style, which its end names.
    let mut settle =
        |doc: &mut [u8], open: &mut Vec<(usize, Props)>, end: usize, piece: Props, main: bool| {
            let paragraph = paragraphs.at(end as u32);
            let style = piece.style.or(paragraph.style);
            let style = styles.get(usize::from(style.unwrap_or_default()));
            let bare = paper
                && main
                && style.is_some()
                && paragraph.style.is_some()
                && !paragraph.table
                && !paragraph.lost
                && !paragraph.moved
                && !paragraph.ground
                && doc.get(end) != Some(&7);
            let style = style.copied().unwrap_or_default();
            let mut stretch = false;
            for (at, piece) in open.drain(..) {
                let props = chars.at(at as u32).resolve(piece, style, &styles);
                let state = props.state();
                let word = match &doc[at..at + width] {
                    [byte] => *byte > 32,
                    pair => word(pair, 0).is_some_and(|sign| sign > 32),
                };
                let sunk = bare && state == State::Shown && props.sunk() && word;
                if !word && state == State::Shown && props.sunk() {
                    continue;
                }
                let hidden = state == State::Hidden || sunk;
                withheld.count += usize::from(hidden && !stretch);
                if state != State::Shown || sunk {
                    withheld.any = true;
                    let sign = if sunk && !stretch { b' ' } else { 31 };
                    doc[at..at + width].copy_from_slice(&[sign, 0][..width]);
                }
                stretch = hidden;
            }
        };
    let mut open = Vec::new();
    let mut last = (0, Props::default(), false);
    walk(doc, width, &pieces, |doc, sign| {
        last = (sign.at, *sign.piece, sign.count < body);
        match sign.unit {
            END => settle(doc, &mut open, sign.at, last.1, last.2),
            _ => open.push((last.0, last.1)),
        }
    })?;
    settle(doc, &mut open, last.0, last.1, last.2);
    Some(withheld)
}

/// Early Word keeps the footnote text immediately after the body. Only
/// automatic, specially marked references and a matching set of note
/// starts have a stable correspondence. Fast saves can reuse their bytes.
pub(super) fn references(doc: &mut [u8]) -> Option<super::notes::Notes> {
    if flat(doc) || long(doc, 0x38)? == 0 || word(doc, 10)? & 4 != 0 {
        return None;
    }
    let (pieces, body) = text(doc)?;
    let [piece] = pieces.as_slice() else {
        return None;
    };
    let end = body.checked_add(long(doc, 0x38)? as usize)?;
    if piece.at < 0x194 || piece.len < end || piece.len > doc.len() {
        return None;
    }
    let first = piece.at;
    let width = piece.width;
    let mut source = super::records::Text::default();
    source.pieces = pieces;
    if source.unit(doc, body)? != 2 {
        return None;
    }
    let stand = *super::symbols::free(doc, &source)?.first()?;
    let macintosh = macintosh(doc)?;
    let read = |list: &[u8]| {
        let mut props = Props::default();
        let rest = each(list, macintosh, |code, value| props.set(code, value));
        props.lost = !rest.is_empty();
        props
    };
    let chars = runs(doc, &CHARACTERS, read)?;
    let styles = styles(part(doc, 0x60)?, false, |list| Some(read(list)))?;
    let paragraphs = paragraphs(doc, macintosh, |_, _, _| ())?;
    // Keep one visibility state per reference. It is bounded by
    // the input itself and must survive a small text-output limit.
    // Two note starts need a paragraph end between them.
    let maximum = (end - body).div_ceil(2);
    let mut references = Vec::new();
    let mut notes = 0;
    let marker = |unit: &[u8]| matches!(unit, [2] | [2, 0]);
    let raw = doc.get(first..)?.get(..end.checked_mul(width)?)?;
    for (cp, unit) in raw.chunks_exact(width).enumerate() {
        if !marker(unit) {
            continue;
        }
        let at = first + cp * width;
        let style = paragraphs.at(at as u32).style.unwrap_or_default();
        let style = styles.get(usize::from(style)).copied().unwrap_or_default();
        let props = chars
            .at(at as u32)
            .resolve(Props::default(), style, &styles);
        if props.lost || !props.special() {
            return None;
        }
        if cp < body {
            if references.len() >= maximum {
                return None;
            }
            references.push(props.state());
        } else if cp == body || source.unit(doc, cp - 1)? == 13 {
            notes += 1;
        } else {
            return None;
        }
    }
    if notes == 0 || notes != references.len() {
        return None;
    }
    let body = &mut doc[first..first + body * width];
    let slots = body.chunks_exact_mut(width).filter(|unit| marker(unit));
    for (slot, &state) in slots.zip(&references) {
        slot[0] = if state == State::Shown { stand } else { 31 };
    }
    Some(super::notes::Notes::old(stand, references))
}

/// What the styles say about each line of the body that shows text, and whether it is the first one
/// of its paragraph. What is hidden must have left the text. Puts the numbers and bullets in front of
/// the paragraphs into `marks`.
pub(super) fn said(
    doc: &mut [u8],
    marks: &mut Vec<Marks>,
    raised: &mut super::raised::Raised,
    available: &mut usize,
) -> Option<Vec<(Props, bool)>> {
    let flat = flat(doc);
    let macintosh = macintosh(doc)?;
    let width = width(doc)?;
    let looks = Looks::default();
    let read = |list: &[u8]| {
        let mut props = Props::default();
        each(list, macintosh, |code, value| {
            props.set(code, value);
            looks.set(&mut props, code, value);
        });
        props
    };
    let styles = match flat {
        true => flat_styles(part(doc, 0x5e)?)?,
        false => styles(part(doc, 0x60)?, false, |list| Some(read(list)))?,
    };
    let paragraphs = paragraphs(doc, macintosh, |props, code, value| {
        looks.set(props, code, value);
    })?;
    let body = long(doc, 0x34)? as usize;
    let pieces = pieces(doc, read)?;
    let foot = body.checked_add(long(doc, 0x38)? as usize)?;
    let margin = foot.checked_add(long(doc, 0x3c)? as usize)?;
    let independent = long(doc, 0x4c)? == 0 && long(doc, 0x50)? == 0;
    let mut scripts = (!flat
        && (memchr::memmem::find(doc, &[104, 1]).is_some()
            || memchr::memmem::find(doc, &[104, 2]).is_some()))
    .then(|| runs(doc, &CHARACTERS, read))
    .flatten()
    .filter(|runs| {
        runs.0.iter().any(|(_, _, props)| props.script().is_some())
            || styles.iter().any(|style| style.script().is_some())
    });
    let mut line = Vec::new();
    let mut room = *available;
    let mut found: Vec<Marks> = Vec::new();
    let mut said = Vec::new();
    let (mut visible, mut first) = (false, true);
    walk(doc, width, &pieces, |doc, sign| {
        if !matches!(sign.unit, BREAK | END) {
            // A single vertical shift in a large document must not
            // require an unbounded map of all the other lines.
            if scripts.is_some() {
                let cost = if line.is_empty() { 256 } else { 32 };
                if let Some(left) = room.checked_sub(cost) {
                    room = left;
                } else {
                    line.clear();
                    scripts = None;
                    *raised = Default::default();
                }
            }
            if let Some(chars) = &scripts {
                let props = chars.at(sign.at as u32);
                let style = paragraphs.at(sign.at as u32).style.unwrap_or_default();
                let style = styles.get(usize::from(style)).copied().unwrap_or_default();
                line.push((
                    sign.unit,
                    props.resolve(*sign.piece, style, &styles).script(),
                ));
            }
            visible = visible || !blank(sign.unit, width);
            return;
        }
        let (limit, own) = paragraphs.run(sign.at as u32);
        // The end of a page can stand inside of a paragraph.
        let inside =
            doc[sign.at] == 12 && limit.is_some_and(|limit| limit as usize > sign.at + width);
        let ends = sign.unit == END && !inside;
        let seen = std::mem::take(&mut visible);
        if !line.is_empty() {
            raised.old_line(&mut line, width, sign.count < body);
        }
        if sign.count < margin {
            let part = usize::from(sign.count >= body) + usize::from(sign.count >= foot);
            while found.len() <= part {
                found.push(Marks::new(&looks, &styles));
            }
            let story = &mut found[part];
            let mut props = *sign.piece;
            let style = props.style.or(own.style).unwrap_or_default();
            let style = styles.get(usize::from(style)).copied().unwrap_or_default();
            props.place = props.place.or(own.place);
            props.depth = props.depth.or(own.depth);
            props.location = props.location.or(own.location);
            props.table = own.table;
            props.row_end = own.row_end;
            props.inherit(style);
            if part == 2 && !independent {
                story.skipped |= props.depth.is_some_and(|d| d != 0);
                return;
            }
            if seen {
                story.line(first);
                if part == 0 {
                    said.push((props, first));
                }
                first = false;
            }
            if ends {
                story.end(&looks, &props, &style, available, doc[sign.at] == 7);
            }
        }
        first |= ends;
    })?;
    for story in &mut found {
        story.end_table();
    }
    *marks = found;
    Some(said)
}

/// The number of the style of each paragraph, its place, and what `more` makes of its other properties.
fn paragraphs(doc: &[u8], macintosh: bool, more: impl Fn(&mut Props, u8, &[u8])) -> Option<Runs> {
    let flat = flat(doc);
    let index = if flat { &FLAT_PARAGRAPHS } else { &PARAGRAPHS };
    runs(doc, index, |record| {
        let mut props = Props::default();
        let list = if flat {
            // One byte, and the height of the paragraph behind it.
            props.style = record.first().map(|&style| style.into());
            record.get(7..)
        } else {
            props.set(2, record);
            record.get(2..)
        };
        let unread = each(
            list.unwrap_or_default(),
            macintosh,
            |code, value| match code {
                // Whether it stands in the middle
                5 => props.set(code, value),
                24 => props.table = value != [0],
                25 if !flat => props.row_end = value != [0],
                // Word 2 has other properties with these numbers.
                _ if !flat => more(&mut props, code, value),
                _ => {}
            },
        );
        props.lost |= !unread.is_empty();
        props
    })
}

/// The styles of Word 1 and 2. The numbers from 254 down to 246 are those of the nine levels of
/// headings, and authors made styles of their own for titles.
fn flat_styles(sheet: &[u8]) -> Option<Vec<Props>> {
    let mut styles = vec![Props::default(); 256];
    for level in 0..9 {
        styles[254 - usize::from(level)].outline = Some(level);
    }
    // The names begin with those of Word's own styles, which have the last numbers.
    let own = usize::from(word(sheet, 0)?);
    let mut names = sheet.get(4..2 + usize::from(word(sheet, 2)?))?;
    let mut at = 0_usize;
    while let Some((&size, rest)) = names.split_first() {
        // A style that the file does not use has no name, not even an empty one.
        let size = if size == 255 { 0 } else { size.into() };
        let name = rest.get(..size)?;
        if let Some(own) = at.checked_sub(own)
            && let Some(style) = styles.get_mut(own)
        {
            style.title = name.eq_ignore_ascii_case(b"title");
        }
        names = &rest[size..];
        at += 1;
    }
    Some(styles)
}

/// The end of a line, and that of a paragraph, of a cell or of a section.
const BREAK: u16 = 11;
const END: u16 = 13;

/// A character that Word shows, or the end of a paragraph.
struct Sign<'a> {
    /// Where it stands in the file, and how many characters stand before it.
    at: usize,
    count: usize,
    unit: u16,
    piece: &'a Props,
}

/// Call `f` with each character that a page shows and with each end of a paragraph.
fn walk(
    doc: &mut [u8],
    width: usize,
    pieces: &[(usize, usize, Props)],
    mut f: impl FnMut(&mut [u8], Sign),
) -> Option<()> {
    let mut fields = Vec::new();
    let mut instructions = 0;
    // No character of a sound file is read twice.
    let mut left = doc.len();
    let mut count = 0;
    for &(start, len, ref piece) in pieces {
        let end = start.checked_add(len.checked_mul(width)?)?.min(doc.len());
        left = left.checked_sub(end.saturating_sub(start))?;
        for at in (start..end).step_by(width) {
            let unit = match doc.get(at..at + width)? {
                &[low, high] => u16::from_le_bytes([low, high]),
                one => one[0].into(),
            };
            let sign = |unit| Sign {
                at,
                count,
                unit,
                piece,
            };
            match unit {
                7 | 12 | 13 => {
                    f(doc, sign(END));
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
                6 | 9 | 11 | 15..=18 | 22..=30 | 32.. if instructions == 0 => f(doc, sign(unit)),
                _ => {}
            }
            count += 1;
        }
    }
    Some(())
}

/// Whether the file may hide text at all, for one whose formatting could not be read.
pub(super) fn may_hide(doc: &[u8]) -> bool {
    flat(doc) || veils(doc) || doc.windows(2).any(|w| matches!(w, [0xb8, 1 | 0x81]))
}
