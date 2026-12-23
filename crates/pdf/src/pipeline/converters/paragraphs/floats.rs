//! What stands between the two halves of a paragraph that goes on at the head of the next column.
//!
//! The order of reading goes down one column, with the notes and the foot of the page below it, and
//! then to the next one, above whose text the running head, a table or a picture with its words can
//! stand. None of them belongs into the middle of a sentence. They all go behind the paragraph.

use super::{goes_on, meet, mirror, Column, Line, Run};
use crate::layout::TextSpan;
use crate::pipeline::OrderedTextSpan;
use doctwill_core::titles::caption;

/// The most lines between the two halves.
const MOST: usize = 80;
/// The most lines of a title, a running head or a running foot.
const FEW: usize = 2;
/// The size of notes and of the words of a picture, in sizes of the text.
const SMALLER: f32 = 0.93;

/// The printed lines of a page in the order of reading.
struct Lines {
    all: Vec<Line>,
    /// Whether a line is none of a text: a table, or what is turned to the side.
    free: Vec<bool>,
    /// The first and the last line of the column that each of them stands in.
    columns: Vec<(usize, usize)>,
}

/// A paragraph that goes on at the head of another column.
struct Torn {
    /// The last line of its first half, the first one of its second half, and the one behind that.
    last: usize,
    next: usize,
    end: usize,
}

/// Takes what can stand anywhere on a page out of the paragraphs that it interrupts. `role` tells
/// whether a run is part of a text, and is empty for a run that is left out.
pub(in super::super) fn clear<'a>(
    spans: &mut Vec<&'a OrderedTextSpan>,
    role: impl Fn(&'a OrderedTextSpan) -> Option<bool>,
) {
    // Only the text of another column begins higher up.
    let up =
        |s: &[&OrderedTextSpan]| s[1].span.bbox.y > s[0].span.bbox.y + 3. * s[0].span.font_size;
    if !spans.windows(2).any(up) {
        return;
    }
    let lines = Lines::read(spans, &role);
    let words = |i: usize| {
        let runs = spans[lines.all[i].first..].iter().take(4);
        let words: Vec<&str> = runs.map(|s| s.span.text.as_str()).collect();
        words.join(" ")
    };
    let torn = lines.torn(words);
    if torn.is_empty() {
        return;
    }
    let places = lines.places(&torn);
    let mut order: Vec<usize> = (0..lines.all.len()).collect();
    order.sort_by_key(|&i| places[i].map_or((i, true), |before| (before, false)));
    let first = |i: usize| lines.all.get(i).map_or(spans.len(), |line| line.first);
    // Many programs write a blank before the first word of a column. It is in no line.
    let blank = |s: &OrderedTextSpan| s.span.text.trim().is_empty();
    let mut halves = vec![false; lines.all.len()];
    torn.iter().for_each(|t| halves[t.last] = true);
    let runs = order.into_iter().flat_map(|i| {
        let runs = &spans[first(i)..first(i + 1)];
        let word = |s: &&'a OrderedTextSpan| !blank(s) && role(s).is_some();
        let end = runs.iter().rposition(word).filter(|_| halves[i]);
        let (line, behind) = runs.split_at(end.map_or(runs.len(), |end| end + 1));
        line.iter().chain(behind.iter().filter(|s| !blank(s)))
    });
    *spans = spans[..first(0)].iter().chain(runs).copied().collect();
}

fn level(s: &TextSpan) -> bool {
    s.rotation_degrees == 0. && s.wmode == 0 && !s.mirrored && s.font_size > 0.
}

impl Lines {
    fn read<'a>(
        spans: &[&'a OrderedTextSpan],
        role: impl Fn(&'a OrderedTextSpan) -> Option<bool>,
    ) -> Self {
        let mut all: Vec<Line> = Vec::new();
        let mut free: Vec<bool> = Vec::new();
        for (i, &span) in spans.iter().enumerate() {
            let Some(text) = role(span).filter(|_| !span.span.text.trim().is_empty()) else {
                continue;
            };
            let (run, apart) = (Run::of(&span.span), !text || !level(&span.span));
            match all.last_mut().filter(|_| free.last() == Some(&apart)) {
                Some(_) if apart => {}
                Some(line) if line.holds(&run) => line.add(&run),
                _ => {
                    all.push(Line::of(i, &run));
                    free.push(apart);
                }
            }
        }
        mirror(&mut all);
        let mut columns: Vec<(usize, usize)> = (0..all.len()).map(|i| (i, i)).collect();
        for i in 1..all.len() {
            if !free[i - 1] && !free[i] && all[i - 1].over(&all[i]) {
                columns[i].0 = columns[i - 1].0;
            }
        }
        for i in (1..all.len()).rev() {
            if columns[i].0 < i {
                columns[i - 1].1 = columns[i].1;
            }
        }
        Self { all, free, columns }
    }

    /// The step down to a line from the one above it in its column.
    fn step(&self, i: usize) -> Option<f32> {
        let (first, _) = self.columns.get(i)?;
        (*first < i).then(|| self.all[i - 1].y - self.all[i].y)
    }

    /// Whether a line is in letters like those of another one.
    fn alike(&self, i: usize, k: usize) -> bool {
        self.all[i].alike(self.all[k].em) && self.all[i].bold.1 == self.all[k].bold.1
    }

    /// Whether a line stands apart from the one above it: at the head of its column, in other
    /// letters, or further below than the lines around the two.
    fn apart(&self, i: usize) -> bool {
        let Some(step) = self.step(i) else {
            return true;
        };
        let near = [self.step(i - 1), self.step(i + 1)].into_iter().flatten();
        !self.alike(i - 1, i) || step > 1.5 * near.fold(f32::MAX, f32::min)
    }

    /// The paragraphs that go on at the head of another column. `words` gives the first words of a
    /// line.
    fn torn(&self, words: impl Fn(usize) -> String) -> Vec<Torn> {
        let mut torn: Vec<Torn> = Vec::new();
        for next in (1..self.all.len()).filter(|&i| !self.free[i] && self.apart(i)) {
            let last = self.half(next, &words);
            let Some(last) = last.filter(|&last| torn.last().is_none_or(|t| t.next <= last)) else {
                continue;
            };
            let column = Column::new(&self.all[next..=self.columns[next].1]);
            let begins = |i: &usize| !column.turn(*i).goes_on();
            let end = (1..column.lines.len()).find(begins);
            let end = next + end.unwrap_or(column.lines.len());
            torn.push(Torn { last, next, end });
        }
        torn
    }

    /// The last line of the text that goes on with a line. What stands between them is in smaller
    /// letters, has the number of a picture or a table, or is as short as a title and a running head
    /// are.
    fn half(&self, next: usize, words: impl Fn(usize) -> String) -> Option<usize> {
        let b = &self.all[next];
        let column = |last: usize| &self.all[self.columns[last].0..=last];
        let below = &self.all[next..=self.columns[next].1];
        // The first lines of short pieces in the letters of the text.
        let mut short = Vec::new();
        let mut at = next;
        while at > 0 && next - at < MOST {
            at -= 1;
            if self.free[at] || self.all[at].em < SMALLER * b.em {
                continue;
            }
            let end = at;
            if self.alike(at, next) {
                if goes_on(column(at), below) && meet(&self.all, at, next, |i| !self.free[i]) {
                    let aside = |&i: &usize| self.outside(i, at, next);
                    return short.iter().all(aside).then_some(at);
                }
            } else if !b.small {
                // Only small letters show that a line behind a title begins no text.
                return None;
            }
            while !self.apart(at) && next - at < MOST {
                at -= 1;
            }
            if !caption(&words(at)) {
                if end - at >= FEW {
                    return None;
                }
                if self.alike(at, next) {
                    short.push(at);
                }
            }
        }
        None
    }

    /// Whether a line stands above both halves of a paragraph with all that is above them in their
    /// columns, as a running head does, or below both.
    fn outside(&self, i: usize, last: usize, next: usize) -> bool {
        let (y, near) = (self.all[i].y, 0.5 * self.all[i].em);
        let head = self.all[self.columns[last].0].y;
        let foot = self.all[self.columns[next].1].y;
        y > head.max(self.all[next].y) - near || y < foot.min(self.all[last].y) + near
    }

    /// The line before which each line goes that stands between two halves.
    fn places(&self, torn: &[Torn]) -> Vec<Option<usize>> {
        // A paragraph can go on over more than two columns.
        let mut ends: Vec<usize> = (0..=self.all.len()).collect();
        for t in torn.iter().rev() {
            ends[t.last + 1] = ends[t.end];
        }
        let mut places = vec![None; self.all.len()];
        for t in torn {
            places[t.last + 1..t.next].fill(Some(ends[t.last + 1]));
        }
        places
    }
}
