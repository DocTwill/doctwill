//! Signs that a slash strikes out: "≠" and the others that say "not".
//!
//! TeX draws the slash first, with no width of its own, and then the sign at
//! the same place, mostly in another font. Alone, the slash is an ornament to
//! the readers of the page, and without it a formula says the contrary.
use crate::layout::TextSpan;
use unicode_normalization::UnicodeNormalization;

const SLASH: char = '\u{338}';
/// The sign begins where the slash was drawn, up to this share of the em.
const SAME_PLACE: f32 = 0.1;
/// How many runs before and behind a slash its sign is looked for.
const NEAR: usize = 32;

/// A sign that can be struck out, and is not yet.
fn sign(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace() && c.nfd().all(|part| part != SLASH)
}

/// Whether the next run begins with a sign at the place where this one ends.
fn strikes(run: &TextSpan, next: &TextSpan) -> bool {
    let slack = run.font_size * SAME_PLACE;
    run.text.ends_with(SLASH)
        && next.text.starts_with(sign)
        && (next.bbox.x - run.bbox.right()).abs() <= slack
        && (next.bbox.y - run.bbox.y).abs() <= slack
        && (next.wmode, next.rotation_degrees) == (run.wmode, run.rotation_degrees)
}

/// The sign that a run of nothing but a slash strikes out, by the place of the
/// two: a file that was edited draws the sign first, or some runs apart. The
/// answer is the run of the sign and its place among the bytes of the text.
fn struck_by(spans: &[TextSpan], i: usize) -> Option<(usize, usize)> {
    let slash = &spans[i];
    let slack = slash.font_size * SAME_PLACE;
    let sign_at = |j: usize| {
        let run = &spans[j];
        if j == i
            || (run.bbox.y - slash.bbox.y).abs() > slack
            || (run.wmode, run.rotation_degrees) != (slash.wmode, slash.rotation_degrees)
        {
            return None;
        }
        let first = (run.bbox.x, 0, run.text.chars().next()?);
        let last = run.text.chars().next_back()?;
        let width = run.char_widths.last().copied().unwrap_or(f32::NAN);
        let last = (
            run.bbox.right() - width,
            run.text.len() - last.len_utf8(),
            last,
        );
        let mut ends = [first, last].into_iter();
        ends.find(|(x, _, c)| sign(*c) && (x - slash.bbox.x).abs() <= slack)
            .map(|(_, byte, _)| (j, byte))
    };
    let before = (i.saturating_sub(NEAR)..i).rev();
    before
        .chain(i + 1..(i + NEAR).min(spans.len()))
        .find_map(sign_at)
}

/// Put each slash of a run behind its sign, as Unicode has it, and make one
/// character of the two where there is one.
fn turn(run: &mut TextSpan) {
    let chars: Vec<char> = run.text.chars().collect();
    let mut turned: Vec<(char, usize)> = Vec::with_capacity(chars.len());
    let mut at = 0;
    while at < chars.len() {
        let struck = chars
            .get(at + 1)
            .filter(|c| chars[at] == SLASH && sign(**c));
        let Some(&struck) = struck else {
            turned.push((chars[at], at));
            at += 1;
            continue;
        };
        let mut both = [struck, SLASH].into_iter().nfc();
        turned.extend(both.next().map(|c| (c, at + 1)));
        turned.extend(both.next().map(|c| (c, at)));
        at += 2;
    }
    run.text = turned.iter().map(|(c, _)| c).collect();
    for all in [&mut run.char_widths, &mut run.char_x_offsets] {
        *all = match all.len() == chars.len() {
            true => turned.iter().map(|(_, at)| all[*at]).collect(),
            false => Vec::new(),
        };
    }
}

/// Join each slash with the sign that is drawn over it.
pub(super) fn join(spans: &mut Vec<TextSpan>) {
    let mut gone = Vec::new();
    for i in 0..spans.len() {
        if spans[i].text.is_ascii() || !spans[i].text.contains(SLASH) {
            continue;
        }
        if let [run, next, ..] = &mut spans[i..] {
            if strikes(run, next) {
                run.text.pop();
                next.text.insert(0, SLASH);
                for (from, to) in [
                    (&mut run.char_widths, &mut next.char_widths),
                    (&mut run.char_x_offsets, &mut next.char_x_offsets),
                ] {
                    if let Some(last) = from.pop().filter(|_| !to.is_empty()) {
                        to.insert(0, last);
                    }
                }
                if run.text.is_empty() {
                    gone.push(i);
                    continue;
                }
            }
        }
        if spans[i].text.chars().eq([SLASH]) {
            if let Some((j, byte)) = struck_by(spans, i) {
                let run = &mut spans[j];
                let place = run.text[..byte].chars().count();
                run.text.insert(byte, SLASH);
                if place < run.char_widths.len() {
                    run.char_widths.insert(place, 0.0);
                }
                if let Some(&x) = run.char_x_offsets.get(place) {
                    run.char_x_offsets.insert(place, x);
                }
                turn(run);
                gone.push(i);
                continue;
            }
        }
        turn(&mut spans[i]);
    }
    if !gone.is_empty() {
        let (mut gone, mut at) = (gone.into_iter().peekable(), 0);
        spans.retain(|_| {
            at += 1;
            gone.next_if_eq(&(at - 1)).is_none()
        });
    }
}
