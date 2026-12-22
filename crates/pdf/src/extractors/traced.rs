//! Text that is drawn again on its own letters, cut into other runs.
//!
//! A program may draw a line in one go and then once more word by word or
//! letter by letter on the same places. The page shows it once. Runs with the
//! same text at the same place are found by their text; here, a run is a copy
//! when each of its letters stands on the same letter of a longer run.
use super::scripts::height;
use crate::layout::TextSpan;

/// Two letters are at one place when they begin closer than this share of
/// their size: no letter that takes room is as narrow as twice that.
const SAME_PLACE: f32 = 0.1;

/// The longest runs of a line that the others are compared with.
const LONGEST: usize = 16;

/// The letters of an upright run with the places where they begin. None, if
/// the widths of its characters do not add up to the run.
fn letters(span: &TextSpan) -> Option<Vec<(f32, char)>> {
    if span.wmode != 0 || span.rotation_degrees != 0.0 {
        return None;
    }
    let mut x = span.bbox.x;
    let mut widths = span.char_widths.iter();
    let mut out = Vec::with_capacity(span.char_widths.len());
    for c in span.text.chars() {
        if crate::text::rtl_detector::is_rtl_text(c as u32) {
            return None;
        }
        if !c.is_whitespace() {
            out.push((x, c));
        }
        x += widths.next()?;
    }
    let whole = (x - span.bbox.right()).abs() <= span.font_size * SAME_PLACE;
    (whole && widths.next().is_none() && !out.is_empty()).then_some(out)
}

/// Drop the runs that show letters which a longer run of their line shows at
/// the same places. `spans` are in reading order, the runs of a line side by
/// side, and `heights` is from [`super::scripts::set`].
pub(super) fn drop_copies(spans: &mut Vec<TextSpan>, heights: &[(usize, f32)]) {
    let mut gone = Vec::new();
    let mut from = 0;
    while from < spans.len() {
        let (y, near) = (spans[from].bbox.y, spans[from].font_size * SAME_PLACE);
        let (mut to, mut right) = (from + 1, spans[from].bbox.right());
        let mut covered = false;
        while let Some(run) = spans.get(to) {
            let step = run.bbox.x - spans[to - 1].bbox.x;
            if (run.bbox.y - y).abs() > near || step < 0.0 {
                break;
            }
            // It begins where the run before begins, or ends within one.
            covered |= step <= near || run.bbox.right() <= right + near;
            right = right.max(run.bbox.right());
            to += 1;
        }
        if covered {
            copies(&spans[from..to], from, heights, &mut gone);
        }
        from = to;
    }
    if !gone.is_empty() {
        gone.sort_unstable();
        let mut at = 0;
        spans.retain(|_| {
            at += 1;
            gone.binary_search(&(at - 1)).is_err()
        });
    }
}

/// The runs of a line that are copies, counted from `first`.
fn copies(line: &[TextSpan], first: usize, heights: &[(usize, f32)], gone: &mut Vec<usize>) {
    let mut runs: Vec<_> = line.iter().map(letters).enumerate().collect();
    runs.retain(|(_, letters)| letters.is_some());
    runs.sort_by_key(|(_, letters)| std::cmp::Reverse(letters.as_ref().map(Vec::len)));
    for (at, (i, run)) in runs.iter().enumerate() {
        let (span, Some(run)) = (&line[*i], run) else {
            continue;
        };
        let near = span.font_size * SAME_PLACE;
        let shown = |(j, whole): &(usize, Option<Vec<(f32, char)>>)| {
            let (over, Some(whole)) = (&line[*j], whole) else {
                return false;
            };
            // Runs of one length are found by their text.
            whole.len() > run.len()
                && (over.font_size - span.font_size).abs() <= near
                && over.artifact_type == span.artifact_type
                && (height(over, heights) - height(span, heights)).abs() <= near
                && run.iter().all(|&(x, c)| {
                    let from = whole.partition_point(|&(there, _)| there < x - near);
                    let mut there = whole[from..].iter().take_while(|&&(at, _)| at <= x + near);
                    there.any(|&(_, letter)| letter == c)
                })
        };
        if runs[..at].iter().take(LONGEST).any(shown) {
            gone.push(first + i);
        }
    }
}
