//! Another gutter for the lower or the upper part of a region.
//!
//! One gutter is looked for in all lines of a region. A page can have blocks of several widths: two columns of boxes to
//! tick, and below them two frames of which the left one is wider than its column of boxes. The place that was found
//! goes through the words of the wider block then, and its lines are read across those of the one beside it. The white
//! between the lower blocks tells where they part: it goes further up and down than the lines that the first place
//! leaves whole, and the line that crossed the first place begins where the other lines of its block begin.
use super::{Part, Region, Side, PAIRS, ROW};
use crate::utils::safe_float_cmp;
use std::borrow::Cow;
use std::ops::Range;

/// Parts with columns, and places of white in one, that are looked at.
const MOST_PARTS: usize = 8;

impl Region<'_> {
    /// The region with the gutter of some lines moved to the white that parts more of them. All lines around these are
    /// left for a cut of their own.
    pub(super) fn moved(&self, parts: &[Part]) -> Option<Region<'_>> {
        if !self.sides.contains(&Side::Over) {
            return None;
        }
        let columns = |part: &Part| match part {
            Part::Columns(part) => Some(part.clone()),
            _ => None,
        };
        let columns = parts.iter().filter_map(columns).take(MOST_PARTS);
        columns.into_iter().find_map(|part| self.moved_at(&part))
    }

    fn moved_at(&self, part: &Range<usize>) -> Option<Region<'_>> {
        let of = |side| self.of(part, side).map(|k| &self.lines[k]);
        let start = of(Side::Right).map(|l| l.x0).fold(f32::MAX, f32::min);
        let end = of(Side::Left).map(|l| l.ink).fold(f32::MIN, f32::max);
        let em = self.lines[part.clone()]
            .iter()
            .map(|l| l.em)
            .fold(0.0, f32::max);
        // The white between the two sides can get narrow where a wider block follows. Any other is no narrower than it.
        let wide = em.max(start - end);
        let least = |(from, to): (f32, f32)| {
            let between = from < start && to >= start;
            if between {
                em
            } else {
                wide
            }
        };
        let mut words: Vec<(f32, f32)> = self.lines[part.clone()]
            .iter()
            .map(|l| (l.x0, l.ink))
            .collect();
        words.sort_by(|a, b| safe_float_cmp(a.0, b.0));
        let mut end = words.first()?.1;
        let mut whites = Vec::new();
        for (x0, ink) in words {
            if x0 - end >= least((end, x0)) {
                whites.push((end, x0));
            }
            end = end.max(ink);
        }
        let runs = whites.into_iter().take(MOST_PARTS);
        let runs = runs.map(|white| self.along(part, white, least(white)));
        let (run, x) = runs.max_by_key(|(run, _)| run.len())?;
        if run.len() == part.len() {
            return None;
        }
        // The lines that crossed the first place begin where the block begins to which they belong now.
        let block = |k: usize| {
            let left = self.lines[k].x0 < x;
            let same = run.clone().filter(move |&j| (self.lines[j].x0 < x) == left);
            same.map(|j| self.lines[j].x0).fold(f32::MAX, f32::min)
        };
        let mut over = self.of(&run, Side::Over);
        if !over.any(|k| self.lines[k].x0 - block(k) <= self.lines[k].em) {
            return None;
        }
        let own = Region::cut_at(self.all, &self.lines[run.clone()], x)?;
        if own.pairs(0..own.lines.len()) < self.pairs(run.clone()).max(PAIRS) {
            return None;
        }
        let (before, after) = (run.start, self.lines.len() - run.end);
        let lines = [
            &self.lines[..run.start],
            &own.lines[..],
            &self.lines[run.end..],
        ];
        let sides = |n| std::iter::repeat_n(Side::Over, n);
        let paired = |n| std::iter::repeat_n(false, n);
        Some(Region {
            all: self.all,
            lines: Cow::Owned(lines.concat()),
            sides: sides(before).chain(own.sides).chain(sides(after)).collect(),
            paired: paired(before)
                .chain(own.paired)
                .chain(paired(after))
                .collect(),
        })
    }

    /// How far up and down some white goes that no line crosses, and its middle. It can get narrower on the way.
    fn along(&self, part: &Range<usize>, white: (f32, f32), least: f32) -> (Range<usize>, f32) {
        let same = |a: usize, b: usize| {
            let (a, b) = (&self.lines[a], &self.lines[b]);
            (a.y - b.y).abs() <= ROW * a.em.min(b.em)
        };
        let past = |(from, to): (f32, f32), k: usize| {
            let line = &self.lines[k];
            let left = (from, to.min(line.x0));
            let right = (from.max(line.ink), to);
            let wide = |white: (f32, f32)| white.1 - white.0;
            let rest = if wide(left) > wide(right) {
                left
            } else {
                right
            };
            (wide(rest) >= least).then_some(rest)
        };
        // Row by row: the words of one line stand on both sides, or it goes across.
        let mut white = white;
        let mut run = part.clone();
        while run.end < self.lines.len() {
            let row = (run.end..self.lines.len()).take_while(|&k| same(run.end, k));
            let row = run.end..row.last().unwrap_or(run.end) + 1;
            let Some(rest) = row.clone().try_fold(white, past) else {
                break;
            };
            (white, run.end) = (rest, row.end);
        }
        while run.start > 0 {
            let last = run.start - 1;
            let row = (0..run.start).rev().take_while(|&k| same(last, k));
            let row = row.last().unwrap_or(last)..run.start;
            let Some(rest) = row.clone().try_fold(white, past) else {
                break;
            };
            (white, run.start) = (rest, row.start);
        }
        (run, (white.0 + white.1) / 2.0)
    }
}
