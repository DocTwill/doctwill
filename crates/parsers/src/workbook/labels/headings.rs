//! Which parts of the grid support a column heading for a formula.
//! A layout block can split at a row of text or span a gap. Neither
//! choice alone establishes a new header or the continuation of one.
use super::{AROUND, Book, Cell, Kind, Line, Table, cell_at, subtotal};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy)]
pub(super) enum Source {
    Own,
    Previous(u32),
    Unknown,
}

pub(super) struct Headings {
    pub end: usize,
    pub continues: bool,
    pub source: Source,
}

fn amount(c: &Cell) -> bool {
    matches!(c.kind, Kind::Number | Kind::Date | Kind::Error | Kind::Flag)
}

/// A line of text surrounded by data may only be a record with missing
/// measurements. Only words in the columns of those measurements count.
pub(super) fn source(book: &Book, table: &Table<'_>, at: usize) -> Source {
    let sheet = table.sheet;
    let line = &table.lines[at];
    if line.cells.len() < 2 || !line.cells.iter().all(|c| c.kind == Kind::Text) {
        return Source::Own;
    }
    let left = table.columns[0];
    let right = *table.columns.last().unwrap();
    let Some(last) = line.row.checked_sub(1) else {
        return Source::Own;
    };
    let above = sheet.cells.partition_point(|c| c.row < line.row);
    // An independent table to one side can keep a gap busy.
    let prior = sheet.cells[..above]
        .iter()
        .rev()
        .take(AROUND * AROUND)
        .find(|c| (left..=right).contains(&c.column));
    let Some(prior) = prior else {
        return Source::Own;
    };
    let previous = Line {
        row: prior.row,
        at: line.at,
        cells: sheet.row(prior.row, left, right),
    };
    // A multi-line header can begin with a repeated qualifier. Its
    // following line gives the individual fields above the amounts.
    if table.header.contains(&at) && at + 1 < table.header.end {
        let next = &table.lines[at + 1];
        let distinct: HashSet<_> = next
            .cells
            .iter()
            .filter(|c| c.kind == Kind::Text)
            .map(|c| sheet.shown(c).trim())
            .take(AROUND)
            .collect();
        if distinct.len() > 1 && prior.row != last {
            return Source::Own;
        }
    }
    let words = line
        .cells
        .iter()
        .filter(|c| cell_at(&previous, c.column).is_some_and(amount));
    let mut first = None;
    let mut count = 0;
    let mut different = false;
    let mut styled = true;
    for c in words {
        count += 1;
        let text = sheet.shown(c).trim();
        if let Some(first) = first {
            different |= text != first;
        } else {
            first = Some(text)
        }
        let look = book.look(c);
        styled &= look.bold || look.fill.is_some();
    }
    if first.is_none() {
        return Source::Own;
    }
    // A newly introduced field with its own numbers changes the
    // schema. It cannot be a missing measurement in the original field.
    if styled
        && count == 1
        && line.cells.iter().take(AROUND).any(|c| {
            !cell_at(&previous, c.column).is_some_and(amount)
                && table.lines[at + 1..]
                    .iter()
                    .take(AROUND)
                    .filter_map(|l| cell_at(l, c.column))
                    .next()
                    .is_some_and(amount)
        })
    {
        return Source::Own;
    }
    if prior.row == last
        && !different
        && previous
            .cells
            .iter()
            .take(AROUND)
            .any(|c| subtotal(sheet, c))
    {
        return Source::Unknown;
    }
    match (prior.row == last, different) {
        (true, false) => Source::Previous(last),
        (true, true) if !styled => Source::Unknown,
        (false, false) if count > 1 => Source::Unknown,
        _ => Source::Own,
    }
}

/// Numerical columns and record keys established before a break.
#[derive(Default)]
struct Records {
    rows: usize,
    numbers: HashMap<u32, usize>,
    words: HashSet<u32>,
    keys: HashMap<u32, usize>,
}

impl Records {
    fn push(&mut self, line: &Line<'_>) {
        let mut any = false;
        let mut first = None;
        for c in line.cells {
            if amount(c) {
                *self.numbers.entry(c.column).or_default() += 1;
                any = true;
            } else if c.kind == Kind::Text {
                self.words.insert(c.column);
                first.get_or_insert(c.column);
            }
        }
        if any {
            self.rows += 1;
            if let Some(first) = first {
                *self.keys.entry(first).or_default() += 1;
            }
        }
    }

    fn key(&self) -> Option<u32> {
        self.keys
            .iter()
            .filter(|&(_, &n)| 2 * n >= self.rows)
            .max_by_key(|&(&col, &n)| (n, std::cmp::Reverse(col)))
            .map(|(&col, _)| col)
    }

    fn moved(&self, line: &Line<'_>) -> bool {
        let Some(key) = self.key() else { return false };
        cell_at(line, key).is_some_and(amount)
            && line.cells.iter().any(|c| {
                c.kind == Kind::Text
                    && self
                        .numbers
                        .get(&c.column)
                        .is_some_and(|n| 2 * n >= self.rows)
            })
    }

    fn continues(&self, lines: &[Line<'_>]) -> bool {
        if self.rows == 0 {
            return true;
        }
        let key = self.key();
        let numeric: Vec<_> = self
            .numbers
            .iter()
            .filter(|&(_, &n)| 2 * n >= self.rows)
            .map(|(&col, _)| col)
            .collect();
        if numeric.is_empty() {
            return false;
        }
        let mut last = None;
        for line in lines.iter().take(2 * AROUND) {
            if last.is_some_and(|row| line.row > row + 1) {
                break;
            }
            last = Some(line.row);
            // An intervening line of column names starts a different list.
            if !line.cells.iter().any(amount)
                && numeric
                    .iter()
                    .any(|&col| cell_at(line, col).is_some_and(|c| c.kind == Kind::Text))
            {
                return false;
            }
            if key.is_none_or(|col| cell_at(line, col).is_some_and(|c| c.kind == Kind::Text))
                && numeric
                    .iter()
                    .all(|&col| cell_at(line, col).is_some_and(amount))
            {
                // Even if the same amounts continue, a former text field
                // now holding a number changes the layout of the record.
                return !line.cells.iter().any(|c| {
                    amount(c)
                        && !self.numbers.contains_key(&c.column)
                        && self.words.contains(&c.column)
                });
            }
        }
        false
    }
}

impl Headings {
    pub(super) fn new(book: &Book, table: &Table<'_>) -> Self {
        let lines = &table.lines;
        let mut result = Self {
            source: Source::Own,
            end: lines.len(),
            continues: false,
        };
        if table.header.is_empty() {
            return result;
        }
        result.source = source(book, table, table.header.start);
        let mut records = Records::default();
        // Matching widths are necessary but two unrelated plain lists
        // can have the same width. Require a shared heading, repeated
        // units or section titles as separate evidence of a report.
        let units = repeated_units(table);
        let sections = lines[table.body..]
            .iter()
            .filter(
                |l| matches!(l.cells, [c] if c.kind == Kind::Text && c.column == table.columns[0]),
            )
            .take(2)
            .count()
            == 2;
        let report = table.header.len() > 1
            || units
            || table.merges.iter().any(|a| a.end.1 > a.start.1)
            || sections;
        let mut section_titles = HashSet::new();
        let mut current = table.body;
        let mut previous_total = false;
        for i in table.body..lines.len() {
            let line = &lines[i];
            let gap = i > table.body && line.row > lines[i - 1].row + 1;
            if gap && records.rows > 0 {
                // A subtotal alone cannot decide this. A report can
                // continue with the same fields after each subtotal.
                if !report || !records.continues(&lines[i..]) {
                    result.end = i;
                    break;
                }
                result.continues = true;
                previous_total = false;
                current = i;
            }
            if records.rows > 0 && records.moved(line) {
                result.end = i;
                break;
            }
            if records.rows > 0 && line.cells.iter().all(|c| c.kind == Kind::Text) {
                if let [title] = line.cells
                    && gap
                    && title.style != 0
                    && !units
                    && !section_titles.contains(&title.column)
                {
                    result.end = i;
                    break;
                }
                let names = line
                    .cells
                    .iter()
                    .any(|c| records.numbers.contains_key(&c.column));
                if names && (gap || !matches!(source(book, table, i), Source::Previous(_))) {
                    result.end = i;
                    break;
                }
            }
            // A label alone can open a section under the same columns.
            // A lone styled title in a simple list and a sum finishing
            // that list have no such evidence on their own.
            if i > current && !result.continues && table.header.len() == 1 && !units {
                let prev = &lines[i - 1];
                let title = matches!(prev.cells, [cell] if cell.kind == Kind::Text
                    && cell.column == table.columns[0] && cell.style != 0);
                // Before any records, a styled title followed by one cell
                // can be a form. A text result there looks like a second
                // section title, and merges can belong to a later table.
                let form = records.rows == 0 && title && line.cells.len() == 1;
                let simple = !sections && table.merges.is_empty();
                if form || (simple && records.rows > 0 && (previous_total || title)) {
                    result.end = i;
                    break;
                }
            }
            if let [title] = line.cells
                && title.kind == Kind::Text
            {
                section_titles.insert(title.column);
            }
            if records.rows < 2 * AROUND {
                records.push(line)
            }
            previous_total = !table.sheet.formulas.is_empty()
                && line.cells.iter().any(|c| subtotal(table.sheet, c));
        }
        result
    }
}

fn repeated_units(table: &Table<'_>) -> bool {
    let mut names = table
        .names
        .iter()
        .skip(table.labels)
        .filter(|n| !n.is_empty());
    matches!((names.next(),names.next()),(Some(one),Some(two)) if one==two && names.all(|n|n==one))
}
