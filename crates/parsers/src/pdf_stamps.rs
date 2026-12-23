//! Marks that a program prints on the sheets of a document.
//!
//! A shop, a journal or an office puts a line on every page: "ONLY FOR REFERENCE" across it in large
//! letters, or "Downloaded on 9/15/2021" up its side. It is none of the text, and the pages around have
//! it at the same place. What it says stays in the text once, as a running line does.
use super::{AROUND, BAND, LARGER, MIN_LETTERS, Mark, Step, letters, step, words};
use doctwill_pdf::TurnedLines;
use doctwill_pdf::geometry::Rect;
use doctwill_pdf::layout::{TextSpan, TurnedLine, is_slanted};
use std::cell::OnceCell;
use std::sync::OnceLock;

/// Space between a line up the side of a page and its text, in em. The label of an axis stands at the
/// numbers of its chart.
const APART: f32 = 1.5;
/// How many of the pages before, or of those behind, have the same mark: at least so many, and this
/// share of them. The name of a column can stand upright at the same place on two pages.
const MANY: (usize, f32) = (2, 2. / 3.);
/// How far the marks of a left and a right page can be from the same place, in parts of the width of the
/// sheet: a book has more space on its inner sides.
const INNER: f32 = 0.05;

/// The marks of all pages, as far as they were asked for.
pub struct Stamps {
    lines: TurnedLines,
    marks: Vec<OnceLock<Vec<Mark>>>,
}

impl Stamps {
    pub fn new(lines: TurnedLines) -> Self {
        let marks = lines.iter().map(|_| OnceLock::new()).collect();
        Self { lines, marks }
    }

    /// The lines of a page that are not level, each with its words.
    fn page(&self, page: usize) -> impl Iterator<Item = (&TurnedLine, &Mark)> {
        let lines = self.lines.get(page).map_or(&[][..], Vec::as_slice);
        let marks = self.marks.get(page).map_or(&[][..], |marks| {
            marks.get_or_init(|| {
                let marks = lines.iter().map(|line| Mark::of(words(&line.text)));
                marks.collect()
            })
        });
        lines.iter().zip(marks)
    }

    /// The marks of a page that the pages around have too. `spans` are its runs, and `visible` is the part
    /// of it that a reader sees. The text of the document has this size.
    pub fn of(
        &self,
        page: usize,
        spans: &[TextSpan],
        visible: Rect,
        size: Option<f32>,
    ) -> Vec<TurnedLine> {
        let sides = OnceCell::new();
        let marks = self.page(page).filter(|&(line, mark)| {
            letters(&mark.key) >= MIN_LETTERS
                && match is_slanted(line.degrees) {
                    // The names of the columns of a chart stand at an angle too, in small letters.
                    true => size.is_some_and(|size| line.size > LARGER * size),
                    false => beside(line, sides.get_or_init(|| level(spans, visible)), visible),
                }
                && self.runs_on(line, mark, page, visible)
        });
        marks.map(|(line, _)| line.clone()).collect()
    }

    /// Whether most pages before or behind have this mark at its place, or the same with a number that
    /// counts with the pages, and none of them another one, or so many pages in a row have it. A name on
    /// a map moves from sheet to sheet, and a ribbon that says something of its page has other words on
    /// some of them.
    fn runs_on(&self, line: &TurnedLine, mark: &Mark, page: usize, visible: Rect) -> bool {
        let same = |other: &Mark, j: usize| {
            other.key == mark.key
                || other.words.len() == mark.words.len()
                    && match j < page {
                        true => step(other, mark, page - j) == Some(Step::Counts),
                        false => step(mark, other, j - page) == Some(Step::Counts),
                    }
        };
        let middle = |r: &Rect| r.x + r.width / 2.;
        let there = |other: &TurnedLine| {
            let (a, b) = (&line.bbox, &other.bbox);
            let shared = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
            // The left and the right page of a book have it on their outer sides.
            let turned = 2. * middle(&visible) - middle(b);
            let slanted = is_slanted(line.degrees);
            let near = |x: f32, space: f32| (middle(a) - x).abs() <= space;
            let inner = if slanted { 0. } else { INNER * visible.width };
            2. * shared >= a.height.min(b.height)
                && (near(middle(b), line.size) || near(turned, line.size.max(inner)))
        };
        let many = |pages: std::ops::Range<usize>| {
            let (all, mut copies) = (pages.len(), 0);
            for j in pages {
                let mut marks = self.page(j).filter(|(at, _)| there(at)).peekable();
                if marks.peek().is_some() {
                    if !marks.any(|(_, other)| same(other, j)) {
                        return false;
                    }
                    copies += 1;
                }
            }
            copies >= MANY.0 && copies as f32 >= MANY.1 * all as f32
        };
        let last = (page + AROUND + 1).min(self.lines.len());
        let (before, behind) = (
            page.saturating_sub(AROUND)..page,
            page + 1..last.max(page + 1),
        );
        let has = |j: &usize| {
            self.page(*j)
                .any(|(at, other)| there(at) && same(other, *j))
        };
        let row = || {
            before.clone().rev().take_while(has).count() + behind.clone().take_while(has).count()
        };
        many(before.clone()) || many(behind.clone()) || row() >= AROUND
    }
}

/// The left and the right side of the level text between the margins of a page. A letterhead can be
/// wider than the text.
fn level(spans: &[TextSpan], visible: Rect) -> Option<(f32, f32)> {
    let text = spans.iter().filter(|s| {
        let at = (s.bbox.y - visible.y) / visible.height;
        let shown = !s.is_invisible && !s.text.trim().is_empty();
        shown && s.rotation_degrees == 0. && at > BAND && at < 1. - BAND
    });
    let sides = text.map(|s| (s.bbox.x, s.bbox.x + s.bbox.width));
    sides.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// Whether a line stands beside all of the text, or in the margin of a page without any.
fn beside(line: &TurnedLine, sides: &Option<(f32, f32)>, visible: Rect) -> bool {
    let (at, space, edge) = (&line.bbox, APART * line.size, BAND * visible.width);
    let (left, right) = match sides {
        Some((left, right)) => (left - space, right + space),
        None => (visible.x + edge, visible.x + visible.width - edge),
    };
    at.x + at.width <= left || at.x >= right
}
