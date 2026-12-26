//! The word gaps of logical OCR runs and the narrow blanks inside a letter.
use super::vowel_signs::{read, write};
use crate::{
    fonts::PageFont,
    layout::TextSpan,
    text::{
        bidi::rtl_letter,
        rtl_detector::{
            is_arabic_diacritic, is_arabic_letter, is_hebrew_diacritic, is_hebrew_letter,
            is_right_joining_arabic, is_rtl_diacritic,
        },
    },
};

/// A scan can put each word at the left of the last, with the letters
/// already in reading order. Keep those words together before sorting
/// by x reverses them. A visual-order layer was turned separately.
pub(super) fn scan(runs: &mut Vec<TextSpan>, fonts: &[Option<PageFont>]) {
    let hidden = |s: &TextSpan| s.is_invisible && s.rtl_keep_order;
    if !runs.iter().any(hidden) {
        return;
    }
    let word = |s: &TextSpan| {
        s.is_invisible
            && !s.mirrored
            && s.wmode == 0
            && s.rotation_degrees == 0.
            && s.bbox.width > 0.
            && s.font_size > 0.
            && s.rtl_painted.is_none()
            && (s.rtl_keep_order
                || s.text.chars().count() == 1
                || s.text.chars().all(char::is_numeric))
            && !s.text.is_empty()
            && s.text
                .chars()
                .all(|c| rtl_letter(c) || is_rtl_diacritic(c as u32) || c.is_numeric())
    };
    let mut groups: Vec<TextSpan> = Vec::with_capacity(runs.len());
    let mut previous = false;
    for mut next in runs.drain(..) {
        let whole = word(&next);
        let left = groups.last_mut().filter(|_| previous && whole);
        previous = whole;
        if let Some(right) = left {
            let em = right.font_size;
            let distance = right.bbox.x - next.bbox.right();
            let same = fonts[right.sequence]
                .as_ref()
                .zip(fonts[next.sequence].as_ref())
                .is_some_and(|(a, b)| a.is(b));
            if same
                && right.rtl_keep_order
                && right.font_size == next.font_size
                && right.mcid == next.mcid
                && right.mcid_scope == next.mcid_scope
                && right.artifact_type == next.artifact_type
                && (right.bbox.y - next.bbox.y).abs() < 0.15 * em
                && (-0.05 * em..1.5 * em).contains(&distance)
                && next.bbox.x < right.bbox.x
            {
                if distance >= 0.22 * em {
                    right.text.push(' ');
                    right.char_widths.push(distance);
                }
                right.text.push_str(&next.text);
                right.char_widths.append(&mut next.char_widths);
                right.char_x_offsets.clear();
                right.bbox.width = right.bbox.right() - next.bbox.x;
                right.bbox.x = next.bbox.x;
                right.rtl_draw_logical = true;
                continue;
            }
        }
        groups.push(next);
    }
    *runs = groups;
}

/// The second part of a glyph can be mapped to a blank. Require a
/// measured, negligible advance and two letters that can actually
/// join, or a mark of the preceding letter in the same script.
pub(super) fn close(runs: &mut [TextSpan]) {
    for run in runs {
        if run.text.is_ascii()
            || !run.text.contains(' ')
            || !run.text.contains(rtl_letter)
            || run.mirrored
            || run.wmode != 0
            || run.rtl_painted.is_some()
        {
            continue;
        }
        let mut letters = read(run);
        let mut kept = 0;
        let narrow = |w: f32| w >= 0. && w <= run.font_size * 0.06;
        for i in 0..letters.len() {
            let (c, w) = letters[i];
            if c == ' ' && narrow(w) && kept > 0 && i + 1 < letters.len() {
                let a = letters[kept - 1].0 as u32;
                let (b, width) = letters[i + 1];
                let b = b as u32;
                let vowel = narrow(width)
                    && ((is_arabic_letter(a) && is_arabic_diacritic(b))
                        || (is_hebrew_letter(a) && is_hebrew_diacritic(b)));
                let joined = is_arabic_letter(a)
                    && is_arabic_letter(b)
                    && !is_right_joining_arabic(a)
                    && a != 0x621
                    && b != 0x621;
                if vowel || joined {
                    letters[kept - 1].1 += w;
                    continue;
                }
            }
            letters[kept] = letters[i];
            kept += 1;
        }
        if kept < letters.len() {
            write(run, &letters[..kept]);
        }
    }
}
