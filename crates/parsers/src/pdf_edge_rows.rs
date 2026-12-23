//! Running lines that are read as rows of a table.
//!
//! A foot in three columns, "Address | Phone | Web", comes out as a small table
//! of every page, and a head right above a table as its first rows. The lines
//! are known by their place on many pages. A row at the edge of a table leaves
//! with them if it says nothing else.
//!
//! The names of the columns stand in the same place on every page as well, if
//! the table fills these pages. They stay.
use super::{Desk, Furniture, Line, Shown, squeeze};
use crate::{
    pdf::{cells, rule},
    ruled::Region,
};
use doctwill_core::Merge;
use doctwill_pdf::geometry::Rect;
use std::collections::HashMap;

/// Rows of a table that are looked at from its edge.
const MAX_ROWS: usize = 64;

/// How many letters more one text has than another.
#[derive(Default)]
struct Balance {
    letters: HashMap<char, isize>,
    uneven: usize,
    size: isize,
}

impl Balance {
    fn add(&mut self, key: &str, by: isize) {
        for c in key.chars() {
            let n = self.letters.entry(c).or_default();
            self.uneven -= usize::from(*n != 0);
            *n += by;
            self.uneven += usize::from(*n != 0);
            self.size += by;
        }
    }
}

/// Row `n` can hold the names of the columns if each column has one, be it that
/// of a cell over several. That of the labels, the first, often has none. One
/// cell over all of them is a title.
fn names(rows: &[Vec<String>], merges: &[Merge], n: usize) -> bool {
    let said = |cell: Option<&String>| cell.is_some_and(|cell| !cell.trim().is_empty());
    let mut named: Vec<bool> = rows[n].iter().map(|cell| said(Some(cell))).collect();
    let mut texts = named.iter().filter(|named| **named).count();
    let over = |merge: &&Merge| merge.row <= n + 1 && merge.row + merge.rowspan > n + 1;
    for merge in merges.iter().filter(over) {
        let (row, column) = (merge.row.max(1) - 1, merge.column.max(1) - 1);
        if said(rows[row].get(column)) {
            texts += usize::from(row < n);
            let columns = named.iter_mut().skip(column).take(merge.colspan);
            columns.for_each(|named| *named = true);
        }
    }
    named.len() > 1 && named[1..].iter().all(|named| *named) && !(named[0] && texts == 1)
}

/// A cell that reaches from one of the first `rows` into a row below them.
fn torn(merges: &[Merge], rows: usize) -> bool {
    let mut merges = merges.iter();
    merges.any(|merge| merge.row <= rows && merge.row + merge.rowspan > rows + 1)
}

/// Whether a line stands in this box, or beside a part of it: the box of a table
/// ends with its cells, and what is known of one in Markdown is its first cell.
fn touches(area: &Rect, line: &Rect) -> bool {
    let shared = |a: (f32, f32), b: (f32, f32)| (a.0 + a.1).min(b.0 + b.1) - a.0.max(b.0);
    let high = shared((area.y, area.height), (line.y, line.height));
    let wide = shared((area.x, area.width), (line.x, line.width));
    wide > 0. && high >= 0.5 * area.height.min(line.height)
}

impl Furniture {
    /// How many of these rows, the first of which stands at the edge of the
    /// page, are running lines and can leave, and which lines they hold whole.
    fn running<'r>(
        &self,
        rows: impl ExactSizeIterator<Item = &'r Vec<String>>,
        at: Option<&Rect>,
        header: bool,
        can: impl Fn(usize) -> bool,
        names: impl Fn(usize) -> bool,
    ) -> (usize, Vec<usize>) {
        let own = |line: &Line| line.header == header && !line.used && !line.part;
        let mut lines: Vec<usize> = (0..self.lines.len())
            .filter(|&i| own(&self.lines[i]))
            .collect();
        let y = |i: usize| self.lines[i].rect.y * if header { -1. } else { 1. };
        lines.sort_by(|&a, &b| y(a).total_cmp(&y(b)));
        let there = |&i: &usize| at.is_none_or(|at| touches(at, &self.lines[i].rect));
        let outer = lines.iter().position(there).unwrap_or(lines.len());
        lines.drain(..outer);
        // A line can stand in a table with some of its parts and beside it
        // with the others.
        let mut parts: HashMap<String, usize> = HashMap::new();
        for (n, &i) in lines.iter().enumerate().filter(|(_, i)| there(i)) {
            for part in &self.lines[i].parts {
                parts.entry(squeeze(part)).or_insert(n);
            }
        }
        // The rows and the lines from `from` to `next` do not say the same yet.
        let (mut balance, mut from, mut next) = (Balance::default(), 0, 0);
        let (mut whole, mut held) = (Vec::new(), false);
        let (mut best, all) = ((0, 0), rows.len());
        for (n, row) in rows.take(MAX_ROWS).enumerate() {
            let even = balance.uneven == 0;
            let keys = row.iter().map(|cell| Shown::of(cell).key());
            let keys: Vec<String> = keys.filter(|key| !key.is_empty()).collect();
            keys.iter().for_each(|key| balance.add(key, 1));
            while balance.size > 0 && next < lines.len() {
                balance.add(&self.lines[lines[next]].key, -1);
                next += 1;
            }
            let mut told = next > from && balance.uneven == 0;
            let mut sure = lines[from..next].iter().any(|&i| self.lines[i].sure);
            let later = |last: usize, key: &String| Some(last.max(*parts.get(key)?));
            if told {
                whole.extend_from_slice(&lines[from..next]);
            } else if even
                && keys.len() > 1
                && let Some(last) = keys.iter().try_fold(0, later)
            {
                told = true;
                sure = keys.iter().all(|key| self.lines[lines[parts[key]]].sure);
                (balance, next) = (Balance::default(), from.max(last + 1));
            }
            if balance.size > 0 {
                break;
            }
            if told {
                from = next;
            }
            // What stands above a page number is no name of a column.
            held = !sure && (held || names(n));
            let blank = n > 0 && best.0 == n && row.iter().all(|cell| cell.trim().is_empty());
            if (told || blank) && (n + 1 == all || !held && can(n + 1)) {
                best = (n + 1, whole.len());
            }
        }
        whole.truncate(best.1);
        (best.0, whole)
    }

    /// Whether a running line stands in this box.
    fn crossed(&self, at: &Rect) -> bool {
        let mut lines = self.lines.iter();
        lines.any(|line| !line.used && touches(at, &line.rect))
    }

    /// Take the running lines out of the rows of a table that stands at `at`.
    /// Gives the number of rows that leave at its start and at its end.
    fn edges(&mut self, rows: &[Vec<String>], merges: &[Merge], at: &Rect) -> (usize, usize) {
        let whole = |n| !torn(merges, n);
        let named = |n| names(rows, merges, n);
        let (first, head) = self.running(rows.iter(), Some(at), true, whole, named);
        let left = || rows[first..].iter().rev();
        let foot = |at| self.running(left(), at, false, |n| whole(rows.len() - n), |_| false);
        let (mut last, mut foot_lines) = foot(Some(at));
        // The head and the foot of a page alone can be a table, too.
        if first > 0 && last == 0 {
            (last, foot_lines) = foot(None);
            if first + last < rows.len() {
                (last, foot_lines) = (0, Vec::new());
            }
        }
        for i in head.into_iter().chain(foot_lines) {
            self.lines[i].used = true;
        }
        for row in &rows[..first] {
            self.keep(true, &row.join(" "));
        }
        for row in &rows[rows.len() - last..] {
            self.keep(false, &row.join(" "));
        }
        (first, last)
    }

    /// The same for a table in Markdown, whose second line is a rule.
    pub(super) fn take_table(&mut self, text: &str, at: &Rect) -> Option<String> {
        let text = text.trim();
        if text.starts_with('<') || !self.crossed(at) {
            return None;
        }
        let mut lines: Vec<&str> = text.lines().collect();
        let ruled = lines.get(1).is_some_and(|line| rule(line));
        let rule = ruled.then(|| lines.remove(1));
        let rows: Vec<Vec<String>> = lines.iter().map(|line| cells(line)).collect();
        let (first, last) = self.edges(&rows, &[], at);
        if first + last == 0 {
            return None;
        }
        let mut stay = lines[first..lines.len() - last].to_vec();
        if stay.is_empty() {
            return Some(String::new());
        }
        if let Some(rule) = rule {
            stay.insert(1, rule);
        }
        Some(stay.join("\n"))
    }
}

impl Desk {
    /// Take the running lines out of the rows of a table. Tells whether it has
    /// a row left.
    pub fn take_rows(&mut self, table: &mut Region) -> bool {
        if !self.page.crossed(&table.bbox) {
            return true;
        }
        let (first, last) = self.page.edges(&table.fields, &table.merges, &table.bbox);
        let stay = first..table.fields.len() - last;
        table.fields.truncate(stay.end);
        table.fields.drain(..first);
        table
            .merges
            .retain(|merge| merge.row > first && merge.row <= stay.end);
        for merge in &mut table.merges {
            merge.row -= first;
        }
        !table.fields.is_empty()
    }
}
