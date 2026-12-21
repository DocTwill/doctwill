//! Some producers paint one table row at a time, including wrapped values.
//! A page column detector can then split a true row across distant paragraphs.
//! Only trust paint order when several successive rows agree geometrically.
use super::{clean_key, pdf_evidence, pdf_numbers};
use doctwill_pdf::layout::TextSpan;
use std::collections::HashMap;

struct Cell {
    start: f32,
    end: f32,
    text: String,
}

struct Line {
    axis: i8,
    y: f32,
    em: f32,
    cells: Vec<Cell>,
    digits: bool,
}

impl Line {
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

fn lines(spans: &[TextSpan], current: &str) -> Option<Vec<Line>> {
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
        if rows.last().is_none_or(|r| {
            r.axis != axis
                || (r.y - y).abs() > 0.35 * em
                || r.cells.last().is_some_and(|c| x < c.start - 0.25 * em)
        }) {
            rows.push(Line {
                axis,
                y,
                em,
                cells: vec![],
                digits: false,
            });
        }
        let row = rows.last_mut()?;
        let t = s.text.trim();
        row.digits |= t.bytes().any(|c| c.is_ascii_digit());
        if let Some(c) = row.cells.last_mut()
            && x - c.end < em * 0.5
        {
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
            c.end = c.end.max(x + s.bbox.width);
        } else {
            row.cells.push(Cell {
                start: x,
                end: x + s.bbox.width,
                text: t.to_owned(),
            });
        }
        last = Some(s);
    }
    Some(rows)
}

// Wrapped labels are sometimes painted one cell at a time. Only group
// neighbouring lines if the text advances to a non-overlapping column or
// if it wraps within the current column and returns to the same row band.
fn wrapped(lines: Vec<Line>) -> Vec<Line> {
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
    let headings: HashMap<_, _> = current
        .lines()
        .filter(|l| l.starts_with('#'))
        .map(|l| (clean_key(l), l))
        .collect();
    let mut text = String::new();
    let mut prior = false;
    for (i, row) in rows.iter().enumerate() {
        if !text.is_empty() {
            text.push_str(if table[i] && prior { "\n" } else { "\n\n" });
        }
        prior = table[i];
        if table[i] {
            text.push_str("| ");
            for (j, cell) in row.cells.iter().enumerate() {
                if j > 0 {
                    text.push_str(" | ");
                }
                for v in cell.text.chars() {
                    if matches!(v, '|' | '\\') {
                        text.push('\\');
                    }
                    text.push(v);
                }
            }
            text.push_str(" |");
            if !rows[i].digits
                && (i == 0 || !table[i - 1])
                && row.cells.len() >= 3
                && row
                    .cells
                    .iter()
                    .all(|c| c.text.chars().any(char::is_alphabetic))
                && rows[i + 1..]
                    .iter()
                    .zip(&table[i + 1..])
                    .take_while(|(_, t)| **t)
                    .all(|(r, _)| r.cells.len() == row.cells.len())
            {
                text.push_str("\n|");
                for _ in &row.cells {
                    text.push_str(" --- |");
                }
            }
        } else {
            let line = row.string(" ");
            if let Some(old) = headings.get(&clean_key(&line)) {
                text.push_str(old);
            } else {
                text.push_str(&line);
            }
        }
    }
    if text.len() > current.len() * 3
        || headings.values().any(|v| !text.contains(*v))
        || !pdf_evidence::keeps_words(current, &text)
        || values.missing(&text) > values.missing(current)
        || pdf_numbers::Values::in_text(current).missing(&text) > 0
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

fn preserves_runs(before: &str, after: &str) -> bool {
    let split = |c: char| !c.is_ascii_digit();
    let runs: std::collections::HashSet<_> = after.split(split).filter(|s| !s.is_empty()).collect();
    before
        .split(split)
        .filter(|s| !s.is_empty())
        .all(|v| runs.contains(v))
}
