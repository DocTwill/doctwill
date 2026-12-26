//! Boxes to tick that stand side by side, each with its word above or below it.
//!
//! "Mobile" and "Land line" below a box each: the words are a line of their own, and nothing in it told to which of
//! them a box belongs. A row of such boxes has no words beside it, and every box has one of its own on the same side.
//! Rows of boxes below each other are a table, whose columns have names.
use super::beside::{letters, Beside, LABEL};
use crate::geometry::Rect;
use crate::layout::TextSpan;

/// Boxes of one row stand as high as each other and have one size, in points.
const NEAR: f32 = 1.5;
/// Two boxes in one column that are this near to each other, in their heights, are in a table.
const TABLE: f32 = 5.0;
/// Boxes of a page that are looked at, at most.
const MOST: usize = 300;

impl Beside {
    /// For each of the boxes the place of its word, if it stands in such a row.
    pub fn stacked(&self, spans: &[TextSpan], boxes: &[Rect]) -> Vec<Option<Rect>> {
        let mut found = vec![None; boxes.len()];
        if boxes.len() < 2 || boxes.len() > MOST {
            return found;
        }
        let alike = |a: &Rect, b: &Rect| {
            (a.width - b.width).abs() < NEAR && (a.height - b.height).abs() < NEAR
        };
        let mut seen = vec![false; boxes.len()];
        for i in 0..boxes.len() {
            let level =
                |k: &usize| (boxes[*k].y - boxes[i].y).abs() < NEAR && alike(&boxes[*k], &boxes[i]);
            if seen[i] {
                continue;
            }
            let row: Vec<usize> = (i..boxes.len()).filter(level).collect();
            row.iter().for_each(|&k| seen[k] = true);
            let in_table = |k: &usize| {
                let own = &boxes[*k];
                boxes.iter().any(|other| {
                    let (across, up) = ((other.x - own.x).abs(), (other.y - own.y).abs());
                    alike(own, other) && across < NEAR && up > NEAR && up < TABLE * own.height
                })
            };
            let alone = |k: &&usize| !self.has_neighbour(spans, &boxes[**k]);
            if row.len() < 2 || row.iter().any(in_table) {
                continue;
            }
            let free = row.iter().filter(alone).count();
            if 2 * free <= row.len() {
                let &[a, b] = row.as_slice() else {
                    continue;
                };
                let first = if boxes[a].x < boxes[b].x { a } else { b };
                if free != 1 || !self.question(spans, &boxes[first]) {
                    continue;
                }
            }
            for above in [false, true] {
                let words = row.iter().map(|&k| self.word_at(spans, &boxes[k], above));
                let Some(words) = words.collect::<Option<Vec<Rect>>>() else {
                    continue;
                };
                let same = |a: &Rect, b: &Rect| (a.x - b.x).abs() < NEAR;
                let shared = (0..words.len()).any(|a| (0..a).any(|b| same(&words[a], &words[b])));
                if !shared {
                    row.iter()
                        .zip(words)
                        .for_each(|(&k, word)| found[k] = Some(word));
                    break;
                }
            }
        }
        found
    }

    /// A question at the outer edge of a pair has its own punctuation.
    /// Even when close to one box, it names neither option by itself.
    fn question(&self, spans: &[TextSpan], place: &Rect) -> bool {
        self.near(place.y, place.y + place.height).any(|i| {
            let s = &spans[i];
            let named = s.text.trim_end().ends_with(['?', '？', ':', '：'])
                && s.text.contains(char::is_alphabetic);
            let gap = place.x - s.bbox.right();
            let middle = s.bbox.y + 0.3 * s.font_size;
            named
                && (0.0..=LABEL * s.font_size).contains(&gap)
                && (place.y..=place.y + place.height).contains(&middle)
        })
    }

    /// Whether a word stands beside a box, in its line and as near as a label.
    fn has_neighbour(&self, spans: &[TextSpan], place: &Rect) -> bool {
        let mut near = self.near(place.y, place.y + place.height);
        near.any(|i| {
            let run = &spans[i];
            let middle = run.bbox.y + 0.3 * run.font_size;
            let gap = (run.bbox.x - place.right()).max(place.x - run.bbox.right());
            (place.y..=place.y + place.height).contains(&middle)
                && gap <= LABEL * run.font_size
                && run.text.contains(char::is_alphanumeric)
        })
    }

    /// The word that stands right above a box or right below it: a run that is centred on the box, or the one of its
    /// words that is.
    fn word_at(&self, spans: &[TextSpan], place: &Rect, above: bool) -> Option<Rect> {
        let (low, high) = if above {
            (place.y + 0.5 * place.height, place.y + 3.0 * place.height)
        } else {
            (place.y - 2.0 * place.height, place.y + 0.5 * place.height)
        };
        let middle = place.x + place.width / 2.0;
        let mut words = self.near(low, high).filter_map(|i| {
            let run = &spans[i];
            let (size, y) = (run.font_size, run.bbox.y);
            let gap = if above {
                y - 0.2 * size - place.y - place.height
            } else {
                place.y - y - 0.8 * size
            };
            if !(-0.5 * size..=size).contains(&gap)
                || run.rotation_degrees != 0.0
                || run.bbox.x > middle
                || run.bbox.right() < middle
            {
                return None;
            }
            let edges = letters(run);
            let signs: Vec<char> = run.text.chars().collect();
            let word = |at: usize| signs[at].is_alphanumeric();
            let own = |at: usize| (edges[at] + edges[at + 1]) / 2.0;
            // All of the run is the word where it is centred on the box.
            let first = (0..signs.len()).find(|&at| word(at))?;
            let last = (0..signs.len()).rfind(|&at| word(at))?;
            let centred = |from: usize, to: usize| {
                ((edges[from] + edges[to + 1]) / 2.0 - middle).abs() <= 0.5 * place.width
            };
            let (from, to) = if centred(first, last) {
                (first, last)
            } else {
                let inside = (0..signs.len()).filter(|&at| word(at));
                let nearest = |a: &usize, b: &usize| {
                    let off = |at: usize| (own(at) - middle).abs();
                    crate::utils::safe_float_cmp(off(*a), off(*b))
                };
                let at = inside.min_by(nearest)?;
                let from = (0..at).rev().take_while(|&k| word(k)).last().unwrap_or(at);
                let to = (at..signs.len())
                    .take_while(|&k| word(k))
                    .last()
                    .unwrap_or(at);
                centred(from, to).then_some((from, to))?
            };
            // What stands in the edge of a place is not taken for a part of it: leave room for all letters.
            let wide = edges[to + 1] - edges[from];
            let edge = (wide / 8.0).min(2.0);
            let word = Rect::new(
                edges[from] - edge,
                y - 0.1 * size,
                wide + 2.0 * edge,
                0.9 * size,
            );
            Some((gap, word))
        });
        let first = words.next()?;
        let nearest = words.fold(first, |a, b| if b.0 < a.0 { b } else { a });
        Some(nearest.1)
    }
}
