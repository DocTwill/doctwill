//! Columns by the place of each field in its row.
//!
//! The numbers of a column end at the same edge, and the signs behind some of them hang out of it: a
//! percent sign or a bracket. The sign of a currency stands at the other edge. Where one column ends
//! with such signs and the next one begins with the others, no corridor runs down the page between
//! the two. In a row that fills all columns, the second field still belongs to the second one.
use super::{
    columns::{Column, place},
    grow,
    paint::{Bit, Cell, Piece, Row, cell_text},
};
use doctwill_core::is_currency;
use std::{cmp::Reverse, collections::BTreeMap};

/// How many numbers of fields are tried.
const TRIES: usize = 3;

/// The columns that the rows with the same number of fields have, first those of the number that most
/// rows have. One row with several values makes no table of them.
pub(super) fn columns(rows: &[Row]) -> Vec<Vec<Column>> {
    let mut counts: BTreeMap<usize, Vec<&Row>> = BTreeMap::new();
    for r in rows.iter().filter(|r| r.cells.len() > 2) {
        counts.entry(r.cells.len()).or_default().push(r);
    }
    let valued = |r: &&&Row| grow::figures(r.cells.iter().map(cell_text));
    if counts.values().flatten().filter(valued).nth(1).is_none() {
        return Vec::new();
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by_key(|(fields, rows)| Reverse((rows.len(), *fields)));
    let tried = counts.iter().take(TRIES);
    tried.filter_map(|(_, rows)| of(rows)).collect()
}

/// The columns of rows that fill all of them.
fn of(rows: &[&Row]) -> Option<Vec<Column>> {
    let mut cols: Vec<Column> = Vec::new();
    for r in rows {
        if cols.is_empty() {
            cols.extend(r.cells.iter().map(|c| Column { x0: c.x0, x1: c.x1 }));
        }
        for (col, c) in cols.iter_mut().zip(&r.cells) {
            col.x0 = col.x0.min(c.x0);
            col.x1 = col.x1.max(c.x1);
        }
    }
    // Two that reach into each other end in the middle of what both have.
    for k in 1..cols.len() {
        let (left, right) = (cols[k - 1].x1, cols[k].x0);
        if left > right {
            cols[k - 1].x1 = (left + right) * 0.5;
            cols[k].x0 = cols[k - 1].x1;
        }
    }
    (cols.len() > 1 && cols.iter().all(|c| c.x1 > c.x0)).then_some(cols)
}

/// The rows of values with a field for each column that one of theirs stands over. A dash and the
/// amount of the next column can stand as close to each other as two words.
pub(super) fn divided<'a>(rows: &[Row<'a>], cols: &[Column]) -> Option<Vec<Row<'a>>> {
    let mut any = false;
    let mut out: Vec<Row> = Vec::with_capacity(rows.len());
    for r in rows {
        let over = |c: &Cell| place(c, cols).0 < place(c, cols).1;
        if !r.cells.iter().any(over) || !grow::figures(r.cells.iter().map(cell_text)) {
            out.push(r.clone());
            continue;
        }
        let mut cells: Vec<Cell> = Vec::with_capacity(cols.len());
        for c in &r.cells {
            match parts(c, cols) {
                Some(parts) => {
                    any = true;
                    cells.extend(parts);
                }
                None => cells.push(c.clone()),
            }
        }
        out.push(Row { cells });
    }
    any.then_some(out)
}

/// The fields of one that stands over several columns, if all of them but the first one are values.
fn parts<'a>(c: &Cell<'a>, cols: &[Column]) -> Option<Vec<Cell<'a>>> {
    let [line] = &c.lines[..] else {
        return None;
    };
    let words = line.words()?;
    // The column that most of a word stands in, or the last one that begins before its end.
    let column = |word: &Piece| {
        let within = |k: &Column| word.x1.min(k.x1) - word.x0.max(k.x0);
        let most = (0..cols.len()).max_by(|&a, &b| within(&cols[a]).total_cmp(&within(&cols[b])));
        let before = || cols.iter().rposition(|k| k.x0 < word.x1).unwrap_or(0);
        most.filter(|&k| within(&cols[k]) > 0.)
            .unwrap_or_else(before)
    };
    // The words that begin a field, and the narrowest space before one of them. No other space is
    // wider, as those in a date can be, and no list goes on behind a comma.
    let mut fields: Vec<Vec<Bit>> = Vec::new();
    let (mut last, mut end, mut inner, mut outer) = (0, f32::MAX, 0f32, f32::MAX);
    for (n, word) in words.iter().enumerate() {
        // The sign of a currency stands with the amount behind it.
        let sign = is_currency(word.text().trim());
        let amount = words.get(n + 1).filter(|_| sign).unwrap_or(word);
        let (at, space, word) = (column(amount), word.x0 - end, word.clone());
        end = word.x1;
        match fields.last_mut() {
            Some(_) if at < last => return None,
            Some(bits) if at == last => {
                inner = inner.max(space);
                bits.extend(word.bits);
            }
            _ => {
                if n > 0 {
                    outer = outer.min(space);
                }
                fields.push(word.bits);
            }
        }
        last = at;
    }
    let field = |bits| Cell::of(vec![line.with(bits)]);
    let fields: Vec<Cell> = fields.into_iter().map(field).collect();
    let texts: Vec<String> = fields.iter().map(cell_text).collect();
    let (before, behind) = (texts.split_last()?.1, &texts[1..]);
    let ends = |f: &String| !f.ends_with([',', ';']);
    let valued = |f: &String| grow::value(f) || is_currency(f);
    let apart = outer >= 0.9 * inner && before.iter().all(ends) && behind.iter().all(valued);
    (fields.len() > 1 && apart).then_some(fields)
}
