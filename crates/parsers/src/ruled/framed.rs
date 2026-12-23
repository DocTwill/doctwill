//! Frames around a page, or around a part of it, that look like the grid of a table.
//!
//! A frame has a line below its title and one above its foot, so it has rows and columns like a
//! table. Its large cell tells it apart: the text there stands in columns or in rows of fields of
//! its own, as on a page without lines. As one cell it would lose its paragraphs and its tables, and
//! the lines of its columns would be woven into each other.
use super::paint::Piece;

/// The lines of a text of some length, and the rows of fields. Two or three lines side by side can
/// be a pair of addresses or of signatures, which a cell may hold.
const LINES: usize = 6;
/// The characters of a line of text, on average over a column. Shorter lines are the fields of a
/// table that was painted column by column.
const LONG: usize = 24;
/// The characters of the sign or the number of an item.
const SIGN: usize = 3;
/// The fields around the text: a title, a page number, a date, a note at the foot. A form has more.
const AROUND: usize = 8;

fn length(line: &Piece) -> usize {
    line.bits.iter().map(|b| b.text.chars().count()).sum()
}

/// Whether most characters of a grid stand in one of its cells, and there as on a page. `cells` has
/// the lines of each cell.
pub(super) fn page(cells: &[Vec<Piece>]) -> bool {
    let count = |cell: &Vec<Piece>| cell.iter().map(length).sum::<usize>();
    let counts: Vec<usize> = cells.iter().map(count).collect();
    let all: usize = counts.iter().sum();
    let large = counts.iter().position(|n| *n * 2 > all);
    let filled = counts.iter().filter(|n| **n > 0).count();
    large.filter(|_| filled <= 1 + AROUND).is_some_and(|at| {
        // A long cell of a table has the words of its row beside it, and the lines around a second
        // text keep it apart from the first one.
        let (low, top) = ends(&cells[at]);
        let beside = |l: &Piece| low - 1. <= l.y && l.y <= top + 1.;
        let mut others = cells.iter().enumerate().filter(|(i, _)| *i != at);
        others.all(|(_, cell)| !text(cell) && !cell.iter().any(beside))
            && (in_columns(&cells[at]) || in_rows(&cells[at]))
    })
}

/// Whether lines are a text of some length.
fn text<'a, 'b: 'a>(lines: impl IntoIterator<Item = &'a Piece<'b>>) -> bool {
    let (mut count, mut chars) = (0, 0);
    for line in lines {
        count += 1;
        chars += length(line);
    }
    count >= LINES && chars >= LONG * count
}

/// The height of the lowest line and of the highest one.
fn ends<'a, 'b: 'a>(lines: impl IntoIterator<Item = &'a Piece<'b>>) -> (f32, f32) {
    let both = (f32::MAX, f32::MIN);
    (lines.into_iter()).fold(both, |(low, top), l| (low.min(l.y), top.max(l.y)))
}

/// Whether most rows of a text have several fields.
fn in_rows(lines: &[Piece]) -> bool {
    if lines.len() < 2 * LINES {
        return false;
    }
    let mut lines: Vec<&Piece> = lines.iter().collect();
    lines.sort_by(|a, b| b.y.total_cmp(&a.y));
    let rows = lines.chunk_by(|a, b| a.y - b.y < 0.4 * a.em.max(b.em));
    let (mut all, mut parted) = (0, 0);
    for row in rows {
        all += 1;
        // The sign or the number of an item in front of its text is no field.
        let first = row.iter().min_by(|a, b| a.x0.total_cmp(&b.x0));
        let sign = first.is_some_and(|l| length(l) <= SIGN);
        parted += usize::from(row.len() > 1 + usize::from(sign));
    }
    parted >= LINES && parted * 2 > all
}

/// Whether lines were painted from the top to the bottom more than once, and the second time beside
/// the first.
fn in_columns(lines: &[Piece]) -> bool {
    if lines.len() < 2 * LINES {
        return false;
    }
    let mut lines: Vec<&Piece> = lines.iter().collect();
    lines.sort_by_key(|l| l.painted().0);
    let up = |a: &&Piece, b: &&Piece| b.y - a.y > 2. * a.em.max(b.em);
    let ways: Vec<&[&Piece]> = lines.chunk_by(|a, b| !up(a, b)).collect();
    ways.windows(2).any(|w| beside(w[0], w[1]))
}

/// Whether two texts that each go down the page stand side by side.
fn beside(a: &[&Piece], b: &[&Piece]) -> bool {
    let ends = |way: &[&Piece]| ends(way.iter().copied());
    let ((a_low, a_top), (b_low, b_top)) = (ends(a), ends(b));
    let (low, top) = (a_low.max(b_low), a_top.min(b_top));
    // A title over both columns stands above the second one.
    let sides = |way: &[&Piece]| {
        let lines = || (way.iter().copied()).filter(|l| low - 1. <= l.y && l.y <= top + 1.);
        let left = lines().map(|l| l.x0).fold(f32::MAX, f32::min);
        let right = lines().map(|l| l.x1).fold(f32::MIN, f32::max);
        text(lines()).then_some((left, right))
    };
    let sides = sides(a).zip(sides(b));
    sides.is_some_and(|(a, b)| a.1 < b.0 || b.1 < a.0)
}
