//! A printed comb field can hold one separate digit in each equal-sized
//! cell, with no widget. Its walls and its label identify it before
//! reading order can strand the digits in another column.
use crate::elements::{PathContent, PathOperation};
use crate::layout::TextSpan;

const MIN: usize = 3;
const MAX: usize = 40;
const LIMIT: usize = 20_000;

fn digit(s: &TextSpan) -> bool {
    let text = s.text.trim().as_bytes();
    text.len() == 1
        && text[0].is_ascii_digit()
        && s.mcid.is_none()
        && !s.is_invisible
        && s.rotation_degrees == 0.0
        && s.wmode == 0
        && !s.mirrored
        && s.artifact_type.is_none()
        && s.rtl_place.is_none()
}

/// A label without punctuation needs other filled fields on the same
/// left edge. A lone heading followed by a row of digits is ambiguous.
fn field_edge(spans: &[TextSpan]) -> Option<f32> {
    let mut labels = spans.iter().filter(|s| {
        if s.is_invisible || s.rotation_degrees != 0. || s.mcid.is_some() {
            return false;
        }
        let Some((name, value)) = s.text.split_once([':', '：']) else {
            return false;
        };
        name.split_whitespace().count() <= 4
            && name.contains(char::is_alphabetic)
            && value.contains(char::is_alphanumeric)
    });
    let first = labels.next()?;
    let same = labels.any(|s| {
        (s.bbox.x - first.bbox.x).abs() < 0.4 * first.font_size
            && (s.bbox.y - first.bbox.y).abs() > first.font_size
    });
    same.then_some(first.bbox.x)
}

pub(super) fn possible(spans: &[TextSpan]) -> bool {
    spans.len() <= LIMIT
        && spans.iter().filter(|s| digit(s)).nth(MIN - 1).is_some()
        && (spans
            .iter()
            .any(|s| s.text.trim_end().ends_with([':', '：']))
            || field_edge(spans).is_some())
}

#[derive(Clone, Copy)]
struct Side {
    x: f32,
    low: f32,
    high: f32,
}

fn sides(paths: &[PathContent]) -> Vec<Side> {
    let mut out = Vec::new();
    for path in paths
        .iter()
        .filter(|p| !p.unseen && p.stroke_color.is_some())
    {
        let mut at = None;
        for step in &path.operations {
            let mut line = |x: f32, y: f32, end: f32| {
                if x.is_finite() && y.is_finite() && end.is_finite() && (end - y).abs() > 3. {
                    out.push(Side {
                        x,
                        low: y.min(end),
                        high: y.max(end),
                    });
                }
            };
            match *step {
                PathOperation::Rectangle(x, y, w, h) => {
                    line(x, y, y + h);
                    line(x + w, y, y + h);
                    at = None;
                }
                PathOperation::MoveTo(x, y) => at = Some((x, y)),
                PathOperation::LineTo(x, y) => {
                    if let Some((_, b)) = at.filter(|(a, _)| (a - x).abs() < 0.5) {
                        line(x, b, y);
                    }
                    at = Some((x, y));
                }
                _ => at = None,
            }
            if out.len() > LIMIT {
                return vec![];
            }
        }
    }
    out.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    out
}

fn framed(spans: &[TextSpan], digits: &[usize], sides: &[Side]) -> bool {
    let first = &spans[digits[0]];
    let em = first.font_size;
    let center = |i: usize| spans[digits[i]].bbox.center().x;
    let n = digits.len();
    let step = (center(n - 1) - center(0)) / (n - 1) as f32;
    if !(0.85 * em..2.7 * em).contains(&step)
        || digits.iter().enumerate().any(|(i, &k)| {
            let s = &spans[k];
            s.font_name != first.font_name
                || (s.font_size - em).abs() > 0.1 * em
                || (center(i) - center(0) - i as f32 * step).abs() > 0.12 * em
        })
    {
        return false;
    }
    let y = first.bbox.center().y;
    let mut level: Option<Side> = None;
    for i in 0..=n {
        let x = center(0) + (i as f32 - 0.5) * step;
        let near = 0.16 * em;
        let start = sides.partition_point(|s| s.x < x - near);
        let band = || {
            sides[start..]
                .iter()
                .take_while(|s| s.x <= x + near)
                .take(65)
        };
        if band().count() > 64 {
            return false;
        }
        let Some(side) = band().find(|s| s.low < y && y < s.high) else {
            return false;
        };
        let h = side.high - side.low;
        if !(0.75 * em..2.5 * em).contains(&h)
            || level.is_some_and(|l| {
                (l.low - side.low).abs() > near || (l.high - side.high).abs() > near
            })
            || band().any(|s| (s.low - side.high).abs() < near || (s.high - side.low).abs() < near)
        {
            return false;
        }
        level = Some(*side);
    }
    true
}

pub(super) fn join(
    spans: &mut Vec<TextSpan>,
    paths: &[PathContent],
    visible: impl Fn(&TextSpan) -> bool,
) {
    let sides = sides(paths);
    if sides.len() < MIN + 1 {
        return;
    }
    let edge = field_edge(spans);
    let mut order: Vec<_> = (0..spans.len())
        .filter(|&i| !spans[i].text.trim().is_empty() && !spans[i].is_invisible)
        .collect();
    order.sort_by(|&a, &b| spans[a].bbox.y.total_cmp(&spans[b].bbox.y));
    let mut found = Vec::new();
    for row in order
        .chunk_by_mut(|&a, &b| (spans[a].bbox.y - spans[b].bbox.y).abs() < 0.2 * spans[a].font_size)
    {
        row.sort_by(|&a, &b| spans[a].bbox.x.total_cmp(&spans[b].bbox.x));
        let mut i = 0;
        while i < row.len() {
            let name = &spans[row[i]];
            i += 1;
            let labeled = name.text.trim_end().ends_with([':', '：'])
                || edge.is_some_and(|x| {
                    (name.bbox.x - x).abs() < 0.4 * name.font_size
                        && name.text.split_whitespace().count() <= 4
                        && name
                            .text
                            .chars()
                            .all(|c| c.is_alphabetic() || c.is_whitespace())
                });
            if !labeled || !name.text.contains(char::is_alphabetic) || name.rotation_degrees != 0. {
                continue;
            }
            let length = row[i..].iter().take_while(|&&k| digit(&spans[k])).count();
            if (MIN..=MAX).contains(&length) {
                let plain = &row[i..i + length];
                let first = &spans[plain[0]];
                let gap = first.bbox.x - name.bbox.right();
                if (0.0..10. * first.font_size).contains(&gap)
                    && visible(name)
                    && plain.iter().all(|&i| visible(&spans[i]))
                    && framed(spans, plain, &sides)
                {
                    found.push(plain.to_vec());
                }
            }
            i += length;
        }
    }
    if found.is_empty() {
        return;
    }
    let mut drop = vec![false; spans.len()];
    for row in found {
        let mut area = spans[row[0]].bbox;
        let mut text = String::new();
        for &i in &row {
            area = area.union(&spans[i].bbox);
            text.push_str(spans[i].text.trim());
            drop[i] = true;
        }
        // Preserve each digit's measured origin. Their advances span
        // the gaps between cells, including any letter spacing.
        let origins: Vec<_> = row.iter().map(|&i| spans[i].bbox.x).collect();
        let widths = origins
            .windows(2)
            .map(|x| x[1] - x[0])
            .chain([area.right() - origins[origins.len() - 1]])
            .collect();
        let run = &mut spans[row[0]];
        run.text = text;
        run.bbox = area;
        run.char_widths = widths;
        run.char_x_offsets = origins;
        drop[row[0]] = false;
    }
    let mut drop = drop.into_iter();
    spans.retain(|_| !drop.next().unwrap_or(false));
}
