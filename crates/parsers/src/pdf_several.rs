//! Several tables in one run of rows.
//!
//! Statements stand close below each other, each with a head of its own. The names of the next columns
//! then stand between two rows of values.
use super::{
    columns, grow,
    paint::{Bit, Cell, Row, cell_text},
};
use doctwill_core::Shown;
use std::ops::Range;

/// How many rows a head can have from its first names down to the values.
const DEEP: usize = 4;
/// How far a name can stand beside its values, in ems.
const NEAR: f32 = 0.5;

/// The tables in a run of rows, or all of the rows if they are one. What stands between two tables is
/// in neither of them.
pub(super) fn tables(rows: &[Row]) -> Vec<Range<usize>> {
    let whole = std::iter::once(0..rows.len()).collect();
    let parts = parts(rows);
    if parts.len() < 2 {
        return whole;
    }
    let count = |part: &Range<usize>| columns::count(&rows[part.clone()]);
    let named = |part: &Range<usize>| complete(&rows[part.clone()]);
    // Rows that go on in the columns of a part behind a line between them belong to it, if it is a table
    // with them. Its first names can stand over no column.
    let longer = |(part, end): (Range<usize>, usize)| {
        let names = values(&rows[part.clone()]).is_some_and(|first| first > 0);
        let table = |from: usize| end > part.end && count(&(from..end)).is_some();
        let more = table(part.start) || names && table(part.start + 1);
        part.start..if more { end } else { part.end }
    };
    let mut parts: Vec<Range<usize>> = parts.into_iter().map(longer).collect();
    let mut counts: Vec<Option<usize>> = parts.iter().map(count).collect();
    // Names of groups that do not stand over their columns are not in the table.
    for (part, own) in parts.iter_mut().zip(&mut counts).skip(1) {
        let below = part.start + 1..part.end;
        if own.is_none() && named(&below) {
            *own = count(&below);
            if own.is_some() {
                *part = below;
            }
        }
    }
    let apart = match columns::count(rows).filter(|_| columns::shared(rows)) {
        // Each is a table with names over all values. If all have the same columns, the names of groups of
        // columns that only the first has are for the others as well.
        Some(all) => {
            let levels: Vec<usize> = parts.iter().map(|p| levels(&rows[p.clone()])).collect();
            counts.iter().all(Option::is_some)
                && parts[1..].iter().all(named)
                && (counts.iter().flatten().any(|&n| n < all)
                    || levels.iter().all(|&n| n >= levels[0]))
        }
        None => counts.iter().any(Option::is_some),
    };
    if apart { parts } else { whole }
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

/// How many rows of a head have several fields.
fn levels(rows: &[Row]) -> usize {
    let head = &rows[..values(rows).unwrap_or(0)];
    head.iter().filter(|r| r.cells.len() > 1).count()
}

/// Whether a field names a period: a year, a day, or a few words with a year.
pub(super) fn period(text: &str) -> bool {
    let year = |w: &str| matches!(Shown::of(w), Shown::Year);
    matches!(Shown::of(text), Shown::Year | Shown::Date)
        || text.chars().count() < 25 && text.split(|c: char| !c.is_alphanumeric()).any(year)
}

/// Whether some fields can be names of columns with one year after the other, each name as often as the
/// others. The years in a row of values, as those in which some debts end, seldom follow each other.
pub(crate) fn years<'a>(names: impl Iterator<Item = &'a str>) -> bool {
    let year = |w: &str| {
        w.parse::<u16>()
            .ok()
            .filter(|_| Shown::of(w) == Shown::Year)
    };
    let of = |name: &str| {
        let words = name.split(|c: char| !c.is_alphanumeric());
        period(name).then(|| words.filter_map(year).next_back().unwrap_or(0))
    };
    let mut names: Vec<&str> = names.collect();
    let count = names.len();
    names.sort_unstable();
    names.dedup();
    let Some(mut years) = names
        .iter()
        .map(|name| of(name))
        .collect::<Option<Vec<u16>>>()
    else {
        return false;
    };
    years.sort_unstable();
    years.dedup();
    names.len() > 1
        && count.is_multiple_of(names.len())
        && years.windows(2).all(|y| y[0] + 1 == y[1])
}

/// The first row with values, if it is below a head.
pub(super) fn values(rows: &[Row]) -> Option<usize> {
    let filled = |r: &Row| {
        let texts: Vec<String> = r.cells.iter().map(cell_text).collect();
        !texts.iter().all(|f| grow::label(f)) && grow::figures(texts.iter())
    };
    rows.iter().take(DEEP + 1).position(filled)
}

/// Whether a row is written in bold letters.
fn bold(row: &Row) -> bool {
    let bold = |b: &Bit| b.text.trim().is_empty() || b.span.font_weight.is_bold();
    let mut lines = row.cells.iter().flat_map(|c| &c.lines);
    lines.all(|line| line.bits.iter().all(bold))
}

/// The rows from each head to the last values below it, and the rows of words that go on below these. With
/// each of them, where the last row with figures ends that stands in its columns above the next head.
fn parts(rows: &[Row]) -> Vec<(Range<usize>, usize)> {
    let texts: Vec<Vec<String>> = (rows.iter())
        .map(|r| r.cells.iter().map(cell_text).collect())
        .collect();
    let named = |n: usize| texts[n].len() > 1 && texts[n].iter().all(|f| grow::label(f));
    let filled = |n: usize| !named(n) && grow::figures(texts[n].iter());
    let bold: Vec<bool> = rows.iter().map(bold).collect();
    // The first row of a head that ends the rows from `from` down to the last values.
    let head = |n: usize, from: usize, last: usize| {
        let below = (n + 1..rows.len()).take(DEEP).find(|&n| filled(n))?;
        let (label, values) = rows[below].cells.split_first()?;
        // It has no name for the labels, or it has years behind it, the names of the head above or bold ones
        // as that has. A row of words inside a table has a label as the rows of values do.
        let behind = |n: usize| rows[n].cells[0].x0 > label.x1;
        let names = |n: usize| texts[n].iter().skip(1);
        let dated =
            |n: usize| years(texts[n].iter().map(|f| &**f)) || years(names(n).map(|f| &**f));
        let marked = bold[from] && bold[n] && !bold[last] && !bold[below];
        let again = || marked || names(from).eq(names(n));
        if !(behind(n) || dated(n) || again()) {
            return None;
        }
        // Two names at least stand over values. The title of a group is one.
        let values = values.iter().zip(&texts[below][1..]);
        let values: Vec<_> = values.filter(|(_, f)| grow::value(f)).collect();
        let over = |c: &&Cell| values.iter().any(|(v, _)| v.x0 < c.x1 && c.x0 < v.x1);
        let over = rows[n].cells.iter().filter(over);
        if over.count() < 2 {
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
    // A row with as many fields as the last values, each below its own, is of the same table. So is a
    // second line behind the labels, if a row above has one there too. A title can stand anywhere.
    let follows = |n: usize, from: usize, last: usize| {
        let (own, values) = (&rows[n].cells, &rows[last].cells);
        let below = |(c, v): (&Cell, &Cell)| v.x0 < c.x1 && c.x0 < v.x1;
        let same = |(c, o): (&Cell, &Cell)| (c.x0 - o.x0).abs() < NEAR * c.em();
        let line = |r: &Row| r.cells.len() == own.len() && own.iter().zip(&r.cells).all(same);
        let second = n == last + 1 && own.len() < values.len() && own[0].x0 > values[0].x1;
        own.len() == values.len() && own.iter().zip(values).all(below)
            || second && rows[from..last].iter().any(line)
    };
    let figures = |n: usize| {
        let figure = |f: &String| f.contains(char::is_numeric) || !f.contains(char::is_alphabetic);
        texts[n].len() > 1 && texts[n].iter().skip(1).all(figure)
    };
    let mut out = Vec::new();
    let (mut from, mut last, mut count) = (0, 0, 0);
    for n in 0..rows.len() {
        if filled(n) {
            (last, count) = (n, count + 1);
        } else if count > 1
            && named(n)
            && let Some(top) = head(n, from, last)
        {
            let end = (last + 1..top).find(|&n| !follows(n, from, last));
            let end = end.unwrap_or(top);
            let more = (end..top).rfind(|&n| figures(n) && follows(n, from, last));
            out.push((from..end, more.map_or(end, |n| n + 1)));
            (from, count) = (top, 0);
        }
    }
    out.push((from..rows.len(), rows.len()));
    out
}

/// Distinguish a dialogue from a glossary using repeated short
/// speaker labels, complete sentences and a question or exclamation.
pub(super) fn speech(rows: &[Vec<String>]) -> bool {
    if rows.len() < 4 || rows.iter().any(|r| r.len() != 2) {
        return false;
    }
    let mut speakers = std::collections::HashSet::new();
    let mut turns = 0;
    let mut last = "";
    let mut dialogue = false;
    for row in rows {
        let name = row[0].trim_end_matches(':');
        let speech = row[1].trim_end_matches(['"', '”', '’']);
        if name.is_empty()
            || name.chars().count() > 32
            || !name.contains(char::is_uppercase)
            || name.contains(char::is_lowercase)
            || name.contains(char::is_numeric)
            || !speech.ends_with(['.', '!', '?'])
            || speech.split_whitespace().count() < 4
        {
            return false;
        }
        speakers.insert(name);
        dialogue |= speech.ends_with(['!', '?']);
        turns += usize::from(name != last);
        last = name;
    }
    dialogue
        && speakers.len() >= 2
        && speakers.len() * 2 <= rows.len()
        && turns * 4 >= 3 * rows.len()
}
