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

/// The runs on a longer one that are looked at for other text.
const OTHERS: usize = 64;

/// A letter of a run, where it begins, and whether a word begins with it.
struct Letter {
    x: f32,
    shown: char,
    first: bool,
}

/// The letters of an upright run with the places where they begin. None, if
/// the widths of its characters do not add up to the run.
fn letters(span: &TextSpan) -> Option<Vec<Letter>> {
    if span.wmode != 0 || span.rotation_degrees != 0.0 {
        return None;
    }
    let mut x = span.bbox.x;
    let mut widths = span.char_widths.iter();
    let mut out = Vec::with_capacity(span.char_widths.len());
    let mut first = true;
    for c in span.text.chars() {
        if crate::text::rtl_detector::is_rtl_text(c as u32) {
            return None;
        }
        if !c.is_whitespace() {
            out.push(Letter { x, shown: c, first });
        }
        first = c.is_whitespace();
        x += widths.next()?;
    }
    let whole = (x - span.bbox.right()).abs() <= span.font_size * SAME_PLACE;
    (whole && widths.next().is_none() && !out.is_empty()).then_some(out)
}

/// Drop the runs that show letters which a longer run of their line shows at
/// the same places. `spans` are in reading order, the runs of a line side by
/// side, `heights` is from [`super::scripts::set`], and `known` has the numbers
/// of the runs that begin with a letter which is painted again.
pub(super) fn drop_copies(spans: &mut Vec<TextSpan>, heights: &[(usize, f32)], known: &[usize]) {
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
            let copies = copies(&spans[from..to], heights, known);
            gone.extend(copies.into_iter().map(|i| from + i));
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

/// The runs of a line that are copies.
fn copies(line: &[TextSpan], heights: &[(usize, f32)], known: &[usize]) -> Vec<usize> {
    let read = line.iter().enumerate();
    let mut runs: Vec<(usize, Vec<Letter>)> = read
        .filter_map(|(i, span)| Some((i, letters(span)?)))
        .collect();
    runs.sort_by_key(|(_, letters)| std::cmp::Reverse(letters.len()));
    // The letters of a longer run that a run shows again: the longer run, the
    // first one, the one behind the last one, and the run.
    let mut again: Vec<(usize, usize, usize, usize)> = Vec::new();
    for (at, (i, run)) in runs.iter().enumerate() {
        let span = &line[*i];
        let near = span.font_size * SAME_PLACE;
        let place = |whole: &[Letter], letter: &Letter| {
            let from = whole.partition_point(|there| there.x < letter.x - near);
            let there = whole[from..]
                .iter()
                .take_while(|there| there.x <= letter.x + near);
            let mut there = there.map(|there| there.shown);
            Some(from + there.position(|shown| shown == letter.shown)?)
        };
        for (over, (j, whole)) in runs[..at].iter().take(LONGEST).enumerate() {
            let long = &line[*j];
            // Runs of one length are found by their text.
            if whole.len() == run.len()
                || (long.font_size - span.font_size).abs() > near
                || long.artifact_type != span.artifact_type
                || (height(long, heights) - height(span, heights)).abs() > near
            {
                continue;
            }
            // Letters may be painted from right to left as well.
            let ends = run.iter().try_fold((usize::MAX, 0), |(from, to), letter| {
                let at = place(whole, letter)?;
                Some((from.min(at), to.max(at + 1)))
            });
            if let Some((from, to)) = ends {
                again.push((over, from, to, *i));
                break;
            }
        }
    }
    // The end of a word whose widths are too large stands on the word after it,
    // and may have the same letters. The word after that one then begins on it
    // as well. So a part of a word is a copy only if no other text begins there.
    again.sort_unstable();
    let mut gone = Vec::new();
    for copies in again.chunk_by(|a, b| a.0 == b.0) {
        let (j, whole) = &runs[copies[0].0];
        let long = &line[*j];
        let mut same: Vec<usize> = copies.iter().map(|copy| copy.3).collect();
        same.sort_unstable();
        let inside = long.bbox.x..long.bbox.right() - long.font_size * SAME_PLACE;
        let others = runs.iter().filter(|(i, letters)| {
            i != j && inside.contains(&letters[0].x) && same.binary_search(i).is_err()
        });
        let foreign = others
            .take(OTHERS)
            .filter(|(i, _)| !long.text.contains(line[*i].text.trim()));
        let last = foreign
            .map(|(_, letters)| letters[0].x)
            .fold(f32::MIN, f32::max);
        let word = |at: usize| whole.get(at).is_none_or(|letter| letter.first);
        let mut at = 0;
        while at < copies.len() {
            let (begin, mut end, from) = (copies[at].1, copies[at].2, at);
            at += 1;
            while at < copies.len() && copies[at].1 <= end {
                end = end.max(copies[at].2);
                at += 1;
            }
            let mut copies = copies[from..at].iter().map(|copy| copy.3);
            let known = |i: usize| known.binary_search(&line[i].sequence).is_ok();
            let words = word(begin) && word(end);
            if words || last <= whole[begin].x || copies.clone().all(known) {
                gone.extend(&mut copies);
            }
        }
    }
    gone
}
