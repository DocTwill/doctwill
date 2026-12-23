//! Raised and lowered signs that a producer draws apart from their line.
//!
//! A program may set a whole line in one go and leave a gap in it for the
//! exponent or the mark, which it draws later or before: "10 m  of floor" and
//! a small 2 for the gap. The line is one run then, and the sign touches the
//! end of none. Such a run is opened at the gap, so that the sign finds the
//! word it belongs to as it does everywhere else.
use super::{PLACE_SLACK_PT, SCRIPT_CHARS, SCRIPT_RISE, SCRIPT_SHIFT, SCRIPT_TOUCH};
use crate::layout::TextSpan;
use std::collections::HashMap;

/// The most lines that are tried for one sign. A line of print has one or two
/// neighbours within reach; a page that puts more runs there is no text.
const TRIES: usize = 64;

/// A gap within a run: a blank that the producer drew or that stands for a
/// move of the pen, with its place on the page and in the text.
struct Gap {
    left: f32,
    right: f32,
    /// The bytes of the blank.
    text: std::ops::Range<usize>,
    /// The same as a range of characters.
    chars: std::ops::Range<usize>,
}

/// The gaps of a run between its letters. None, if the widths of its
/// characters do not add up to the run: the places within are unknown then.
fn gaps(span: &TextSpan) -> Vec<Gap> {
    let mut out: Vec<Gap> = Vec::new();
    let mut x = span.bbox.x;
    let mut chars = 0;
    for (at, (byte, c)) in span.text.char_indices().enumerate() {
        chars = at + 1;
        let Some(&width) = span.char_widths.get(at) else {
            return Vec::new();
        };
        if crate::text::rtl_detector::is_rtl_text(c as u32) {
            return Vec::new();
        }
        if c.is_whitespace() && at > 0 {
            match out.last_mut() {
                Some(gap) if gap.chars.end == at => {
                    gap.right = x + width;
                    gap.text.end = byte + c.len_utf8();
                    gap.chars.end = at + 1;
                }
                _ => out.push(Gap {
                    left: x,
                    right: x + width,
                    text: byte..byte + c.len_utf8(),
                    chars: at..at + 1,
                }),
            }
        }
        x += width;
    }
    let known = span.char_widths.len() == chars
        && (x - span.bbox.right()).abs() <= span.font_size * SCRIPT_TOUCH;
    if !known {
        return Vec::new();
    }
    if out.last().is_some_and(|gap| gap.chars.end == chars) {
        out.pop();
    }
    out
}

/// The part of a run between two places of its text, `chars` being the same
/// places counted in characters, set from `left` to `right`, with a blank of
/// the width `lead` before it.
fn part(
    span: &TextSpan,
    text: std::ops::Range<usize>,
    chars: std::ops::Range<usize>,
    [left, right]: [f32; 2],
    lead: Option<f32>,
) -> TextSpan {
    let mut part = span.clone();
    part.text = lead
        .map(|_| ' ')
        .into_iter()
        .chain(span.text[text].chars())
        .collect();
    part.char_widths = lead
        .into_iter()
        .chain(span.char_widths[chars].iter().copied())
        .collect();
    part.bbox.x = left;
    part.bbox.width = right - left;
    part
}

/// A sign in a gap: which one, and the ends of the sign.
struct Sign {
    gap: usize,
    left: f32,
    right: f32,
}

/// Open every run that has a smaller one raised or lowered in one of its gaps.
///
/// The sign must touch the letter before the gap, as it does at the end of a
/// run, and end within the gap; it is off the line by the share of the em that
/// the reader takes for a script. What it leaves of the gap stays a blank
/// before the letters that follow.
pub(super) fn open_lines(spans: &mut Vec<TextSpan>, spacing_after: &HashMap<usize, f32>) {
    let flat = |s: &TextSpan| {
        s.wmode == 0
            && s.rotation_degrees == 0.0
            && s.font_size > 0.0
            && [s.font_size, s.bbox.x, s.bbox.y, s.bbox.width]
                .iter()
                .all(|v| v.is_finite())
    };
    let sizes = spans.iter().filter(|s| flat(s)).map(|s| s.font_size);
    let largest = sizes.fold(0.0f32, f32::max);
    // A letter takes at most four bytes.
    let small = |s: &&TextSpan| {
        let text = s.text.trim();
        s.font_size * 1.15 < largest
            && !text.is_empty()
            && text.len() <= SCRIPT_CHARS * 4
            && flat(s)
    };
    if !spans.iter().any(|s| small(&s)) {
        return;
    }
    let mut lines: Vec<usize> = (0..spans.len())
        .filter(|&j| flat(&spans[j]) && spans[j].text.trim().contains(char::is_whitespace))
        .collect();
    lines.sort_by(|&a, &b| spans[a].bbox.y.total_cmp(&spans[b].bbox.y));
    let mut known: HashMap<usize, Vec<Gap>> = HashMap::new();
    let mut signs: HashMap<usize, Vec<Sign>> = HashMap::new();
    for sign in spans.iter().filter(small) {
        let (y, size) = (sign.bbox.y, sign.font_size);
        let (left, right) = (sign.bbox.x, sign.bbox.right());
        let from = lines.partition_point(|&j| spans[j].bbox.y < y - largest * SCRIPT_RISE);
        let near = lines[from..]
            .iter()
            .take_while(|&&j| spans[j].bbox.y <= y + largest * 0.5);
        let mut best: Option<(f32, usize, usize)> = None;
        for &j in near.take(TRIES) {
            let line = &spans[j];
            let (em, rise) = (line.font_size, y - line.bbox.y);
            if em <= size * 1.15
                || size < em * 0.4
                || rise > em * SCRIPT_RISE
                || rise < -em * 0.5
                || rise.abs() < em * SCRIPT_SHIFT
                || line.bbox.x >= left
                || line.bbox.right() <= right
                || best.is_some_and(|(least, ..)| least <= rise.abs())
            {
                continue;
            }
            let gaps = known.entry(j).or_insert_with(|| gaps(line));
            let slack = em * SCRIPT_TOUCH;
            let after = spacing_after.get(&line.sequence).copied().unwrap_or(0.0);
            let gap = gaps.partition_point(|gap| gap.right < right - slack);
            if gaps
                .get(gap)
                .is_some_and(|gap| gap.left - after - slack <= left)
            {
                best = Some((rise.abs(), j, gap));
            }
        }
        if let Some((_, j, gap)) = best {
            signs.entry(j).or_default().push(Sign { gap, left, right });
        }
    }
    if signs.is_empty() {
        return;
    }
    // A line that is drawn twice is opened once, for the signs of both copies.
    let copies = copies(spans, signs.keys().copied().collect());
    for (copy, line) in &copies {
        if let Some(more) = signs.remove(copy) {
            signs.entry(*line).or_default().extend(more);
        }
    }
    let whole = std::mem::take(spans);
    spans.reserve(whole.len() + signs.len());
    for (j, span) in whole.into_iter().enumerate() {
        let Some(mut signs) = signs.remove(&j) else {
            if !copies.contains_key(&j) {
                spans.push(span);
            }
            continue;
        };
        signs.sort_by(|a, b| a.gap.cmp(&b.gap).then(a.left.total_cmp(&b.left)));
        let gaps = &known[&j];
        let (mut text, mut chars, mut left) = (0, 0, span.bbox.x);
        let mut lead = None;
        for signs in signs.chunk_by(|a, b| a.gap == b.gap) {
            let gap = &gaps[signs[0].gap];
            // The glyphs of the sign follow each other from the letter on.
            let mut end = gap.left;
            for sign in signs {
                if sign.left - end <= span.font_size * SCRIPT_TOUCH {
                    end = end.max(sign.right);
                }
            }
            if end == gap.left {
                continue;
            }
            let ends = [left, gap.left];
            spans.push(part(
                &span,
                text..gap.text.start,
                chars..gap.chars.start,
                ends,
                lead,
            ));
            (text, chars) = (gap.text.end, gap.chars.end);
            // What is left of the gap parts two words, unless it is no more
            // than the pen moves on after a sign.
            lead = Some(gap.right - end).filter(|&rest| rest >= span.font_size * 0.1);
            left = lead.map_or(gap.right, |_| end);
        }
        let ends = [left, span.bbox.right()];
        match text {
            0 => spans.push(span),
            _ => spans.push(part(
                &span,
                text..span.text.len(),
                chars..span.char_widths.len(),
                ends,
                lead,
            )),
        }
    }
}

/// Whether two runs are one that a program draws twice, as many do to make it
/// bold, or once for its outline and once for its filling. The copy stands off
/// by less than any letter is wide.
fn twice(a: &TextSpan, b: &TextSpan) -> bool {
    let near = a.font_size * SCRIPT_TOUCH;
    a.text == b.text && (a.bbox.x - b.bbox.x).abs() <= near && (a.bbox.y - b.bbox.y).abs() <= near
}

/// The copies of the `opened` lines, each with the line that stays.
fn copies(spans: &[TextSpan], mut opened: Vec<usize>) -> HashMap<usize, usize> {
    opened.sort_unstable();
    let mut lines: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut out = HashMap::new();
    // One text can stand at many places of a page.
    let like = |lines: &[usize], i: usize| {
        let mut near = lines.iter().rev().take(TRIES);
        near.find(|&&j| twice(&spans[i], &spans[j])).copied()
    };
    for &i in &opened {
        let lines = lines.entry(&*spans[i].text).or_default();
        match like(lines, i) {
            Some(line) => _ = out.insert(i, line),
            None => lines.push(i),
        }
    }
    for (i, span) in spans.iter().enumerate() {
        if let Some(lines) = lines.get(&*span.text) {
            if let Some(line) = like(lines, i).filter(|_| opened.binary_search(&i).is_err()) {
                out.insert(i, line);
            }
        }
    }
    out
}

/// Signs on signs on signs: no page sets them deeper.
const DEEP: usize = 8;

/// An exponent begins at most this share of its em after the index below it:
/// the slant of the letter that bears both parts them.
const PILE_SHIFT: f32 = 0.35;

/// An index has fewer letters than this, or the letters that bear it are fewer.
const WORD: usize = 3;

/// A word that stands off the line by less than this share of the em is on it,
/// and has its blank where the page leaves room for one.
const OFF_LINE: f32 = 0.1;

/// Whether a script, given by its runs from the left, is a word of its own
/// beside the word that it is set at, and no index or ending of it: both have
/// letters enough. Small letters behind capitals are an ending or an index,
/// as in XVIème.
fn own_word<'a>(before: &str, runs: impl Iterator<Item = &'a str>) -> bool {
    let ends = |letters: &mut dyn Iterator<Item = char>| {
        let letters: Vec<char> = letters.take(WORD).collect();
        let all =
            |kind: fn(char) -> bool| letters.len() == WORD && letters.iter().all(|&c| kind(c));
        let cased = |c: char| c.is_lowercase() || c.is_uppercase();
        (all(cased), all(char::is_uppercase), all(char::is_lowercase))
    };
    let (word, capitals, _) = ends(&mut before.chars().rev());
    word && {
        let (word, _, small) = ends(&mut runs.flat_map(str::chars));
        word && !(capitals && small)
    }
}

/// Put every script on the line of the letter that it, or the sign it stands
/// on, belongs to.
///
/// A letter can bear an index and an exponent above each other. Set glyph by
/// glyph, they would mix on one line; each of them becomes one run then, the
/// index first, but a prime before the index.
///
/// Gives the numbers of the moved runs with the heights at which they were
/// drawn, by number.
pub(super) fn set(spans: &mut Vec<TextSpan>, base_of: &[Option<usize>]) -> Vec<(usize, f32)> {
    let drawn: Vec<f32> = spans.iter().map(|s| s.bbox.y).collect();
    let mut heights = Vec::new();
    let mut borne: HashMap<usize, [Vec<usize>; 2]> = HashMap::new();
    for (i, base) in base_of.iter().enumerate() {
        let Some(base) = *base else { continue };
        let (mut sign, mut letter) = (i, base);
        for _ in 0..DEEP {
            let Some(next) = base_of[letter] else { break };
            (sign, letter) = (letter, next);
        }
        spans[i].bbox.y = drawn[letter];
        heights.push((spans[i].sequence, drawn[i]));
        let height = drawn[sign] - drawn[letter];
        // Smaller letters on the line itself are neither index nor exponent.
        if height.abs() > PLACE_SLACK_PT {
            borne.entry(letter).or_default()[usize::from(height > 0.0)].push(i);
        }
    }
    let mut gone = Vec::new();
    for sides in borne.values_mut() {
        for side in sides.iter_mut().filter(|side| !side.is_empty()) {
            side.sort_by(|&a, &b| spans[a].bbox.x.total_cmp(&spans[b].bbox.x));
            let first = side[0];
            let runs = side.iter().map(|&i| spans[i].text.as_str());
            let off = |base: usize| (drawn[first] - drawn[base]).abs();
            if base_of[first].is_some_and(|base| {
                off(base) > spans[base].font_size * OFF_LINE && own_word(&spans[base].text, runs)
            }) {
                let copy = |&&i: &&usize| twice(&spans[i], &spans[first]);
                let same = side.iter().take_while(copy).count();
                for &i in &side[..same] {
                    let run = &mut spans[i];
                    if run.char_widths.len() == run.text.chars().count() {
                        run.char_widths.insert(0, 0.0);
                    }
                    run.text.insert(0, ' ');
                }
            }
        }
        let [lower, upper] = sides;
        if lower.is_empty() || upper.is_empty() {
            continue;
        }
        let ends = |side: &[usize]| {
            let start = |ends: [f32; 2], &i: &usize| {
                let b = &spans[i].bbox;
                [ends[0].min(b.x), ends[1].max(b.right())]
            };
            side.iter().fold([f32::MAX, f32::MIN], start)
        };
        let ([a, b], [c, d]) = (ends(lower), ends(upper));
        if a.max(c) >= b.min(d) {
            continue;
        }
        for side in [&mut *lower, upper] {
            if side.len() > 1 && join(spans, side) {
                gone.extend_from_slice(&side[1..]);
                side.truncate(1);
            }
        }
        if let ([low], [high]) = (&lower[..], &upper[..]) {
            let prime = |c: char| matches!(c, '\'' | '′' | '″' | '‴');
            let (first, second) = match spans[*high].text.trim().chars().all(prime) {
                true => (*high, *low),
                false => (*low, *high),
            };
            if pile(spans, first, second) {
                gone.push(second);
            }
        }
    }
    if !gone.is_empty() {
        gone.sort_unstable();
        let mut at = 0;
        spans.retain(|_| {
            at += 1;
            gone.binary_search(&(at - 1)).is_err()
        });
    }
    heights.sort_unstable_by_key(|(number, _)| *number);
    heights
}

/// The height at which a run was drawn. `heights` is from [`set`]. An index
/// and an exponent begin at one place and stand on one line after it, so that
/// only this tells the "2" over a "2" from a "2" that is painted twice.
pub(super) fn height(span: &TextSpan, heights: &[(usize, f32)]) -> f32 {
    let moved = heights.binary_search_by_key(&span.sequence, |(number, _)| *number);
    moved.map_or(span.bbox.y, |at| heights[at].1)
}

/// How far the runs of figures alone that [`set`] moved stood above the line on
/// which they are now, by number.
pub(super) fn figures(spans: &[TextSpan], heights: &[(usize, f32)]) -> Vec<(usize, f32)> {
    if heights.is_empty() {
        return Vec::new();
    }
    let alone = |span: &&TextSpan| {
        let figures = |c: char| c.is_ascii_digit() || "+-=()".contains(c);
        !span.text.is_empty() && span.text.chars().all(figures)
    };
    let rise = |span: &TextSpan| (span.sequence, height(span, heights) - span.bbox.y);
    let mut figures: Vec<_> = spans.iter().filter(alone).map(rise).collect();
    figures.retain(|(_, rise)| rise.abs() > PLACE_SLACK_PT);
    figures.sort_by_key(|(number, _)| *number);
    figures
}

/// Put two runs that stand above each other at one letter after one another.
/// Letter above letter keeps its place. But a run that begins more than an em
/// before the end of the other would be read as a line of its own, so the two
/// become one run then; true, when the second is in the first.
fn pile(spans: &mut [TextSpan], first: usize, second: usize) -> bool {
    let [a, b] = [first, second].map(|i| spans[i].bbox);
    let size = spans[first].font_size;
    // The upper number of a fraction begins before the lower one.
    if b.x < a.x - size * PILE_SHIFT {
        return false;
    }
    if a.right() - b.x <= size {
        if first > second && a.x == b.x {
            spans.swap(first, second);
        }
        return false;
    }
    let (one, two) = (&spans[first], &spans[second]);
    // Two numbers above each other are a fraction as often as two scripts, and
    // would become another number.
    let number = |s: &TextSpan| s.text.trim().chars().all(|c| c.is_numeric());
    if one.mcid != two.mcid || one.mcid_scope != two.mcid_scope || (number(one) && number(two)) {
        return false;
    }
    let (text, widths) = (two.text.clone(), two.char_widths.clone());
    let left = a.x.min(b.x);
    let width = a.right().max(b.right()) - left;
    let scale = width / (a.width + b.width);
    let known = |s: &TextSpan| s.char_widths.len() == s.text.chars().count();
    let known = known(one) && known(two);
    let whole = &mut spans[first];
    whole.text.push_str(&text);
    whole.char_widths.extend(widths);
    whole.char_widths.iter_mut().for_each(|w| *w *= scale);
    if !known {
        whole.char_widths.clear();
    }
    whole.bbox.x = left;
    whole.bbox.width = width;
    true
}

/// Make one run of the glyphs of a script, in the first of them. False, and
/// nothing is done, when they belong to several marked parts of the page.
fn join(spans: &mut [TextSpan], runs: &mut [usize]) -> bool {
    runs.sort_by(|&a, &b| spans[a].bbox.x.total_cmp(&spans[b].bbox.x));
    let mut whole = spans[runs[0]].clone();
    let mut known = whole.char_widths.len() == whole.text.chars().count();
    for pair in runs.windows(2) {
        let run = &spans[pair[1]];
        if twice(&spans[pair[0]], run) {
            continue;
        }
        if run.mcid != whole.mcid || run.mcid_scope != whole.mcid_scope {
            return false;
        }
        known &= run.char_widths.len() == run.text.chars().count();
        let gap = run.bbox.x - whole.bbox.right();
        if gap > whole.font_size * 0.2 {
            whole.text.push(' ');
            whole.char_widths.push(gap);
        } else if let Some(last) = whole.char_widths.last_mut() {
            *last += gap;
        }
        whole.text.push_str(&run.text);
        whole.char_widths.extend_from_slice(&run.char_widths);
        whole.bbox.width = run.bbox.right() - whole.bbox.x;
    }
    if !known {
        whole.char_widths.clear();
    }
    spans[runs[0]] = whole;
    true
}
