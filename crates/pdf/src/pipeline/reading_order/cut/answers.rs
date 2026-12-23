//! Questions at the left and the boxes for their answers at the right.
//!
//! Such a page looks like two columns. Read as columns, it gives all questions and then all boxes, and nobody can tell
//! any more what was answered. The boxes show that the right side is no column of text: each question begins level with
//! the first box of its answers.
use super::{Region, Side, APART, BESIDE, MOST, PAIRS, ROW, TIGHT};
use crate::extractors::forms::{EMPTY, TICKED};
use std::collections::HashMap;
use std::ops::Range;

/// The widest distance between two lines of one question, by the letter size.
const LOOSE: f32 = 1.5;

/// Lines of one side that stand beside each other.
struct Row {
    lines: Vec<usize>,
    y: f32,
    em: f32,
}

impl Row {
    /// How far a row beside this one can stand above or below it.
    fn reach(&self, other: &Row) -> f32 {
        BESIDE * self.em.min(other.em)
    }

    fn beside(&self, other: &Row) -> bool {
        (self.y - other.y).abs() < self.reach(other)
    }
}

/// Whether a text begins with a bracket that holds more than the letter or the number of an item.
fn is_remark(text: &str) -> bool {
    let inside = text.strip_prefix(['(', '\u{FF08}']);
    inside.is_some_and(|rest| !rest.chars().take(5).any(|c| matches!(c, ')' | '\u{FF09}')))
}

impl Region<'_> {
    /// Whether a run of a line begins or ends with a box to tick, as it does where the box has a label.
    fn boxed(&self, k: usize) -> bool {
        let sign = |text: &str| {
            text.starts_with([TICKED, EMPTY]) || text.trim_end().ends_with([TICKED, EMPTY])
        };
        self.lines[k].runs.iter().any(|&i| sign(&self.all[i].text))
    }

    fn rows_at(&self, part: &Range<usize>, side: Side) -> Vec<Row> {
        let mut rows: Vec<Row> = Vec::new();
        for k in self.of(part, side) {
            let line = &self.lines[k];
            match rows.last_mut() {
                Some(row) if (row.y - line.y).abs() <= ROW * row.em.min(line.em) => {
                    row.lines.push(k);
                }
                _ => rows.push(Row {
                    lines: vec![k],
                    y: line.y,
                    em: line.em,
                }),
            }
        }
        rows
    }

    /// The letters and signs of a row, every box as an empty one.
    fn letters(&self, row: &Row) -> String {
        let runs = row.lines.iter().flat_map(|&k| &self.lines[k].runs);
        let letters = runs.flat_map(|&i| self.all[i].text.chars());
        let letters = letters.filter(|c| !c.is_whitespace());
        letters
            .map(|c| if c == TICKED { EMPTY } else { c })
            .collect()
    }

    /// Where the rows of a part begin whose left side asks and whose right side has the boxes for the answers.
    pub(super) fn answers(&self, part: &Range<usize>) -> Option<Vec<usize>> {
        if !self.of(part, Side::Right).any(|k| self.boxed(k)) {
            return None;
        }
        let ticks = |row: &Row| row.lines.iter().any(|&k| self.boxed(k));
        // Between the boxes stands a unit or a note, but no text.
        let mut answers = self.rows_at(part, Side::Right);
        let all = answers.len();
        answers.retain(ticks);
        // A list does not offer the same twice: such boxes belong to the words before them, be there a box too.
        let label = |row: &Row| self.letters(row);
        let alike = answers.len() > 1
            && answers
                .windows(2)
                .all(|two| label(&two[0]) == label(&two[1]));
        let asked = self.rows_at(part, Side::Left);
        let own = asked.iter().filter(|row| ticks(row)).count();
        let list = !alike && own as f32 > (1.0 - MOST) * asked.len() as f32;
        if list || 2 * answers.len() < all {
            return None;
        }
        // The first box that does not stand above a row of the left side.
        let from = |row: &Row| answers.partition_point(|a| a.y >= row.y + a.reach(row));
        let answered = |row: &Row| answers.get(from(row)).is_some_and(|a| a.beside(row));

        // A question goes on in the next line, unless white parts the two, the first one ends a sentence or both have
        // boxes. A small letter and a remark in brackets always go on, a line with a box of its own never.
        let texts: Vec<String> = asked.iter().map(label).collect();
        let usual = self.usual(self.of(part, Side::Left)).unwrap_or(f32::MAX);
        let begins = |&n: &usize| {
            let Some(above) = n.checked_sub(1) else {
                return true;
            };
            let (row, before) = (&asked[n], &asked[above]);
            // A file can give a size below zero.
            let em = row.em.abs();
            let usual = usual.max(TIGHT * em).min(LOOSE * em);
            let small = texts[n].starts_with(char::is_lowercase) || is_remark(&texts[n]);
            let ends = texts[above].ends_with(['.', '?', '!', ':', '。', '？', '！', '：', '؟']);
            before.y - row.y > APART * usual
                || ticks(row)
                || !small && (ends || answered(before) && answered(row))
        };
        let begins: Vec<usize> = (0..asked.len()).filter(begins).collect();
        // A box above the first question is the answer to none of them.
        if from(asked.first()?) > 0 {
            return None;
        }

        // Each question with its rows of boxes.
        let ends = begins.iter().skip(1).copied().chain([asked.len()]);
        let blocks = begins.iter().copied().zip(ends).map(|(a, b)| {
            let end = asked.get(b).map_or(answers.len(), from);
            (a..b, from(&asked[a])..end)
        });
        let blocks: Vec<(Range<usize>, Range<usize>)> =
            blocks.filter(|(_, boxes)| !boxes.is_empty()).collect();
        // The same answers below each other, more white than between two answers to one question, or a box beside every
        // question show that other answers begin.
        let first = |boxes: &Range<usize>| label(&answers[boxes.start]);
        let mut same: HashMap<String, usize> = HashMap::new();
        for (_, boxes) in &blocks {
            *same.entry(first(boxes)).or_default() += 1;
        }
        let step = |n: usize| answers[n - 1].y - answers[n].y;
        let inner = blocks
            .iter()
            .flat_map(|(_, boxes)| (boxes.start + 1..boxes.end).map(step))
            .reduce(f32::min);
        let single = blocks.len() >= PAIRS && inner.is_none();
        let fits = |(lines, boxes): &&(Range<usize>, Range<usize>)| {
            let top = &answers[boxes.start];
            let level = top.beside(&asked[lines.start]) || top.beside(&asked[lines.end - 1]);
            let white = || inner.is_some_and(|inner| step(boxes.start) > APART * inner);
            level && (single || boxes.start == 0 || same[&first(boxes)] > 1 || white())
        };
        let fit = blocks.iter().filter(fits).count();
        if fit < 2 || (fit as f32) < MOST * blocks.len() as f32 {
            return None;
        }
        let start = |&n: &usize| {
            let k = asked[n].lines[0];
            self.beside(k, Side::Right).min().map_or(k, |j| j.min(k))
        };
        let mut rows: Vec<usize> = begins.iter().map(start).collect();
        rows.sort_unstable();
        rows.dedup();
        Some(rows)
    }
}
