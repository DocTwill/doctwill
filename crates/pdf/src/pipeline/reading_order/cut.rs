//! What a cut from top to bottom does to the lines of a region.
//!
//! The detectors of the page cut look for white between the left edges of lines, in the sum of all lines or in the
//! widest gap of each. So a page of one column can have a place that looks like a gutter: a title in two runs, a few
//! short lines, a formula, the numbers of a list. Whether columns stand there is told by the lines themselves.
//! Between two columns lines stand beside each other; in one column the cut goes through them, and the right half of
//! a sentence comes pages after its left half. Labels stand beside lines too, but each of them belongs to the text at
//! its side.
use crate::layout::TextSpan;
use crate::pipeline::converters;
use crate::utils::safe_float_cmp;
use std::borrow::Cow;
use std::cell::OnceCell;
use std::ops::Range;

mod answers;
mod strip;

/// Lines that have to stand beside each other for columns in a part of a region.
const PAIRS: usize = 3;
/// Labels that make a list.
const LABELS: usize = 3;
/// How wide a column of labels can be, by the width of that with the texts.
const NARROW: f32 = 0.75;
/// How many of the lines of one side have to be of one kind, or of the labels level with their texts.
const MOST: f32 = 0.8;
/// How far the baselines of two runs of one line can stand apart, by the letter size.
const ROW: f32 = 0.25;
/// How far those of two cells in one row of a table can, by the letter size: it is set as one line.
const HAIR: f32 = 0.02;
/// How far the baselines of two lines beside each other can stand apart, by the letter size.
const BESIDE: f32 = 0.75;
/// The same for a label and the first line of its text.
const LEVEL: f32 = 0.35;
/// The widest space between two words of a line, by the letter size.
const JOIN: f32 = 0.6;
/// The usual width of a letter, by its size. Those of Korean, Chinese and Japanese are twice as wide.
const LETTER: f32 = 0.5;
/// The smallest distance between two blocks, by that between two lines.
const APART: f32 = 1.2;
/// The smallest distance between two labels that the length of a text explains, by that between two lines.
const WHITE: f32 = 2.5;
/// The distance between two lines set tight, by the letter size.
const TIGHT: f32 = 1.1;
/// How many lines of one row are searched for the one that a run goes on.
const OPEN: usize = 8;
/// How many lines before and after one are searched for a line beside it.
const NEAR: usize = 64;
/// How many lines before and after one tell whether it stands in columns.
const AROUND: usize = 2;
/// The longest marker of an item, in bytes.
const MARKER: usize = 32;
/// A longer line of several words is running text, by the letter size.
const RUNNING: f32 = 8.0;

/// What a cut does.
pub(super) enum Cut {
    /// It goes between more lines than through them, best at this place.
    Between(f32),
    /// It goes through lines.
    Through,
    /// It goes through lines, but columns stand in a part of the region, or labels beside their texts: the parts in
    /// the order in which they are read, each column one of its own.
    InParts(Vec<Vec<usize>>),
}

/// The runs of a region, and their lines as soon as a cut is judged.
pub(super) struct Lines<'a> {
    all: &'a [TextSpan],
    indices: &'a [usize],
    found: OnceCell<Vec<Line>>,
}

impl<'a> Lines<'a> {
    pub(super) fn of(all: &'a [TextSpan], indices: &'a [usize]) -> Self {
        let found = OnceCell::new();
        Self {
            all,
            indices,
            found,
        }
    }

    fn cut(&self, x: f32) -> Option<Region<'_>> {
        let lines = self.found.get_or_init(|| lines(self.all, self.indices));
        Region::cut_at(self.all, lines, x)
    }

    /// What the cut at `x` does, where the runs that start left of it are one side and all others the other.
    pub(super) fn judge(&self, x: f32) -> Cut {
        let Some(region) = self.cut(x) else {
            return Cut::Through;
        };
        // The numbers of a table would stay with the labels of the one beside it, and be read as if they were theirs. So
        // the two tables are parted first.
        let behind = region.behind_numbers();
        let tables = behind.and_then(|x| Some((self.cut(x)?, x)));
        if let Some(cut @ Cut::Between(_)) = tables.map(|(region, x)| self.decide(&region, x)) {
            return cut;
        }
        self.decide(&region, x)
    }

    fn decide(&self, region: &Region, x: f32) -> Cut {
        if region.tears_blanks() {
            return Cut::Through;
        }
        let parts = region.parts();
        match region.moved(&parts) {
            Some(moved) => self.cut_of(&moved, moved.parts(), x),
            None => self.cut_of(region, parts, x),
        }
    }

    fn cut_of(&self, region: &Region, parts: Vec<Part>, x: f32) -> Cut {
        let every = 0..region.lines.len();
        let labels =
            region.listed(every.clone()) || parts.iter().any(|part| matches!(part, Part::Rows(_)));
        let over = region.of(&every, Side::Over).count();
        if over <= region.pairs(every) && !labels {
            return Cut::Between(region.white().unwrap_or(x));
        }
        if parts.iter().all(|part| matches!(part, Part::Plain(_))) {
            return Cut::Through;
        }
        region
            .read(self.indices, parts)
            .map_or(Cut::Through, Cut::InParts)
    }

    /// The parts of a region with columns on both sides of `x`, if it is not enough to look where each run starts:
    /// lines over the gutter stand above or below the columns, or a line has runs on both sides. A title over two
    /// columns is of neither of them. White that is wider than between two lines parts it from them.
    pub(super) fn parted(&self, x: f32) -> Option<Vec<Vec<usize>>> {
        let region = self.cut(x)?;
        let end = region.lines.len();
        let columns = |part| match part {
            Part::Columns(part) => Some(part),
            _ => None,
        };
        let columns: Vec<Range<usize>> = region.parts().into_iter().filter_map(columns).collect();
        // Columns with hardly a line beside another stand between the first and the last line of one side.
        let held = |&k: &usize| region.sides[k] != Side::Over;
        let first = columns.first().map(|part| part.start);
        let first = first.or_else(|| (0..end).find(held))?;
        let last = columns.last().map(|part| part.end - 1);
        let last = last.or_else(|| (0..end).rfind(held))? + 1;
        let usual = region.usual(0..end)?;
        let apart = |k: usize| region.lines[k - 1].y - region.lines[k].y > APART * usual;
        let titles = |part: Range<usize>| region.sides[part].contains(&Side::Over);
        // Text over the gutter that has white above and below it and nothing beside it ends the columns above it, and
        // others begin below. A line that runs over a narrow gutter has the lines of its column close by.
        let bands = (columns.windows(2).map(|pair| pair[0].end..pair[1].start)).filter(|band| {
            let beside = |k: usize, j: usize| j != k && region.lines[k].beside(&region.lines[j]);
            let clear = |k: usize| !region.near[k].clone().any(|j| beside(k, j));
            titles(band.clone())
                && region.of(band, Side::Over).all(clear)
                && apart(band.start)
                && apart(band.end)
        });
        let bands: Vec<Range<usize>> = bands.collect();
        let first = if first > 0 && titles(0..first) && apart(first) {
            first
        } else {
            0
        };
        let last = if last < end && titles(last..end) && apart(last) {
            last
        } else {
            end
        };
        let right = |&run: &usize| self.all[run].bbox.left() >= x;
        let torn = |l: &Line| l.x0 < x && l.runs.iter().any(right);
        if first == 0 && last == end && bands.is_empty() && !region.lines.iter().any(torn) {
            return None;
        }
        let mut parts = vec![Part::Plain(0..first)];
        let mut from = first;
        for band in bands {
            parts.extend([Part::Columns(from..band.start), Part::Plain(band.clone())]);
            from = band.end;
        }
        parts.extend([Part::Columns(from..last), Part::Plain(last..end)]);
        region.read(self.indices, parts)
    }
}

/// Runs of one row with no more than the space of a word between them.
#[derive(Clone)]
struct Line {
    x0: f32,
    /// How far the letters can reach.
    x1: f32,
    /// How far they reach by the widths of the runs.
    ink: f32,
    y: f32,
    em: f32,
    runs: Vec<usize>,
}

impl Line {
    /// The two lines before and from one of its runs on.
    fn parted(&self, all: &[TextSpan], at: usize) -> Vec<Line> {
        let (before, after) = self.runs.split_at(at);
        let edge = all[after[0]].bbox.left();
        let far = |runs: &[usize], end: fn(&TextSpan) -> f32| {
            let ends = runs.iter().map(|&run| end(&all[run]));
            ends.fold(f32::MIN, f32::max)
        };
        let line = |x0: f32, runs: &[usize]| Line {
            x0,
            x1: far(runs, reach),
            ink: far(runs, ink),
            runs: runs.to_vec(),
            ..*self
        };
        let mut first = line(self.x0, before);
        first.x1 = first.x1.min(edge);
        vec![first, line(edge, after)]
    }

    fn beside(&self, other: &Line) -> bool {
        (self.y - other.y).abs() < BESIDE * self.em.min(other.em)
    }
}

/// Whether a character is an accent behind its letter, with no place of its own.
pub(super) fn over_letter(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{20d0}'..='\u{20ff}')
}

/// Where the ink of a run ends: without the blanks behind it, which reach into the gutter.
fn ink(s: &TextSpan) -> f32 {
    let (all, shown) = (s.text.chars().count(), s.text.trim_end().chars().count());
    s.bbox.left() + s.bbox.width * shown as f32 / all.max(1) as f32
}

/// The same, but no further than its letters can reach. The text layers of scans have widths of their own.
fn reach(s: &TextSpan) -> f32 {
    let ems = |c: char| {
        if over_letter(c) {
            0.0
        } else if c >= '\u{1100}' {
            2.0 * LETTER
        } else {
            LETTER
        }
    };
    let letters: f32 = s.text.trim_end().chars().map(ems).sum();
    ink(s).min(s.bbox.left() + letters * s.font_size)
}

/// The lines of a region from top to bottom.
fn lines(all: &[TextSpan], indices: &[usize]) -> Vec<Line> {
    let mut shown: Vec<usize> = indices.to_vec();
    shown.retain(|&i| !all[i].text.trim().is_empty());
    shown.sort_by(|&a, &b| safe_float_cmp(all[b].bbox.y, all[a].bbox.y));
    let same_row = |&a: &usize, &b: &usize| {
        (all[a].bbox.y - all[b].bbox.y).abs() <= ROW * all[a].font_size.min(all[b].font_size)
    };
    let mut lines: Vec<Line> = Vec::new();
    for row in shown.chunk_by(same_row) {
        let mut row = row.to_vec();
        row.sort_by(|&a, &b| safe_float_cmp(all[a].bbox.x, all[b].bbox.x));
        // The lines of the row that can go on, with the last run of each. Rows of several columns can stand so close
        // to each other that they are one here.
        let mut open: Vec<(Line, usize)> = Vec::new();
        for i in row {
            let s = &all[i];
            let left = s.bbox.left();
            let level = |line: &Line| (line.y - s.bbox.y).abs() <= ROW * line.em.min(s.font_size);
            let before = open
                .iter_mut()
                .rev()
                .take(OPEN)
                .find(|(line, _)| level(line));
            if let Some((line, last)) = before {
                let before = &all[*last];
                // The space of a word is that of the smaller letters: a large initial stands beside several lines.
                let (small, large) = (before.font_size.min(s.font_size), line.em.max(s.font_size));
                let alike = (before.rotation_degrees, before.wmode) == (s.rotation_degrees, 0);
                // A run that seems to reach into the next one has a width that is not that of its letters.
                let gap = left - ink(before);
                let gap = if gap < -ROW * small {
                    left - reach(before)
                } else {
                    gap
                };
                if alike && (-large..JOIN * small).contains(&gap) {
                    line.x1 = line.x1.max(reach(s));
                    line.ink = line.ink.max(ink(s));
                    line.em = large;
                    line.y = s.bbox.y;
                    line.runs.push(i);
                    *last = i;
                    continue;
                }
                // A run ends before the next one starts, whatever its width says.
                line.x1 = line.x1.min(left.max(line.x0));
            }
            let next = Line {
                x0: left,
                x1: reach(s),
                ink: ink(s),
                y: s.bbox.y,
                em: s.font_size,
                runs: vec![i],
            };
            open.push((next, i));
        }
        lines.extend(open.into_iter().map(|(line, _)| line));
    }
    lines
}

/// The numbers of a section or an item: 1 and 2 of "1.2".
fn numbering(word: &str) -> Option<Vec<u32>> {
    let parts = word.strip_suffix('.').unwrap_or(word).split('.');
    parts.map(|part| part.parse().ok()).collect()
}

/// Whether the next section after 1.2 can have this number: 1.2.1, 1.3 or 2.
fn follows(before: &[u32], next: &[u32]) -> bool {
    let Some((last, parents)) = next.split_last() else {
        return false;
    };
    let below = parents == before && *last <= 1;
    let same = before.len() >= next.len()
        && before.starts_with(parents)
        && before[parents.len()].checked_add(1) == Some(*last);
    below || same
}

/// On which side of a cut a line stands.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
    Over,
}

/// A part of a region: lines that belong together, or columns, or rows that each begin with a label.
enum Part {
    Plain(Range<usize>),
    Columns(Range<usize>),
    Rows(Vec<Range<usize>>),
}

/// The lines of a region, and what a cut makes of them.
struct Region<'a> {
    all: &'a [TextSpan],
    lines: Cow<'a, [Line]>,
    sides: Vec<Side>,
    /// Whether a line of the other side stands beside this one.
    paired: Vec<bool>,
    /// For each line those among which the ones beside it are.
    near: Vec<Range<usize>>,
    /// Whether a line is the marker of an item, once somebody asked.
    markers: Vec<OnceCell<bool>>,
}

/// For each line those up to `NEAR` before and after it, without the ones behind which all lines stand higher or lower
/// than beside it.
fn near(lines: &[Line]) -> Vec<Range<usize>> {
    // The lowest line up to each one, and the highest from it on.
    let mut low: Vec<f32> = lines.iter().map(|l| l.y).collect();
    let mut high = low.clone();
    for k in 1..lines.len() {
        low[k] = low[k].min(low[k - 1]);
        let k = lines.len() - 1 - k;
        high[k] = high[k].max(high[k + 1]);
    }
    let near = |(k, l): (usize, &Line)| {
        let reach = BESIDE * l.em;
        let (from, to) = (k.saturating_sub(NEAR), (k + NEAR).min(lines.len()));
        let above = (from..k).rev().find(|&j| low[j] - l.y >= reach);
        let below = (k + 1..to).find(|&j| l.y - high[j] >= reach);
        above.map_or(from, |j| j + 1)..below.unwrap_or(to)
    };
    lines.iter().enumerate().map(near).collect()
}

impl<'a> Region<'a> {
    /// `None` if nothing starts at the right of the cut.
    fn cut_at(all: &'a [TextSpan], lines: &'a [Line], x: f32) -> Option<Self> {
        // The right side begins where the first tenth of its lines start.
        let mut starts: Vec<f32> = lines.iter().map(|l| l.x0).filter(|&x0| x0 >= x).collect();
        starts.sort_by(|a, b| safe_float_cmp(*a, *b));
        let edge = *starts.get(starts.len() / 10)?;
        let side = |l: &Line| {
            if l.x0 >= x {
                Side::Right
            } else if l.x1 > edge + l.em {
                Side::Over
            } else {
                Side::Left
            }
        };
        // Where the gutter is narrow, a line of the left column comes as near to that of the right one as a word to the
        // next. The run that goes on there begins where all lines of the right column begin.
        let next = |l: &Line| {
            let near = |&run: &usize| (all[run].bbox.left() - edge).abs() <= ROW * l.em;
            (l.x0 < x).then(|| l.runs.iter().skip(1).position(near))?
        };
        let next: Vec<Option<usize>> = lines.iter().map(next).collect();
        let columns = |k: &usize| next[*k].is_some() || side(&lines[*k]) != Side::Over;
        let two = |k: usize| {
            let around = k.saturating_sub(AROUND)..(k + AROUND + 1).min(lines.len());
            let around = around.filter(|&j| j != k);
            next[k].filter(|_| 2 * around.clone().filter(columns).count() >= around.count())
        };
        let mut lines = Cow::Borrowed(lines);
        if next.iter().any(Option::is_some) {
            let parted = |(k, l): (usize, &Line)| match two(k) {
                Some(at) => l.parted(all, at + 1),
                None => vec![l.clone()],
            };
            lines = Cow::Owned(lines.iter().enumerate().flat_map(parted).collect());
        }
        let sides = lines.iter().map(side).collect();
        let paired = vec![false; lines.len()];
        let mut region = Region {
            all,
            near: near(&lines),
            markers: vec![OnceCell::new(); lines.len()],
            lines,
            sides,
            paired,
        };
        for k in 0..region.lines.len() {
            let other = match region.sides[k] {
                Side::Left => Side::Right,
                Side::Right => Side::Left,
                Side::Over => continue,
            };
            let paired = region.beside(k, other).next().is_some();
            region.paired[k] = paired;
        }
        Some(region)
    }

    /// The middle of the white between the two sides.
    fn white(&self) -> Option<f32> {
        let of = |side| {
            self.of(&(0..self.lines.len()), side)
                .map(|k| &self.lines[k])
        };
        let start = of(Side::Right).map(|l| l.x0).reduce(f32::min)?;
        let end = |l: &Line| if l.ink < start { l.ink } else { l.x1 };
        let end = of(Side::Left).map(end).reduce(f32::max)?;
        (end < start).then_some((end + start) / 2.0)
    }

    /// The lines of one side near to the line `k` that stand beside it.
    fn beside(&self, k: usize, side: Side) -> impl Iterator<Item = usize> + '_ {
        let near = self.near[k].clone();
        near.filter(move |&j| self.sides[j] == side && self.lines[k].beside(&self.lines[j]))
    }

    /// The lines of one side in a part.
    fn of(&self, part: &Range<usize>, side: Side) -> impl Iterator<Item = usize> + '_ {
        part.clone().filter(move |&k| self.sides[k] == side)
    }

    /// Whether most lines at the right that stand beside others are there to be written on. Each has its label before it, so
    /// no column begins with them.
    fn tears_blanks(&self) -> bool {
        let right = self.of(&(0..self.lines.len()), Side::Right);
        let right = right.filter(|&k| self.beside(k, Side::Left).next().is_some());
        let (mut all, mut blanks) = (0, 0);
        for k in right {
            let first = self.lines[k].runs.first();
            let text = first.map_or("", |&i| self.all[i].text.trim_start());
            all += 1;
            blanks += usize::from(text.starts_with("___"));
        }
        blanks >= PAIRS && 2 * blanks > all
    }

    /// In how many rows lines of both sides stand beside each other. The words of a line that is set wide are lines of
    /// their own here, and one row.
    fn pairs(&self, part: Range<usize>) -> usize {
        let count = |side| {
            let paired = |k: usize| self.paired[k].then(|| &self.lines[k]);
            let mut rows: Vec<&Line> = self.of(&part, side).filter_map(paired).collect();
            rows.dedup_by(|a, b| (a.y - b.y).abs() <= ROW * a.em.min(b.em));
            rows.len()
        };
        count(Side::Left).min(count(Side::Right))
    }

    /// How far the line `k` stands below the next one above it in its column, if that is not before the line `from`.
    fn step(&self, from: usize, k: usize) -> Option<f32> {
        let own = &self.lines[k];
        let above = from.max(k.saturating_sub(NEAR))..k;
        let above = above.rev().filter(|&j| self.sides[j] == self.sides[k]);
        let above = above
            .map(|j| &self.lines[j])
            .filter(|l| l.x0 < own.x1 && own.x0 < l.x1);
        above.map(|l| l.y - own.y).find(|&step| step > ROW * own.em)
    }

    /// The usual distance between two lines of a column: a quarter of all distances are smaller.
    fn usual(&self, lines: impl Iterator<Item = usize>) -> Option<f32> {
        let mut steps: Vec<f32> = lines.filter_map(|k| self.step(0, k)).collect();
        steps.sort_by(|a, b| safe_float_cmp(*a, *b));
        steps.get(steps.len() / 4).copied()
    }

    /// Whether a line ends with a colon, as the name of a field does.
    fn colon(&self, k: usize) -> bool {
        let last = self.lines[k]
            .runs
            .last()
            .map(|&i| self.all[i].text.trim_end());
        last.is_some_and(|text| text.ends_with([':', '\u{FF1A}']))
    }

    /// The text of a line that is no longer than the marker of an item can be, and one word.
    fn word(&self, k: usize) -> Option<String> {
        let runs = || {
            let runs = self.lines[k].runs.iter();
            runs.map(|&i| self.all[i].text.as_str())
        };
        if runs().map(str::len).sum::<usize>() > MARKER {
            return None;
        }
        let text: String = runs().collect();
        let word = text.trim();
        (!word.contains(char::is_whitespace)).then(|| word.to_owned())
    }

    /// Whether a line is no more than the number, the letter or the sign of an item.
    fn marker(&self, k: usize) -> bool {
        *self.markers[k].get_or_init(|| self.is_marker(k))
    }

    fn is_marker(&self, k: usize) -> bool {
        let Some(word) = self.word(k) else {
            return false;
        };
        if converters::is_bullet_span(&word)
            || converters::is_standalone_ordered_list_marker(&word).is_some()
        {
            return true;
        }
        // "1.2" can be the value in a table too. The number of an item follows the one above it.
        let Some(own) = numbering(&word).filter(|own| own.len() > 1) else {
            return false;
        };
        let near = |j: &usize| self.sides[*j] == self.sides[k];
        let other = |j: usize| numbering(&self.word(j)?);
        let mut above = (k.saturating_sub(NEAR)..k).rev().filter(near);
        let mut below = (k + 1..(k + NEAR).min(self.lines.len())).filter(near);
        above
            .find_map(other)
            .is_some_and(|above| follows(&above, &own))
            || below
                .find_map(other)
                .is_some_and(|below| follows(&own, &below))
    }

    /// Whether a line has a number and no letters. The marker of an item is none.
    fn number(&self, k: usize) -> bool {
        let letters = || {
            let runs = self.lines[k].runs.iter();
            runs.flat_map(|&i| self.all[i].text.chars())
        };
        !letters().any(char::is_alphabetic) && letters().any(char::is_numeric) && !self.marker(k)
    }

    /// The place behind the numbers at the right of the cut, if it parts them from their labels and those of another
    /// table stand behind them. The next label is a little higher or lower than the number then, as each table is set
    /// by itself. Where a third table with rows of its own stands before the labels, two of them would stay together.
    fn behind_numbers(&self) -> Option<f32> {
        let same = |a: &Line, b: &Line| (a.y - b.y).abs() <= ROW * a.em.min(b.em);
        let left = |a: &usize, b: &usize| safe_float_cmp(self.lines[*a].x0, self.lines[*b].x0);
        let label = |k: usize| !self.number(k);
        let (mut from, mut valued, mut level, mut labels) = (0, 0, 0, f32::INFINITY);
        let mut others = Vec::new();
        // Where the white behind the numbers begins and ends in each row.
        let mut ends: Vec<(f32, i32)> = Vec::new();
        for row in self.lines.chunk_by(same) {
            let row = from..from + row.len();
            from = row.end;
            let next = self.of(&row, Side::Right).min_by(left);
            let own = self.of(&row, Side::Left).filter(|&k| label(k)).max_by(left);
            let Some(own) = own.filter(|_| !next.is_none_or(label)) else {
                others.extend(row);
                continue;
            };
            valued += 1;
            labels = labels.min(self.lines[own].x0);
            let mut right: Vec<usize> = self.of(&row, Side::Right).collect();
            right.sort_by(left);
            if let Some(pair) = right.windows(2).find(|pair| label(pair[1])) {
                let (number, label) = (&self.lines[pair[0]], &self.lines[pair[1]]);
                if number.ink < label.x0 {
                    ends.extend([(number.ink, 1), (label.x0, -1)]);
                    let apart = (number.y - label.y).abs();
                    level += usize::from(apart <= HAIR * number.em.min(label.em));
                }
            }
        }
        let most = |some: usize, all: usize| some as f32 >= MOST * all as f32;
        if !most(ends.len() / 2 - level, ends.len() / 2) {
            return None;
        }
        // The place that lies in the white of most rows.
        ends.sort_by(|a, b| safe_float_cmp(a.0, b.0));
        let (mut open, mut best) = (0, (PAIRS as i32 - 1, None));
        for pair in ends.windows(2) {
            open += pair[0].1;
            if open > best.0 {
                best = (open, Some((pair[0].0 + pair[1].0) / 2.0));
            }
        }
        let place = best.1?;
        others.retain(|&k| self.lines[k].ink < labels && self.number(k));
        if others.len() >= PAIRS {
            return None;
        }
        // Before it stand numbers, and most of them have a label.
        let column = |k: &usize| self.sides[*k] == Side::Right && self.lines[*k].x0 < place;
        let column: Vec<usize> = (0..self.lines.len()).filter(column).collect();
        let mut numbers: Vec<usize> = column.iter().copied().filter(|&k| self.number(k)).collect();
        let all = numbers.len();
        numbers.dedup_by(|a, b| same(&self.lines[*a], &self.lines[*b]));
        (most(all, column.len()) && most(valued, numbers.len())).then_some(place)
    }

    /// Whether one side of a part has little more than the markers of a list. Behind them is no gutter.
    fn listed(&self, part: Range<usize>) -> bool {
        [Side::Left, Side::Right].into_iter().any(|side| {
            let count = self.of(&part, side).count();
            let markers = self.of(&part, side).filter(|&k| self.marker(k)).count();
            count > 0 && markers as f32 >= MOST * count as f32
        })
    }

    /// The parts between the lines that go over the gutter, and which of them have columns.
    fn parts(&self) -> Vec<Part> {
        let mut parts: Vec<(bool, Range<usize>)> = Vec::new();
        let mut from = 0;
        for part in self
            .sides
            .chunk_by(|a, b| (*a == Side::Over) == (*b == Side::Over))
        {
            let range = from..from + part.len();
            from = range.end;
            let few = |range: Range<usize>| self.pairs(range) < PAIRS;
            if part[0] == Side::Over || few(range.clone()) && self.answers(&range).is_none() {
                match parts.last_mut() {
                    Some((false, last)) => last.end = range.end,
                    _ => parts.push((false, range)),
                }
                continue;
            }
            // Lines above the first and below the last pair go on with the text there, unless the widest space parts
            // them.
            let gap = |k: usize| self.lines[k - 1].y - self.lines[k].y;
            let widest =
                |a: usize, b: usize| (a..=b).max_by(|&a, &b| safe_float_cmp(gap(a), gap(b)));
            let first = range
                .clone()
                .find(|&k| self.paired[k])
                .unwrap_or(range.start);
            let last = range
                .clone()
                .rfind(|&k| self.paired[k])
                .unwrap_or(range.start);
            let start = if range.start > 0 {
                widest(range.start, first).unwrap_or(first)
            } else {
                0
            };
            let end = if range.end < self.lines.len() {
                widest(last + 1, range.end).unwrap_or(range.end)
            } else {
                range.end
            };
            match parts.last_mut() {
                Some((false, last)) => last.end = start,
                _ if start > range.start => parts.push((false, range.start..start)),
                _ => {}
            }
            parts.push((true, start..end));
            if end < range.end {
                parts.push((false, end..range.end));
            }
        }
        let known = |(columns, part): (bool, Range<usize>)| match columns {
            false => Part::Plain(part),
            true => match self.rows(part.clone()) {
                Some(rows) => Part::Rows(rows),
                None if self.pairs(part.clone()) < PAIRS || self.listed(part.clone()) => {
                    Part::Plain(part)
                }
                None => Part::Columns(part),
            },
        };
        parts.into_iter().map(known).collect()
    }

    /// The rows of a part, where one side is no column but labels: each of them stands level with the start of its
    /// text on the other side. A label ends with a colon or is the marker of an item, or its text is longer than
    /// itself, and white follows it as far as the text goes on.
    fn rows(&self, part: Range<usize>) -> Option<Vec<Range<usize>>> {
        let begins = |rows: Vec<(usize, _)>| rows.into_iter().map(|(row, _)| row).collect();
        let labels = self.labels(&part, Side::Left, Side::Right).map(begins);
        let mut rows = match labels.or_else(|| self.answers(&part)) {
            Some(rows) => rows,
            None => self.above(&part, self.labels(&part, Side::Right, Side::Left)?),
        };
        // Lines above the first label are a row of their own.
        if rows[0] > part.start {
            rows.insert(0, part.start);
        }
        let ends = rows.iter().skip(1).copied().chain([part.end]);
        Some(rows.iter().copied().zip(ends).map(|(a, b)| a..b).collect())
    }

    /// Where the rows of labels at the right begin. The number of a page stands beside the title, and the author above:
    /// a text begins after the widest space since the label before. The text that follows a label is a row without one:
    /// the label is read behind the text beside it, not behind all texts down to the next label.
    fn above(&self, part: &Range<usize>, labels: Vec<(usize, Option<usize>)>) -> Vec<usize> {
        let step = |k: usize| self.step(part.start, k).unwrap_or(0.0);
        let mut from = part.start;
        let mut rows = Vec::new();
        let mut behind = None;
        for (row, next) in labels {
            let since = from..row + 1;
            from = row + 1;
            let widest = |&a: &usize, &b: &usize| safe_float_cmp(step(a), step(b));
            let begin = self.of(&since, Side::Left).max_by(widest).unwrap_or(row);
            rows.extend(behind.filter(|&behind| behind < begin));
            rows.push(begin);
            behind = next;
        }
        rows.extend(behind);
        rows
    }

    /// Where the rows of the labels begin, and where the next text begins behind each of them, if the side `own` has
    /// labels for the text of the side `other`.
    fn labels(
        &self,
        part: &Range<usize>,
        own: Side,
        other: Side,
    ) -> Option<Vec<(usize, Option<usize>)>> {
        // The marker of an item and the text beside it on the same side are one line. Where the markers have the side
        // for themselves, they are the labels.
        let listed = self.listed(part.clone());
        let before_text = |k: usize| {
            let text = |j: usize| !self.marker(j);
            !listed && self.marker(k) && self.beside(k, self.sides[k]).any(text)
        };
        let marks: Vec<bool> = part.clone().map(before_text).collect();
        let marks =
            |k: usize| k.checked_sub(part.start).and_then(|at| marks.get(at)) == Some(&true);
        let marks = &marks;
        let of = |part: &Range<usize>, side: Side| self.of(part, side).filter(move |&k| !marks(k));
        // Labels stand one below the other, and so do their texts. Beside columns every line finds a neighbour.
        let single = |side: Side| {
            let alone = |&k: &usize| self.beside(k, side).all(|j| j == k || marks(j));
            let count = of(part, side).filter(alone).count();
            count as f32 >= MOST * of(part, side).count() as f32
        };
        if !single(own) || !single(other) {
            return None;
        }
        // A block begins after a wider distance than the usual one, which is larger for larger letters.
        let usual = self.usual(of(part, other))?;
        let usual = |k: usize| usual.max(TIGHT * self.lines[k].em);
        let step = |k: usize| self.step(part.start, k);
        let begins = |&k: &usize| step(k).is_none_or(|step| step > APART * usual(k));
        let texts: Vec<usize> = of(part, other).filter(begins).collect();
        let mut labels: Vec<usize> = Vec::new();
        let mut ended = false;
        for k in of(part, own) {
            if ended || begins(&k) {
                labels.push(k);
            }
            ended = self.colon(k) || self.marker(k);
        }
        if labels.len() < LABELS {
            return None;
        }
        let (mut rows, mut with_text, mut fit) = (Vec::new(), 0, 0);
        // How many labels end with a sign, and for how many that or the white below them says that they are labels.
        let (mut signed, mut sure) = (0, 0);
        for (at, &first) in labels.iter().enumerate() {
            let next = labels.get(at + 1).copied();
            let row = first..next.unwrap_or(part.end);
            let last = of(&row, own).last().unwrap_or(first);
            let (lines, below) = (of(&row, own).count(), of(&row, other).count());
            // The last word of a running text can look like a marker too.
            let running = |k: usize| {
                let line = &self.lines[k];
                k < last && line.x1 - line.x0 > RUNNING * line.em && self.word(k).is_none()
            };
            let marker = self.marker(last) && !of(&row, own).any(running);
            let colon = self.colon(last);
            let sign = colon || marker;
            // The text begins beside the first line of its label. Beside the last one it is no shorter than the label.
            let level = |k: usize| {
                let own = &self.lines[k];
                let level = |l: &Line| (l.y - own.y).abs() <= LEVEL * l.em.min(own.em);
                let starts = |&j: &usize| texts.binary_search(&j).is_ok() && level(&self.lines[j]);
                self.beside(k, other).any(|j| starts(&j))
            };
            // A marker, or a name as long as its text, says itself that a text begins.
            let named =
                (marker || colon && lines == below) && self.beside(last, other).next().is_some();
            // Two lines beside each other that both end with a colon are titles of columns.
            let titles = colon && self.beside(last, other).any(|j| self.colon(j));
            let fits = !titles && (level(first) || level(last) && below >= lines || named);
            // A title between the labels has no text beside it.
            with_text += usize::from(fits || below > 0);
            fit += usize::from(fits);
            // More white than an empty line follows a label where its text goes on.
            let white = |k: usize| self.lines[last].y - self.lines[k].y > WHITE * usual(k);
            signed += usize::from(fits && sign);
            sure += usize::from(fits && (sign || below > lines && next.is_some_and(white)));
            // The first line of the text can stand a little above its label, and the marker of an item before it.
            let start = |k: usize| self.beside(k, other).min().map_or(k, |j| j.min(k));
            let below = &texts[texts.partition_point(|&k| k <= last)..];
            let behind = |&&k: &&usize| !self.lines[k].beside(&self.lines[last]);
            let behind = below.iter().find(behind).map(|&k| start(k));
            rows.push((start(first), behind));
        }
        rows.dedup_by_key(|row| row.0);
        let fits = fit >= LABELS && fit as f32 >= MOST * with_text as f32;
        // Two texts beside each other, as in two languages, have their titles on the same height too.
        let narrow = self.wide(part, own) <= NARROW * self.wide(part, other);
        let labels = narrow || signed * 2 >= with_text;
        (fits && labels && sure >= 2.max(with_text / 4)).then_some(rows)
    }

    /// How wide the lines on one side of a part are together that stand one below the other. More than one column can
    /// stand there.
    fn wide(&self, part: &Range<usize>, side: Side) -> f32 {
        let lines = self.of(part, side).map(|k| &self.lines[k]);
        let mut places: Vec<(f32, f32)> = lines.map(|l| (l.x0, l.x1)).collect();
        places.sort_by(|a, b| safe_float_cmp(a.0, b.0));
        let (mut widest, mut start, mut end) = (0.0, 0.0, f32::MIN);
        for (x0, x1) in places {
            if x0 >= end {
                (start, end) = (x0, x1);
            }
            end = f32::max(end, x1);
            widest = f32::max(widest, end - start);
        }
        widest
    }

    /// The runs of the parts in the order in which the parts are read. In each of them they keep their own order.
    /// `None` if all of them are in one.
    fn read(&self, indices: &[usize], parts: Vec<Part>) -> Option<Vec<Vec<usize>>> {
        let mut places: Vec<(usize, usize)> = Vec::new();
        let mut count = 0;
        let mut put = |part: Range<usize>, of: fn(Side) -> bool| {
            let held = part.filter(|&k| of(self.sides[k]));
            places.extend(
                held.flat_map(|k| &self.lines[k].runs)
                    .map(|&run| (run, count)),
            );
            count += 1;
        };
        for part in parts {
            match part {
                Part::Plain(part) => put(part, |_| true),
                Part::Columns(part) => {
                    put(part.clone(), |side| side != Side::Right);
                    put(part, |side| side == Side::Right);
                }
                Part::Rows(rows) => {
                    for row in rows {
                        // A label of one line goes on with its text. The lines of others would stand among those of
                        // the other side.
                        if self.of(&row, Side::Left).count() < 2 {
                            put(row, |_| true);
                            continue;
                        }
                        put(row.clone(), |side| side == Side::Left);
                        put(row, |side| side == Side::Right);
                    }
                }
            }
        }
        places.sort_unstable();
        let mut out = vec![Vec::new(); count];
        let mut at = 0;
        for &i in indices {
            // A blank is of no line. It ends the word before it.
            if let Ok(k) = places.binary_search_by_key(&i, |&(run, _)| run) {
                at = places[k].1;
            }
            out[at].push(i);
        }
        out.retain(|part| !part.is_empty());
        (out.len() > 1).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{near, Cut, Line, Lines, NEAR};
    use crate::geometry::Rect;
    use crate::layout::{FontWeight, TextSpan};
    use crate::pipeline::reading_order::{
        ReadingOrderContext, ReadingOrderStrategy, XYCutStrategy,
    };

    /// A run that starts at `x0` and ends at `x1`: its name, and letters up to the end.
    fn run(name: &str, x0: f32, x1: f32, y: f32) -> TextSpan {
        let letters = ((x1 - x0) / 5.0) as usize;
        let mut text = name.to_owned();
        while text.len() < letters {
            text.push(if text.len() + 1 < letters && text.ends_with("nnnnnn") {
                ' '
            } else {
                'n'
            });
        }
        TextSpan {
            text,
            bbox: Rect::new(x0, y, x1 - x0, 10.0),
            font_size: 10.0,
            ..TextSpan::default()
        }
    }

    fn weighed(mut span: TextSpan, weight: FontWeight) -> TextSpan {
        span.font_weight = weight;
        span
    }

    /// The names in the order in which the runs are read; a name that follows itself is told once.
    fn told(spans: Vec<TextSpan>) -> Vec<String> {
        let context = ReadingOrderContext::new();
        let ordered = XYCutStrategy::default().apply(spans, &context).unwrap();
        let name = |text: &str| {
            text.split(' ')
                .next()
                .unwrap_or("")
                .trim_end_matches('n')
                .to_owned()
        };
        let mut names: Vec<String> = ordered.iter().map(|s| name(&s.span.text)).collect();
        names.dedup();
        names
    }

    fn names(all: &str) -> Vec<String> {
        all.split(' ').map(str::to_owned).collect()
    }

    /// A file can write a question with a size below zero, among others with boxes far at the right.
    #[test]
    fn a_question_with_a_size_below_zero_is_read() {
        let mut spans = Vec::new();
        for n in 0..5 {
            let y = 700.0 - 24.0 * n as f32;
            let mut asked = run(&format!("q{n}"), 72.0, 260.0, y);
            if n == 2 {
                asked.font_size = -10.0;
            }
            spans.push(asked);
            for (name, x) in [("yes", 330.0), ("no", 394.0)] {
                let mut answer = run(name, x, x + 32.0, y);
                answer.text = format!("{name} \u{2610}");
                spans.push(answer);
            }
        }
        let told = told(spans);
        assert!((0..5).all(|n| told.contains(&format!("q{n}"))), "{told:?}");
    }

    /// The lines beside one are those that a look at all lines near to it finds.
    #[test]
    fn no_line_beside_another_is_left_out() {
        let mut seed = 7u64;
        let mut draw = |of: &[f32]| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            of[(seed >> 8) as usize % of.len()]
        };
        for _ in 0..200 {
            let mut y = 700.0;
            let line = |_| {
                y -= draw(&[0.0, 0.3, -2.0, 5.0, 12.0, 30.0]);
                Line {
                    x0: 0.0,
                    x1: 1.0,
                    ink: 1.0,
                    y,
                    em: draw(&[6.0, 10.0, 40.0, 0.0, f32::NAN]),
                    runs: Vec::new(),
                }
            };
            let lines: Vec<Line> = (0..150).map(line).collect();
            for (k, near) in near(&lines).into_iter().enumerate() {
                let beside = |j: &usize| lines[k].beside(&lines[*j]);
                let all = k.saturating_sub(NEAR)..(k + NEAR).min(lines.len());
                assert!(near.clone().filter(beside).eq(all.filter(beside)));
                assert!(near.contains(&k));
            }
        }
    }

    /// Lines of one column whose second run starts at the same place, as after a change of the font.
    fn broken_lines(count: usize, top: f32) -> Vec<TextSpan> {
        let line = |k: usize| {
            let (name, y) = (format!("{k}|"), top - 12.0 * k as f32);
            [run(&name, 50.0, 300.0, y), run(&name, 305.0, 550.0, y)]
        };
        (0..count).flat_map(line).collect()
    }

    fn column(name: &str, x0: f32, x1: f32, top: f32, count: usize) -> Vec<TextSpan> {
        let line = |k: usize| run(name, x0, x1, top - 12.0 * k as f32);
        (0..count).map(line).collect()
    }

    #[test]
    fn columns_below_lines_of_one_column_are_found() {
        let mut spans = broken_lines(20, 740.0);
        spans.extend(column("left|", 50.0, 290.0, 470.0, 14));
        spans.extend(column("right|", 315.0, 550.0, 470.0, 14));
        let mut expected: Vec<String> = (0..20).map(|k| format!("{k}|")).collect();
        expected.extend(names("left| right|"));
        assert_eq!(told(spans), expected);
    }

    #[test]
    fn lines_to_write_on_stay_beside_their_labels() {
        // A form for two players, and below it a text that goes across.
        let form = |first: &str| {
            let mut spans = Vec::new();
            for k in 0..8 {
                let y = 700.0 - 24.0 * k as f32;
                spans.push(run("label|", 40.0, 40.0 + 10.0 * k as f32, y));
                for (x0, x1) in [(150.0, 320.0), (360.0, 540.0)] {
                    spans.push(run(first, x0, x1, y));
                }
            }
            spans.push(run("text|", 200.0, 480.0, 500.0));
            let every: Vec<usize> = (0..spans.len()).collect();
            let lines = Lines::of(&spans, &every);
            [130.0, 340.0].map(|x| matches!(lines.judge(x), Cut::Through))
        };
        assert_eq!(form("______|"), [true, true]);
        // Words begin a column.
        assert_eq!(form("words|"), [false, false]);
    }

    #[test]
    fn a_title_over_two_columns_is_of_neither() {
        // A space between two of its words stands just above the gutter.
        let mut spans = vec![
            run("title|", 80.0, 298.0, 740.0),
            run("title|", 302.0, 480.0, 740.0),
            run("title|", 120.0, 298.0, 727.0),
            run("title|", 302.0, 440.0, 727.0),
        ];
        spans.extend(column("left|", 50.0, 290.0, 690.0, 30));
        spans.extend(column("right|", 310.0, 550.0, 690.0, 30));
        assert_eq!(told(spans), names("title| left| right|"));
    }

    #[test]
    fn justified_lines_are_not_torn_where_a_gutter_is_seen_among_their_words() {
        // Spaces between the words of the left column stand below each other in every other line.
        let mut spans = Vec::new();
        for k in 0..18 {
            let y = 700.0 - 12.0 * k as f32;
            let name = format!("{k}|");
            let words = match k % 2 {
                0 => vec![
                    (162.0, 200.0),
                    (205.0, 254.0),
                    (259.0, 290.0),
                    (295.0, 334.0),
                ],
                _ => vec![(162.0, 334.0)],
            };
            spans.extend(words.into_iter().map(|(x0, x1)| run(&name, x0, x1, y)));
            spans.push(run("right|", 356.0, 538.0, y));
        }
        let mut expected: Vec<String> = (0..18).map(|k| format!("{k}|")).collect();
        expected.push("right|".to_owned());
        assert_eq!(told(spans), expected);
    }

    #[test]
    fn a_line_set_wide_is_one_row_however_many_words_it_has() {
        let words = [93, 123, 174, 206, 271, 329, 384, 443, 505, 532];
        let word = |at: &[i32]| run("wide|", at[0] as f32, at[1] as f32 - 7.0, 360.0);
        let mut spans = vec![
            run("title|", 93.0, 202.0, 434.0),
            run("first|", 93.0, 294.0, 407.0),
        ];
        spans.extend(words.windows(2).map(word));
        spans.push(run("last|", 93.0, 355.0, 341.0));
        spans.extend((0..14).map(|k| run(&format!("{k}|"), 93.0, 525.0, 318.0 - 18.7 * k as f32)));
        spans.push(run("number|", 508.0, 532.0, 30.0));
        let mut expected = names("title| first| wide| last|");
        expected.extend((0..14).map(|k| format!("{k}|")));
        expected.extend(names("number|"));
        assert_eq!(told(spans), expected);
    }

    #[test]
    fn a_line_in_runs_of_several_fonts_is_not_torn_where_no_other_line_starts() {
        let (mut spans, mut expected) = (Vec::new(), Vec::new());
        for k in 0..4 {
            let (first, last, y) = (format!("{k}|"), format!("{k}||"), 709.0 - 40.0 * k as f32);
            for (x0, x1) in [(90.0, 97.0), (108.0, 292.0), (297.0, 362.0), (367.0, 516.0)] {
                spans.push(run(&first, x0, x1, y));
            }
            spans.push(run(&last, 108.0, 150.0, y - 13.0));
            expected.extend([first, last]);
        }
        assert_eq!(told(spans), expected);
    }

    #[test]
    fn a_title_in_two_runs_is_whole_above_a_column_that_begins_below_it() {
        let mut spans = vec![
            run("title|", 82.0, 300.0, 696.0),
            run("title|", 304.0, 520.0, 696.0),
        ];
        spans.extend(column("right|", 340.0, 540.0, 640.0, 28));
        spans.extend(column("left|", 81.0, 290.0, 340.0, 2));
        assert_eq!(told(spans), names("title| left| right|"));
    }

    #[test]
    fn labels_stay_with_their_texts() {
        // An invitation: each label with the heights and widths of the lines of its text.
        let rows: [(&str, &[(f32, f32)]); 6] = [
            ("Date:", &[(585.7, 160.0)]),
            ("Time:", &[(555.5, 166.0), (539.0, 133.0), (522.6, 148.0)]),
            ("Place:", &[(489.7, 155.0), (473.3, 274.0)]),
            ("Speaker:", &[(440.4, 276.0), (424.0, 304.0)]),
            ("Program:", &[(391.2, 198.0)]),
            ("Price:", &[(358.3, 300.0), (341.9, 216.0)]),
        ];
        for weight in [FontWeight::Normal, FontWeight::Bold] {
            let mut spans = Vec::new();
            for (label, lines) in rows {
                let mut own = run("", 43.0, 47.0 + 8.0 * label.len() as f32, lines[0].0);
                own.text = label.to_owned();
                spans.push(weighed(own, weight));
                let line =
                    |&(y, width): &(f32, f32)| run(&label.to_lowercase(), 151.0, 151.0 + width, y);
                spans.extend(lines.iter().map(line));
            }
            let expected: Vec<String> = rows
                .iter()
                .flat_map(|row| [row.0.to_owned(), row.0.to_lowercase()])
                .collect();
            assert_eq!(told(spans), expected, "{weight:?}");
        }
    }

    /// The number of an item, and the lines of its text behind it.
    fn item(number: &str, name: &str, x: f32, lines: &[f32]) -> Vec<TextSpan> {
        let mut mark = run("", x, x + 8.0, lines[0]);
        mark.text = number.to_owned();
        let text = |&y: &f32| run(name, x + 27.0, x + 340.0, y);
        [mark].into_iter().chain(lines.iter().map(text)).collect()
    }

    #[test]
    fn labels_stay_beside_a_text_that_has_a_list() {
        // The minutes of a meeting: the items have numbers with lines of their own beside those of their texts.
        let mut spans = vec![
            run("present|", 78.0, 140.0, 700.0),
            run("they|", 156.0, 510.0, 700.0),
            run("order|", 78.0, 120.0, 590.0),
            run("opened|", 156.0, 550.0, 590.0),
            run("opened|", 156.0, 480.0, 576.0),
            run("matters|", 78.0, 136.0, 540.0),
            run("advised|", 156.0, 560.0, 540.0),
        ];
        spans.extend((1..4).map(|k| run("advised|", 156.0, 560.0, 540.0 - 14.0 * k as f32)));
        for (k, name) in ["one|", "two|", "three|"].iter().enumerate() {
            let y = 678.0 - 22.0 * k as f32;
            spans.extend(item(&format!("{}.", k + 1), name, 176.0, &[y]));
        }
        let expected = "present| they| 1. one| 2. two| 3. three| order| opened| matters| advised|";
        assert_eq!(told(spans), names(expected));
    }

    #[test]
    fn a_label_at_the_right_stands_behind_the_text_beside_it() {
        // The agenda of a meeting: the number of a resolution stands beside the first line of its item. Other items
        // follow before the next one that has a number. The labels are painted first.
        let items = [
            ("1.", "accounts|", Some("first|")),
            ("2.", "directors|", Some("second|")),
            ("3.", "business|", None),
            ("4.", "auditors|", Some("third|")),
            ("5.", "shares|", Some("fourth|")),
            ("6.", "notice|", None),
        ];
        let (mut spans, mut texts, mut expected) = (Vec::new(), Vec::new(), Vec::new());
        for (k, (number, name, label)) in items.into_iter().enumerate() {
            let y = 700.0 - 60.0 * k as f32;
            spans.extend(label.map(|label| run(label, 478.0, 532.0, y)));
            texts.extend(item(number, name, 56.0, &[y, y - 12.0, y - 24.0]));
            expected.extend([number, name]);
            expected.extend(label);
        }
        spans.extend(texts);
        let every: Vec<usize> = (0..spans.len()).collect();
        let Cut::InParts(parts) = Lines::of(&spans, &every).judge(470.0) else {
            panic!("no labels");
        };
        let name = |&at: &usize| spans[at].text.trim_end_matches(['n', ' ']);
        let mut found: Vec<&str> = parts.iter().flatten().map(name).collect();
        found.dedup();
        assert_eq!(found, expected);
    }

    /// The parts of a cut, each with the names of its runs in the order in which they are read.
    fn parts(spans: &[TextSpan], x: f32) -> Option<Vec<Vec<&str>>> {
        let every: Vec<usize> = (0..spans.len()).collect();
        let Cut::InParts(parts) = Lines::of(spans, &every).judge(x) else {
            return None;
        };
        let name = |&at: &usize| spans[at].text.trim_end_matches(['n', ' ']);
        let names = |part: &Vec<usize>| part.iter().map(name).collect();
        Some(parts.iter().map(names).collect())
    }

    #[test]
    fn the_number_below_a_short_label_marks_it() {
        // The rooms of a flat: the number of each stands below that of the flat, and the name of the room between.
        let mut spans = Vec::new();
        for k in 0..4 {
            let y = 430.0 - 30.0 * k as f32;
            let mut number = run("", 82.0, 103.0, y - 13.0);
            number.text = format!("2.0{}", k + 1);
            let mut flat = run("", 82.0, 94.0, y);
            flat.text = "G1".to_owned();
            spans.extend([flat, number, run("room|", 126.0, 200.0, y - 6.0)]);
            spans.push(run("floor|", 126.0, 190.0, y - 16.0));
        }
        let found = parts(&spans, 115.0).expect("labels");
        assert_eq!(found.concat()[..5], ["G1", "2.01", "room|", "floor|", "G1"]);
    }

    #[test]
    fn labels_beside_names_that_stand_in_steps_are_narrow() {
        // The wines of a card: each name is little longer than the price at the right, but they begin at several places.
        let mut spans = Vec::new();
        for k in 0..5 {
            let y = 600.0 - 40.0 * k as f32;
            let x = 420.0 + 11.0 * (k % 4) as f32;
            spans.push(run("wine|", x, x + 95.0, y));
            spans.push(run("grape|", x, x + 80.0, y - 11.0));
            spans.push(run("price|", 560.0, 635.0, y));
        }
        let found = parts(&spans, 555.0).expect("labels");
        assert_eq!(found.concat()[..4], ["wine|", "grape|", "price|", "wine|"]);
    }

    #[test]
    fn columns_whose_texts_end_like_a_marker_are_no_labels() {
        // Two columns of references. The last line of some is the end of an address, such as "8.".
        let mut spans = Vec::new();
        for (name, x) in [("left|", 50.0), ("right|", 320.0)] {
            for k in 0..6 {
                let y = 700.0 - 64.0 * k as f32;
                spans.extend((0..3).map(|line| run(name, x, x + 240.0, y - 11.0 * line as f32)));
                let mut end = run("", x, x + 9.0, y - 33.0);
                end.text = format!("{k}.");
                spans.push(end);
            }
        }
        let every: Vec<usize> = (0..spans.len()).collect();
        let cut = Lines::of(&spans, &every).judge(305.0);
        assert!(matches!(cut, Cut::Between(x) if x > 290.0 && x < 320.0));
    }

    #[test]
    fn a_column_as_wide_as_each_of_two_others_has_no_labels() {
        // The manual of a car: titles in the first and the third column stand on the same height, the second is short.
        let mut spans = Vec::new();
        let mut text = |name: &str, x: f32, block: usize| {
            let y = 500.0 - 44.0 * block as f32;
            spans.push(run(name, x, x + 60.0, y));
            spans.push(run(name, x, x + 176.0, y - 14.0));
            spans.push(run(name, x, x + 150.0, y - 26.0));
        };
        (0..10).for_each(|block| text("left|", 80.0, block));
        text("middle|", 272.0, 0);
        [0, 4, 8]
            .into_iter()
            .for_each(|block| text("right|", 464.0, block));
        let every: Vec<usize> = (0..spans.len()).collect();
        let cut = Lines::of(&spans, &every).judge(456.0);
        assert!(matches!(cut, Cut::Between(x) if x > 448.0 && x < 464.0));
    }

    #[test]
    fn the_number_of_a_page_stays_with_its_title() {
        // A table of contents: the author above each title, the number beside the first or the last line of the title.
        let titles = [(3, 0), (2, 0), (2, 0), (2, 1), (1, 0), (2, 0), (1, 0)];
        let mut spans = vec![run("contents|", 128.0, 208.0, 628.0)];
        let mut expected = names("contents|");
        let mut y = 534.0;
        for (k, (lines, beside)) in titles.into_iter().enumerate() {
            let (author, title) = (format!("author{k}|"), format!("title{k}|"));
            spans.push(run(&author, 128.0, 216.0, y));
            y -= 19.0;
            let line = |line: usize| run(&title, 128.0, 344.0, y - 12.5 * line as f32);
            spans.extend((0..lines).map(line));
            let mut number = run("", 470.0, 481.0, y - 12.5 * beside as f32);
            number.text = format!("{}", 11 + 14 * k);
            expected.extend([author, title, number.text.clone()]);
            spans.push(number);
            y -= 12.5 * lines as f32 + 24.5;
        }
        assert_eq!(told(spans), expected);
    }

    #[test]
    fn a_page_has_the_same_order_in_letters_of_every_weight() {
        // Three schools beside each other. The lines of one row stand on nearly the same height.
        let page = |weight| -> Vec<TextSpan> {
            let columns = [
                ("west|", 69.0, [662.8, 646.7, 467.8, 437.5]),
                ("middle|", 237.0, [663.1, 647.0, 467.6, 438.5]),
                ("east|", 369.0, [663.8, 647.6, 467.8, 437.5]),
            ];
            let lines = columns
                .into_iter()
                .flat_map(|(name, x, ys)| ys.into_iter().map(move |y| run(name, x, x + 105.0, y)));
            lines.map(|line| weighed(line, weight)).collect()
        };
        assert_eq!(told(page(FontWeight::Bold)), told(page(FontWeight::Normal)));
        assert_eq!(
            told(page(FontWeight::Bold))[..3],
            names("west| middle| east|")
        );
    }

    /// What a cut does to a table of names and values.
    fn between_names_and(values: &[&str]) -> bool {
        let row = |(k, value): (usize, &&str)| {
            let y = 700.0 - 12.0 * k as f32;
            let mut value_run = run("", 300.0, 325.0, y);
            value_run.text = (*value).to_owned();
            [run("name|", 50.0, 150.0, y), value_run]
        };
        let spans: Vec<TextSpan> = values.iter().enumerate().flat_map(row).collect();
        let every: Vec<usize> = (0..spans.len()).collect();
        matches!(Lines::of(&spans, &every).judge(225.0), Cut::Between(_))
    }

    #[test]
    fn values_and_the_dots_of_a_line_are_no_markers_of_a_list() {
        assert!(between_names_and(&[
            "14.3", "8.1", "28.5", "2.9", "42.7", "49.8"
        ]));
        assert!(between_names_and(&["."; 6]));
        assert!(!between_names_and(&[
            "1.1", "1.2", "1.2.1", "1.2.2", "1.3", "2.1"
        ]));
        assert!(!between_names_and(&["1.", "2.", "3.", "4.", "5.", "6."]));
    }

    /// A table painted one column after the other: labels that end anywhere, and two numbers for most of them.
    fn table(x: f32, top: f32) -> Vec<TextSpan> {
        let mut columns = [vec![], vec![], vec![]];
        for k in 0..24 {
            let y = top - 15.0 * k as f32;
            columns[0].push(run("label|", x, x + 45.0 + 17.0 * (k % 5) as f32, y));
            for (column, right) in [(1, 215.0), (2, 250.0)] {
                if k % 5 > 0 {
                    let mut number = run("", x + right - 15.0, x + right, y);
                    number.text = format!("{}", 100 * column + k);
                    columns[column].push(number);
                }
            }
        }
        columns.concat()
    }

    #[test]
    fn two_tables_are_parted_before_the_columns_of_one() {
        let cut = |tables: &[TextSpan], x: f32| {
            let every: Vec<usize> = (0..tables.len()).collect();
            match Lines::of(tables, &every).judge(x) {
                Cut::Between(x) => x,
                _ => panic!("no cut"),
            }
        };
        let two = [table(40.0, 700.0), table(325.0, 699.5)].concat();
        assert!((290.0..325.0).contains(&cut(&two, 196.0)));
        // Rows that are set as one line are those of one table.
        let one = [table(40.0, 700.0), table(325.0, 700.0)].concat();
        assert!((153.0..240.0).contains(&cut(&one, 196.0)));
        // The first two of three tables would stay together, and their rows are not level.
        let three = [table(40.0, 692.5), table(325.0, 700.0), table(610.0, 699.5)];
        assert!((438.0..525.0).contains(&cut(&three.concat(), 481.0)));
    }

    /// The names in each part of a cut at `x` that goes through some lines and between others.
    fn parts_at(spans: &[TextSpan], x: f32) -> Vec<String> {
        let every: Vec<usize> = (0..spans.len()).collect();
        let Cut::InParts(parts) = Lines::of(spans, &every).judge(x) else {
            panic!("no parts")
        };
        let name = |i: usize| spans[i].text.split('|').next().unwrap_or("").to_owned();
        let names = |part: Vec<usize>| {
            let mut names: Vec<String> = part.into_iter().map(name).collect();
            names.dedup();
            names.join(" ")
        };
        parts.into_iter().map(names).collect()
    }

    #[test]
    fn a_block_that_is_wider_than_the_column_above_it_is_whole() {
        // The first place for a gutter lies in a wide blank of the last line of the left block.
        let mut spans = column("top|", 35.0, 555.0, 780.0, 12);
        spans.extend(column("left|☐", 35.0, 130.0, 600.0, 4));
        spans.extend(column("right|☐", 300.0, 400.0, 600.0, 4));
        for (x0, x1, y) in [
            (37.0, 277.0, 540.0),
            (37.0, 180.0, 528.0),
            (37.0, 98.0, 516.0),
            (187.0, 222.0, 516.0),
            (37.0, 180.0, 504.0),
        ] {
            spans.push(run("frame|", x0, x1, y));
        }
        spans.extend(column("beside|", 303.0, 547.0, 540.0, 4));
        // The foot of the page belongs to neither.
        spans.push(run("foot|", 71.0, 143.0, 400.0));
        spans.push(run("foot|", 246.0, 378.0, 400.0));
        let parts = parts_at(&spans, 183.0);
        assert_eq!(parts, ["top", "left frame", "right beside", "foot"]);
        // Without boxes the two columns above are a text, which shows its gutter.
        spans
            .iter_mut()
            .for_each(|s| s.text = s.text.replace('☐', "a"));
        assert_ne!(parts_at(&spans, 183.0), parts);
    }

    #[test]
    fn a_title_across_two_columns_moves_no_gutter() {
        // The white behind the numbers goes past the title, but the title begins with none of the blocks there.
        let mut spans = Vec::new();
        for top in [700.0, 600.0] {
            for k in 0..6 {
                let y = top - 12.0 * k as f32;
                let mut number = run("", 50.0, 56.0, y);
                number.text = format!("{}", k + 1);
                spans.extend([
                    number,
                    run("text|", 100.0, 280.0, y),
                    run("right|", 310.0, 540.0, y),
                ]);
            }
        }
        spans.push(run("title|", 200.0, 400.0, 620.0));
        let every: Vec<usize> = (0..spans.len()).collect();
        let lines = Lines::of(&spans, &every);
        let region = lines.cut(295.0).unwrap();
        assert!(region.moved(&region.parts()).is_none());
    }

    #[test]
    fn numbers_before_a_text_are_a_column_of_their_own() {
        // What stands level with the lines of a text says nothing about them.
        let mut spans = Vec::new();
        for k in 0..12 {
            let mut number = run("", 60.0, 75.0, 700.0 - 24.0 * k as f32);
            number.text = format!("{}", 1200 - 100 * k);
            spans.push(number);
        }
        spans.extend(column("text|", 150.0, 540.0, 700.0, 24));
        let every: Vec<usize> = (0..spans.len()).collect();
        assert!(matches!(
            Lines::of(&spans, &every).judge(112.0),
            Cut::Between(_)
        ));
    }

    #[test]
    fn a_line_that_comes_near_to_the_next_column_ends_there() {
        let mut spans = Vec::new();
        for k in 0..12 {
            let y = 700.0 - 12.0 * k as f32;
            // Every third line of the left column leaves no more than the space of a word.
            let end = if k % 3 == 1 { 298.0 } else { 275.0 };
            spans.extend([run("left|", 50.0, end, y), run("right|", 300.0, 540.0, y)]);
        }
        assert_eq!(told(spans), names("left| right|"));
    }

    #[test]
    fn the_numbers_of_a_list_stay_with_their_items() {
        // The titles of the sections start where the numbers do.
        let sections = [
            ("A|", &[1, 1][..]),
            ("B|", &[1, 1, 1, 2, 2, 1, 2]),
            ("C|", &[1, 1, 1, 2, 1, 2]),
        ];
        let (mut spans, mut expected) = (Vec::new(), Vec::new());
        let mut y = 710.0;
        for (section, items) in sections {
            spans.push(run(section, 72.5, 307.5, y));
            expected.push(section.to_owned());
            y -= 23.5;
            for (k, &lines) in items.iter().enumerate() {
                let mut number = run("", 72.5, 80.8, y);
                number.text = format!("{}.", k + 1);
                let name = format!("{section}{k}");
                expected.extend([number.text.clone(), name.clone()]);
                spans.push(number);
                for line in 0..lines {
                    let end = if line + 1 < lines {
                        540.0
                    } else {
                        300.0 + 40.0 * k as f32
                    };
                    spans.push(run(&name, 108.5, end, y - 11.5 * line as f32));
                }
                y -= 11.5 * lines as f32 + 12.0;
            }
        }
        assert_eq!(told(spans), expected);
    }

    #[test]
    fn two_texts_with_their_titles_on_the_same_height_are_columns() {
        // One text in two languages. The last lines of two parts end with a colon.
        let mut spans = Vec::new();
        for (name, x, colons) in [("left|", 50.0, &[7, 27][..]), ("right|", 320.0, &[])] {
            let tops = (0..8).map(|k| 700.0 - 12.0 * k as f32);
            let titles = (0..5).map(|k| 570.0 - 44.0 * k as f32);
            let below = (0..15).map(|k| 350.0 - 12.0 * k as f32);
            for (k, y) in tops.chain(titles).chain(below).enumerate() {
                let mut line = run(
                    name,
                    x,
                    if (8..13).contains(&k) {
                        x + 90.0
                    } else {
                        x + 230.0
                    },
                    y,
                );
                if colons.contains(&k) {
                    line.text.push(':');
                }
                spans.push(line);
            }
        }
        let every: Vec<usize> = (0..spans.len()).collect();
        assert!(matches!(
            Lines::of(&spans, &every).judge(300.0),
            Cut::Between(_)
        ));
    }

    #[test]
    fn two_columns_of_titles_with_colons_are_no_labels() {
        let mut spans = Vec::new();
        for (name, x) in [("left|", 50.0), ("right|", 320.0)] {
            for k in 0..5 {
                let y = 700.0 - 42.0 * k as f32;
                let mut title = run(name, x, x + 60.0, y);
                title.text = format!("{name}:");
                spans.push(title);
                spans.push(run(name, x, x + 200.0, y - 12.0));
                spans.push(run(name, x, x + 200.0, y - 24.0));
            }
        }
        let every: Vec<usize> = (0..spans.len()).collect();
        let cut = Lines::of(&spans, &every).judge(285.0);
        assert!(matches!(cut, Cut::Between(x) if x > 250.0 && x < 320.0));
    }
}
