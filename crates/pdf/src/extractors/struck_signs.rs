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

fn sign(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace() && c != SLASH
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
