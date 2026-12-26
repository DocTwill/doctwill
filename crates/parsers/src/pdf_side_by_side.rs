//! Three and more columns of text side by side.
//!
//! The first view of a page knows one gutter. On a page with more of them it
//! reads some columns line by line and weaves their sentences into each other.
//! The page is then read once more, column after column. That reading takes the
//! place of a view only if it holds the same letters, digits and signs as often,
//! so that it neither loses nor adds any, and only if its order is the better
//! one: it follows more lines down their column, or it puts fewer of them
//! before a line that stands above them, and it is no worse in the other count.
//! A view that reads each column through two articles, one above the other,
//! follows as many lines as this order and puts many before those above them.
//! The page as it was painted keeps its articles and boxes whole, and a narrow
//! column behind the text, which this order does not tell. So it only gives way to
//! one that follows more lines, and only if it puts lines before those above them,
//! or if it leaves its columns often: at more than one line in ten, and twice as
//! often as this order.
//!
//! The first page of a paper that has a narrow column beside its abstract alone,
//! and its text in two columns below, is such a page too. A view can read it as
//! well, with that column before the abstract, so one line more says nothing there.

use super::compose::{Body, Part};
use super::{links, paint, quietly};
use doctwill_pdf::{PdfDocument, layout::TextSpan, pipeline::converters::may_mark};
use std::collections::HashMap;

/// Lines of a page that are compared with each other. The largest page of a
/// newspaper has about a thousand.
const MAX_LINES: usize = 2_000;

/// The text of a page as it was painted. None if it has a table.
pub(super) fn plain(parts: &[Part]) -> Option<String> {
    let text = |part: &Part| match &part.body {
        Body::Text(text) | Body::Heading(text, _) => Some(text.clone()),
        Body::Table(..) | Body::Region(_) => None,
    };
    let texts: Option<Vec<_>> = parts.iter().map(text).collect();
    Some(texts?.join("\n"))
}

/// A large quotation can appear as two narrow columns if consecutive lines
/// have wide spaces at one position. Require the two paragraphs of the view
/// to be exactly the left and right fragments. A capital or a sentence end
/// inside the run, or a table in either reading, leaves the order alone.
pub(super) fn quotation(
    spans: &[TextSpan],
    view: &str,
    painted: Option<&[Part]>,
    sheet: Option<&crate::pdf_sheet::Sheet>,
) -> Option<String> {
    if !(4..=512).contains(&spans.len()) || view.contains(['|', '\t']) || view.contains("<table") {
        return None;
    }
    let page;
    let view = if let Some(parts) = painted {
        // Consecutive literal blanks inside one run can also be
        // taken for a gutter only by the later reading.
        if !spans.iter().any(|s| s.text.trim().contains("  "))
            || parts.iter().any(|part| part.text().is_none())
        {
            return None;
        }
        page = super::compose::Better::written(parts);
        &page
    } else {
        view
    };
    fn body(s: &str) -> &str {
        s.trim_start_matches('#').trim()
    }
    let paragraphs: Vec<_> = view.split("\n\n").collect();
    let candidates: Vec<_> = paragraphs
        .windows(2)
        .enumerate()
        .filter_map(|(i, pair)| {
            let first = body(pair[0]);
            if first.len() >= 512
                || !first.starts_with(char::is_uppercase)
                || !first.ends_with(char::is_lowercase)
            {
                return None;
            }
            let j = if pair[1].trim().starts_with(char::is_lowercase) {
                i + 1
            } else {
                i + 2
            };
            let second = paragraphs.get(j)?.trim();
            (second.len() < 512 && second.starts_with(char::is_lowercase)).then_some((i, j))
        })
        .take(8)
        .collect();
    if candidates.is_empty() || spans.iter().any(|s| s.is_invisible) {
        return None;
    }
    let mut pieces = paint::pieces(spans)?;
    pieces.sort_by(|a, b| b.y.total_cmp(&a.y).then(a.x0.total_cmp(&b.x0)));
    let level = |a: &paint::Piece, b: &paint::Piece| (a.y - b.y).abs() < 0.2 * a.em;
    let lines: Vec<_> = pieces.chunk_by(level).collect();
    let halves = |row: &[paint::Piece]| match row {
        [x, y] => {
            let gap = y.x0 - x.x1;
            let single = x
                .bits
                .first()
                .zip(y.bits.first())
                .is_some_and(|(a, b)| std::ptr::eq(a.span, b.span));
            if !x.level()
                || !y.level()
                || (x.em - y.em).abs() > 0.1 * x.em
                || x.x1 - x.x0 > 14. * x.em
                || y.x1 - y.x0 > 14. * x.em
                || gap < 0.4 * x.em
                || gap > (x.x1 - x.x0).max(y.x1 - y.x0)
            {
                return None;
            }
            Some((
                x.text().trim().to_owned(),
                y.text().trim().to_owned(),
                single,
            ))
        }
        [x] if x.level() && x.x1 - x.x0 < 32. * x.em => {
            let raw = x.bits.first()?.span.text.trim();
            let (u, v) = raw.split_once("  ")?;
            let v = v.trim_start();
            if v.contains("  ") || u.is_empty() || v.is_empty() {
                return None;
            }
            Some((u.to_owned(), v.to_owned(), true))
        }
        _ => None,
    };
    for (i, j) in candidates {
        let first = body(paragraphs[i]);
        let second = paragraphs[j].trim();
        for (start, line) in lines.iter().enumerate() {
            let Some((u, v, _)) = halves(line) else {
                continue;
            };
            if !first.starts_with(&u) || !second.starts_with(&v) {
                continue;
            }
            let a = &line[0];
            let mut edge = a.x1;
            let (mut left, mut right, mut words) = (Vec::new(), Vec::new(), Vec::new());
            let mut last = a.y;
            let mut previous = None;
            for row in lines.iter().skip(start).take(12) {
                let Some((u, v, single)) = halves(row) else {
                    break;
                };
                let x = &row[0];
                if (a.x0 - x.x0).abs() > a.em
                    || last - x.y > 1.7 * a.em
                    || (a.em - x.em).abs() > 0.1 * a.em
                {
                    break;
                }
                edge = edge.max(row.last()?.x1);
                if !single {
                    let first = x.bits.first()?.span.sequence;
                    let end = row.last()?.bits.last()?.span.sequence;
                    if end <= first || previous.is_some_and(|n| n >= first) {
                        break;
                    }
                    previous = Some(end);
                }
                if !u.ends_with(char::is_lowercase)
                    || !v.starts_with(char::is_lowercase)
                    || !left.is_empty() && !u.starts_with(char::is_lowercase)
                    || right
                        .last()
                        .is_some_and(|s: &String| super::compose::ends_sentence(s))
                {
                    break;
                }
                left.push(u.clone());
                right.push(v.clone());
                words.extend([u, v]);
                last = x.y;
                if left.len() >= 3 && left.join(" ") == first && right.join(" ") == second {
                    // A short inset in the body face needs a frame or
                    // whole lines crossing it both above and below.
                    if previous.is_some() && !paragraphs[i].starts_with('#') {
                        let framed = sheet.is_some_and(|s| {
                            s.boxes()
                                .iter()
                                .any(|r| r.x0 <= a.x0 && r.x1 >= edge && r.y0 < last && r.y1 > a.y)
                        });
                        let across = |s: &&TextSpan| {
                            s.bbox.x < a.x0
                                && s.bbox.right() > edge
                                && super::compose::ends_sentence(s.text.trim())
                        };
                        let above = spans
                            .iter()
                            .filter(across)
                            .any(|s| s.bbox.y > a.y + 2. * a.em);
                        let below = spans
                            .iter()
                            .filter(across)
                            .any(|s| s.bbox.y < last - 2. * a.em);
                        if !(framed || above && below) {
                            break;
                        }
                    }
                    let mut blocks = paragraphs.clone();
                    let mut joined = words.join(" ");
                    let mut end = j + 1;
                    if j > i + 1 {
                        // The same cut can run through a whole line below
                        // the display. Require that exact source run.
                        let Some(right) = paragraphs.get(end) else {
                            break;
                        };
                        let line = format!("{} {}", paragraphs[i + 1].trim(), right.trim());
                        if !spans
                            .iter()
                            .any(|s| s.bbox.y < last && s.text.trim() == line)
                        {
                            break;
                        }
                        joined.push_str("\n\n");
                        joined.push_str(&line);
                        end += 1;
                    }
                    blocks.splice(i..end, [joined.as_str()]);
                    return Some(blocks.join("\n\n"));
                }
            }
        }
    }
    None
}

/// A short panel can hold just a title and one line below it. There is no
/// wrapping to reveal the column, so require agreement of the left edges,
/// type change, and a clear gutter between whole pairs. A row of amounts
/// under table headers has no such evidence from the words.
fn panels(spans: &[TextSpan], view: &str) -> Option<(Vec<TextSpan>, String)> {
    if !(4..=16).contains(&spans.len()) || view.contains(['|', '\t']) || view.contains("<table") {
        return None;
    }
    let mut runs: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    let n = runs.len() / 2;
    if !(2..=4).contains(&n) || n * 2 != runs.len() {
        return None;
    }
    runs.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
    let (titles, values) = runs.split_at_mut(n);
    let em = values[0].font_size;
    for row in [&mut *titles, &mut *values] {
        let y = row[0].bbox.y;
        if row
            .iter()
            .any(|s| s.rotation_degrees != 0. || s.wmode != 0 || (s.bbox.y - y).abs() > 0.4 * em)
        {
            return None;
        }
        row.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
    }
    let words = |text: &str| {
        text.split_whitespace()
            .filter(|s| s.contains(char::is_alphabetic))
            .take(2)
            .count()
    };
    if !values.iter().any(|s| words(&s.text) >= 2) {
        return None;
    }
    let mut edge = f32::MIN;
    let mut order = Vec::with_capacity(2 * n);
    for (&head, &value) in titles.iter().zip(values.iter()) {
        let (a, b) = (head.bbox, value.bbox);
        let larger = head.font_size >= 1.2 * value.font_size;
        let heavier = head.font_weight.is_bold() && !value.font_weight.is_bold();
        let number = !value.text.trim().contains(char::is_whitespace)
            && doctwill_core::Shown::of(&value.text) != doctwill_core::Shown::Text;
        if !(larger || heavier)
            || number
            || head.text.len() > 120
            || words(&head.text) == 0
            || (a.x - b.x).abs() > em
            || !(0.8..7.).contains(&((a.y - b.y) / em))
            || a.x.min(b.x) < edge + 2. * em
        {
            return None;
        }
        edge = a.right().max(b.right());
        order.extend([head.clone(), value.clone()]);
    }
    let wanted: String = order.iter().map(|s| key(&s.text)).collect();
    (key(view) != wanted).then_some((order, wanted))
}

/// Short lists or lines below separate titles lack paragraph wraps.
/// The first pass can put both titles in front, or a later pass may
/// join them. Require a separate left edge and a clear gutter for
/// every column and account for all the text, including the preamble.
fn lists(spans: &[TextSpan], view: &str) -> Option<(Vec<TextSpan>, String)> {
    if !(6..=160).contains(&spans.len())
        || view.contains(['|', '\t'])
        || view.contains("<table")
        || spans
            .iter()
            .any(|s| s.rotation_degrees != 0. || s.wmode != 0 || s.is_invisible)
    {
        return None;
    }
    let mut runs: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    runs.sort_by(|a, b| {
        b.bbox
            .y
            .total_cmp(&a.bbox.y)
            .then(a.bbox.x.total_cmp(&b.bbox.x))
    });
    let first = runs
        .windows(2)
        .take(5)
        .position(|w| (w[0].bbox.y - w[1].bbox.y).abs() < 0.25 * w[0].font_size)?;
    let (above, runs) = runs.split_at_mut(first);
    let em = runs[0].font_size;
    let n = runs
        .iter()
        .take_while(|r| runs[0].bbox.y - r.bbox.y < 0.3 * em)
        .count();
    if !(2..=4).contains(&n) || runs.len() < 3 * n {
        return None;
    }
    let (heads, body) = runs.split_at_mut(n);
    heads.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
    let mut columns = vec![Vec::new(); n];
    for &s in body.iter() {
        let i = heads
            .partition_point(|h| h.bbox.x <= s.bbox.x + 0.6 * em)
            .checked_sub(1)?;
        let h = heads[i];
        let separated =
            h.font_weight.is_bold() && !s.font_weight.is_bold() || h.font_size >= 1.2 * s.font_size;
        if !separated
            || (h.bbox.x - s.bbox.x).abs() > 0.6 * em
            || !s.text.contains(char::is_alphabetic)
            || s.text.len() > 240
            || s.text.contains(['\n', '\r'])
            || s.text.trim_end().ends_with([':', '：'])
        {
            return None;
        }
        columns[i].push(s);
    }
    let mut order = Vec::with_capacity(spans.len());
    order.extend(above.iter().copied().cloned());
    let mut edge = f32::MIN;
    for (&h, lines) in heads.iter().zip(columns) {
        if lines.len() < 2
            || h.bbox.x < edge + 1.5 * em
            || !h.text.contains(char::is_alphabetic)
            || h.text.len() > 160
            || h.text.trim_end().ends_with([':', '：'])
        {
            return None;
        }
        let size = lines[0].font_size;
        if !(0.75..=7.).contains(&((h.bbox.y - lines[0].bbox.y) / size))
            || lines
                .windows(2)
                .any(|w| !(0.75..=2.5).contains(&((w[0].bbox.y - w[1].bbox.y) / size)))
        {
            return None;
        }
        let marked = |s: &&TextSpan| s.text.trim_start().starts_with(|c| may_mark(c) || c == '-');
        let line = |s: &&TextSpan| {
            s.text
                .split_whitespace()
                .filter(|w| w.contains(char::is_alphabetic))
                .nth(1)
                .is_some()
                && !s.text.trim_end().ends_with(['.', '!', '?'])
        };
        if !(lines.iter().all(marked) || lines.len() >= 3 && lines.iter().all(line)) {
            return None;
        }
        edge = lines
            .iter()
            .map(|s| s.bbox.right())
            .fold(h.bbox.right(), f32::max);
        order.push(h.clone());
        order.extend(lines.into_iter().cloned());
    }
    let wanted = order.iter().map(|s| key(&s.text)).collect();
    Some((order, wanted))
}

/// The last line on the left may be an author's note in the body type.
/// Restore only an interrupted column wrap and move the exact printed note
/// after the paragraph it interrupted. A list after a full stop stays put.
fn note(spans: &[TextSpan], view: &str) -> Option<String> {
    let marked = |text: &str| {
        let Some((mark, words)) = text.split_once(char::is_whitespace) else {
            return false;
        };
        let number = mark.trim_matches(['(', ')', '.']);
        let sign = matches!(mark, "*" | "†" | "‡" | "§")
            || mark.ends_with(['.', ')'])
                && (1..=3).contains(&number.len())
                && number.bytes().all(|n| n.is_ascii_digit());
        sign && words.split_whitespace().nth(2).is_some()
    };
    if !(7..=2000).contains(&spans.len()) || view.contains('|') {
        return None;
    }
    let mut notes = spans
        .iter()
        .filter(|s| s.text.len() <= 256 && marked(s.text.trim()));
    let foot = notes.next()?;
    if notes.next().is_some() || foot.rotation_degrees != 0. {
        return None;
    }
    let note = foot.text.trim();
    let (above, rest) = view.split_once(note)?;
    let before = above.trim_end();
    let after = rest.trim_start();
    if rest.contains(note)
        || !before.ends_with(char::is_lowercase)
        || !after.starts_with(char::is_lowercase)
    {
        return None;
    }
    let same = |s: &&TextSpan| {
        s.rotation_degrees == 0. && !s.text.trim().is_empty() && !std::ptr::eq(*s, foot)
    };
    let mut left = spans
        .iter()
        .filter(same)
        .filter(|s| (s.bbox.x - foot.bbox.x).abs() < s.font_size);
    let prior = left.clone().min_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y))?;
    let em = prior.font_size;
    if left.nth(2).is_none()
        || !before.ends_with(prior.text.trim())
        || !(0.7..2.).contains(&((prior.bbox.y - foot.bbox.y) / em))
        || foot.font_size > 1.05 * em
    {
        return None;
    }
    let to_right = |s: &&TextSpan| s.bbox.x > prior.bbox.right().max(foot.bbox.right());
    let right = spans.iter().filter(same).filter(to_right);
    let first = right.clone().max_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y))?;
    if !after.starts_with(first.text.trim())
        || first.bbox.y < prior.bbox.y + 2. * em
        || (first.font_size - em).abs() > 0.1 * em
        || right
            .filter(|s| (s.bbox.x - first.bbox.x).abs() < em)
            .nth(2)
            .is_none()
    {
        return None;
    }
    let at = after.find("\n\n").unwrap_or(after.trim_end().len());
    let (paragraph, tail) = after.split_at(at);
    Some(format!("{before} {paragraph}\n\n{note}{tail}"))
}

/// The view of a page with its columns one after the other. None for a page
/// with fewer columns that has none beside its abstract, or if the view or the
/// page as it was `painted` is as good.
pub(super) fn recover(
    pdf: &PdfDocument,
    page: usize,
    spans: &[TextSpan],
    view: &str,
    painted: Option<&str>,
    first: bool,
) -> Option<String> {
    // A prior reflow can preserve the words but place every title
    // before both lists. Only a complete list layout may supersede it.
    let lists = lists(spans, view);
    if !first && lists.is_none() {
        return None;
    }
    if first
        && painted.is_none()
        && let Some(text) = note(spans, view)
    {
        return Some(text);
    }
    if let Some((_, wanted)) = &lists
        && key(view) == *wanted
        && painted.is_some_and(|s| key(s) != *wanted)
    {
        return Some(view.to_owned());
    }
    let (text, wanted) = match lists.or_else(|| panels(spans, view)) {
        Some((runs, wanted)) => {
            let text =
                quietly(|| pdf.ordered_markdown(page, &Default::default(), runs, (&[], false)))
                    .ok()?
                    .ok()?;
            (text, Some(wanted))
        }
        None => {
            let text = quietly(|| pdf.columns_markdown(page, &Default::default(), spans))
                .ok()?
                .ok()??;
            (text, None)
        }
    };
    let mut text = links::joined(&text).unwrap_or(text);
    crate::pdf_numbers::restore(spans, &mut text);
    let text = crate::pdf_signs::restore(spans, &text).unwrap_or(text);
    let text = crate::pdf_spaces::restore(pdf, page, spans, &text).unwrap_or(text);
    // A link over two lines is one link down a column and two links across the columns.
    let ((now, links), (before, known)) = (links::apart(&text), links::apart(view));
    if letters(&now) != letters(&before) || links != known {
        return None;
    }
    if let Some(wanted) = wanted {
        return (key(&now) == wanted && key(&before) != wanted).then_some(text);
    }
    let lines: Vec<Line> = paint::pieces(spans)?
        .iter()
        .map(|piece| Line {
            left: piece.x0,
            right: piece.x1,
            foot: piece.y,
            size: piece.em,
            key: key(&piece.text()),
        })
        .filter(|line| !line.key.is_empty())
        .collect();
    if lines.len() > MAX_LINES {
        return None;
    }
    let joins = joins(&lines);
    let new = Order::of(&lines, &joins, &now);
    let more = if PdfDocument::has_columns(spans) {
        1
    } else {
        2
    };
    if !new.better(&Order::of(&lines, &joins, &before), more) {
        return None;
    }
    let mends = |old: &str| new.mends(&Order::of(&lines, &joins, old), joins.len());
    painted.is_none_or(mends).then_some(text)
}

/// How often a text holds each character. Blanks, hyphens and the marks of
/// Markdown do not count: words cut at the end of a line are joined in one
/// reading and not in the other. Neither do the signs of a list, which one
/// reading can show as an item where the other one keeps the sign.
pub(super) fn letters(text: &str) -> HashMap<char, usize> {
    let mut count = HashMap::new();
    let marks = |c: &char| matches!(c, '*' | '#' | '-' | '\u{ad}' | '|' | '\\') || may_mark(*c);
    for c in text.chars().filter(|c| !c.is_whitespace() && !marks(c)) {
        *count.entry(c).or_default() += 1;
    }
    count
}

pub(super) fn key(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// A printed line of a column.
struct Line {
    left: f32,
    right: f32,
    foot: f32,
    size: f32,
    key: String,
}

impl Line {
    /// Whether two lines stand one above the other, in the same column.
    fn shares(&self, other: &Self) -> bool {
        let shared = self.right.min(other.right) - self.left.max(other.left);
        2.0 * shared >= (self.right - self.left).min(other.right - other.left)
    }
}

/// Each line joined with the next one below it in its column.
fn joins(lines: &[Line]) -> Vec<String> {
    let join = |line: &Line| {
        let step = |below: &Line| line.foot - below.foot;
        let below = lines
            .iter()
            .filter(|l| step(l) > 0.0 && step(l) <= 3.0 * line.size && line.shares(l))
            .min_by(|a, b| step(a).total_cmp(&step(b)))?;
        Some(format!("{}{}", line.key, below.key))
    };
    // A few letters do not tell a line.
    lines
        .iter()
        .filter_map(join)
        .filter(|join| join.chars().count() >= 12)
        .collect()
}

/// The order of the lines of a page in a text.
struct Order {
    /// Lines that go on with the next line below them in their column.
    followed: usize,
    /// Pairs of lines in one column of which the lower one comes first.
    raised: usize,
}

impl Order {
    /// Whether it is as good in both counts and better in one: it follows at
    /// least `more` lines more. A single pair of lines out of order says nothing.
    fn better(&self, old: &Self, more: usize) -> bool {
        let as_good = self.followed >= old.followed && self.raised <= old.raised;
        as_good && (self.followed >= old.followed + more || self.raised + 1 < old.raised)
    }

    /// Whether it is the better one where the page as it was painted is out of order.
    fn mends(&self, old: &Self, joins: usize) -> bool {
        let left = |order: &Self| joins - order.followed;
        let often = 10 * left(old) > joins && 2 * left(self) <= left(old);
        let better = self.followed > old.followed && self.raised <= old.raised;
        better && (self.raised < old.raised || often)
    }

    fn of(lines: &[Line], joins: &[String], text: &str) -> Self {
        let text = key(text);
        let followed = joins.iter().filter(|join| text.contains(join.as_str()));
        // A short line, or one that the page prints twice, has no place of its own.
        let mut placed: Vec<(usize, &Line)> = lines
            .iter()
            .filter(|line| line.key.chars().count() >= 12)
            .filter_map(|line| {
                let mut found = text.match_indices(&line.key);
                let (at, _) = found.next()?;
                found.next().is_none().then_some((at, line))
            })
            .collect();
        placed.sort_by_key(|(at, _)| *at);
        let raised = placed.iter().enumerate().map(|(n, (_, line))| {
            let above = |(_, later): &&(usize, &Line)| {
                later.foot > line.foot + 0.5 * line.size && line.shares(later)
            };
            placed[n + 1..].iter().filter(above).count()
        });
        Self {
            followed: followed.count(),
            raised: raised.sum(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, Order, joins, key, letters};

    #[test]
    fn a_joined_word_and_a_bold_run_hold_the_same_letters() {
        assert_eq!(
            letters("**Grafi-** **sche** Palette"),
            letters("Palette **Grafische**")
        );
        assert_ne!(letters("note¹ 5"), letters("note1 5"));
        assert_ne!(letters("a, b"), letters("a b"));
    }

    #[test]
    fn a_text_down_the_columns_follows_more_lines_than_one_across_them() {
        let texts = [
            ["the first column begins", "and ends below its start"],
            ["the second column begins", "beside the first of them"],
        ];
        let mut lines = Vec::new();
        for (c, column) in texts.iter().enumerate() {
            for (n, text) in column.iter().enumerate() {
                let left = 60.0 + 200.0 * c as f32;
                lines.push(Line {
                    left,
                    right: left + 180.0,
                    foot: 700.0 - 12.0 * n as f32,
                    size: 9.0,
                    key: key(text),
                });
            }
        }
        let joins = joins(&lines);
        let read = |order: [(usize, usize); 4]| {
            let text: Vec<&str> = order.iter().map(|&(c, n)| texts[c][n]).collect();
            let order = Order::of(&lines, &joins, &text.join(" "));
            (order.followed, order.raised)
        };
        assert_eq!(read([(0, 0), (0, 1), (1, 0), (1, 1)]), (2, 0));
        assert_eq!(read([(0, 0), (1, 0), (0, 1), (1, 1)]), (0, 0));
        assert_eq!(read([(0, 1), (0, 0), (1, 0), (1, 1)]), (1, 1));
    }

    #[test]
    fn an_order_is_better_if_it_is_as_good_in_both_counts_and_better_in_one() {
        let better = |new: (usize, usize), old: (usize, usize), more| {
            let order = |(followed, raised)| Order { followed, raised };
            order(new).better(&order(old), more)
        };
        assert!(better((77, 0), (76, 0), 1));
        assert!(!better((77, 0), (76, 0), 2));
        assert!(better((79, 0), (77, 0), 2));
        for more in [1, 2] {
            assert!(better((107, 0), (107, 228), more));
            assert!(!better((65, 0), (65, 1), more));
            assert!(!better((80, 3), (70, 2), more));
            assert!(!better((69, 0), (70, 40), more));
        }
    }

    #[test]
    fn a_painted_page_gives_way_only_where_it_is_out_of_order() {
        let order = |followed, raised| Order { followed, raised };
        let mends = |new: (usize, usize), old: (usize, usize), joins| {
            order(new.0, new.1).mends(&order(old.0, old.1), joins)
        };
        // It leaves its columns at more than half of the lines.
        assert!(mends((486, 0), (210, 0), 506));
        // It puts lines before those above them.
        assert!(mends((174, 0), (150, 12), 174));
        // As many go on, with a narrow column behind the text.
        assert!(!mends((61, 0), (61, 180), 64));
        // One line more is as good.
        assert!(!mends((167, 0), (166, 0), 167));
        // Both leave the columns about as often.
        assert!(!mends((80, 0), (71, 0), 101));
        assert!(!mends((167, 1), (90, 0), 167));
    }
}
