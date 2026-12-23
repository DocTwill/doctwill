//! Several tables in one run of rows.
//!
//! Statements stand close below each other, each with a head and with columns of its own. The names of
//! the next columns then stand between two rows of values, and no columns fit all rows.
use super::{
    columns, grow,
    paint::{Cell, Row, cell_text},
};
use doctwill_core::Shown;
use std::ops::Range;

/// How many rows a head can have from its first names down to the values.
const DEEP: usize = 4;
/// How far a name can stand beside its values, in ems.
const NEAR: f32 = 0.5;

/// The tables in a run of rows, or all of the rows if they share their columns. What stands between
/// two tables is in neither of them.
pub(super) fn tables(rows: &[Row]) -> Vec<Range<usize>> {
    let parts = parts(rows);
    let own = |part: &Range<usize>| columns::count(&rows[part.clone()]);
    let named = |part: &Range<usize>| complete(&rows[part.clone()]);
    let apart = || {
        let shared = columns::shared(rows);
        let Some(all) = shared.then(|| columns::count(rows)).flatten() else {
            return parts.iter().any(|part| own(part).is_some());
        };
        // Each is a table with names over all values, and one of them has no use for all columns.
        let counts: Option<Vec<usize>> = parts.iter().map(own).collect();
        counts.is_some_and(|own| own.iter().any(|&n| n < all)) && parts[1..].iter().all(named)
    };
    match parts.len() > 1 && apart() {
        true => parts,
        false => std::iter::once(0..rows.len()).collect(),
    }
}

/// Whether the head of a table has a name over each value of the first row, or nearly over it. A row in
/// the middle of a table can have new names for some of its columns.
fn complete(rows: &[Row]) -> bool {
    let Some(first) = values(rows) else {
        return false;
    };
    let named = |v: &Cell| {
        let mut names = rows[..first].iter().flat_map(|r| &r.cells);
        let near = NEAR * v.em();
        names.any(|c| v.x0 < c.x1 + near && c.x0 < v.x1 + near)
    };
    rows[first].cells.iter().skip(1).all(named)
}

/// Whether a field names a period: a year, a day, or a few words with a year.
pub(super) fn period(text: &str) -> bool {
    let year = |w: &str| matches!(Shown::of(w), Shown::Year);
    matches!(Shown::of(text), Shown::Year | Shown::Date)
        || text.chars().count() < 25 && text.split(|c: char| !c.is_alphanumeric()).any(year)
}

/// The first row with values, if it is below a head.
pub(super) fn values(rows: &[Row]) -> Option<usize> {
    let filled = |r: &Row| {
        let texts: Vec<String> = r.cells.iter().map(cell_text).collect();
        !texts.iter().all(|f| grow::label(f)) && grow::figures(texts.iter())
    };
    rows.iter().take(DEEP + 1).position(filled)
}

/// The rows from each head to the last values below it, and the rows of words that go on below these.
fn parts(rows: &[Row]) -> Vec<Range<usize>> {
    let texts: Vec<Vec<String>> = (rows.iter())
        .map(|r| r.cells.iter().map(cell_text).collect())
        .collect();
    let named = |n: usize| texts[n].len() > 1 && texts[n].iter().all(|f| grow::label(f));
    let filled = |n: usize| !named(n) && grow::figures(texts[n].iter());
    // The first row of a head that ends the rows down to the last values.
    let head = |n: usize, last: usize| {
        let below = (n + 1..rows.len()).take(DEEP).find(|&n| filled(n))?;
        let (label, values) = rows[below].cells.split_first()?;
        // It has no name for the labels, or years behind it. A row of words inside a table has a
        // label as the rows of values do.
        let behind = |n: usize| rows[n].cells[0].x0 > label.x1;
        // Two names at least stand over values. The title of a group is one.
        let values = values.iter().zip(&texts[below][1..]);
        let values: Vec<_> = values.filter(|(_, f)| grow::value(f)).collect();
        let over = |c: &&Cell| values.iter().any(|(v, _)| v.x0 < c.x1 && c.x0 < v.x1);
        let over = rows[n].cells.iter().filter(over);
        if over.count() < 2 || !behind(n) && !texts[n][1..].iter().all(|f| period(f)) {
            return None;
        }
        // The names of groups of columns stand above, but the title of a table in its middle.
        let (left, right) = (label.x0, values.last()?.0.x1);
        let group = |n: usize| {
            let cells = &rows[n].cells;
            let middle = (cells[0].x0 + cells[0].x1 - left - right) * 0.5;
            behind(n) && (cells.len() > 1 || middle.abs() > rows[n].em())
        };
        let mut top = n;
        while top > last + 1 && group(top - 1) {
            top -= 1;
        }
        Some(top)
    };
    // A row with as many fields as the last values, each below its own, is of the same table.
    let follows = |n: usize, last: usize| {
        let (own, values) = (&rows[n].cells, &rows[last].cells);
        let below = |(c, v): (&Cell, &Cell)| v.x0 < c.x1 && c.x0 < v.x1;
        own.len() == values.len() && own.iter().zip(values).all(below)
    };
    let mut out = Vec::new();
    let (mut from, mut last, mut count) = (0, 0, 0);
    for n in 0..rows.len() {
        if filled(n) {
            (last, count) = (n, count + 1);
        } else if count > 1
            && named(n)
            && let Some(top) = head(n, last)
        {
            let end = (last + 1..top).find(|&n| !follows(n, last));
            out.push(from..end.unwrap_or(top));
            (from, count) = (top, 0);
        }
    }
    out.push(from..rows.len());
    out
}
