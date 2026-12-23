//! Another gutter for the lower part of a form.
//!
//! One gutter is looked for in all lines of a region. The labels of boxes to tick are short, so two columns of them leave
//! a wide white, and the place can be found far from the gutter. Below them a form can have two frames of which the left
//! one is wider: the place goes through a line or two of it then, and other words of it are taken for those of the frame
//! beside it. The white between the frames tells where they part: it goes past the lines that cross the first place, and
//! has columns above and below them.
use super::{near, Line, Part, Region, Side, PAIRS, ROW};
use crate::extractors::forms::is_box;
use crate::utils::safe_float_cmp;
use std::borrow::Cow;
use std::cell::OnceCell;
use std::ops::Range;

/// Places in a region, and places of white at each, that are looked at.
const MOST: usize = 8;
/// Rows in which lines of both blocks stand beside each other, above the lines between and below them. One can be there
/// by chance.
const ROWS: usize = 2;

impl Region<'_> {
    /// The region with the gutter of some lines moved to the white that parts all of them. All lines around these are
    /// left for a cut of their own.
    pub(super) fn moved(&self, parts: &[Part]) -> Option<Region<'_>> {
        let across = parts.windows(3).filter_map(|part| match part {
            [Part::Columns(above), Part::Plain(over), Part::Columns(below)] => {
                Some((above, over, below))
            }
            _ => None,
        });
        // Several lines go across on purpose, as a table does. A text fills its columns and shows their gutter.
        let few = across.filter(|(above, over, below)| {
            over.len() < PAIRS
                && [*above, *below]
                    .into_iter()
                    .any(|part| self.has_boxes(part))
        });
        let mut few = few.take(MOST);
        few.find_map(|(above, over, below)| {
            let ways = [above, below]
                .into_iter()
                .flat_map(|part| self.whites(part));
            let mut ways = ways.map(|white| self.along(over, white));
            ways.find_map(|(run, x)| self.moved_at([above, over, below], run, x))
        })
    }

    /// Whether most lines of a part are boxes to tick with their labels.
    fn has_boxes(&self, part: &Range<usize>) -> bool {
        let with_box = |line: &&Line| line.runs.iter().any(|&i| self.all[i].text.contains(is_box));
        2 * self.lines[part.clone()].iter().filter(with_box).count() > part.len()
    }

    /// The places of white in a part, no narrower than a letter. The one between the two sides can get narrow where a
    /// wider block follows.
    fn whites(&self, part: &Range<usize>) -> Vec<(f32, f32)> {
        let lines = &self.lines[part.clone()];
        let em = lines.iter().map(|l| l.em).fold(0.0, f32::max);
        let mut words: Vec<(f32, f32)> = lines.iter().map(|l| (l.x0, l.ink)).collect();
        words.sort_by(|a, b| safe_float_cmp(a.0, b.0));
        let mut end = f32::MAX;
        let mut whites = Vec::new();
        for (x0, ink) in words {
            if x0 - end >= em {
                whites.push((end, x0));
            }
            end = if end == f32::MAX { ink } else { end.max(ink) };
        }
        whites.truncate(MOST);
        whites
    }

    fn moved_at(&self, parts: [&Range<usize>; 3], run: Range<usize>, x: f32) -> Option<Region<'_>> {
        let [above, over, below] = parts;
        if run.start > over.start || run.end < over.end {
            return None;
        }
        let own = Region::cut_at(self.all, &self.lines[run.clone()], x)?;
        // Both parts have columns at this place as well.
        let shift = |k: usize| k - run.start;
        let first = shift(run.start.max(above.start))..shift(over.start);
        let last = shift(over.end)..shift(run.end.min(below.end));
        let rows = [first.clone(), last.clone()].map(|part| own.pairs(part));
        if rows.into_iter().any(|rows| rows < ROWS)
            || own.pairs(0..own.lines.len()) < self.pairs(run.clone()).max(PAIRS)
        {
            return None;
        }
        // Where every line keeps its side the same columns are meant, and what crosses them goes across on purpose.
        let changes = |k: usize| own.sides[k] != self.sides[k + run.start];
        if !first.chain(last).any(changes) {
            return None;
        }
        // A line that crossed the first place begins where the block begins to which it belongs now.
        let left = |side: Side| {
            let lines = own.of(&(0..own.lines.len()), side);
            lines.map(|k| own.lines[k].x0).fold(f32::MAX, f32::min)
        };
        let begins = [Side::Left, Side::Right].map(|side| (side, left(side)));
        let flush = |k: usize| {
            let begins = begins.iter().find(|(side, _)| *side == own.sides[k]);
            begins.is_some_and(|(_, x0)| own.lines[k].x0 - x0 <= own.lines[k].em)
        };
        let mut over = over.clone().map(shift);
        if !over.any(flush) {
            return None;
        }
        let (before, after) = (run.start, self.lines.len() - run.end);
        let lines = [
            &self.lines[..run.start],
            &own.lines[..],
            &self.lines[run.end..],
        ]
        .concat();
        let sides = |n| std::iter::repeat_n(Side::Over, n);
        let paired = |n| std::iter::repeat_n(false, n);
        Some(Region {
            all: self.all,
            near: near(&lines),
            markers: vec![OnceCell::new(); lines.len()],
            lines: Cow::Owned(lines),
            sides: sides(before)
                .chain(own.sides.iter().copied())
                .chain(sides(after))
                .collect(),
            paired: paired(before)
                .chain(own.paired.iter().copied())
                .chain(paired(after))
                .collect(),
        })
    }

    /// The lines around some that a white parts too, and its middle. It can get narrower on the way.
    fn along(&self, part: &Range<usize>, white: (f32, f32)) -> (Range<usize>, f32) {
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
            (wide(rest) >= line.em).then_some(rest)
        };
        // Row by row: the words of one line stand on both sides, or it goes across.
        let mut white = white;
        let mut run = part.start..part.start;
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
