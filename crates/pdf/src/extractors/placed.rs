//! Which placed regions are text. A layout program marks whatever it imports as a placement, and often as a figure
//! too: a chart, but also an article of a newspaper or the whole page.
use crate::layout::TextSpan;
use doctwill_core::letters::Letter;

/// A line of running text is at least this wide, in ems. The labels of a drawing are shorter.
const WIDE: f32 = 10.;

struct Line {
    left: f32,
    right: f32,
    y: f32,
    em: f32,
    letters: usize,
}

/// How many letters `spans` have.
pub(super) fn letters(spans: &[TextSpan]) -> usize {
    let count = |s: &TextSpan| s.text.chars().filter(|c| c.is_letter_or_digit()).count();
    spans.iter().map(count).sum()
}

/// Whether most letters of a placed region stand in running text: in wide lines close below each other that have the
/// same left edge.
pub(super) fn is_text(spans: &[TextSpan]) -> bool {
    let mut lines: Vec<Line> = Vec::new();
    for s in spans {
        let letters = letters(std::slice::from_ref(s));
        if letters == 0 || s.rotation_degrees != 0. {
            continue;
        }
        let (left, right, y, em) = (s.bbox.left(), s.bbox.right(), s.bbox.y, s.font_size.abs());
        match lines.last_mut() {
            Some(l)
                if (l.y - y).abs() < 0.3 * em
                    && (l.right - em..l.right + 1.5 * em).contains(&left) =>
            {
                l.right = l.right.max(right);
                l.letters += letters;
            }
            _ => lines.push(Line {
                left,
                right,
                y,
                em,
                letters,
            }),
        }
    }
    lines.retain(|l| l.right - l.left >= WIDE * l.em);
    lines.sort_by(|a, b| a.left.total_cmp(&b.left));
    let mut running = 0;
    for column in lines.chunk_by_mut(|a, b| b.left - a.left < 0.5 * a.em) {
        column.sort_by(|a, b| b.y.total_cmp(&a.y));
        let mut above = false;
        for (i, line) in column.iter().enumerate() {
            let next = column
                .get(i + 1)
                .is_some_and(|l| (0.7 * line.em..2.2 * line.em).contains(&(line.y - l.y)));
            running += if above || next { line.letters } else { 0 };
            above = next;
        }
    }
    2 * running > letters(spans)
}
