//! Some producers paint one table row at a time, including wrapped values.
//! A page column detector can then split a true row across distant paragraphs.
//! Only trust paint order when several successive rows agree geometrically.
use super::columns::{Gaps, parted};
use super::compose::{Links, bullet, displayed, ends_sentence};
use super::{clean_key, contents, grow, links, paint, pdf_evidence, pdf_numbers, titled};
use doctwill_core::is_currency;
use doctwill_pdf::{
    layout::{TextSpan, had_room, line_runs_on},
    pipeline::converters::{entry, listed},
};
use std::collections::{HashMap, HashSet};
use std::{
    borrow::Cow,
    cell::{LazyCell, OnceCell},
    cmp::Reverse,
    ops::Range,
};

#[derive(Clone)]
struct Cell<'a> {
    start: f32,
    end: f32,
    /// Where its letters begin and end, without the blanks around them.
    ink: (f32, f32),
    /// Its runs, each with whether it goes on the last word. None if it has several lines.
    runs: Vec<(&'a TextSpan, bool)>,
    text: String,
    /// Its words with the addresses to which they lead, each word for itself.
    linked: Option<String>,
}

#[derive(Clone)]
struct Line<'a> {
    axis: i8,
    y: f32,
    em: f32,
    cells: Vec<Cell<'a>>,
    /// The cell painted last.
    at: usize,
    digits: bool,
    /// Whether it ends an entry of a table of contents.
    entry: bool,
    /// The lines of its only cell, if that has several.
    folded: Vec<String>,
}

impl contents::Printed for Line<'_> {
    fn place(&self) -> contents::Place {
        let (first, last) = (&self.cells[0], &self.cells[self.cells.len() - 1]);
        let bold = |(run, _): &(&TextSpan, bool)| run.font_weight.is_bold();
        contents::Place {
            x0: first.start,
            x1: last.end,
            y: self.y,
            em: self.em,
            bold: first.runs.first().is_some_and(bold),
            entry: self.entry,
        }
    }
}

impl Cell<'_> {
    fn shown(&self) -> &str {
        self.linked.as_deref().unwrap_or(&self.text)
    }

    /// Where each of its words begins and ends.
    fn inks(&self) -> Option<Vec<(f32, f32)>> {
        let mut inks: Vec<(f32, f32)> = vec![];
        for &(run, joined) in &self.runs {
            let mut words = paint::words(run)?.into_iter();
            if joined && let (Some(last), Some(next)) = (inks.last_mut(), words.next()) {
                last.1 = last.1.max(next.1);
            }
            inks.extend(words);
        }
        (self.text.split_whitespace().count() == inks.len()).then_some(inks)
    }

    /// Its texts with the columns that they stand over, if it holds values of several columns.
    fn divided(&self, columns: &[(f32, f32)], least: f32) -> Option<Row<'_>> {
        let inks = self.inks()?;
        let words: Vec<&str> = self.shown().split_whitespace().collect();
        let only = |ink: &(f32, f32)| {
            let mut under = (0..columns.len()).filter(|&k| overlap(columns[k], *ink) > least);
            under.next().filter(|_| under.next().is_none())
        };
        let places: Vec<_> = words.iter().copied().zip(inks.iter().map(only)).collect();
        let text = |(at, part): (usize, Range<usize>)| (at, Cow::Owned(words[part].join(" ")));
        Some(parted(&places)?.into_iter().map(text).collect())
    }
}

impl Line<'_> {
    /// The cell which a run of size `em` goes on, or the place of a new one.
    ///
    /// A row may be painted in two passes, its values first and then the name
    /// before them. The second pass is the same row if its places are free:
    /// blanks before or behind a value take none.
    fn place(&self, start: f32, ink: (f32, f32), em: f32) -> Option<(usize, bool)> {
        let last = &self.cells[self.at];
        let next = self.cells.get(self.at + 1);
        if ink.0 >= last.ink.0 - 0.25 * em && next.is_none_or(|next| ink.1 <= next.ink.0) {
            let new = start - last.end >= em * 0.5;
            return Some((self.at + usize::from(new), new));
        }
        let k = self.cells.partition_point(|c| c.ink.0 < ink.0);
        let after = self.cells.get(k).is_none_or(|next| ink.1 <= next.ink.0);
        (after && (k == 0 || self.cells[k - 1].ink.1 <= ink.0)).then_some((k, true))
    }

    /// Puts the sign of a currency into the cell of the amount behind it.
    fn sign_amounts(&mut self) {
        let sign = |cell: &Cell| cell.text.len() < 8 && is_currency(&cell.text);
        for k in (1..self.cells.len()).rev() {
            let amount = &self.cells[k];
            if !sign(&self.cells[k - 1])
                || sign(amount)
                || amount.text.contains(char::is_alphabetic)
            {
                continue;
            }
            let amount = self.cells.remove(k);
            let cell = &mut self.cells[k - 1];
            cell.end = amount.end;
            cell.ink.1 = amount.ink.1;
            cell.runs.extend(amount.runs);
            cell.text.push(' ');
            cell.text.push_str(&amount.text);
        }
    }

    fn counted(&self) -> bool {
        self.digits
            && (3..=48).contains(&self.cells.len())
            && self.cells.last().unwrap().end - self.cells[0].start > 10. * self.em
    }

    fn matches(&self, next: &Self) -> bool {
        (0.58..=5.0).contains(&((self.y - next.y) / self.em)) && self.aligned(next)
    }

    /// Whether two rows have three columns in common.
    fn aligned(&self, next: &Self) -> bool {
        if self.axis != next.axis || !(0.75..1.35).contains(&(self.em / next.em)) {
            return false;
        }
        let tol = self.em.min(next.em) * 0.73;
        // Require distinct columns. Different columns may be justified on
        // their left, right or centre axes.
        let mut from = 0;
        let mut n = 0;
        for a in &self.cells {
            if let Some(i) = next.cells[from..].iter().position(|b| {
                (a.start - b.start).abs() < tol
                    || (a.end - b.end).abs() < tol
                    || ((a.start + a.end) - (b.start + b.end)).abs() < 2. * tol
            }) {
                n += 1;
                if n >= 3 {
                    return true;
                }
                from += i + 1;
            }
        }
        false
    }

    fn string(&self, divider: &str) -> String {
        let cells: Vec<_> = self.cells.iter().map(|cell| cell.text.as_str()).collect();
        cells.join(divider)
    }

    /// Its text with the addresses to which its words lead.
    fn shown(&self, divider: &str) -> String {
        let cells: Vec<_> = self.cells.iter().map(Cell::shown).collect();
        cells.join(divider)
    }

    /// Looks for the addresses to which its words lead: those of the areas over them, and those
    /// that are themselves among the `known` ones of the view.
    fn link(&mut self, links: &Links, known: &HashSet<&str>) {
        let sign = |c: char| !c.is_alphanumeric() && c != '/';
        let y = self.y + 0.3 * self.em;
        for cell in &mut self.cells {
            let near = links.near(cell.ink.0, cell.ink.1, y);
            let inks = (!near.is_empty()).then(|| cell.inks()).flatten();
            let mut found = false;
            let linked = cell.text.split_whitespace().enumerate().map(|(n, word)| {
                let bare = word.trim_matches(sign);
                let from = word.len() - word.trim_start_matches(sign).len();
                let ink = inks.as_ref().map(|inks| inks[n]);
                let over = ink.and_then(|ink| {
                    let middle = (ink.0 + ink.1) / 2.;
                    near.iter()
                        .find(|(area, _)| area.x <= middle && middle <= area.x + area.width)
                });
                let (from, to, address) = if let (Some((area, at)), Some(ink)) = (over, ink) {
                    // The signs around an address can stand outside of its area.
                    let from = if ink.0 < area.x - 1. { from } else { 0 };
                    let to = if ink.1 > area.x + area.width + 1. {
                        word.trim_end_matches(sign).len()
                    } else {
                        word.len()
                    };
                    (from, to, links.address(*at))
                } else if let Some(address) = known.get(bare) {
                    (from, from + bare.len(), *address)
                } else if let Some(address) = known.get(format!("mailto:{bare}").as_str()) {
                    (from, from + bare.len(), *address)
                } else {
                    return word.to_owned();
                };
                if from >= to {
                    return word.to_owned();
                }
                found = true;
                format!(
                    "{}[{}]({address}){}",
                    &word[..from],
                    &word[from..to],
                    &word[to..]
                )
            });
            let linked = linked.collect::<Vec<_>>().join(" ");
            cell.linked = found.then_some(linked);
        }
    }
}

/// Where the letters of a run which starts at `x` begin and end.
fn ink(s: &TextSpan, x: f32) -> (f32, f32) {
    let blank = |c: &char| c.is_whitespace();
    let n = s.text.chars().count();
    let (first, last) = (
        s.text.chars().take_while(blank).count(),
        n - s.text.chars().rev().take_while(blank).count(),
    );
    let width = |from: usize, to: usize| match s.char_widths.get(from..to) {
        Some(widths) if s.char_widths.len() == n => widths.iter().sum(),
        _ => s.bbox.width * (to - from) as f32 / n as f32,
    };
    (x + width(0, first), x + s.bbox.width - width(last, n))
}

/// How far two stretches of a line lie over each other.
fn overlap(a: (f32, f32), b: (f32, f32)) -> f32 {
    a.1.min(b.1) - a.0.max(b.0)
}

/// The most titles to look at, and the most lines of one.
const TITLES: usize = 32;
const TITLE_LINES: usize = 8;
/// The most lines of a page among which one above the gap of two columns is looked for.
const WIDE_LINES: usize = 1000;
/// The most lines of a paragraph, and paragraphs with the same first line to look at.
const PARAGRAPH_LINES: usize = 100;
const ALIKE: usize = 8;
/// The letters of a text that is longer than most labels in the rows of a table.
const LABEL: usize = 24;
/// The most rows that a table gets above it, and below it.
const MORE_ROWS: usize = 64;
/// How often two lines of a page are compared with each other to put them in order.
const MAX_LOOKS: usize = 1_000_000;
/// The longest number that is asked whether two lines have made it.
const GLUED_DIGITS: usize = 32;
/// The signs that a view puts before a title and around stressed words, and before other signs.
const MARKS: &str = "#*_\\";

/// The texts of a row with the columns they stand in.
type Row<'a> = Vec<(usize, Cow<'a, str>)>;

/// The rows of a table with the column of each text, and how many columns there are.
///
/// Cells that stand above each other share a column. A title over two cells of
/// another row joins none: it stands in the first one below it, and at the front
/// if its row holds nothing else. There is no table if two cells of a row would
/// share a column.
fn columns<'a>(rows: &'a [Line<'a>]) -> Option<(Vec<Row<'a>>, usize)> {
    let least = |row: &Line| 0.15 * row.em;
    let pairs = rows.iter().flat_map(|row| row.cells.windows(2));
    let gaps = Gaps::new(pairs.map(|pair| (pair[0].ink.1, pair[1].ink.0)));
    let wide: Vec<Vec<bool>> = rows
        .iter()
        .map(|row| {
            let under = |c: &Cell| gaps.under(c.ink.0, c.ink.1, least(row));
            row.cells.iter().map(under).collect()
        })
        .collect();
    let mut inks: Vec<(f32, f32, f32)> = rows
        .iter()
        .zip(&wide)
        .flat_map(|(row, wide)| {
            row.cells
                .iter()
                .zip(wide)
                .filter(|(_, wide)| !**wide)
                .map(|(c, _)| (c.ink.0, c.ink.1, least(row)))
        })
        .collect();
    inks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut columns: Vec<(f32, f32)> = vec![];
    for (start, end, least) in inks {
        match columns.last_mut() {
            Some(last) if last.1 - start > least => last.1 = last.1.max(end),
            _ => columns.push((start, end)),
        }
    }
    // Every row gets all columns, so their number is limited.
    if !(2..=96).contains(&columns.len()) {
        return None;
    }
    let places = rows
        .iter()
        .zip(&wide)
        .map(|(row, wide)| {
            let least = least(row);
            let over = |cell: &Cell, from: usize| {
                (from..columns.len()).find(|&k| overlap(columns[k], cell.ink) > least)
            };
            let mut out: Row = vec![];
            for (i, cell) in row.cells.iter().enumerate() {
                let next = row.cells.get(i + 1).and_then(|next| over(next, 0));
                let free = |parts: &Row| {
                    out.last().is_none_or(|last| last.0 < parts[0].0)
                        && next.is_none_or(|next| parts[parts.len() - 1].0 < next)
                };
                let parts = wide[i].then(|| cell.divided(&columns, least)).flatten();
                if let Some(parts) = parts.filter(free) {
                    out.extend(parts);
                } else if matches!(wide[..], [true]) {
                    out.push((0, Cow::Borrowed(cell.shown())));
                } else {
                    let from = out.last().map_or(0, |last| last.0 + 1);
                    out.push((over(cell, from)?, Cow::Borrowed(cell.shown())));
                }
            }
            Some(out)
        })
        .collect::<Option<_>>()?;
    Some((places, columns.len()))
}

/// Whether these rows are a table of contents whose titles stand on steps, which are no columns: no
/// row fills the `width` of the grid, and the last cells are the numbers of pages, none lower than
/// the one before it. A title of several lines has its number in the last one.
fn stepped(rows: &[Line], width: usize) -> bool {
    let page = |row: &Line| -> Option<u16> {
        let number = &row.cells.last()?.text;
        let digits = number.len() <= 4 && number.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| number.parse().ok()).flatten()
    };
    let pages: Vec<_> = rows.iter().filter_map(page).collect();
    let open = |row: &&Line| row.cells.len() > 1 && page(row).is_none();
    rows.iter().all(|row| row.cells.len() < width.min(4))
        && pages.len() >= 5
        && pages.len() >= 4 * rows.iter().filter(open).count()
        && pages.is_sorted()
        && pages.first() != pages.last()
}

/// Whether rows without common columns are a table. The words of a text in type of one width can
/// stand below each other by chance: then their number changes from line to line, and few of them
/// are values.
fn tabular(rows: &[Line]) -> bool {
    valued(rows) || even(rows)
}

fn valued(rows: &[Line]) -> bool {
    let cells = || rows.iter().map(|row| &row.cells).filter(|c| c.len() > 1);
    let named = |cell: &&Cell| cell.text.contains(char::is_alphabetic);
    cells().flatten().filter(named).count() * 2 < cells().flatten().count()
}

/// Whether more than half of the rows have the same number of cells.
fn even(rows: &[Line]) -> bool {
    let mut counts = HashMap::new();
    for row in rows.iter().filter(|row| row.cells.len() > 1) {
        *counts.entry(row.cells.len()).or_insert(0) += 1;
    }
    counts.into_values().any(|count| count * 2 > rows.len())
}

/// Whether these rows are a table by the gaps between their cells. Those of a line that is set to the
/// full width are no wider than one em and a half.
fn spaced(rows: &[Line]) -> bool {
    let wide = |row: &Line, pair: &[Cell]| pair[1].ink.0 - pair[0].ink.1 > 1.5 * row.em;
    let all = |row: &Line| row.cells.windows(2).all(|pair| wide(row, pair));
    let one = |row: &&Line| row.cells.windows(2).any(|pair| wide(row, pair));
    valued(rows)
        || rows.iter().all(all)
        || even(rows) && rows.iter().filter(one).count() * 2 > rows.len()
}

fn lines<'a>(spans: &'a [TextSpan], current: &str) -> Option<Vec<Line<'a>>> {
    let mut visible: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    visible.sort_by_key(|s| s.sequence);
    let plain_no_bold = LazyCell::new(|| current.replace("**", ""));
    let plain_no_stars = LazyCell::new(|| current.replace('*', ""));
    let mut rows: Vec<Line> = vec![];
    let mut last: Option<&TextSpan> = None;
    for s in visible {
        let (x, y, axis) = match s.rotation_degrees.round() as i32 {
            0 => (s.bbox.x, s.bbox.y, 0),
            90 => (s.bbox.y, -s.bbox.x, 1),
            -90 | 270 => (-s.bbox.y, s.bbox.x, -1),
            _ => return None,
        };
        let em = s.font_size.clamp(5., 24.);
        if !x.is_finite()
            || !y.is_finite()
            || !em.is_finite()
            || !s.bbox.width.is_finite()
            || s.text.contains(['\n', '\r', '\u{fffd}'])
        {
            return None;
        }
        let right = x + s.bbox.width;
        let drawn = ink(s, x);
        // Lines below each other are further apart than a third of the larger one.
        let mut place = rows
            .last()
            .filter(|r| r.axis == axis && (r.y - y).abs() <= 0.35 * em.max(r.em))
            .and_then(|r| r.place(x, drawn, em));
        // A stamp that is painted into the middle of a line does not end it.
        if place.is_none()
            && let [.., line, stamp] = &rows[..]
            && line.axis == axis
            && (line.y - y).abs() < 0.05 * em
            && (stamp.y - y).abs() > 0.35 * em.max(stamp.em)
            && let Some(cell) = line.cells.last()
            && (-0.1..0.6).contains(&((x - cell.end) / em))
            && (line.em - em).abs() < 0.05 * em
        {
            last = cell.runs.last().map(|(run, _)| *run);
            place = Some((line.cells.len() - 1, false));
            let n = rows.len();
            rows.swap(n - 2, n - 1);
        }
        if place.is_none() {
            rows.push(Line {
                axis,
                y,
                em,
                cells: vec![],
                at: 0,
                digits: false,
                entry: false,
                folded: vec![],
            });
        }
        let row = rows.last_mut()?;
        let t = s.text.trim();
        row.digits |= t.bytes().any(|c| c.is_ascii_digit());
        let (at, new) = place.unwrap_or((0, true));
        row.at = at;
        if !new {
            let c = &mut row.cells[at];
            let sep = last
                .and_then(|prev| pdf_numbers::join_fragments(prev, s))
                .unwrap_or(" ");
            let gap = x - c.end;
            // Font changes and a tightly fitted initial are not necessarily
            // word boundaries (including syntax-highlighted identifiers,
            // digits, and punctuation such as `bufToInt64` or
            // `bufio.NewReader(rs)`). Require the same joined spelling in the
            // first view.
            let mut joined = false;
            if (-0.16..=0.07).contains(&(gap / em))
                && !last.is_some_and(|prev| prev.text.ends_with(char::is_whitespace))
                && !s.text.starts_with(char::is_whitespace)
                && let Some(left) = c.text.rsplit(char::is_whitespace).next()
                && let Some(right) = t.split(char::is_whitespace).next()
                && !left.is_empty()
                && !right.is_empty()
                && left.len() + right.len() < 128
                && !(left.bytes().all(|b| b.is_ascii_digit())
                    && right.bytes().all(|b| b.is_ascii_digit()))
            {
                let pair = format!("{left}{right}");
                let plain: &str = if pair.contains('*') {
                    &plain_no_bold
                } else {
                    &plain_no_stars
                };
                // A pair has no blanks, so a text that has it has it in one of its words. A short
                // one has to begin or to end that word.
                joined = plain.contains(&pair)
                    && (pair.len() >= 3
                        || plain
                            .split_whitespace()
                            .any(|word| word.starts_with(&pair) || word.ends_with(&pair)));
            }
            if !joined {
                c.text.push_str(sep);
            }
            c.text.push_str(t);
            c.end = c.end.max(right);
            c.ink.1 = c.ink.1.max(drawn.1);
            c.runs.push((s, joined || sep.is_empty()));
        } else {
            // The blanks around a value end where another one stands.
            let (mut start, mut end) = (x, right);
            if let Some(next) = row.cells.get_mut(at) {
                end = end.min(next.ink.0);
                next.start = next.start.max(end);
            }
            if let Some(before) = at.checked_sub(1).map(|k| &mut row.cells[k]) {
                start = start.max(before.ink.1);
                before.end = before.end.min(start);
            }
            let cell = Cell {
                start,
                end,
                ink: drawn,
                runs: vec![(s, false)],
                text: t.to_owned(),
                linked: None,
            };
            row.cells.insert(at, cell);
        }
        last = Some(s);
    }
    Some(rows)
}

// Wrapped labels are sometimes painted one cell at a time. Only group
// neighbouring lines if the text advances to a non-overlapping column or
// if it wraps within the current column and returns to the same row band.
fn wrapped(lines: Vec<Line<'_>>) -> Vec<Line<'_>> {
    let mut rows: Vec<Line> = vec![];
    for mut line in lines {
        if let Some(prev) = rows.last_mut()
            && prev.axis == line.axis
            && (0.85..1.2).contains(&(prev.em / line.em))
            && (line.y - prev.y).abs() <= prev.em * 1.95
        {
            let n = prev.cells.len();
            let c = prev.cells.last_mut().unwrap();
            let next = &line.cells[0];
            let right = next.start - c.end;
            let wrap = (next.start - c.start).abs() < prev.em * 0.6
                && (prev.y - line.y) > prev.em * 0.6
                && line.cells.len() == 1;
            if wrap || (right >= prev.em * 0.45 && n + line.cells.len() <= 48) {
                prev.digits |= line.digits;
                if !(wrap && n == 1) {
                    prev.folded.clear();
                } else if prev.folded.is_empty() {
                    prev.folded = vec![c.text.clone(), next.text.clone()];
                } else {
                    prev.folded.push(next.text.clone());
                }
                if wrap {
                    let room = (next.ink.1 - c.ink.1) / prev.em;
                    c.end = c.end.max(next.end);
                    c.ink = (c.ink.0.min(next.ink.0), c.ink.1.max(next.ink.1));
                    c.runs.clear();
                    if !line_runs_on(&c.text, &next.text) || had_room(&next.text, room) {
                        c.text.push(' ');
                    }
                    c.text.push_str(&next.text);
                } else {
                    prev.cells.append(&mut line.cells);
                }
                continue;
            }
        }
        rows.push(line);
    }
    rows
}

/// A text without the marks of a view before it and the sign of an item.
fn unmarked(text: &str) -> &str {
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || MARKS.contains(c));
    let dash = || {
        text.strip_prefix(['-', '–', '—'])?
            .strip_prefix(char::is_whitespace)
    };
    text.strip_prefix(bullet).or_else(dash).unwrap_or(text)
}

/// The letters and signs of a text without blanks, soft hyphens and the marks of a view.
fn bare(text: &str) -> String {
    let left = |c: &char| !c.is_whitespace() && *c != '\u{ad}' && !MARKS.contains(*c);
    text.chars().filter(left).collect()
}

/// The letters and signs of a line of a view, without its marks and the addresses of its links.
fn letters(line: &str) -> String {
    bare(unmarked(&links::apart(line).0))
}

/// The paragraphs and items of a view without its tables, sorted by their letters and signs. Each
/// stands in a line of its own.
fn paragraphs(view: &str) -> Vec<(String, &str)> {
    let lines = view.lines().map(str::trim);
    let plain = lines.filter(|line| !line.starts_with(['|', '<']));
    let keyed = plain.map(|line| (letters(line), line));
    let mut known: Vec<_> = keyed.filter(|(key, _)| !key.is_empty()).collect();
    known.sort();
    known
}

/// The titles of several lines that one of the views has whole: each is written at its first line,
/// and its other lines are left out. They need not stand one below the other among these, and the
/// other view can have each of them as a title. `free` tells which lines are none of a table.
fn titles<'a>(
    lines: &[(String, String)],
    free: &[bool],
    views: [&'a str; 2],
) -> HashMap<usize, &'a str> {
    let mut found: HashMap<usize, &str> = HashMap::new();
    let headings = views.into_iter().flat_map(str::lines);
    let headings = headings.map(str::trim).filter(|line| line.starts_with('#'));
    let keyed = headings.map(|title| (letters(title), title));
    let headings: Vec<_> = keyed.take(TITLES).collect();
    // Whether another title begins within these lines and goes on behind them.
    let cut = |parts: &[usize]| {
        let next = parts.last().and_then(|&i| lines.get(i + 1));
        let next = next.map_or("", |line| &line.0);
        !next.is_empty()
            && (1..parts.len()).any(|k| {
                let within = parts[k..].iter().map(|&i| lines[i].0.as_str());
                let within: String = within.chain([next]).collect();
                headings.iter().any(|(key, _)| key.starts_with(&within))
            })
    };
    for (key, title) in &headings {
        let mut rest = key.as_str();
        let mut parts = Vec::new();
        while !rest.is_empty() && parts.len() < TITLE_LINES {
            let begins = |&i: &usize| !lines[i].0.is_empty() && rest.starts_with(&lines[i].0);
            let new = |i: &usize| free[*i] && !found.contains_key(i) && !parts.contains(i);
            let next = (0..lines.len()).filter(begins).filter(new);
            // The longest one, of these the next one, and else the first one.
            let below = parts.last().map(|&i: &usize| i + 1);
            let rank = |&i: &usize| (lines[i].0.len(), Some(i) == below, Reverse(i));
            let Some(next) = next.max_by_key(rank) else {
                break;
            };
            rest = &rest[lines[next].0.len()..];
            parts.push(next);
        }
        let own: Vec<_> = parts.iter().map(|&i| lines[i].1.as_str()).collect();
        if rest.is_empty() && parts.len() > 1 && !cut(&parts) && !glued(&[title], &own) {
            let first = parts.iter().min().copied();
            found.extend(parts.into_iter().map(|i| (i, "")));
            found.extend(first.map(|i| (i, *title)));
        }
    }
    found
}

/// Whether titles have words in one that their lines have apart, as the names of narrow columns in large
/// type. A word can go on in the next line, and the letters of one can stand apart. Two titles can share
/// a line, as those in two languages do.
fn glued(titles: &[&str], lines: &[&str]) -> bool {
    let words = |line: &&str| {
        let words = line.split_whitespace();
        words.filter(|word| word.chars().nth(1).is_some()).count()
    };
    let shown: usize = lines.iter().map(words).sum();
    let own = titles.iter().flat_map(|title| title.split_whitespace());
    shown > own.count() + lines.len()
}

/// The titles that stand beside each other on a line of the page, each of one cell or more of it. A
/// name in large type and one in small type at the two margins are no line of text.
fn beside<'a>(row: &Line, titles: &[(String, &'a str)]) -> Option<Vec<&'a str>> {
    let mut found = vec![];
    let mut key = String::new();
    for cell in &row.cells {
        key.push_str(&bare(&cell.text));
        if let Some((_, title)) = titles.iter().find(|title| title.0 == key) {
            found.push(*title);
            key.clear();
        }
    }
    (key.is_empty() && found.len() > 1).then_some(found)
}

/// The labels that end with a colon, each with the text that stands right of it but was painted in
/// another pass: both go to the first of their places. `behind` tells whether one of the readings
/// has the second text right behind the first one. The end of a line of prose can be one, too.
fn labelled(
    rows: &[Line],
    lines: &[(String, String)],
    free: &[bool],
    behind: impl Fn(&str, &str) -> bool,
) -> HashMap<usize, String> {
    let label = |i: usize| lines[i].0.ends_with([':', '\u{ff1a}']);
    let left = |i: usize| rows[i].cells[0].ink.0;
    let mut order: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].axis == 0).collect();
    order.sort_by(|&a, &b| rows[b].y.total_cmp(&rows[a].y));
    let mut found: HashMap<usize, String> = HashMap::new();
    let mut from = 0;
    for (n, &i) in order
        .iter()
        .enumerate()
        .filter(|&(_, &i)| free[i] && label(i))
    {
        let near = 0.35 * rows[i].em;
        while rows[order[from]].y > rows[i].y + near {
            from += 1;
        }
        let end = rows[i].cells[rows[i].cells.len() - 1].ink.1;
        let below = order[n..]
            .iter()
            .take_while(|&&j| rows[j].y >= rows[i].y - near);
        let beside = order[from..n].iter().chain(below).take(ALIKE * ALIKE);
        let right = beside.copied().filter(|&j| j != i && left(j) >= end);
        let next = right.min_by(|&a, &b| left(a).total_cmp(&left(b)));
        let apart = |j: &usize| free[*j] && !label(*j) && i.abs_diff(*j) > 1;
        let Some(j) = next.filter(apart).filter(|j| !found.contains_key(j)) else {
            continue;
        };
        if behind(&lines[i].0, &lines[j].0) {
            found.insert(i.max(j), String::new());
            found.insert(i.min(j), format!("{} {}", lines[i].1, lines[j].1));
        }
    }
    found
}

/// The paragraph that begins with this text and goes on with these lines, how many of them it has,
/// and what stands behind its end in the last one: nothing, unless it may end `within` a line.
fn paragraph<'a, 'l>(
    first: &'l str,
    lines: &'l [(String, String)],
    known: &[(String, &'a str)],
    within: bool,
) -> Option<(&'a str, usize, &'l str)> {
    // The hyphen at the end of a line can be gone.
    let stem = |line: &str| line.trim_end_matches('-').len();
    let start = &first[..stem(first)];
    if start.is_empty() {
        return None;
    }
    let from = known.partition_point(|(key, _)| key.as_str() < start);
    let alike = known[from..].iter().take(ALIKE);
    let mut alike = alike.take_while(|(key, _)| key.starts_with(start));
    alike.find_map(|(key, text)| {
        let (mut rest, mut line, mut count) = (key.as_str(), first, 0);
        loop {
            if within && let Some(behind) = line.strip_prefix(rest) {
                return Some((*text, count, behind));
            }
            let (start, hyphen) = line.split_at(stem(line));
            rest = rest.strip_prefix(start)?;
            rest = rest.strip_prefix(hyphen).unwrap_or(rest);
            if rest.is_empty() {
                return Some((*text, count, ""));
            }
            let next = lines.get(count).filter(|_| count + 1 < PARAGRAPH_LINES)?;
            (line, count) = (&next.0, count + 1);
            if line.is_empty() {
                return None;
            }
        }
    })
}

/// The sentences that one of the readings has whole although something else was painted between their
/// lines, as the table is that a text goes around, or although the other one tears them: the paragraph
/// is written at its first line, and its other lines are left out. `free` tells which lines are none of
/// a table, and `found` which ones are taken.
fn halves<'a>(
    lines: &[(String, String)],
    free: &[bool],
    known: &[Vec<(String, &'a str)>],
    found: &mut HashMap<usize, &'a str>,
) {
    // The letters of a paragraph that a line has. The hyphen at its end can be gone.
    let taken = |rest: &str, line: &str| {
        let stem = line.trim_end_matches('-');
        let after = rest.strip_prefix(stem).filter(|_| !stem.is_empty())?;
        let after = after.strip_prefix(&line[stem.len()..]).unwrap_or(after);
        Some(rest.len() - after.len())
    };
    let small = |i: usize| lines[i].1.starts_with(char::is_lowercase);
    let long = |i: usize| {
        let mut letters = lines[i].0.chars().filter(|c| c.is_alphabetic());
        letters.nth(LABEL).is_some()
    };
    for i in 0..lines.len() {
        let stem = lines[i].0.trim_end_matches('-');
        if !free[i] || stem.is_empty() || found.contains_key(&i) {
            continue;
        }
        // The lines of a paragraph that begins with this one, and whether they stand apart.
        let parts = |key: &str| -> Option<(Vec<usize>, bool)> {
            let (mut parts, mut torn) = (vec![i], false);
            let mut rest = &key[taken(key, &lines[i].0)?..];
            while !rest.is_empty() {
                let last = parts[parts.len() - 1];
                let new = |j: &usize| {
                    free[*j]
                        && !found.contains_key(j)
                        && !parts.contains(j)
                        && taken(rest, &lines[*j].0).is_some()
                };
                let next = Some(last + 1).filter(|j| *j < lines.len() && new(j));
                let far = || {
                    let text = !torn && long(last);
                    let mut other = (last + 1..lines.len()).chain(0..i);
                    other.find(|j| text && small(*j) && new(j))
                };
                let next = next.or_else(far)?;
                torn |= next != last + 1;
                rest = &rest[taken(rest, &lines[next].0)?..];
                parts.push(next);
                if parts.len() > PARAGRAPH_LINES {
                    return None;
                }
            }
            Some((parts, torn))
        };
        let alike = known.iter().flat_map(|known| {
            let from = known.partition_point(|(key, _)| key.as_str() < stem);
            let alike = known[from..].iter().take(ALIKE);
            alike.take_while(|(key, _)| key.starts_with(stem))
        });
        // The longest one whose lines stand together and the longest one of the others, and the shortest
        // one that ends inside a sentence that goes on below it.
        let [mut whole, mut torn]: [Option<(&str, &str, Vec<usize>)>; 2] = [None, None];
        let mut cut = usize::MAX;
        for (key, text) in alike {
            let Some((parts, apart)) = parts(key) else {
                continue;
            };
            let below = parts[parts.len() - 1] + 1;
            let open = !apart && !ends_sentence(key) && long(below - 1);
            if open && free.get(below) == Some(&true) && small(below) {
                cut = cut.min(key.len());
            }
            let best = if apart { &mut torn } else { &mut whole };
            if (best.as_ref()).is_none_or(|(longest, ..)| key.len() > longest.len()) {
                *best = Some((key, text, parts));
            }
        }
        // Another paragraph can begin with the same words.
        let goes_on = |key: &str| match &whole {
            Some((start, ..)) => key.starts_with(*start) && !ends_sentence(start),
            None => true,
        };
        let torn = torn.filter(|(key, ..)| goes_on(key));
        let whole = whole.filter(|(key, ..)| cut < key.len());
        if let Some((_, text, parts)) = torn.or(whole) {
            found.extend(parts.into_iter().map(|j| (j, "")));
            found.insert(i, text);
        }
    }
}

/// The paragraphs that begin with the first of these lines and end with one of them, and how many
/// lines they have. The lines of a cell are one here, so one can end `within` it where another
/// begins.
fn read<'a>(
    lines: &[(String, String)],
    known: &[(String, &'a str)],
    within: bool,
) -> Option<(Vec<&'a str>, usize)> {
    let start = letters(&lines.first()?.1);
    let (mut line, mut count) = (start.as_str(), 1);
    let mut found = vec![];
    while found.len() < ALIKE {
        let (text, more, behind) = paragraph(line, &lines[count..], known, within)?;
        found.push(text);
        count += more;
        if behind.is_empty() {
            return Some((found, count));
        }
        line = behind;
    }
    None
}

/// The paragraphs that the lines of a cell are in one of the readings, if each of them is a whole
/// one. Then they are no cell.
fn alone<'a>(lines: &[String], known: &[(String, &'a str)]) -> Option<Vec<&'a str>> {
    let paragraph = |line: &String| {
        let key = bare(line);
        let at = known.binary_search_by(|(other, _)| other.cmp(&key)).ok()?;
        Some(known[at].1)
    };
    lines.iter().map(paragraph).collect()
}

/// Puts what was painted in another pass between two cells of a row into that row: nothing else on
/// a page stands between two pieces of one line. The lines of a cell go together, so that the head
/// of a column keeps its last line.
fn filled(rows: Vec<Line>) -> Vec<Line> {
    let order = by_height(&rows);
    // The row that each piece goes to.
    let mut into: Vec<Option<usize>> = vec![None; rows.len()];
    let mut from = 0;
    for (n, &i) in order.iter().enumerate() {
        let row = &rows[i];
        let near = 0.35 * row.em;
        while rows[order[from]].axis != row.axis || rows[order[from]].y > row.y + near {
            from += 1;
        }
        if row.cells.len() < 2 {
            continue;
        }
        let same = |&&j: &&usize| rows[j].axis == row.axis && rows[j].y >= row.y - near;
        let below = order[n..].iter().take_while(same);
        for &j in order[from..n].iter().chain(below).take(ALIKE * ALIKE) {
            let (start, end) = sides(&rows[j]);
            let gap = |pair: &[Cell]| pair[0].ink.1 < start && end < pair[1].ink.0;
            if j != i && into[j].is_none() && row.cells.windows(2).any(gap) {
                into[j] = Some(i);
            }
        }
    }
    let goes_on = |a: &Line, b: &Line| {
        a.axis == b.axis
            && (0.5..1.6).contains(&((a.y - b.y) / a.em.max(b.em)))
            && overlap(sides(a), sides(b)) > 0.
    };
    let mut at = 0;
    while at < rows.len() {
        let more = rows[at..]
            .windows(2)
            .take_while(|pair| goes_on(&pair[0], &pair[1]));
        let end = at + 1 + more.count();
        if into[at..end].iter().any(Option::is_none) {
            into[at..end].fill(None);
        }
        at = end;
    }
    gathered(rows, &into).into_iter().flatten().collect()
}

/// The lines from the top of the page to its foot, those of each axis for themselves.
fn by_height(rows: &[Line]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| {
        let axis = rows[a].axis.cmp(&rows[b].axis);
        axis.then(rows[b].y.total_cmp(&rows[a].y))
    });
    order
}

/// Puts each piece into the row that it goes to. None stands at its old place.
fn gathered<'a>(rows: Vec<Line<'a>>, into: &[Option<usize>]) -> Vec<Option<Line<'a>>> {
    // A piece that is itself a row for others stays where it is, and so does one that is painted
    // over another one.
    let hosts: HashSet<usize> = into.iter().flatten().copied().collect();
    let mut out: Vec<_> = rows.into_iter().map(Some).collect();
    for (at, row) in into.iter().enumerate() {
        let Some(row) = row.filter(|_| !hosts.contains(&at)) else {
            continue;
        };
        let (Some(piece), Some(mut whole)) = (out[at].take(), out[row].take()) else {
            continue;
        };
        let apart = |cell: &Cell| overlap(cell.ink, sides(&piece)) <= 0.;
        if whole.cells.iter().all(apart) {
            whole.digits |= piece.digits;
            whole.cells.extend(piece.cells);
            whole.cells.sort_by(|a, b| a.ink.0.total_cmp(&b.ink.0));
        } else {
            out[at] = Some(piece);
        }
        out[row] = Some(whole);
    }
    out
}

/// Where the letters of a line begin and end.
fn sides(line: &Line) -> (f32, f32) {
    (line.cells[0].ink.0, line.cells[line.cells.len() - 1].ink.1)
}

/// The lines that stand next to each other at one height, the left one first.
fn neighbours(rows: &[Line]) -> Vec<(usize, usize)> {
    let order = by_height(rows);
    let (mut right, mut left) = (vec![None; rows.len()], vec![None; rows.len()]);
    let mut nearer = |a: usize, b: usize| {
        let (end, start) = (sides(&rows[a]).1, sides(&rows[b]).0);
        if end > start {
            return;
        }
        if right[a].is_none_or(|old: usize| start < sides(&rows[old]).0) {
            right[a] = Some(b);
        }
        if left[b].is_none_or(|old: usize| end > sides(&rows[old]).1) {
            left[b] = Some(a);
        }
    };
    for (n, &i) in order.iter().enumerate() {
        let row = &rows[i];
        let same = |&&j: &&usize| rows[j].axis == row.axis && rows[j].y >= row.y - 0.35 * row.em;
        let beside = order[n + 1..].iter().take_while(same);
        for &j in beside.take(ALIKE * ALIKE) {
            nearer(i, j);
            nearer(j, i);
        }
    }
    let pairs = right.iter().enumerate().filter_map(|(a, &b)| Some((a, b?)));
    pairs.filter(|&(a, b)| left[b] == Some(a)).collect()
}

/// The row for each piece that stands beside one but was painted in another pass: labels at the left
/// of their values, or those of a second language at the right. At least three rows of a table have
/// such pieces with a common edge. The lines of a text beside a table share an edge, too, but most of
/// them stand beside no row. `behind` tells whether a reading has the second text right behind the
/// first one, which it has for most of them. `led` tells whether it has the first one anywhere before
/// the second one in a line: if it has not, a table of numbers without a word has lost its labels.
fn flanks(
    rows: &[Line],
    behind: impl Fn(&Line, &Line) -> bool,
    led: impl Fn(&Line, &Line) -> bool,
) -> Option<Vec<Option<usize>>> {
    let pairs = neighbours(rows);
    // The pieces by the side on which they stand, their left or right edge, and its place.
    let mut edges = vec![];
    for (n, &(a, b)) in pairs.iter().enumerate() {
        for (right, piece, row) in [(false, a, b), (true, b, a)] {
            if rows[piece].cells.len() == 1 {
                let (start, end) = sides(&rows[piece]);
                edges.push(((right, false), start, n, rows[row].counted()));
                edges.push(((right, true), end, n, rows[row].counted()));
            }
        }
    }
    edges.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut into: Vec<Option<usize>> = vec![None; rows.len()];
    let mut from = 0;
    while from < edges.len() {
        let (kind, x, n, _) = edges[from];
        let near = x + 0.35 * rows[pairs[n].0].em;
        let group = edges[from..].iter();
        let group = group.take_while(|edge| edge.0 == kind && edge.1 <= near);
        let group = &edges[from..from + group.count()];
        from += group.len();
        let of = |n: usize| {
            if kind.0 {
                (pairs[n].1, pairs[n].0)
            } else {
                pairs[n]
            }
        };
        let mut hosts: Vec<_> = group
            .iter()
            .filter(|edge| edge.3)
            .map(|edge| edge.2)
            .collect();
        // Rows of one table have common columns.
        hosts.sort_by(|&a, &b| rows[of(b).1].y.total_cmp(&rows[of(a).1].y));
        let alike = |pair: &[usize]| rows[of(pair[0]).1].matches(&rows[of(pair[1]).1]);
        let alike: Vec<_> = hosts.windows(2).map(alike).collect();
        let in_table = |k: usize| alike.get(k) == Some(&true) || k > 0 && alike[k - 1];
        let hosts: Vec<_> = (0..hosts.len())
            .filter(|&k| in_table(k))
            .map(|k| hosts[k])
            .collect();
        if hosts.len() < 3 {
            continue;
        }
        let (top, foot) = (&rows[of(hosts[0]).1], &rows[of(hosts[hosts.len() - 1]).1]);
        let shares = |line: &&Line| {
            let edge = if kind.1 { sides(line).1 } else { sides(line).0 };
            line.cells.len() == 1
                && line.axis == top.axis
                && (foot.y - 0.35 * foot.em..=top.y + 0.35 * top.em).contains(&line.y)
                && (x..=near).contains(&edge)
        };
        let known = |n: usize| behind(&rows[pairs[n].0], &rows[pairs[n].1]);
        // The lines of a text go on in lower case.
        let word = |text: &str| text.chars().filter(|c| c.is_alphabetic()).count() > 2;
        let named = |line: &Line| line.cells.iter().any(|cell| word(&cell.text));
        let goes_on = |n: usize| {
            let mut signs = rows[pairs[n].0].cells[0].text.chars();
            signs
                .find(|c| c.is_alphabetic())
                .is_some_and(char::is_lowercase)
        };
        let label = |n: usize| named(&rows[pairs[n].0]) && !named(&rows[pairs[n].1]);
        // Two of three rows at least have one.
        let beside = |row: &&Line| {
            row.counted()
                && row.axis == top.axis
                && (foot.y..=top.y).contains(&row.y)
                && overlap(sides(row), sides(top)) > 0.
        };
        let in_row = |n: usize| led(&rows[pairs[n].0], &rows[pairs[n].1]);
        let nameless = !kind.0
            && hosts.iter().all(|&n| label(n))
            && 3 * hosts.len() >= 2 * rows.iter().filter(beside).count()
            && 3 * hosts.iter().filter(|&&n| goes_on(n)).count() < hosts.len()
            && 2 * hosts.iter().filter(|&&n| in_row(n)).count() < hosts.len();
        if 2 * hosts.len() < rows.iter().filter(shares).count()
            || !nameless && 2 * hosts.iter().filter(|&&n| known(n)).count() < hosts.len()
        {
            continue;
        }
        // A row that lacks a value has its label, too, and so have the first one and the last one.
        let step = (top.y - foot.y) / (hosts.len() - 1) as f32;
        let shorter = |n: usize| {
            let row = &rows[pairs[n].1];
            let near = (foot.y - 1.5 * step..=top.y + 1.5 * step).contains(&row.y);
            nameless && label(n) && row.digits && near && row.axis == top.axis
        };
        for &(_, _, n, host) in group {
            let (piece, row) = of(n);
            if host || shorter(n) {
                into[piece] = Some(row);
            } else if known(n) && (rows[row].cells.len() > 1 || into[pairs[n].0].is_none()) {
                into[pairs[n].1] = into[pairs[n].1].or(Some(pairs[n].0));
            }
        }
    }
    into.iter().any(Option::is_some).then_some(into)
}

/// Joins the pieces of rows that another reading has in one line: `whole` tells whether it has these
/// letters so. The lines of a scan are not quite level, and the end of a long one can stand below
/// its begin.
fn mended<'a>(
    rows: Vec<Line<'a>>,
    table: &mut Vec<bool>,
    whole: impl Fn(&str) -> bool,
) -> Vec<Line<'a>> {
    let mut out: Vec<Line> = Vec::with_capacity(rows.len());
    let mut inside = table.iter();
    let mut kept = Vec::with_capacity(rows.len());
    for row in rows {
        let inside = inside.next().is_some_and(|inside| *inside);
        let before = out
            .last_mut()
            .filter(|_| inside && kept.last() == Some(&true));
        let piece = before.filter(|before| {
            let ends = before.cells.last().zip(row.cells.first());
            before.axis == row.axis
                && (before.y - row.y).abs() <= 0.7 * before.em.max(row.em)
                && ends.is_some_and(|(last, first)| last.ink.1 < first.ink.0)
                && whole(&clean_key(&(before.string(" ") + &row.string(" "))))
        });
        if let Some(before) = piece {
            before.digits |= row.digits;
            before.cells.extend(row.cells);
        } else {
            out.push(row);
            kept.push(inside);
        }
    }
    *table = kept;
    out
}

/// The rows right above or below a table that stand in its columns, the nearest first, each with the
/// lines that are its pieces: up to the last one with a value, if one of them is painted apart from
/// its name. `order` are the lines from the top of the page to its foot.
fn beyond<'a>(
    rows: &[Line<'a>],
    order: &[usize],
    table: Range<usize>,
    up: bool,
    taken: &[bool],
) -> Vec<(Line<'a>, Vec<usize>)> {
    let edge = if up { table.start } else { table.end - 1 };
    let (mut y, em, axis) = (rows[edge].y, rows[edge].em, rows[edge].axis);
    let own = &rows[table];
    let (from, to) = own.iter().map(sides).fold(sides(&rows[edge]), |all, side| {
        (all.0.min(side.0), all.1.max(side.1))
    });
    let values: Vec<_> = own
        .iter()
        .flat_map(|row| &row.cells[1..])
        .map(|cell| cell.ink)
        .collect();
    let second = values.iter().map(|ink| ink.0).fold(f32::INFINITY, f32::min);
    let beside = |&i: &usize| {
        let away = if up { rows[i].y - y } else { y - rows[i].y };
        rows[i].axis == axis && away > 0.35 * em && overlap(sides(&rows[i]), (from, to)) > 0.
    };
    let mut lines: Vec<usize> = order.iter().copied().filter(beside).collect();
    if up {
        lines.reverse();
    }
    let mut found = vec![];
    // How many of them count: up to the last row with a value, if one of them is torn.
    let (mut torn, mut count) = (false, 0);
    let level = |a: &usize, b: &usize| (rows[*a].y - rows[*b].y).abs() <= 0.35 * em;
    for pieces in lines.chunk_by(level).take(MORE_ROWS) {
        let mut pieces = pieces.to_vec();
        pieces.sort_by(|&a, &b| sides(&rows[a]).0.total_cmp(&sides(&rows[b]).0));
        let mut row = rows[pieces[0]].clone();
        for &piece in &pieces[1..] {
            row.cells.extend(rows[piece].cells.iter().cloned());
            row.digits |= rows[piece].digits;
        }
        // On a loosely spaced table the totals may have exactly
        // the pitch of the rows above. A label painted separately
        // still belongs to its numbers when every column lines up.
        let gap = (row.y - y).abs();
        let same_pitch = !up
            && pieces.len() > 1
            && own.len() >= 3
            && row.cells.len() == own[own.len() - 1].cells.len()
            && row.cells.len() >= 2
            && (2.5..=4.).contains(&(gap / em))
            && own.windows(2).rev().take(2).all(|w| {
                (w[0].y - w[1].y - gap).abs() <= 0.25 * em
                    && w[1].cells.len() == row.cells.len()
                    && w[1].cells.iter().zip(&row.cells).all(|(a, b)| {
                        (a.ink.0 - b.ink.0).abs() <= 0.5 * em
                            || (a.ink.1 - b.ink.1).abs() <= 0.5 * em
                    })
            });
        let near = (0.45..=2.5).contains(&(gap / em)) || same_pitch;
        let clash = |pair: &[Cell]| pair[0].ink.1 > pair[1].ink.0;
        if !near || row.cells.windows(2).any(clash) || pieces.iter().any(|&piece| taken[piece]) {
            break;
        }
        y = row.y;
        let (name, rest) = (&row.cells[0], &row.cells[1..]);
        let under = |cell: &Cell| values.iter().any(|&ink| overlap(cell.ink, ink) > 0.);
        let value = |&piece: &usize| rows[piece].cells.iter().all(|cell| grow::value(&cell.text));
        if rest.is_empty() {
            // The name of a group, or another line of a name.
            if name.ink.0 < from - 0.5 * em || name.ink.1 > second {
                break;
            }
        } else if (name.ink.0 - from).abs() > 0.5 * em
            || !name.text.contains(char::is_alphabetic)
            || !row.digits
            || !rest.iter().all(under)
            || pieces.len() > 1 && !pieces[1..].iter().any(value)
        {
            break;
        } else {
            torn |= pieces.len() > 1;
            count = found.len() + 1;
        }
        found.push((row, pieces));
    }
    found.truncate(if torn { count } else { 0 });
    found
}

/// A row for a table: the index of its own row that it completes, or behind which it stands, whether
/// it completes that one, the whole row, and the lines that it takes.
type Inner<'a> = (usize, bool, Line<'a>, Vec<usize>);

/// The rows of a table that were painted in another pass than the rest of it, or in two: with a name
/// in the first column and all other cells under the columns of the table, in letters of its size.
/// The first and the last one count if they have values and lack their name: the names of the
/// columns are none.
fn within<'a>(
    rows: &[Line<'a>],
    order: &[usize],
    table: Range<usize>,
    taken: &[bool],
) -> Vec<Inner<'a>> {
    let own = &rows[table.clone()];
    let (top, foot, em) = (own[0].y, own[own.len() - 1].y, own[0].em);
    let from = own
        .iter()
        .map(|row| sides(row).0)
        .fold(f32::INFINITY, f32::min);
    let cells = own.iter().flat_map(|row| &row.cells[1..]);
    let values: Vec<_> = cells.map(|cell| cell.ink).collect();
    let second = values.iter().map(|ink| ink.0).fold(f32::INFINITY, f32::min);
    let to = values.iter().map(|ink| ink.1).fold(second, f32::max);
    let here = |&i: &usize| {
        rows[i].axis == own[0].axis
            && rows[i].y < top + 0.35 * em
            && rows[i].y > foot - 0.35 * em
            && overlap(sides(&rows[i]), (from, to)) > 0.
    };
    let lines: Vec<usize> = order.iter().copied().filter(here).collect();
    let level = |a: &usize, b: &usize| (rows[*a].y - rows[*b].y).abs() <= 0.35 * em;
    let levels: Vec<&[usize]> = lines.chunk_by(level).collect();
    // A line of a name that has several of them.
    let label = |level: &&[usize]| {
        let first = |&i: &usize| !table.contains(&i) && sides(&rows[i]).1 < second;
        level.iter().all(first)
    };
    let mut found = vec![];
    let mut last = 0;
    for (n, level) in levels.iter().enumerate() {
        let (inside, pieces): (Vec<usize>, Vec<usize>) =
            level.iter().partition(|i| table.contains(i));
        let above = last;
        last = inside.last().copied().unwrap_or(last);
        let around = [n.checked_sub(1), Some(n + 1)];
        let mut around = around.iter().flatten().filter_map(|&n| levels.get(n));
        let edge = (rows[level[0]].y - top)
            .abs()
            .min((rows[level[0]].y - foot).abs())
            < 0.35 * em;
        let bare = |&i: &usize| {
            let mut texts = rows[i].cells.iter().map(|cell| cell.text.trim());
            texts.clone().all(grow::value) && !texts.all(titled::year)
        };
        if pieces.is_empty()
            || inside.len() > 1
            || edge && !inside.first().is_some_and(bare)
            || around
                .any(|next| label(next) && (rows[next[0]].y - rows[level[0]].y).abs() < 1.5 * em)
        {
            continue;
        }
        let mut all = level.to_vec();
        all.sort_by(|&a, &b| sides(&rows[a]).0.total_cmp(&sides(&rows[b]).0));
        let mut row = rows[*inside.first().unwrap_or(&all[0])].clone();
        let cells = all.iter().flat_map(|&i| rows[i].cells.iter().cloned());
        row.cells = cells.collect();
        row.digits = all.iter().any(|&i| rows[i].digits);
        let (name, others) = row.cells.split_first().unwrap();
        let under = |cell: &Cell| values.iter().any(|&ink| overlap(cell.ink, ink) > 0.);
        let clash = |pair: &[Cell]| pair[0].ink.1 > pair[1].ink.0;
        let free = |&i: &usize| !taken[i] && (0.75..=1.34).contains(&(rows[i].em / em));
        if pieces.iter().all(free)
            && name.ink.0 > from - 0.5 * em
            && name.ink.1 < second
            && name.text.contains(char::is_alphabetic)
            && !others.is_empty()
            && others.iter().all(under)
            && !row.cells.windows(2).any(clash)
        {
            let at = inside.first().copied().unwrap_or(above.max(table.start));
            found.push((at, !inside.is_empty(), row, pieces));
        }
    }
    found
}

/// Adds the rows to the tables that `within` finds between their own and `beyond` above and below them.
fn extended<'a>(mut rows: Vec<Line<'a>>, table: &mut Vec<bool>) -> Vec<Line<'a>> {
    let order = by_height(&rows);
    let mut taken = table.clone();
    // The rows with their places: before or behind an old one.
    let mut more: Vec<((usize, isize), Line)> = vec![];
    let mut last = 0;
    while let Some(first) = (last..rows.len()).find(|&i| table[i]) {
        last = first + table[first..].iter().take_while(|&&inside| inside).count();
        // They have a column for each cell, as the table has.
        let divided = columns(&rows[first..last]).is_some();
        let found = within(&rows, &order, first..last, &taken);
        for (n, (at, whole, row, pieces)) in (1..).zip(found) {
            pieces.iter().for_each(|&piece| taken[piece] = true);
            if whole {
                rows[at] = row;
            } else {
                more.push(((at, n), row));
            }
        }
        for (edge, step) in [(first, -1), (last - 1, 1)] {
            let found = beyond(&rows, &order, first..last, step < 0, &taken);
            let mut all = rows[first..last].to_vec();
            all.extend(found.iter().map(|(row, _)| row.clone()));
            all.sort_by(|a, b| b.y.total_cmp(&a.y));
            if divided && columns(&all).is_none() {
                continue;
            }
            for (n, (row, pieces)) in (1000..).zip(found) {
                pieces.iter().for_each(|&piece| taken[piece] = true);
                more.push(((edge, step * n), row));
            }
        }
    }
    if taken == *table {
        return rows;
    }
    let left = rows
        .into_iter()
        .enumerate()
        .filter(|(i, _)| table[*i] || !taken[*i]);
    let left = left.map(|(i, row)| ((i, 0), row, table[i]));
    let mut all: Vec<_> = left
        .chain(more.into_iter().map(|(at, row)| (at, row, true)))
        .collect();
    all.sort_by_key(|(at, ..)| *at);
    let (rows, inside) = all
        .into_iter()
        .map(|(_, row, inside)| (row, inside))
        .unzip();
    *table = inside;
    rows
}

/// Whether the lines between the first and the last of these rows belong to the table of both: they follow
/// each other as closely as the lines of a table do, begin with a name in its first column, and what else
/// they hold stands in its other columns. The sign of a currency can stand in the blank before a value.
fn unbroken(rows: &[Line]) -> bool {
    let [first, between @ .., last] = rows else {
        return false;
    };
    let ends = [first, last];
    let close = |pair: &[Line]| (0.45..=2.5).contains(&((pair[0].y - pair[1].y) / pair[0].em));
    let values = first.cells[1].start.min(last.cells[1].start);
    let start = first.cells[0].start.min(last.cells[0].start) - 0.5 * first.em;
    let fits = |row: &Line| {
        let (name, rest) = (&row.cells[0], &row.cells[1..]);
        let under = |cell: &Cell| {
            let mut columns = ends.iter().flat_map(|row| &row.cells[1..]);
            !cell.text.contains(char::is_alphanumeric)
                || columns.any(|column| overlap(cell.ink, column.ink) > 0.)
        };
        name.start > start && name.end < values && rest.iter().all(under)
    };
    first.aligned(last) && rows.windows(2).all(close) && between.iter().all(fits)
}

/// The letters and digits of a view, made when somebody asks for them.
struct Keys<'a> {
    view: &'a str,
    made: OnceCell<(String, String)>,
}

impl<'a> Keys<'a> {
    fn of(view: &'a str) -> Self {
        let made = OnceCell::new();
        Self { view, made }
    }

    fn made(&self) -> &(String, String) {
        self.made.get_or_init(|| {
            let mut run = String::with_capacity(self.view.len());
            let mut lines = String::with_capacity(self.view.len());
            let mut before = false;
            for line in self.view.lines() {
                let inside = line.trim_start().starts_with('|');
                if !(before && inside) {
                    lines.push('\n');
                }
                let key = clean_key(line);
                run.push_str(&key);
                lines.push_str(&key);
                before = inside;
            }
            (run, lines)
        })
    }

    /// As they follow each other.
    fn run(&self) -> &str {
        &self.made().0
    }

    /// With the ends of its lines of text. The rows of a table are one line.
    fn lines(&self) -> &str {
        &self.made().1
    }
}

/// The rows of tables that the view does not have as rows. `whole` tells whether another reading has these
/// letters in one line.
fn bands(rows: &[Line], view: &Keys, whole: impl Fn(&str) -> bool) -> Option<Vec<bool>> {
    // A row must have aligned witnesses before/after it. Monotonically
    // numbered paragraphs or coincidentally paired prose columns cannot
    // establish a grid by themselves.
    let mut supported = vec![false; rows.len()];
    for (i, line) in rows.iter().enumerate().filter(|(_, r)| r.counted()) {
        for j in i.saturating_sub(8)..i {
            if rows[j].counted() && rows[j].matches(line) {
                supported[i] = true;
                supported[j] = true;
            }
        }
    }
    if supported.iter().filter(|&&s| s).count() < 3 {
        return None;
    }
    let mut selected = vec![false; rows.len()];
    let mut i = 0;
    while i < rows.len() {
        if !supported[i] {
            i += 1;
            continue;
        }
        let mut end = i;
        let mut count = 0;
        // Rows that the view tears apart, and those that it has in their order but in several lines.
        let (mut broken, mut divided) = (0, Vec::new());
        for j in i..rows.len() {
            if j > end + 8 || rows[j].axis != rows[i].axis {
                break;
            }
            if supported[j] {
                let apart = (rows[end].y - rows[j].y) / rows[end].em;
                if j > i && !(0.45..=5.5).contains(&apart) && !unbroken(&rows[end..=j]) {
                    break;
                }
                end = j;
                count += 1;
                let key = clean_key(&rows[j].string(" "));
                if key.len() < 7 || view.lines().contains(&key) {
                    continue;
                }
                if view.run().contains(&key) {
                    divided.push(key);
                } else {
                    broken += 1;
                }
            }
        }
        // The other reading has half of these in one line at most. It is made only for this
        // question, so it is asked last.
        let ended = || {
            divided.len() >= 3
                && 2 * (broken + divided.len()) >= count
                && spaced(&rows[i..=end])
                && 2 * divided.iter().filter(|key| whole(key)).count() < divided.len()
        };
        if count >= 3 && (end - i + 1) <= count * 4 && (broken >= 2 || ended()) {
            // Keep the physical header with the rows, without guessing a
            // header when the first line is actually continuation data.
            let first = if i > 0 && rows[i - 1].matches(&rows[i]) {
                i - 1
            } else {
                i
            };
            selected[first..=end].fill(true);
        }
        i = end + 1;
    }
    selected.iter().any(|s| *s).then_some(selected)
}

/// The rows in the order of the paint, but none behind one that stands below it in its column: a
/// title can be painted last, a foot first, and the lines of a page from the bottom up. What is
/// painted together moves together, a table as a whole. None if nothing moves.
fn downward(rows: &[Line], table: &[Option<usize>]) -> Option<Vec<usize>> {
    struct Block {
        rows: Range<usize>,
        axis: i8,
        sides: (f32, f32),
        /// The feet of its first and its last line, and the size of its type.
        feet: (f32, f32),
        em: f32,
        /// Whether it is a line with a piece in its middle, and that over the gap of two columns.
        wide: bool,
    }
    let mut blocks: Vec<Block> = vec![];
    for (i, row) in rows.iter().enumerate() {
        let sides = (row.cells.first()?.start, row.cells.last()?.end);
        let middle = (sides.0 + sides.1) / 2.;
        match blocks.last_mut() {
            Some(last)
                if table[i].is_some() && table[i] == table[i - 1] && last.axis == row.axis =>
            {
                last.rows.end = i + 1;
                last.sides = (last.sides.0.min(sides.0), last.sides.1.max(sides.1));
                last.feet = (last.feet.0.max(row.y), last.feet.1.min(row.y));
                last.em = last.em.max(row.em);
                last.wide = false;
            }
            _ => blocks.push(Block {
                rows: i..i + 1,
                axis: row.axis,
                sides,
                feet: (row.y, row.y),
                em: row.em,
                wide: blocks.len() < WIDE_LINES
                    && row.cells.iter().any(|c| c.start < middle && middle < c.end),
            }),
        }
    }
    let higher =
        |a: &Block, b: &Block| a.axis == b.axis && a.feet.1 > b.feet.0 + 0.5 * a.em.max(b.em);
    let below = |a: &Block, b: &Block| higher(a, b) && overlap(a.sides, b.sides) >= a.em;
    let wide = (0..blocks.len()).filter(|&i| blocks[i].wide);
    for i in wide.collect::<Vec<_>>() {
        // The highest feet on the two sides of its middle, and of what stands right below that.
        let middle = (blocks[i].sides.0 + blocks[i].sides.1) / 2.;
        let [mut left, mut right, mut between] = [f32::NEG_INFINITY; 3];
        let under = blocks.iter().take(WIDE_LINES);
        for block in under.filter(|b| below(&blocks[i], b)) {
            let side = match block.sides {
                (_, end) if end < middle => &mut left,
                (start, _) if start > middle => &mut right,
                _ => &mut between,
            };
            *side = side.max(block.feet.0);
        }
        blocks[i].wide = left.min(right) > between;
    }
    let above = |a: &Block, b: &Block| {
        let width = |b: &Block| b.sides.1 - b.sides.0;
        let half = higher(a, b) && 2. * overlap(a.sides, b.sides) >= width(a).min(width(b));
        half || a.wide && below(a, b)
    };
    // A line painted right after the one that it goes on below.
    let goes_on = |a: &Block, b: &Block| above(a, b) && a.feet.1 - b.feet.0 < 3. * a.em.max(b.em);
    let mut moved = false;
    let mut looks = 0;
    let mut at = 1;
    while at < blocks.len() {
        looks += at;
        if looks > MAX_LOOKS {
            return None;
        }
        let Some(to) = blocks[..at].iter().position(|b| above(&blocks[at], b)) else {
            at += 1;
            continue;
        };
        // What was painted after it and belongs there too, and the lines of a column as a whole.
        let later = blocks[at + 1..]
            .iter()
            .take_while(|b| higher(b, &blocks[to]));
        let later = at + later.count();
        looks += (later - at) * (at - to);
        let joins = |i: &usize| blocks[to..at].iter().any(|b| above(&blocks[*i], b));
        let last = (at..=later).rev().find(joins)?;
        let next = blocks[last..=later].windows(2);
        let end = last + next.take_while(|two| goes_on(&two[0], &two[1])).count() + 1;
        let before = blocks[to + 1..=at].windows(2).rev();
        let start = at - before.take_while(|two| goes_on(&two[0], &two[1])).count();
        // A foot painted first goes behind the lines above it, and behind the other columns of the
        // page too if no line goes on below into it.
        let foot = blocks[to..start].iter();
        let foot = to + foot.take_while(|b| !higher(b, &blocks[to])).count();
        let top = blocks[to..foot]
            .iter()
            .max_by(|a, b| a.feet.0.total_cmp(&b.feet.0))?;
        let apart = |b: &Block| higher(b, top) && !goes_on(b, top);
        let (from, end) = if blocks[foot..=later].iter().all(apart) {
            (foot, later + 1)
        } else if blocks[foot..end].iter().all(|b| higher(b, top)) {
            (foot, end)
        } else {
            (start, end)
        };
        // Nothing comes between two lines of a paragraph but what stands there. What stands above
        // all of it goes before it, and a column beside it stays behind it.
        let lines = blocks[..=to].windows(2).rev();
        let head = to - lines.take_while(|two| goes_on(&two[0], &two[1])).count();
        let mut place = to;
        if head < to && !above(&blocks[to - 1], &blocks[from]) {
            if !blocks[from..end].iter().all(|b| higher(b, &blocks[head])) {
                at += 1;
                continue;
            }
            place = head;
        }
        blocks[place..end].rotate_left(from - place);
        moved = true;
        at = place + 1;
    }
    moved.then(|| blocks.into_iter().flat_map(|b| b.rows).collect())
}

/// `painted` is a second reading of the page.
pub(super) fn recover(
    spans: &[TextSpan],
    current: &str,
    values: &pdf_numbers::Values,
    painted: impl FnOnce() -> Option<String>,
    links: impl FnOnce() -> Links,
) -> Option<String> {
    let digits = |s: &&TextSpan| s.text.bytes().any(|c| c.is_ascii_digit());
    if !(10..=5000).contains(&spans.len()) || spans.iter().filter(digits).take(3).count() < 3 {
        return None;
    }
    let view = current;
    let (current, addresses) = links::apart(view);
    let current = current.as_ref();
    if current.len() > 64_000
        || current.contains("](")
        || current.contains("<table")
        || current
            .chars()
            .any(|c| matches!(c, '\u{0590}'..='\u{08ff}'))
    {
        return None;
    }
    let mut rows = filled(lines(spans, current)?);
    let painted = LazyCell::new(painted);
    let keys = Keys::of(current);
    let second = LazyCell::new(|| {
        let lines = painted.as_deref().unwrap_or_default().lines();
        let keys = lines.map(|line| clean_key(&displayed(line)));
        keys.collect::<Vec<_>>().join("\n")
    });
    let whole = |key: &str| second.contains(key);
    // The second reading knows better which column a text belongs to.
    let behind = |left: &Line, right: &Line| {
        let key = clean_key(&(left.string(" ") + &right.string(" ")));
        key.len() >= 7 && keys.run().contains(&key) && (painted.is_none() || whole(&key))
    };
    // Whether one of the readings has a line in which the second text follows the first one.
    let first = LazyCell::new(|| {
        let keys = current.lines().map(|line| clean_key(&displayed(line)));
        keys.collect::<Vec<_>>().join("\n")
    });
    let led = |label: &Line, row: &Line| {
        let (label, row) = (clean_key(&label.string(" ")), clean_key(&row.string(" ")));
        let before = |keys: &str, at: usize| {
            keys[..at]
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .contains(&label)
        };
        let has = |keys: &str| {
            keys.match_indices(&row)
                .take(ALIKE)
                .any(|(at, _)| before(keys, at))
        };
        !row.is_empty() && (has(&first) || has(&second))
    };
    let mut table = bands(&rows, &keys, whole);
    if table.is_none()
        && let Some(into) = flanks(&rows, behind, led)
    {
        let other: Vec<_> = gathered(rows.clone(), &into)
            .into_iter()
            .flatten()
            .collect();
        table = bands(&other, &keys, whole);
        if table.is_some() {
            rows = other;
        }
    }
    let mut table = if let Some(table) = table {
        table
    } else {
        rows = wrapped(rows);
        bands(&rows, &keys, whole)?
    };
    if let Some(into) = flanks(&rows, behind, led) {
        let gathered = gathered(rows, &into).into_iter().zip(table);
        let left = gathered.filter_map(|(row, inside)| Some((row?, inside)));
        (rows, table) = left.unzip();
    }
    rows = mended(rows, &mut table, whole);
    rows = extended(rows, &mut table);
    rows.iter_mut().for_each(Line::sign_amounts);
    // A producer can paint the caption and column labels last. Move that
    // group only on a single table with at least three aligned columns.
    // Keep any wrapped first label with its values and leave other axes alone.
    let first = table.iter().position(|&t| t)?;
    let last = table.iter().rposition(|&t| t)?;
    let top = &rows[first];
    let above = |r: &Line| r.axis == top.axis && r.y > top.y;
    let start = rows.iter().position(|r| r.axis == top.axis)?;
    let tail = rows.iter().rposition(|r| !above(r))? + 1;
    if last < tail
        && !table[first..last].contains(&false)
        && let Some(labels) = rows[tail..].iter().find(|r| r.matches(top))
        && rows[start..first]
            .iter()
            .all(|r| above(r) && r.y < labels.y)
    {
        let n = rows.len() - tail;
        rows[tail..].sort_by(|a, b| b.y.total_cmp(&a.y));
        for line in rows[tail..].chunk_by_mut(|a, b| a.y - b.y < 0.35 * a.em) {
            line.sort_by(|a, b| a.cells[0].start.total_cmp(&b.cells[0].start));
        }
        rows[start..].rotate_right(n);
        table[start..].rotate_right(n);
    }
    // Each table has a number of its own, also where two of them come to stand together.
    let mut count = 0;
    let mut table: Vec<_> = (0..table.len())
        .map(|i| {
            count += usize::from(table[i] && (i == 0 || !table[i - 1]));
            table[i].then_some(count)
        })
        .collect();
    if let Some(order) = downward(&rows, &table) {
        let mut painted: Vec<_> = rows.into_iter().map(Some).collect();
        rows = order.iter().filter_map(|&i| painted[i].take()).collect();
        table = order.iter().map(|&i| table[i]).collect();
    }
    for row in &mut rows {
        row.entry = row.digits && entry(&row.string(" "));
    }
    if !addresses.is_empty() {
        let links = links();
        let upright = rows.iter_mut().filter(|row| row.axis == 0);
        upright.for_each(|row| row.link(&links, &addresses));
    }
    // Only the table is read in the order of its rows. The lines around it stay the paragraphs that
    // they are, with their headings and stressed words.
    let known = [painted.as_deref().unwrap_or_default(), view].map(paragraphs);
    let keyed = |row: &Line| (bare(&row.string(" ")), row.shown(" "));
    let lines: Vec<_> = rows.iter().map(keyed).collect();
    // The lines above the first row with columns are none of the table.
    let mut above = true;
    let free = rows.iter().zip(&table).map(|(row, &inside)| {
        above = inside.is_none() || above && row.cells.len() < 2;
        above
    });
    let views = [view, painted.as_deref().unwrap_or_default()];
    let free: Vec<_> = free.collect();
    let mut titles = titles(&lines, &free, views);
    halves(&lines, &free, &known, &mut titles);
    let headings = |text: &str| -> Vec<String> {
        let lines = text.lines().filter(|line| line.starts_with('#'));
        lines.map(clean_key).filter(|key| !key.is_empty()).collect()
    };
    let holds = |titles: &[String], heading: &str| titles.iter().any(|t| t.contains(heading));
    // One that only one of the two readings shows can be a row of the table.
    let mut wanted = headings(current);
    if let Some(other) = painted
        .as_deref()
        .map(|other| headings(&links::apart(other).0))
    {
        wanted.retain(|heading| holds(&other, heading));
    }
    let painted_run = LazyCell::new(|| {
        let other = displayed(painted.as_deref().unwrap_or_default());
        clean_key(&other)
    });
    let mut asides = labelled(&rows, &lines, &free, |label, text| {
        let key = clean_key(label) + &clean_key(text);
        key.len() >= 7 && (keys.run().contains(&key) || painted_run.contains(&key))
    });
    if !wanted.is_empty() {
        let lines = views.into_iter().flat_map(str::lines).map(str::trim);
        let lines = lines.filter(|line| line.starts_with('#')).take(TITLES);
        let known: Vec<_> = lines.map(|title| (letters(title), title)).collect();
        for (i, row) in rows.iter().enumerate().filter(|&(i, _)| free[i]) {
            let found = beside(row, &known).filter(|found| {
                let mut keys = found.iter().map(|title| clean_key(&links::apart(title).0));
                keys.any(|key| wanted.contains(&key))
            });
            asides.extend(found.map(|found| (i, found.join("\n\n"))));
        }
    }
    let plain = |from: usize, to: usize, text: &mut String| {
        let mut at = from;
        let mut last = "";
        while at < to {
            let title = titles.get(&at).copied();
            let title = title.or_else(|| asides.get(&at).map(String::as_str));
            let title = title.map(|title| (vec![title], 1));
            let whole = |(found, count): &(Vec<&str>, usize)| {
                let shown = found.iter().flat_map(|text| links::apart(text).1);
                let shown: HashSet<_> = shown.collect();
                let mut own = lines[at..at + count]
                    .iter()
                    .map(|line| links::apart(&line.1).1);
                own.all(|own| own.is_subset(&shown))
            };
            let paragraphs = || {
                [false, true].into_iter().find_map(|within| {
                    let found = known.iter().map(|k| read(&lines[at..to], k, within));
                    let found: Vec<_> = found.flatten().collect();
                    // One of the readings can have a text without its links.
                    let linked = found.iter().position(whole).unwrap_or(0);
                    found.into_iter().nth(linked)
                })
            };
            let alone = || {
                let folded = Some(&rows[at].folded).filter(|folded| !folded.is_empty())?;
                known.iter().find_map(|known| alone(folded, known))
            };
            let own = || (vec![lines[at].1.as_str()], 1);
            let title = title.or_else(|| Some((alone()?, 1)));
            let title = title.or_else(paragraphs).filter(|(found, count)| {
                let own: Vec<_> = lines[at..at + count].iter().map(|l| l.1.as_str()).collect();
                !found.iter().any(|text| text.starts_with('#')) || !glued(found, &own)
            });
            let (found, count) = title.unwrap_or_else(own);
            at += count;
            let found = found.into_iter().filter(|text| !text.is_empty());
            for (i, paragraph) in found.enumerate() {
                // The number of a page stands right of the last line of its title.
                if i > 0 && bare(paragraph).bytes().all(|b| b.is_ascii_digit()) {
                    text.push(' ');
                } else if !last.is_empty() {
                    let list = [last, paragraph].iter().all(|line| line.starts_with("- "));
                    text.push_str(if list { "\n" } else { "\n\n" });
                }
                text.push_str(paragraph);
                last = paragraph;
            }
        }
    };
    let mut text = String::new();
    // Bytes that only show where a row has no value.
    let mut blank = 0;
    let mut at = 0;
    while at < rows.len() {
        let same = |t: &&Option<usize>| t.is_some() && **t == table[at];
        let end = at + table[at..].iter().take_while(same).count();
        if at > 0 {
            text.push_str("\n\n");
        }
        // The entries of a table of contents are lines, however their fields are painted.
        if end > at && listed(rows[at..end].iter().map(|row| row.string(" "))) {
            let first = at;
            while at < end {
                if at > first {
                    text.push_str("\n\n");
                }
                let more = (at + 1..end).take_while(|&i| contents::goes_on(&rows, i));
                let next = at + 1 + more.count();
                if rows[next - 1].entry {
                    let lines: Vec<_> = rows[at..next].iter().map(|r| r.shown(" ")).collect();
                    text.push_str(&lines.join(" "));
                } else {
                    plain(at, next, &mut text);
                }
                at = next;
            }
            continue;
        }
        // Titles above the first row with columns are lines of text.
        let titles = rows[at..end].iter().take_while(|r| r.cells.len() < 2);
        let first = at + titles.count();
        let grid = columns(&rows[first..end]);
        let steps = |(_, width): &(_, usize)| stepped(&rows[first..end], *width);
        let steps = grid.as_ref().is_some_and(steps);
        if let Some((places, width)) = grid.filter(|_| !steps) {
            if first > at {
                plain(at, first, &mut text);
                text.push_str("\n\n");
            }
            for (i, row) in places.into_iter().enumerate() {
                text.push_str(match i {
                    0 => "|",
                    _ => "\n|",
                });
                let mut cells = row.into_iter().peekable();
                for k in 0..width {
                    text.push(' ');
                    match cells.next_if(|(at, _)| *at == k) {
                        Some((_, cell)) => escape(&cell, &mut text),
                        None => blank += 3,
                    }
                    text.push_str(" |");
                }
                if i == 0 {
                    let from = text.len();
                    text.push_str("\n|");
                    text.push_str(&" --- |".repeat(width));
                    blank += text.len() - from;
                }
            }
            at = end;
            continue;
        }
        if end > at && !steps && tabular(&rows[at..end]) {
            for (i, row) in rows[at..end].iter().enumerate() {
                text.push_str(if i > 0 { "\n| " } else { "| " });
                for (j, cell) in row.cells.iter().enumerate() {
                    if j > 0 {
                        text.push_str(" | ");
                    }
                    escape(cell.shown(), &mut text);
                }
                text.push_str(" |");
            }
            at = end;
            continue;
        }
        let end = end.max(at + table[at..].iter().take_while(|t| t.is_none()).count());
        plain(at, end, &mut text);
        at = end;
    }
    let mut gone: Vec<_> = {
        let written = links::apart(&text).1;
        let gone = addresses
            .iter()
            .filter(|&address| !written.contains(address));
        gone.copied().collect()
    };
    gone.sort_unstable();
    let text = relinked(text, &gone)?;
    let linked = links::joined(&text).unwrap_or(text);
    let text = links::apart(&linked).0;
    // No heading goes into the table.
    let titles = headings(&text);
    // The first view can join two numbers of a row to one that the page does not show.
    let shown = pdf_numbers::Values::in_text(current);
    let lost = |(value, _): (&str, usize)| values.contains(value);
    if text.len() - blank > current.len() * 3
        || !wanted.iter().all(|heading| holds(&titles, heading))
        || !pdf_evidence::keeps_words(current, &text)
        || values.missing(&text) > values.missing(current)
        || shown.absent(&text).any(lost)
    {
        return None;
    }
    let digits = |t: &str| {
        let mut hist = [0usize; 10];
        for c in t.bytes().filter(u8::is_ascii_digit) {
            hist[(c - b'0') as usize] += 1;
        }
        hist
    };
    if digits(current)
        .iter()
        .zip(digits(&text))
        .any(|(a, b)| *a > b)
        // A converter can place a row inside its inferred grid and again in
        // adjacent prose. Only discard a duplicate if each original digit
        // run is still separately visible and all protected amounts survive.
        && !(current.contains("|---") && preserves_runs(current, &text, &rows))
    {
        return None;
    }
    drop(text);
    Some(linked)
}

/// The text with a link on the words of each of these addresses. The second reading leaves an
/// address that the page shows without a link. None if the text does not show one of them.
fn relinked(mut text: String, addresses: &[&str]) -> Option<String> {
    let part = |c: char| c.is_alphanumeric() || "[]()/@-_.%".contains(c);
    for address in addresses {
        let shown = address.strip_prefix("mailto:").unwrap_or(address);
        let alone = |&(at, _): &(usize, &str)| {
            let after = || text[at + shown.len()..].trim_start_matches('.');
            !text[..at].ends_with(part) && !after().starts_with(part)
        };
        let (at, _) = text.match_indices(shown).find(alone)?;
        text.replace_range(at..at + shown.len(), &format!("[{shown}]({address})"));
    }
    Some(text)
}

/// Writes a cell as the other readers of a page do: only its bars have a backslash.
fn escape(cell: &str, text: &mut String) {
    text.push_str(&cell.replace('|', "\\|"));
}

/// Whether each number of a view is in the text of these lines too. One that the view has put
/// together from the end of a line and the beginning of another one is none.
fn preserves_runs(before: &str, after: &str, rows: &[Line]) -> bool {
    let digit = |c: char| c.is_ascii_digit();
    let split = |c: char| !digit(c);
    let runs: HashSet<_> = after.split(split).filter(|s| !s.is_empty()).collect();
    let (mut ends, mut starts) = (HashSet::new(), HashSet::new());
    let lines: Vec<String> = rows.iter().map(|row| row.string(" ")).collect();
    for line in &lines {
        ends.insert(&line[line.trim_end_matches(digit).len()..]);
        starts.insert(&line[..line.len() - line.trim_start_matches(digit).len()]);
    }
    let glued = |run: &str| {
        let mut parts = (1..run.len()).map(|at| run.split_at(at));
        run.len() <= GLUED_DIGITS && parts.any(|(a, b)| ends.contains(a) && starts.contains(b))
    };
    before
        .split(split)
        .filter(|s| !s.is_empty())
        .all(|v| runs.contains(v) || glued(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of the page with these pieces.
    fn printed(cells: &[(f32, f32, &str)], y: f32, em: f32) -> Line<'static> {
        let cell = |&(start, end, text): &(f32, f32, &str)| Cell {
            start,
            end,
            ink: (start, end),
            runs: vec![],
            text: text.to_owned(),
            linked: None,
        };
        Line {
            axis: 0,
            y,
            em,
            cells: cells.iter().map(cell).collect(),
            at: 0,
            digits: cells
                .iter()
                .any(|c| c.2.contains(|c: char| c.is_ascii_digit())),
            entry: false,
            folded: vec![],
        }
    }

    /// The rows of a list with a rank, the points, a name, a year and a prize.
    const RANKS: [[&str; 5]; 5] = [
        ["1", "99", "Urs Keller", "1955", "100.00"],
        ["2", "98", "Daniel Gygi", "1958", "80.00"],
        ["3", "97", "Mario Meier", "1960", "60.00"],
        ["4", "95", "Hans Kunz", "1968", "40.00"],
        ["5", "91", "Peter Vogt", "1965", "20.00"],
    ];

    #[test]
    fn rows_that_the_view_ends_wrongly_are_those_of_a_table() {
        let places = [
            (50., 55.),
            (80., 90.),
            (110., 200.),
            (260., 280.),
            (400., 430.),
        ];
        let row = |(i, texts): (usize, &[&str; 5])| {
            let cells = places.iter().zip(texts).map(|(&(a, b), &t)| (a, b, t));
            printed(&cells.collect::<Vec<_>>(), 700. - 14. * i as f32, 9.)
        };
        let rows: Vec<_> = RANKS.iter().enumerate().map(row).collect();
        let whole = RANKS.map(|row| row.join(" "));
        // The rank of the next row stands at the end of the row before.
        let text = whole.join(" ");
        let ends = |ranks: &[&str]| {
            let cut = |text: String, rank: &&str| {
                text.replace(&format!("0 {rank} 9"), &format!("0 {rank}\n\n9"))
            };
            let first = ranks.iter().fold(text.clone(), cut);
            whole.iter().fold(first, |text, row| {
                text.replace(&format!(" {row}"), &format!("\n\n{row}"))
            })
        };
        let view = ends(&["2", "3", "4", "5"]);
        assert!(
            view.starts_with("1 99 Urs Keller 1955 100.00 2\n\n98 Daniel"),
            "{view}"
        );
        assert_eq!(
            bands(&rows, &Keys::of(&view), |_| false),
            Some(vec![true; 5])
        );
        // Another reading has the rows of the table.
        assert_eq!(bands(&rows, &Keys::of(&view), |_| true), None);
        // Two rows alone can be the end of a paragraph.
        let view = ends(&["2", "3"]);
        assert_eq!(bands(&rows, &Keys::of(&view), |_| false), None, "{view}");
        for view in [whole.join("\n\n"), whole.join(" ")] {
            assert_eq!(bands(&rows, &Keys::of(&view), |_| false), None);
        }
        let table = RANKS
            .map(|row| format!("| {} |", row.join(" | ")))
            .join("\n");
        assert_eq!(bands(&rows, &Keys::of(&table), |_| false), None);
    }

    #[test]
    fn typed_words_are_no_cells_but_rows_of_any_length_with_wide_gaps_are() {
        // In type of one width words stand below each other by chance.
        let typed = [
            "from 3 May on the boats of this town may land",
            "at the 2nd pier too but only when the big one",
            "for 40 of them is full. They pay as much here",
            "as in 1955 and the men who help get one pound",
            "a day from the 6 owners who have more than 10",
        ];
        // A calendar has a month, days off or a note in some of its rows only.
        let calendar = [
            &[
                (50, "AUGUST"),
                (140, "2-11"),
                (200, "MON-WED"),
                (290, "Plans"),
                (480, "14"),
            ][..],
            &[(140, "12"), (200, "THURS"), (290, "First day of school")],
            &[
                (50, "SEPTEMBER"),
                (140, "6"),
                (200, "MON"),
                (290, "Labor day"),
                (480, "21"),
                (520, "1"),
            ],
            &[(140, "30"), (200, "THURS"), (290, "Reports go home")],
            &[
                (50, "OCTOBER"),
                (140, "11"),
                (200, "MON"),
                (290, "Holiday"),
                (480, "20"),
                (520, "1"),
            ],
            &[(140, "22"), (200, "FRI"), (290, "End of the first quarter")],
        ];
        let line = |(i, words): (usize, Vec<(f32, &str)>)| {
            let cells = words
                .iter()
                .map(|&(x, word)| (x, x + 5.4 * word.len() as f32, word));
            printed(&cells.collect::<Vec<_>>(), 700. - 14. * i as f32, 9.)
        };
        let words = |line: &'static str| {
            let start = line.as_ptr() as usize;
            let place =
                move |word: &'static str| (word.as_ptr() as usize - start) as f32 * 5.4 + 50.;
            line.split(' ')
                .map(|word| (place(word), word))
                .collect::<Vec<_>>()
        };
        let typed: Vec<_> = typed.map(words).into_iter().enumerate().map(line).collect();
        let rows = calendar.map(|row| row.iter().map(|&(x, word)| (x as f32, word)).collect());
        let calendar: Vec<_> = rows.into_iter().enumerate().map(line).collect();
        for (rows, found) in [(typed, None), (calendar, Some(vec![true; 6]))] {
            assert!(
                rows.windows(2)
                    .filter(|two| two[0].matches(&two[1]))
                    .count()
                    > 2
            );
            // The view goes over the ends of the lines and ends in the middle of them.
            let words = rows
                .iter()
                .map(|row| row.string(" "))
                .collect::<Vec<_>>()
                .join(" ");
            let words: Vec<_> = words.split(' ').collect();
            let view = words
                .chunks(4)
                .map(|part| part.join(" "))
                .collect::<Vec<_>>()
                .join("\n\n");
            assert_eq!(bands(&rows, &Keys::of(&view), |_| false), found, "{view}");
        }
    }

    #[test]
    fn a_title_that_one_view_has_whole_is_found_by_its_lines() {
        let line = |text: &str| (bare(text), text.to_owned());
        let found = |lines: &[&str], views: [&str; 2]| {
            let lines: Vec<_> = lines.iter().copied().map(line).collect();
            let found = titles(&lines, &vec![true; lines.len()], views);
            let mut found: Vec<_> = found.into_iter().map(|(i, t)| (i, t.to_owned())).collect();
            found.sort();
            found
        };
        let whole = |i: usize, title: &str| (i, title.to_owned());
        let title = "# Debts of the Towns Northern Districts";
        let parts = ["Debts of the Towns", "Northern Districts", "in crowns"];
        let pieces = "# Debts of the Towns\n# Northern Districts";
        assert_eq!(
            found(&parts, [title, pieces]),
            [whole(0, title), whole(1, "")]
        );
        assert_eq!(
            found(&parts, [pieces, title]),
            [whole(0, title), whole(1, "")]
        );
        // A line stands between them.
        let parts = ["Debts of the Towns", "in crowns", "Northern Districts"];
        assert_eq!(
            found(&parts, [title, pieces]),
            [whole(0, title), whole(2, "")]
        );
        // The first line of two titles is the same one.
        let parts = [
            "Debts of the Towns",
            "Northern Districts",
            "Debts of the Towns",
            "at Sea",
        ];
        let views = [
            "# Debts of the Towns Northern Districts\n# Debts of the Towns at Sea",
            "",
        ];
        let other = "# Debts of the Towns at Sea";
        let both = [whole(0, title), whole(1, ""), whole(2, other), whole(3, "")];
        assert_eq!(found(&parts, views), both);
        // The first view ends the title within a sentence that is one of its own.
        let parts = ["Motto:", "Who has no peace", "is not at home"];
        let views = [
            "# Motto: Who has no peace",
            "# Motto:\n# Who has no peace is not at home",
        ];
        assert_eq!(
            found(&parts, views),
            [whole(1, "# Who has no peace is not at home"), whole(2, "")]
        );
    }

    #[test]
    fn titles_that_share_a_line_have_all_of_its_words() {
        let lines = [
            "The Free Harbour Town by the Lake",
            "Office for the Higher Schools",
            "College of the Lake 2 Hochschule am See 2",
        ];
        let (one, two) = lines[2].split_at(22);
        let one = format!("# {} {} {}", lines[0], lines[1], one.trim_end());
        assert!(!glued(&[&one, &format!("# {two}")], &lines));
        // The names of three narrow columns are no title.
        let names = ["Name Day of birth", "Town Street", "Mark of the school"];
        assert!(glued(&["## NameDay TownStreet Markof"], &names));
    }

    #[test]
    fn a_sentence_that_one_view_has_whole_is_written_at_its_first_line() {
        let found = |lines: &[&str], views: [&str; 2]| {
            let keyed = |text: &&str| (bare(text), (*text).to_owned());
            let lines: Vec<_> = lines.iter().map(keyed).collect();
            let (known, mut found) = (views.map(paragraphs), HashMap::new());
            halves(&lines, &vec![true; lines.len()], &known, &mut found);
            let mut found: Vec<_> = found.into_iter().map(|(i, t)| (i, t.to_owned())).collect();
            found.sort();
            found
        };
        let halves = [
            "The miller went to the gate with a lamp and",
            "found it open in the night.",
        ];
        let whole = halves.join(" ");
        // The name of a table was painted between them.
        let lines = [halves[0], "Wheels", halves[1]];
        assert_eq!(
            found(&lines, [&whole, ""]),
            [(0, whole.clone()), (2, String::new())]
        );
        // One of the views tears them.
        let torn = halves.join("\n\n");
        assert_eq!(
            found(&halves, [&torn, &whole]),
            [(0, whole.clone()), (1, String::new())]
        );
        // One of the views goes on with the words of another text. The other one has ended the sentence.
        let lines = [halves[0], halves[1], "a mill with two wheels"];
        let other = format!("{} {}", halves[0], lines[2]);
        assert!(found(&lines, [&whole, &other]).is_empty());
        // Two notes that begin in small letters. One of the views has them as one paragraph.
        let lines = [
            "a no patient is at risk at five years.",
            "b the model did not fit the other data.",
        ];
        assert!(found(&lines, [&lines.join("\n\n"), &lines.join(" ")]).is_empty());
        // Nothing shows that the other half, which begins with a capital letter, is one.
        let lines = [halves[0], "Wheels", "Found it open in the night."];
        let other = format!("{} {}", halves[0], lines[2]);
        assert!(found(&lines, [&other, ""]).is_empty());
    }

    #[test]
    fn a_title_above_the_gap_of_two_columns_stands_before_both() {
        let line = |(x0, x1): (f32, f32), y: f32, em: f32| printed(&[(x0, x1, "")], y, em);
        let (left, right) = ((50., 280.), (330., 560.));
        // The left column, the title in the middle of the page, the right column.
        let mut rows: Vec<_> = (0..4)
            .map(|i| line(left, 640. - 14. * i as f32, 9.))
            .collect();
        rows.push(line((205., 405.), 700., 20.));
        rows.extend((0..4).map(|i| line(right, 640. - 14. * i as f32, 9.)));
        let tables = [1, 1, 1, 1, 0, 2, 2, 2, 2].map(|n| (n > 0).then_some(n));
        let first = vec![4, 0, 1, 2, 3, 5, 6, 7, 8];
        assert_eq!(downward(&rows, &tables), Some(first.clone()));
        assert_eq!(downward(&rows, &[None; 9]), Some(first));
        // Two short pieces over the columns with nothing between them are no title of both.
        rows[4] = printed(&[(225., 255., ""), (355., 385., "")], 700., 9.);
        assert_eq!(downward(&rows, &tables), None);
        // A short line at the foot of the left column that reaches into the gap stays there.
        rows[4] = line((205., 300.), 580., 9.);
        assert_eq!(downward(&rows, &tables), None);
    }

    #[test]
    fn the_marks_of_an_axis_are_no_other_number() {
        let line = |text: &str| (bare(text), text.to_owned());
        let lines = ["10", "0"].map(line);
        let known = paragraphs("100\n\n50\n\n10\n\n0");
        for within in [false, true] {
            assert_eq!(read(&lines, &known, within), Some((vec!["10"], 1)));
            assert_eq!(read(&lines[1..], &known, within), Some((vec!["0"], 1)));
        }
    }

    #[test]
    fn a_number_made_of_two_lines_is_not_missed() {
        let lines = [
            "in the years 2000:01–2007:07",
            "3 (13)",
            "45 67",
            "Total 12",
        ]
        .map(|text| printed(&[(50., 200., text)], 700., 9.));
        let keeps =
            |view: &str| preserves_runs(view, "2000:01–2007:07 | 3 (13) | 45 67 | 12", &lines);
        assert!(keeps("in the years 2000:01–2007:073 (13)"));
        assert!(keeps("Total 1245 67"));
        // The two parts stand in one line, or in the other order.
        assert!(!keeps("4567"));
        assert!(!keeps("312"));
    }

    #[test]
    fn a_paragraph_can_end_within_a_row() {
        let view = "The first boat leaves at six.\n\nThe second one [waits](x) for it.\n\nThe third stays.";
        let known = paragraphs(view);
        let lines = |rows: &[&str]| -> Vec<_> {
            let keyed = rows.iter().map(|row| (bare(row), (*row).to_owned()));
            keyed.collect()
        };
        // The lines of a cell are one, and the next cell begins behind them.
        let rows = lines(&[
            "The first boat",
            "leaves at six. The second",
            "one waits for it.",
            "Quay",
        ]);
        assert_eq!(read(&rows, &known, false), None);
        let (found, count) = read(&rows, &known, true).unwrap();
        assert_eq!(count, 3);
        assert_eq!(
            found,
            [
                "The first boat leaves at six.",
                "The second one [waits](x) for it."
            ]
        );
        // What stands behind the end is no paragraph.
        let rows = lines(&["The first boat", "leaves at six. Quay"]);
        assert_eq!(read(&rows, &known, true), None);
        let rows = lines(&["The third", "stays."]);
        assert_eq!(
            read(&rows, &known, false),
            Some((vec!["The third stays."], 2))
        );
    }

    #[test]
    fn the_pieces_of_a_slanted_row_are_joined_if_a_reading_has_them_so() {
        let row = |y: f32, name: &'static str, value: &'static str| {
            [
                printed(&[(50., 90., name), (120., 160., "4 mm")], y, 9.),
                printed(&[(400., 430., value)], y - 5., 9.),
            ]
        };
        let rows = || {
            let rows = [row(700., "Rope", "2.04"), row(680., "Sail", "7.10")];
            rows.into_iter().flatten().collect::<Vec<_>>()
        };
        let texts = |rows: Vec<Line>| -> Vec<_> { rows.iter().map(|r| r.string(" ")).collect() };
        let mut table = vec![true; 4];
        let out = texts(mended(rows(), &mut table, |key| key == "rope4mm204"));
        assert_eq!(out, ["Rope 4 mm 2.04", "Sail 4 mm", "7.10"]);
        assert_eq!(table, [true; 3]);
        // Lines around the table stay as they are painted.
        let mut table = vec![true, false, false, true];
        assert_eq!(texts(mended(rows(), &mut table, |_| true)).len(), 4);
        assert_eq!(table, [true, false, false, true]);
    }

    #[test]
    fn what_is_painted_later_goes_between_two_cells_with_all_its_lines() {
        let row = |y: f32| printed(&[(50., 90., "A8"), (400., 430., "100 m")], y, 9.);
        let piece = |y: f32, text: &'static str| printed(&[(150., 260., text)], y, 9.);
        let texts =
            |rows: Vec<Line>| -> Vec<_> { filled(rows).iter().map(|r| r.string(" ")).collect() };
        let column = vec![
            row(700.),
            row(676.),
            piece(700., "Tube"),
            piece(676., "Rope"),
        ];
        assert_eq!(texts(column), ["A8 Tube 100 m", "A8 Rope 100 m"]);
        // The last line of a head on the row of another one stays with its first line.
        let head = vec![row(700.), piece(711., "Name of"), piece(700., "the goods")];
        assert_eq!(texts(head), ["A8 100 m", "Name of", "the goods"]);
        // One that is painted twice stands there once.
        let twice = vec![
            row(700.),
            piece(700., "Tube"),
            row(640.),
            piece(700., "Tube"),
        ];
        assert_eq!(texts(twice), ["A8 Tube 100 m", "A8 100 m", "Tube"]);
        // What stands beside a row is none of its pieces.
        let beside = vec![row(700.), printed(&[(450., 500., "Quay")], 700., 9.)];
        assert_eq!(texts(beside), ["A8 100 m", "Quay"]);
    }

    #[test]
    fn labels_painted_apart_beside_a_table_go_into_its_rows() {
        let row = |i: u8, cells: &[(f32, f32, &'static str)]| {
            printed(cells, 700. - 12. * f32::from(i), 8.)
        };
        let numbers = [
            (200., 230., "17,310"),
            (260., 290., "21,118"),
            (320., 350., "3.5"),
        ];
        let names = ["Income", "Wages", "Repairs", "Profit"];
        let left = |i: usize| row(i as u8, &[(40., 90., names[i])]);
        let mut rows: Vec<_> = (0..4).map(|i| row(i, &numbers)).collect();
        rows.extend((0..4).map(left));
        let into = |rows: &[Line], behind: bool, led: bool| flanks(rows, |_, _| behind, |_, _| led);
        // The rows have no word of their own.
        let all = vec![None, None, None, None, Some(0), Some(1), Some(2), Some(3)];
        assert_eq!(into(&rows, false, false), Some(all.clone()));
        // Another reading has the labels in these rows already.
        assert_eq!(into(&rows, false, true), None);
        // One row lacks two values, and gets its label all the same.
        rows[2] = row(2, &numbers[1..2]);
        assert_eq!(into(&rows, false, false), Some(all.clone()));
        // The lines of a text beside a table.
        let text = [
            "of the north",
            "and the wages",
            "that were paid",
            "in the year",
        ];
        for (i, line) in text.into_iter().enumerate() {
            rows[4 + i] = row(i as u8, &[(40., 90., line)]);
        }
        assert_eq!(into(&rows, false, false), None);
        // The labels of a second language at the right go there if a reading has them so.
        let named = [(40., 90., "Umsatz"), numbers[0], numbers[1]];
        let mut rows: Vec<_> = (0..4).map(|i| row(i, &named)).collect();
        rows.extend((0..4).map(|i| row(i as u8, &[(420., 470., names[i])])));
        assert_eq!(into(&rows, false, false), None);
        assert_eq!(into(&rows, true, false), Some(all));
        // Most of the lines at this edge stand beside no row.
        for i in 0..5 {
            let y = 694. - 7. * f32::from(i as u8);
            rows.push(printed(&[(420., 470., "Text")], y - 0.5, 1.));
        }
        assert_eq!(into(&rows, true, false), None);
    }

    #[test]
    fn the_lines_of_a_cell_that_are_paragraphs_stand_apart() {
        let lines = ["For every day,", "for all my friends"].map(str::to_owned);
        let known = paragraphs("For every day,\n\n- for all my friends");
        let apart = vec!["For every day,", "- for all my friends"];
        assert_eq!(alone(&lines, &known), Some(apart));
        assert_eq!(
            alone(&lines, &paragraphs("For every day, for all my friends")),
            None
        );
        assert_eq!(alone(&lines, &paragraphs("For every day,")), None);
    }

    #[test]
    fn the_letters_of_a_view_are_those_of_its_lines() {
        let view =
            "# Prices\r\n\n| Straße | 12,5 |\n|---|---|\n| **ÉTÉ** | 7 |\n \n4 °C, *İzmir*\n";
        let keys = Keys::of(view);
        assert_eq!(keys.run(), clean_key(view));
        assert_eq!(keys.lines(), "\nprices\n\nstraße125été7\n\n4ci\u{307}zmir");
        assert_eq!((Keys::of("").run(), Keys::of("").lines()), ("", ""));
    }

    #[test]
    fn a_label_and_its_value_come_together_if_a_reading_has_them_so() {
        let texts = [
            "Report no.:",
            "Customer:",
            "Quay 7",
            "AR-20",
            "CA-459",
            "Eld",
        ];
        let places = [
            (50., 700.),
            (50., 686.),
            (50., 672.),
            (150., 700.),
            (150., 686.),
            (150., 672.),
        ];
        let rows: Vec<_> = texts
            .iter()
            .zip(places)
            .map(|(&text, (x, y))| printed(&[(x, x + 60., text)], y, 9.))
            .collect();
        let lines: Vec<_> = texts.map(|text| (bare(text), text.to_owned())).to_vec();
        let found = labelled(&rows, &lines, &[true; 6], |label, _| {
            label.starts_with("Rep")
        });
        assert_eq!(found.len(), 2);
        assert_eq!((&*found[&0], &*found[&3]), ("Report no.: AR-20", ""));
        let found = labelled(&rows, &lines, &[true; 6], |_, _| true);
        assert_eq!(found.len(), 4);
        assert_eq!((&*found[&1], &*found[&4]), ("Customer: CA-459", ""));
        // The rows of the table keep their cells.
        assert!(labelled(&rows, &lines, &[false; 6], |_, _| true).is_empty());
    }

    #[test]
    fn the_steps_of_a_table_of_contents_are_no_columns() {
        let entries = [(0, 4), (1, 4), (1, 5), (0, 5), (1, 6), (2, 6), (2, 8)];
        let rows = |pages: &[(usize, u32)]| -> Vec<Line<'static>> {
            let row = |(i, &(step, page)): (usize, &(usize, u32))| {
                let x = 50. + 30. * step as f32;
                let mut row = printed(
                    &[(x, x + 10., "1."), (x + 30., x + 90., "Boats")],
                    700. - 14. * i as f32,
                    9.,
                );
                row.cells.extend(printed(&[(500., 510., "")], 0., 9.).cells);
                row.cells[2].text = page.to_string();
                row
            };
            pages.iter().enumerate().map(row).collect()
        };
        let list = rows(&entries);
        let (_, width) = columns(&list).unwrap();
        assert_eq!((width, stepped(&list, width)), (5, true));
        // The rows of a table fill its width, and its values can fall.
        assert!(!stepped(&list, 3));
        let table = rows(&[(0, 4), (1, 9), (1, 5), (0, 5), (1, 6), (2, 6), (2, 8)]);
        assert!(!stepped(&table, width));
        assert!(!stepped(&rows(&entries[..4]), width));
    }

    #[test]
    fn an_address_that_the_page_shows_gets_its_link_back() {
        let text =
            "Write to ann@quay.example, not to joann@quay.example.eu, or see www.quay.example.";
        let linked = relinked(
            text.to_owned(),
            &["mailto:ann@quay.example", "www.quay.example"],
        );
        assert_eq!(
            linked.as_deref(),
            Some(
                "Write to [ann@quay.example](mailto:ann@quay.example), not to joann@quay.example.eu, \
                 or see [www.quay.example](www.quay.example)."
            )
        );
        assert_eq!(
            relinked(text.to_owned(), &["https://quay.example/boats"]),
            None
        );
        assert_eq!(relinked(text.to_owned(), &["quay.example"]), None);
    }
}
