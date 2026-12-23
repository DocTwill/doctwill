//! The columns of a page that is read from the right.
//!
//! Its first column is the right one, and a line of it begins at its right end. The text
//! of a page can stand beside other text for another reason too: the two halves of a
//! verse and the cells of a table are read row by row.
//!
//! Added by DocTwill.

use crate::layout::TextSpan;
use crate::text::{bidi, rtl_detector::is_rtl_text};
use std::collections::HashMap;

/// The letters and blanks of a line in a column. Half a verse has up to 35.
const PROSE: usize = 40;
/// Verses and tables have text on both sides of the gutter in most of their rows.
const BESIDE: f32 = 0.6;
/// So many lines on each side of a gutter make two columns.
const LINES: usize = 4;
/// How far apart, in points, the baselines of one row can be.
const ROW: f32 = 3.0;
/// The narrowest gap, in points, between two columns or a column and a page number.
const GAP: f32 = 4.0;
/// How far, in points, a line that crosses the gutter reaches on both sides of it.
const ACROSS: f32 = 8.0;
/// No page has more columns of text.
const MOST: usize = 12;
/// So many lines in a column that go on show that it is one.
const STEPS: usize = 5;
/// How far below a line, in the size of its letters, the next one of its text can stand.
const NEXT: f32 = 2.4;
/// Beside each other, columns of text have one width, or almost.
const ALIKE: f32 = 1.3;

/// Whether a text has more than twice as many letters that are read from the right as
/// Latin ones.
pub fn reads_from_right<'a>(texts: impl Iterator<Item = &'a str>) -> bool {
    let (mut right, mut latin) = (0usize, 0usize);
    for c in texts.flat_map(str::chars) {
        right += usize::from(is_rtl_text(c as u32));
        latin += usize::from(c.is_ascii_alphabetic());
    }
    right > latin.max(1) * 2
}

/// The gutter between the first column of a page, at its right, and the second one.
/// `find` looks for it in the mirror, where a line begins at its left end.
pub(crate) fn gutter(spans: &[TextSpan], find: impl Fn(&[TextSpan]) -> Option<f32>) -> Option<f32> {
    if !starts_at_right(spans) {
        return None;
    }
    let (edges, mirrored) = mirrored(spans);
    let seen = find(&mirrored).map(|x| edges - x);
    seen.filter(|x| parts_a_page(spans, *x))
}

/// The gutter of a page on which a table or a picture with words stands across the
/// columns, and hides it from those who look for a clear one. It is the gap that the
/// fewest lines cross, if there are two columns of prose beside it.
pub(crate) fn hidden_gutter(spans: &[TextSpan]) -> Option<f32> {
    let two = |band: &Band| band.has_two() && band.is_prose();
    let gap = starts_at_right(spans)
        .then(|| emptiest_gap(spans))
        .flatten();
    gap.filter(|x| bands(spans, *x).iter().any(two))
}

/// The gutters of a page with three and more columns, from the left, each with the number
/// of lines that cross it.
///
/// The lines of a text are full: they break where the next word has no room. The cells of
/// a table are shorter, or one after the other begins at one height in all columns. Verses
/// that stand in more columns than two have two halves each, and no line of them is short.
pub(crate) fn gutters(spans: &[TextSpan]) -> Vec<(f32, usize)> {
    let found = starts_at_right(spans).then(|| {
        let rows = rows(spans);
        let gutters = gaps(&rows);
        let many = (2..MOST).contains(&gutters.len());
        (many && are_columns(rows, &gutters)).then_some(gutters)
    });
    found.flatten().unwrap_or_default()
}

/// Whether text goes down each of the columns between some gutters.
fn are_columns(rows: Vec<Vec<Part>>, gutters: &[(f32, usize)]) -> bool {
    let mut columns: Vec<Vec<Part>> = Vec::new();
    columns.resize_with(gutters.len() + 1, Vec::new);
    for part in rows.into_iter().flatten() {
        let side = |x: f32| gutters.partition_point(|gutter| gutter.0 < x);
        let middle = (part.from + part.to) * 0.5;
        let column = side(middle);
        // A line that crosses a gutter is a title.
        let from = side((part.from + ACROSS).min(middle));
        if from != column || side((part.to - ACROSS).max(middle)) != column {
            continue;
        }
        match columns[column].last_mut() {
            Some(line) if line.y - part.y <= ROW => {
                if part.to > line.to {
                    (line.to, line.word) = (part.to, part.word);
                }
                line.from = line.from.min(part.from);
            }
            _ => columns[column].push(part),
        }
    }
    let mut widths: Vec<f32> = Vec::new();
    // Where the parts of the text begin that follow another one in their column.
    let mut starts: Vec<Vec<f32>> = Vec::new();
    let mut short = 0;
    for lines in &columns {
        let left = lines.iter().map(|l| l.from).fold(f32::INFINITY, f32::min);
        let right = lines.iter().map(|l| l.to).fold(f32::NEG_INFINITY, f32::max);
        let (mut steps, mut full, mut begins) = (0, 0, Vec::new());
        for pair in lines.windows(2) {
            let [line, next] = pair else { continue };
            let goes_on = line.y - next.y <= NEXT * line.size.max(next.size);
            let is_full = line.from - left < next.word + 0.25 * line.size;
            steps += usize::from(goes_on);
            full += usize::from(goes_on && is_full);
            short += usize::from(!is_full);
            if !(goes_on && is_full) {
                begins.push(next.y);
            }
        }
        if steps < STEPS || 4 * full < 3 * steps {
            return false;
        }
        widths.push(right - left);
        starts.push(begins);
    }
    let widest = widths.iter().copied().fold(0.0, f32::max);
    let one_width = widths.iter().all(|width| widest <= ALIKE * width);
    let in_rows = starts.windows(2).any(|pair| {
        let [a, b] = pair else { return false };
        let at = |y: f32| b.partition_point(|other| *other > y + ROW);
        let same = |y: &&f32| b.get(at(**y)).is_some_and(|other| *other >= **y - ROW);
        let same = a.iter().filter(same).count();
        same > 1 && 2 * same >= a.len().min(b.len())
    });
    let halves = columns.len().is_multiple_of(2) && short == 0;
    one_width && !in_rows && !halves
}

/// The gaps that few lines of a page cross, with the number of these lines.
fn gaps(rows: &[Vec<Part>]) -> Vec<(f32, usize)> {
    let few = rows.len() / 4;
    let parts = || rows.iter().flatten();
    let mut ends: Vec<(f32, bool)> = parts()
        .flat_map(|p| [(p.from, true), (p.to, false)])
        .collect();
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f32, usize)> = Vec::new();
    let mut across = 0usize;
    // The begin of the gap, and the emptiest and widest place in it.
    let mut gap: Option<(f32, (usize, f32, f32))> = None;
    for pair in ends.windows(2) {
        let [(from, begins), (to, _)] = *pair else {
            continue;
        };
        across = match begins {
            true => across + 1,
            false => across.saturating_sub(1),
        };
        if across <= few {
            let place = (across, to - from, (from + to) * 0.5);
            let (begin, best) = gap.unwrap_or((from, place));
            let better = (place.0, -place.1) < (best.0, -best.1);
            gap = Some((begin, if better { place } else { best }));
        } else if let Some((begin, (lines, _, x))) = gap.take() {
            if from - begin >= GAP {
                out.push((x, lines));
            }
        }
    }
    if out.len() > MOST {
        return Vec::new();
    }
    // At the ends of the lines the page is as empty.
    out.retain(|(x, _)| {
        parts().filter(|p| p.to <= *x).take(LINES).count() == LINES
            && parts().filter(|p| p.from >= *x).take(LINES).count() == LINES
    });
    out
}

/// Whether the first column of a page with this gutter is the right one.
pub(crate) fn starts_right_of(spans: &[TextSpan], gutter_x: f32) -> bool {
    starts_at_right(spans) && parts_a_page(spans, gutter_x)
}

/// Whether the text beside a gutter, with no line across it, is read column by column.
pub(crate) fn in_columns(spans: &[TextSpan], gutter_x: f32) -> bool {
    bands(spans, gutter_x).iter().all(Band::in_columns)
}

/// Whether the lines of a page have been read from the right.
fn starts_at_right(spans: &[TextSpan]) -> bool {
    spans.iter().any(|s| s.rtl_place.is_some()) && reads_from_right(spans.iter().map(|s| &*s.text))
}

/// Whether there are two columns beside a gutter somewhere on a page.
fn parts_a_page(spans: &[TextSpan], gutter_x: f32) -> bool {
    let two = |band: &Band| band.has_two() && band.in_columns();
    bands(spans, gutter_x).iter().any(two)
}

/// The runs of a page as in a mirror, and the sum of a place and its mirror image.
fn mirrored(spans: &[TextSpan]) -> (f32, Vec<TextSpan>) {
    // The runs in which a gutter is looked for. A blank one can stand far outside of them.
    let counts = |s: &&TextSpan| !s.text.trim().is_empty() && s.bbox.width > 0.0;
    let ends = (spans.iter().filter(counts)).map(|s| (s.bbox.x, s.bbox.right()));
    let ends = ends.filter(|(from, to)| from.is_finite() && to.is_finite());
    let (from, to) = ends.fold((f32::INFINITY, f32::NEG_INFINITY), |all, end| {
        (all.0.min(end.0), all.1.max(end.1))
    });
    let turn = |s: &TextSpan| {
        let mut s = s.clone();
        s.bbox.x = from + to - s.bbox.right();
        s.char_x_offsets.clear();
        s
    };
    (from + to, spans.iter().map(turn).collect())
}

/// What a line holds without a wide gap.
struct Part {
    letters: usize,
    from: f32,
    to: f32,
    y: f32,
    size: f32,
    /// The width of the word that is read first, and the place of its run in the line.
    word: f32,
    first: u32,
}

/// The width of the first word of a run, as if all its letters had one width.
fn first_word(span: &TextSpan) -> f32 {
    let all = span.text.chars().count();
    let word = span.text.split_whitespace().next().unwrap_or("");
    span.bbox.width * word.chars().count() as f32 / all.max(1) as f32
}

/// The parts of the lines of a page, row by row from the top.
fn rows(spans: &[TextSpan]) -> Vec<Vec<Part>> {
    // Stretch marks and vowel signs make a line no longer.
    let letter = |c: &char| *c != '\u{640}' && !bidi::mark(*c);
    let mut parts: HashMap<(bool, usize), Part> = HashMap::new();
    for (index, span) in spans.iter().enumerate() {
        let (from, to, y) = (span.bbox.x, span.bbox.right(), span.bbox.y);
        if span.text.trim().is_empty() || ![from, to, y].iter().all(|v| v.is_finite()) {
            continue;
        }
        // A line of Latin letters alone has not been cut into parts.
        let key = span
            .rtl_place
            .map_or((false, index), |(part, _)| (true, part as usize));
        let place = span.rtl_place.map_or(0, |(_, place)| place);
        let part = parts.entry(key).or_insert(Part {
            letters: 0,
            from,
            to,
            y,
            size: 0.0,
            word: 0.0,
            first: u32::MAX,
        });
        if place < part.first {
            (part.word, part.first) = (first_word(span), place);
        }
        part.size = part.size.max(span.font_size);
        part.letters += span.text.chars().filter(letter).count();
        part.from = part.from.min(from);
        part.to = part.to.max(to);
    }
    let mut parts: Vec<Part> = parts.into_values().collect();
    parts.sort_by(|a, b| b.y.total_cmp(&a.y).then(a.from.total_cmp(&b.from)));
    let mut rows: Vec<Vec<Part>> = Vec::new();
    for part in parts {
        match rows.last_mut() {
            Some(row) if row[0].y - part.y <= ROW => row.push(part),
            _ => rows.push(vec![part]),
        }
    }
    rows
}

/// The rows of a page between two lines that cross the gutter.
#[derive(Default)]
struct Band {
    rows: usize,
    beside: usize,
    /// The letters in the longest part of each row, on the two sides.
    left: Vec<usize>,
    right: Vec<usize>,
}

impl Band {
    fn has_two(&self) -> bool {
        self.left.len().min(self.right.len()) >= LINES
    }

    fn is_prose(&self) -> bool {
        let mut lines = [&self.left[..], &self.right[..]].concat();
        lines.sort_unstable();
        lines.get(lines.len() / 2).is_some_and(|n| *n >= PROSE)
    }

    fn in_columns(&self) -> bool {
        self.is_prose() || (self.beside as f32) < BESIDE * self.rows as f32
    }
}

fn bands(spans: &[TextSpan], gutter_x: f32) -> Vec<Band> {
    let mut bands = vec![Band::default()];
    for row in rows(spans) {
        let across = |part: &Part| part.from < gutter_x - ACROSS && part.to > gutter_x + ACROSS;
        if row.iter().any(across) {
            bands.push(Band::default());
            continue;
        }
        let (mut left, mut right) = (0, 0);
        for part in &row {
            let middle = (part.from + part.to) * 0.5;
            let side = if middle < gutter_x {
                &mut left
            } else {
                &mut right
            };
            *side = part.letters.max(*side);
        }
        if let Some(band) = bands.last_mut() {
            band.rows += 1;
            band.beside += usize::from(left > 0 && right > 0);
            band.left.extend(Some(left).filter(|n| *n > 0));
            band.right.extend(Some(right).filter(|n| *n > 0));
        }
    }
    bands.retain(|band| band.rows > 0);
    bands
}

/// The gap in the middle of a page that the fewest lines cross.
fn emptiest_gap(spans: &[TextSpan]) -> Option<f32> {
    let parts: Vec<Part> = rows(spans).into_iter().flatten().collect();
    let from = parts.iter().map(|p| p.from).fold(f32::INFINITY, f32::min);
    let to = parts.iter().map(|p| p.to).fold(f32::NEG_INFINITY, f32::max);
    let middle = from + 0.3 * (to - from)..=from + 0.7 * (to - from);
    let mut ends: Vec<(f32, i32)> = parts
        .iter()
        .flat_map(|p| [(p.from, 1), (p.to, -1)])
        .collect();
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut across = 0;
    let mut best: Option<(i32, f32, f32)> = None;
    for pair in ends.windows(2) {
        across += pair[0].1;
        let (width, x) = (pair[1].0 - pair[0].0, (pair[0].0 + pair[1].0) * 0.5);
        let better = best.is_none_or(|(lines, wide, _)| (across, wide) < (lines, width));
        if width >= GAP && middle.contains(&x) && better {
            best = Some((across, width, x));
        }
    }
    best.map(|(_, _, x)| x)
}
