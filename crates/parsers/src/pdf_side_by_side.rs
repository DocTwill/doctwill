//! Three and more columns of text side by side.
//!
//! The first view of a page knows one gutter. On a page with more of them it
//! reads some columns line by line and weaves their sentences into each other.
//! The page is then read once more, column after column. That reading takes the
//! place of a view only if it holds the same letters, digits and signs as often,
//! so that it neither loses nor adds any, and only if its order is the better
//! one: it follows more lines down their column, and it puts no more of them
//! before a line that stands above them.

use super::{links, paint, quietly};
use doctwill_pdf::{PdfDocument, layout::TextSpan, pipeline::converters::may_mark};
use std::collections::HashMap;

/// Lines of a page that are compared with each other. The largest page of a
/// newspaper has about a thousand.
const MAX_LINES: usize = 2_000;

/// The view of a page with its columns one after the other. None for a page
/// with fewer columns, or if the view is as good.
pub(super) fn recover(
    pdf: &PdfDocument,
    page: usize,
    spans: &[TextSpan],
    view: &str,
) -> Option<String> {
    let text = quietly(|| pdf.columns_markdown(page, &Default::default(), spans))
        .ok()?
        .ok()??;
    let mut text = links::joined(&text).unwrap_or(text);
    crate::pdf_numbers::restore(spans, &mut text);
    let text = crate::pdf_signs::restore(spans, &text).unwrap_or(text);
    let text = crate::pdf_spaces::restore(pdf, page, spans, &text).unwrap_or(text);
    // A link over two lines is one link down a column and two links across the columns.
    let ((now, links), (before, known)) = (links::apart(&text), links::apart(view));
    if letters(&now) != letters(&before) || links != known {
        return None;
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
    let (old, new) = (
        Order::of(&lines, &joins, &before),
        Order::of(&lines, &joins, &now),
    );
    (new.followed > old.followed && new.raised <= old.raised).then_some(text)
}

/// How often a text holds each character. Blanks, hyphens and the marks of
/// Markdown do not count: words cut at the end of a line are joined in one
/// reading and not in the other. Neither do the signs of a list, which one
/// reading can show as an item where the other one keeps the sign.
fn letters(text: &str) -> HashMap<char, usize> {
    let mut count = HashMap::new();
    let marks = |c: &char| matches!(c, '*' | '#' | '-' | '\u{ad}' | '|' | '\\') || may_mark(*c);
    for c in text.chars().filter(|c| !c.is_whitespace() && !marks(c)) {
        *count.entry(c).or_default() += 1;
    }
    count
}

fn key(text: &str) -> String {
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
}
