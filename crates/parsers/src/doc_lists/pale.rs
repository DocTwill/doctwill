//! White letters of Word 97 files on the white paper. Nobody who looks at the page sees them, and a file can
//! hold orders to a language model in them. The colour alone proves nothing, for white letters on a dark bar
//! show. So they are read wherever they, their paragraph or a style of theirs has a fill, in the cells of
//! tables, in boxes and frames, and in all of a file with something behind its text: a picture or a box,
//! anything that floats in a head or foot of the pages, a colour of the page.
//!
//! All text is also read where letters could stand out of their place on the fill of another text.
use super::{
    pictures::escher_complete,
    records::{Props, long, pages, part, sections, word},
};
use crate::ppt_pictures::{FSP, SHAPE, properties, records, tables};
use memchr::memmem;

/// The number of white among the colours that have one ([MS-DOC], Ico).
pub(super) const WHITE: u8 = 8;
/// What a piece of the text says that is white itself: Prm0 with isprm 0x62.
pub(super) const PIECE: u16 = 0x62 << 1 | (WHITE as u16) << 8;
/// A colour that differs no more than this from white in each part looks like it.
const SAME: u8 = 10;
/// Where the file names the places of the shapes in the body and in the heads ([MS-DOC] §2.8.27, PlcfSpa).
const PLACES: [usize; 2] = [0x1da, 0x1e2];
const DRAWING: u16 = 0xf002;
/// The flag of the shape that stands for the paper ([MS-ODRAW] §2.2.40).
const PAPER: u32 = 0x400;
/// The property that tells whether a shape is filled, and its bits: the first says that the second counts.
const FILLED: (u16, u32, u32) = (0x1bf, 1 << 20, 1 << 4);
/// The properties with which a style of tables fills cells, as they stand in the file.
const STYLED: [[u8; 2]; 2] = [[0x60, 0xd6], [0x87, 0xd6]];

/// Notes what a property says of the colour of letters, of what lies under them, and of their place.
pub(super) fn look(props: &mut Props, code: u16, value: &[u8]) {
    match code {
        0x2a42 => props.pale = Some(value[0] == WHITE),
        0x6870 => props.pale = Some(white(value)),
        // Letters with an outline, a shadow or a movement, and those that stand out or are cut in.
        0x0838 | 0x0839 | 0x0854 | 0x0858 | 0x2859 => props.ground |= value[0] != 0,
        0x2a0c => props.ground |= !matches!(value[0], 0 | WHITE),
        0x442d | 0x4866 => props.ground |= word(value, 0).is_some_and(shaded_80),
        0xc64d | 0xca71 => props.ground |= shaded(value),
        0xd609
        | 0xd60c
        | 0xd612
        | 0xd616
        | 0xd62d
        | 0xd62e
        | 0xd660
        | 0xd670..=0xd672
        | 0x7627
        | 0x7628 => props.ground |= cells(code, value),
        // Raised or lowered letters, frames, and tables that float.
        0x4845 | 0x2423 | 0x261b | 0x442b | 0x8418..=0x841a | 0x360d | 0x940e | 0x940f => {
            props.moved |= value.iter().any(|&byte| byte != 0);
        }
        0x6412 => props.moved |= tight(value),
        // Below zero, the text of a page can begin on its head.
        0x9023 | 0x9024 => props.moved |= value[1] & 0x80 != 0,
        _ => {}
    }
}

/// Whether a colour ([MS-DOC], COLORREF) is white or looks like it. In one that Word chooses itself the last
/// byte is no zero.
fn white(colour: &[u8]) -> bool {
    let near = |part: &u8| *part >= u8::MAX - SAME;
    matches!(colour, [parts @ .., 0] if parts.iter().all(near))
}

/// Whether a shading ([MS-DOC], Shd) gives a text another ground than white. It holds the colour of a pattern,
/// that behind it, and the number of the pattern: zero for none.
fn shaded(shading: &[u8]) -> bool {
    match (shading.get(4..8), word(shading, 8)) {
        (_, Some(0xffff)) => false,
        (Some(back), Some(0)) => back[3] == 0 && !white(back),
        _ => true,
    }
}

/// The same for the older form (Shd80), which holds numbers of colours.
pub(super) fn shaded_80(shading: u16) -> bool {
    let (pattern, back) = (shading >> 10, shading >> 5 & 31);
    shading != 0xffff && (pattern != 0 || back != 0 && back != u16::from(WHITE))
}

/// Whether a property of a table gives cells a fill ([MS-DOC] §2.6.3).
fn cells(code: u16, value: &[u8]) -> bool {
    match code {
        0xd609 => {
            let mut cells = value.as_chunks::<2>().0.iter();
            cells.any(|&cell| shaded_80(u16::from_le_bytes(cell)))
        }
        0xd60c | 0xd612 | 0xd616 | 0xd670..=0xd672 => value.chunks(10).any(shaded),
        _ => true,
    }
}

/// Whether letters stand out of lines of this height ([MS-DOC], LSPD): less than one line, or exactly less than
/// twelve points. Zero states no height.
pub(super) fn tight(line: &[u8]) -> bool {
    let height = word(line, 0).map_or(0, |height| height as i16);
    let exact = word(line, 2) == Some(0);
    height != 0
        && if exact {
            (-239..0).contains(&height)
        } else {
            height < 240
        }
}

/// Puts a blank in the place of letters of this size, for they take up room on the page. Breaks of lines stay.
pub(super) fn blank(letters: &mut [u8], size: usize) {
    const LINE: u8 = 11;
    /// An optional hyphen, which shows nothing.
    const NOTHING: u8 = 31;
    let mut stand = b' ';
    for letter in letters.chunks_exact_mut(size) {
        if letter != &[LINE, 0][..size] {
            letter.copy_from_slice(&[stand, 0][..size]);
            stand = NOTHING;
        }
    }
}

/// Whether some letters can be white. A negative prefilter only, like `may_hide`.
pub(super) fn may_hold(doc: &[u8], table: &[u8]) -> bool {
    let number = memmem::Finder::new(&[0x42, 0x2a]);
    let colour = memmem::Finder::new(&[0x70, 0x68]);
    let holds = |bytes: &[u8]| {
        let white = |at: usize| bytes.get(at + 2..at + 6).is_some_and(white);
        (number.find_iter(bytes)).any(|at| bytes.get(at + 2) == Some(&WHITE))
            || colour.find_iter(bytes).any(white)
    };
    let looks = pages(doc, part(doc, table, 0xfa).unwrap_or_default());
    // The walk reads no file with more pages than fit in it.
    (looks.take(doc.len() / 512).flatten()).any(holds)
        || part(doc, table, 0xa2).is_some_and(holds)
        || part(doc, table, 0x1a2)
            .is_some_and(|clx| holds(clx) || memmem::find(clx, &PIECE.to_le_bytes()).is_some())
}

/// A table style can override a row fill.
pub(super) fn styled(doc: &[u8], table: &[u8]) -> bool {
    let styles = part(doc, table, 0xa2).unwrap_or_default();
    STYLED
        .iter()
        .any(|code| memmem::find(styles, code).is_some())
}

/// Whether nothing but the paper and the fills that `all` its properties tell can lie under a text of the file.
pub(super) fn bare<'a>(
    doc: &[u8],
    table: &[u8],
    all: impl Iterator<Item = &'a Props> + Clone,
) -> bool {
    let moved = |props: &Props| props.moved;
    let filled = || all.clone().any(|props| props.ground) || styled(doc, table);
    let apart = all.clone().any(moved) || sections(doc, table).iter().any(moved);
    laid(doc, table) == Some(false) && !(apart && filled())
}

/// Whether something can lie between the text and the paper. `None` where that cannot be read.
fn laid(doc: &[u8], table: &[u8]) -> Option<bool> {
    let [body, heads] = PLACES.map(|at| part(doc, table, at));
    let body = body?;
    let count = body.len().saturating_sub(4) / 30;
    for i in 0..count {
        // Text flows around a shape, stands before it (3 with the flag) or behind it.
        let flags = word(body, 4 * (count + 1) + 26 * i + 20)?;
        let (around, below) = (flags >> 5 & 15, flags >> 14 & 1 != 0);
        if around > 5 || around == 3 && below {
            return Some(true);
        }
    }
    // All of a head or foot lies under the text of the page.
    Some(heads?.len() > 4 || coloured(part(doc, table, 0x22a)?)?)
}

/// Whether the drawings of a file ([MS-DOC] §2.9.172) give the paper a colour.
fn coloured(drawings: &[u8]) -> Option<bool> {
    if drawings.is_empty() {
        return Some(false);
    }
    let mut rest = drawings.get((long(drawings, 4)? as usize).checked_add(8)?..)?;
    while let Some((_, more)) = rest.split_first() {
        let end = (long(more, 4)? as usize).checked_add(8)?;
        let body = more.get(8..end)?;
        if word(more, 2)? != DRAWING || !escher_complete(body) {
            return None;
        }
        for (.., shape) in records(body).filter(|record| record.2 == SHAPE) {
            let about = records(shape).find(|record| record.2 == FSP)?.3;
            if long(about, 4)? & PAPER == 0 {
                continue;
            }
            let (property, counts, on) = FILLED;
            let tables = tables(shape);
            let fill = properties(tables).filter(|fill| fill.0 == property).last();
            if fill.is_none_or(|(.., value)| value & (counts | on) != counts) {
                return Some(true);
            }
        }
        rest = &more[end..];
    }
    Some(false)
}
