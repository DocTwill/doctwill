//! Some producers paint one table row at a time, including wrapped values.
//! A page column detector can then split a true row across distant paragraphs.
//! Only trust paint order when several successive rows agree geometrically.
use super::columns::{Gaps, parted};
use super::compose::BULLETS;
use super::{clean_key, paint, pdf_evidence, pdf_numbers};
use doctwill_pdf::layout::TextSpan;
use std::{borrow::Cow, collections::HashMap, ops::Range};

struct Cell<'a> {
    start: f32,
    end: f32,
    /// Where its letters begin and end, without the blanks around them.
    ink: (f32, f32),
    /// Its runs, each with whether it goes on the last word. None if it has several lines.
    runs: Vec<(&'a TextSpan, bool)>,
    text: String,
}

struct Line<'a> {
    axis: i8,
    y: f32,
    em: f32,
    cells: Vec<Cell<'a>>,
    /// The cell painted last.
    at: usize,
    digits: bool,
}

impl Cell<'_> {
    /// Its texts with the columns that they stand over, if it holds values of several columns.
    fn divided(&self, columns: &[(f32, f32)], least: f32) -> Option<Row<'_>> {
        let mut inks: Vec<(f32, f32)> = vec![];
        for &(run, joined) in &self.runs {
            let mut words = paint::words(run)?.into_iter();
            if joined && let (Some(last), Some(next)) = (inks.last_mut(), words.next()) {
                last.1 = last.1.max(next.1);
            }
            inks.extend(words);
        }
        let words: Vec<&str> = self.text.split_whitespace().collect();
        if words.len() != inks.len() {
            return None;
        }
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
    /// before them. The second pass is the same row if its places are free.
    fn place(&self, start: f32, end: f32, em: f32) -> Option<(usize, bool)> {
        let last = &self.cells[self.at];
        let free = |k: usize| self.cells.get(k).is_none_or(|next| end <= next.start);
        if start >= last.start - 0.25 * em && free(self.at + 1) {
            let new = start - last.end >= em * 0.5;
            return Some((self.at + usize::from(new), new));
        }
        let k = self.cells.partition_point(|c| c.start < start);
        (free(k) && (k == 0 || self.cells[k - 1].end <= start)).then_some((k, true))
    }

    fn counted(&self) -> bool {
        self.digits
            && (3..=48).contains(&self.cells.len())
            && self.cells.last().unwrap().end - self.cells[0].start > 10. * self.em
    }

    fn matches(&self, next: &Self) -> bool {
        if self.axis != next.axis
            || !(0.58..=5.0).contains(&((self.y - next.y) / self.em))
            || !(0.75..1.35).contains(&(self.em / next.em))
        {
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
        self.cells
            .iter()
            .map(|v| v.text.as_str())
            .collect::<Vec<_>>()
            .join(divider)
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
/// The most lines of a paragraph, and paragraphs with the same first line to look at.
const PARAGRAPH_LINES: usize = 100;
const ALIKE: usize = 8;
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
                    out.push((0, Cow::Borrowed(&*cell.text)));
                } else {
                    let from = out.last().map_or(0, |last| last.0 + 1);
                    out.push((over(cell, from)?, Cow::Borrowed(&*cell.text)));
                }
            }
            Some(out)
        })
        .collect::<Option<_>>()?;
    Some((places, columns.len()))
}

/// Whether rows without common columns are a table. The words of a text in type of one width can
/// stand below each other by chance: then their number changes from line to line, and few of them
/// are values.
fn tabular(rows: &[Line]) -> bool {
    let mut counts = HashMap::new();
    let (mut cells, mut words) = (0, 0);
    for row in rows.iter().filter(|row| row.cells.len() > 1) {
        let named = |cell: &&Cell| cell.text.contains(char::is_alphabetic);
        *counts.entry(row.cells.len()).or_insert(0) += 1;
        cells += row.cells.len();
        words += row.cells.iter().filter(named).count();
    }
    words * 2 < cells || counts.into_values().any(|count| count * 2 > rows.len())
}

fn lines<'a>(spans: &'a [TextSpan], current: &str) -> Option<Vec<Line<'a>>> {
    let mut visible: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    visible.sort_by_key(|s| s.sequence);
    let plain_no_bold = current.replace("**", "");
    let plain_no_stars = current.replace('*', "");
    let no_bold_tokens: Vec<&str> = plain_no_bold.split_whitespace().collect();
    let no_star_tokens: Vec<&str> = plain_no_stars.split_whitespace().collect();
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
        let place = rows
            .last()
            .filter(|r| r.axis == axis && (r.y - y).abs() <= 0.35 * em)
            .and_then(|r| r.place(x, right, em));
        if place.is_none() {
            rows.push(Line {
                axis,
                y,
                em,
                cells: vec![],
                at: 0,
                digits: false,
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
                let tokens = if pair.contains('*') {
                    &no_bold_tokens
                } else {
                    &no_star_tokens
                };
                joined = tokens.iter().any(|tok| {
                    tok.starts_with(&pair)
                        || tok.ends_with(&pair)
                        || (pair.len() >= 3 && tok.contains(&pair))
                });
            }
            if !joined {
                c.text.push_str(sep);
            }
            c.text.push_str(t);
            c.end = c.end.max(right);
            c.ink.1 = c.ink.1.max(ink(s, x).1);
            c.runs.push((s, joined || sep.is_empty()));
        } else {
            let cell = Cell {
                start: x,
                end: right,
                ink: ink(s, x),
                runs: vec![(s, false)],
                text: t.to_owned(),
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
                if wrap {
                    c.end = c.end.max(next.end);
                    c.ink = (c.ink.0.min(next.ink.0), c.ink.1.max(next.ink.1));
                    c.runs.clear();
                    c.text.push(' ');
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
    // The sign can be a glyph in a font of its own, which has no letter.
    let sign = |c: char| BULLETS.contains(c) || matches!(c, '\u{e000}'..='\u{f8ff}');
    let dash = || {
        text.strip_prefix(['-', '–', '—'])?
            .strip_prefix(char::is_whitespace)
    };
    text.strip_prefix(sign).or_else(dash).unwrap_or(text)
}

/// The letters and signs of a text without blanks, soft hyphens and the marks of a view.
fn bare(text: &str) -> String {
    let left = |c: &char| !c.is_whitespace() && *c != '\u{ad}' && !MARKS.contains(*c);
    text.chars().filter(left).collect()
}

/// The paragraphs and items of a view without its tables, sorted by their letters and signs. Each
/// stands in a line of its own.
fn paragraphs(view: &str) -> Vec<(String, &str)> {
    let lines = view.lines().map(str::trim);
    let plain = lines.filter(|line| !line.starts_with(['|', '<']));
    let keyed = plain.map(|line| (bare(unmarked(line)), line));
    let mut known: Vec<_> = keyed.filter(|(key, _)| !key.is_empty()).collect();
    known.sort();
    known
}

/// The titles of several lines whose lines do not stand one below the other among these: each is
/// written whole at its first line, and its other lines are left out. `free` tells which lines are
/// none of a table.
fn titles<'a>(
    lines: &[(String, String)],
    free: &[bool],
    views: [&'a str; 2],
) -> HashMap<usize, &'a str> {
    let mut found: HashMap<usize, &str> = HashMap::new();
    let headings = views.into_iter().flat_map(str::lines);
    let headings = headings.map(str::trim).filter(|line| line.starts_with('#'));
    for title in headings.take(TITLES) {
        let key = bare(unmarked(title));
        let mut rest = key.as_str();
        let mut parts = Vec::new();
        while !rest.is_empty() && parts.len() < TITLE_LINES {
            let begins = |&i: &usize| !lines[i].0.is_empty() && rest.starts_with(&lines[i].0);
            let new = |i: &usize| free[*i] && !found.contains_key(i) && !parts.contains(i);
            let next = (0..lines.len()).filter(begins).filter(new);
            let Some(next) = next.max_by_key(|&i| lines[i].0.len()) else {
                break;
            };
            rest = &rest[lines[next].0.len()..];
            parts.push(next);
        }
        let apart = parts.windows(2).any(|pair| pair[1] != pair[0] + 1);
        if rest.is_empty() && apart {
            let first = parts.iter().min().copied();
            found.extend(parts.into_iter().map(|i| (i, "")));
            found.extend(first.map(|i| (i, title)));
        }
    }
    found
}

/// The paragraph that begins with the first of these lines and ends with one of them, and how many
/// lines it has.
fn paragraph<'a>(
    lines: &[(String, String)],
    known: &[(String, &'a str)],
) -> Option<(&'a str, usize)> {
    // The hyphen at the end of a line can be gone.
    let stem = |line: &str| line.trim_end_matches('-').len();
    let first = bare(unmarked(&lines.first()?.1));
    let start = &first[..stem(&first)];
    if start.is_empty() {
        return None;
    }
    let from = known.partition_point(|(key, _)| key.as_str() < start);
    let alike = known[from..].iter().take(ALIKE);
    let mut alike = alike.take_while(|(key, _)| key.starts_with(start));
    alike.find_map(|(key, text)| {
        let (mut rest, mut line, mut count) = (key.as_str(), first.as_str(), 1);
        loop {
            let (start, hyphen) = line.split_at(stem(line));
            rest = rest.strip_prefix(start)?;
            rest = rest.strip_prefix(hyphen).unwrap_or(rest);
            if rest.is_empty() {
                return Some((*text, count));
            }
            let next = lines.get(count).filter(|_| count < PARAGRAPH_LINES)?;
            (line, count) = (&next.0, count + 1);
            if line.is_empty() {
                return None;
            }
        }
    })
}

fn bands(rows: &[Line], md: &str) -> Option<Vec<bool>> {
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
    let current = clean_key(md);
    let mut selected = vec![false; rows.len()];
    let mut i = 0;
    while i < rows.len() {
        if !supported[i] {
            i += 1;
            continue;
        }
        let mut end = i;
        let mut count = 0;
        let mut broken = 0;
        for j in i..rows.len() {
            if j > end + 8 || rows[j].axis != rows[i].axis {
                break;
            }
            if supported[j] {
                if j > i && !(0.45..=5.5).contains(&((rows[end].y - rows[j].y) / rows[end].em)) {
                    break;
                }
                end = j;
                count += 1;
                let key = clean_key(&rows[j].string(" "));
                if key.len() >= 7 && !current.contains(&key) {
                    broken += 1;
                }
            }
        }
        if count >= 3 && broken >= 2 && (end - i + 1) <= count * 4 {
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

pub(super) fn recover(
    spans: &[TextSpan],
    current: &str,
    values: &pdf_numbers::Values,
    painted: impl FnOnce() -> Option<String>,
) -> Option<String> {
    if !(10..=5000).contains(&spans.len())
        || current.len() > 64_000
        || current.contains("](")
        || current.contains("<table")
        || current
            .chars()
            .any(|c| matches!(c, '\u{0590}'..='\u{08ff}'))
        || spans
            .iter()
            .filter(|s| s.text.bytes().any(|c| c.is_ascii_digit()))
            .take(3)
            .count()
            < 3
    {
        return None;
    }
    let mut rows = lines(spans, current)?;
    let mut table = if let Some(table) = bands(&rows, current) {
        table
    } else {
        rows = wrapped(rows);
        bands(&rows, current)?
    };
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
    // Only the table is read in the order of its rows. The lines around it stay the paragraphs that
    // they are, with their headings and stressed words.
    let painted = painted();
    let known = [painted.as_deref().unwrap_or_default(), current].map(paragraphs);
    let keyed = |line: String| (bare(&line), line);
    let lines: Vec<_> = rows.iter().map(|row| keyed(row.string(" "))).collect();
    // The lines above the first row with columns are none of the table.
    let mut above = true;
    let free = rows.iter().zip(&table).map(|(row, &inside)| {
        above = !inside || above && row.cells.len() < 2;
        above
    });
    let views = [current, painted.as_deref().unwrap_or_default()];
    let titles = titles(&lines, &free.collect::<Vec<_>>(), views);
    let plain = |from: usize, to: usize, text: &mut String| {
        let mut at = from;
        let mut last = "";
        while at < to {
            let title = titles.get(&at).map(|&title| (title, 1));
            let known = || known.iter().find_map(|k| paragraph(&lines[at..to], k));
            let (paragraph, count) = title.or_else(known).unwrap_or((&lines[at].1, 1));
            at += count;
            if paragraph.is_empty() {
                continue;
            }
            if !last.is_empty() {
                let list = [last, paragraph].iter().all(|line| line.starts_with("- "));
                text.push_str(if list { "\n" } else { "\n\n" });
            }
            text.push_str(paragraph);
            last = paragraph;
        }
    };
    let mut text = String::new();
    // Bytes that only show where a row has no value.
    let mut blank = 0;
    let mut at = 0;
    while at < rows.len() {
        let end = at + table[at..].iter().take_while(|&&t| t).count();
        if at > 0 {
            text.push_str("\n\n");
        }
        // Titles above the first row with columns are lines of text.
        let titles = rows[at..end].iter().take_while(|r| r.cells.len() < 2);
        let first = at + titles.count();
        if let Some((places, width)) = columns(&rows[first..end]) {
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
        if end > at && tabular(&rows[at..end]) {
            for (i, row) in rows[at..end].iter().enumerate() {
                text.push_str(if i > 0 { "\n| " } else { "| " });
                for (j, cell) in row.cells.iter().enumerate() {
                    if j > 0 {
                        text.push_str(" | ");
                    }
                    escape(&cell.text, &mut text);
                }
                text.push_str(" |");
            }
            at = end;
            continue;
        }
        let end = end.max(at + table[at..].iter().take_while(|&&t| !t).count());
        plain(at, end, &mut text);
        at = end;
    }
    // No heading goes into the table. One that only one of the two readings shows can be a row of it.
    let headings = |text: &str| -> Vec<String> {
        let lines = text.lines().filter(|line| line.starts_with('#'));
        lines.map(clean_key).filter(|key| !key.is_empty()).collect()
    };
    let holds = |titles: &[String], heading: &str| titles.iter().any(|t| t.contains(heading));
    let titles = headings(&text);
    let mut wanted = headings(current);
    if let Some(other) = painted.as_deref().map(headings) {
        wanted.retain(|heading| holds(&other, heading));
    }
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
        && !(current.contains("|---") && preserves_runs(current,&text))
    {
        return None;
    }
    Some(text)
}

fn escape(cell: &str, text: &mut String) {
    for v in cell.chars() {
        if matches!(v, '|' | '\\') {
            text.push('\\');
        }
        text.push(v);
    }
}

fn preserves_runs(before: &str, after: &str) -> bool {
    let split = |c: char| !c.is_ascii_digit();
    let runs: std::collections::HashSet<_> = after.split(split).filter(|s| !s.is_empty()).collect();
    before
        .split(split)
        .filter(|s| !s.is_empty())
        .all(|v| runs.contains(v))
}
