// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Unicode Bidirectional Algorithm (UAX #9) helpers for PDF text
//! extraction.
//!
//! Extracted PDF text can contain Arabic and Hebrew runs in either
//! *visual order* (typical of older Acrobat outputs and a few
//! tagged-PDF flows) or *logical order* (the common case for tools
//! that explicitly post-process to Unicode logical order, including
//! the pdfium `hebrew_mirrored.pdf` test fixture). The PDF
//! specification does not constrain which order a producer chooses;
//! callers must know which case they have before reordering.
//!
//! This module is a thin wrapper around the `unicode-bidi` crate
//! (UAX #9 implementation). It exposes the operations the converters
//! actually need:
//! - `looks_rtl(text)` — quick yes/no check for whether `text` contains
//!   any RTL characters worth running the bidi algorithm against.
//! - `visual_order` resolves direction at the buffer flush, before
//!   positions and the boundaries between multi-letter glyphs are lost.
//! - `paragraph_is_rtl(text)` — dominant paragraph direction per UAX
//!   #9 §3.3.1 (level of the first strong character).
//!
//! Issue #377 D7 background: the `right_to_left_02` fixture is an
//! Arabic government document where pdf_oxide previously inserted
//! spurious `**bold**` markers around individual letters because
//! contextual glyph forms (initial / medial / final shapes) flipped
//! the font-weight detector. The markdown converter strips those
//! markers (see `pipeline::converters::markdown::strip_inline_emphasis_in_rtl`)
//! while leaving order alone.

#![forbid(unsafe_code)]

use unicode_bidi::{BidiInfo, Level};

/// Cheap pre-check: does `text` look like it contains any RTL
/// characters? Used by the converter to skip the bidi pass entirely
/// for pure-LTR pages (the common case).
///
/// Delegates to `crate::text::rtl_detector::is_rtl_text` so the
/// authoritative list of supported RTL Unicode ranges (Hebrew,
/// Arabic main, Arabic Supplement, Arabic Extended-A, Arabic
/// Presentation Forms-A and -B) lives in exactly one place. A
/// previous inline copy of those ranges in this module risked
/// silent drift when one was updated and the other was not.
pub fn looks_rtl(text: &str) -> bool {
    text.chars()
        .any(|c| crate::text::rtl_detector::is_rtl_text(c as u32))
}

/// Whether the *dominant* paragraph direction of `text` is RTL,
/// computed per UAX #9 §3.3.1 from the level of the first strong
/// character in the first paragraph. Mixed-direction strings whose
/// first strong char is LTR (e.g. an English label followed by an
/// Arabic value) report as LTR even though they contain RTL chars.
pub fn paragraph_is_rtl(text: &str) -> bool {
    if !looks_rtl(text) {
        return false;
    }
    let info = BidiInfo::new(text, None);
    info.paragraphs
        .first()
        .map(|p| p.level.is_rtl())
        .unwrap_or(false)
}

/// Only strong RTL letters can establish the direction of a text run.
/// In particular a string of Eastern Arabic digits is still read LTR.
pub(crate) fn rtl_letter(ch: char) -> bool {
    use unicode_bidi::{bidi_class, BidiClass};
    crate::text::rtl_detector::is_rtl_text(ch as u32)
        && ch.is_alphabetic()
        && !positional_mark(ch)
        && matches!(bidi_class(ch), BidiClass::R | BidiClass::AL)
}

// The presentation forms of vowel marks have AL rather than NSM in
// Unicode. They do not supply an independent letter origin.
fn positional_mark(c: char) -> bool {
    matches!(c,'\u{fc5e}'..='\u{fc63}'|'\u{fcf2}'..='\u{fcf4}'|'\u{fe70}'..='\u{fe7f}')
}

pub(crate) fn mark(c: char) -> bool {
    positional_mark(c) || unicode_bidi::bidi_class(c) == unicode_bidi::BidiClass::NSM
}

/// If a mark was drawn just before its base, its origin can lie in
/// the next glyph's advance. Put it after that base for rule L3. `glyphs` holds
/// the first letter and the origin of each glyph, `clusters` the glyphs of
/// several letters; both the new text and its clusters come back.
pub(crate) fn attach_marks(
    text: &str,
    glyphs: &[(char, f32)],
    clusters: &[std::ops::Range<usize>],
) -> (String, Vec<std::ops::Range<usize>>) {
    let mut order: Vec<usize> = (0..glyphs.len()).collect();
    let mut i = 0;
    while i < glyphs.len() {
        if !mark(glyphs[i].0) {
            i += 1;
            continue;
        }
        let start = i;
        while i < glyphs.len() && mark(glyphs[i].0) {
            i += 1;
        }
        if let Some(&(base, x)) = glyphs.get(i) {
            if rtl_letter(base) && glyphs[start..i].iter().all(|&(_, at)| at >= x) {
                order[start..=i].rotate_right(1);
            }
        }
        i += 1;
    }
    let mut inside = clusters.iter().peekable();
    let mut starts = Vec::with_capacity(glyphs.len() + 1);
    for (at, _) in text.char_indices() {
        while inside.next_if(|r| r.end <= at).is_some() {}
        if !inside.peek().is_some_and(|r| r.start < at) {
            starts.push(at);
        }
    }
    starts.push(text.len());
    let (mut out, mut moved) = (String::with_capacity(text.len()), Vec::new());
    for n in order {
        let from = out.len();
        out.push_str(&text[starts[n]..starts[n + 1]]);
        if out[from..].chars().nth(1).is_some() {
            moved.push(from..out.len());
        }
    }
    (out, moved)
}

/// Moves the blanks at the ends of a right-to-left text to the other end: from
/// where they are read to where they are painted, and back.
pub(crate) fn turn_blanks(text: &mut String) {
    let start = text.len() - text.trim_start().len();
    let end = text.trim_end().len();
    if start < end && (start > 0 || end < text.len()) && paragraph_is_rtl(text) {
        *text = [&text[end..], &text[start..end], &text[..start]].concat();
    }
}

/// Plain Hebrew has a separate origin-matching pass at the page level.
/// Keep its visual spans eligible for that pass.
pub(crate) fn plain_hebrew(text: &str) -> bool {
    use crate::text::rtl_detector::is_hebrew_letter;
    let mut seen = false;
    for c in text.chars() {
        if is_hebrew_letter(c as u32) {
            seen = true;
        } else if !c.is_whitespace() && !matches!(c, ',' | '.' | ';' | ':' | '!' | '?') {
            // The pass at the page level takes no other marks.
            return false;
        }
    }
    seen
}

pub(crate) fn presentation(ch: char) -> bool {
    matches!(ch,'\u{fb50}'..='\u{fdff}'|'\u{fe70}'..='\u{fefc}')
}

/// Whether the letters of a run are painted from left to right, so that the
/// last one read comes first. The caller supplies origins in the baseline
/// frame. A run of one letter, letters that go to the left and incomplete
/// position data give no permission to turn the run.
///
/// Kerning puts a letter back under its neighbour: a reh beside an alef starts
/// at the same place or a little before it. One such pair does not hide the
/// way of a whole line, so up to half of the steps may stand still or go back,
/// none of them by more than half of the mean step.
/// A kashida (U+0640) only lengthens the joint between two letters: layout
/// programs overlap its glyphs until the line is full, so its origin says
/// nothing about the order of the letters.
pub(crate) fn visual_order(chars_with_x: &[(char, f32)]) -> bool {
    let letters = || {
        chars_with_x
            .iter()
            .filter(|(c, _)| rtl_letter(*c) && *c != '\u{640}')
            .map(|(_, x)| *x)
    };
    let (Some(first), Some(last)) = (letters().next(), letters().next_back()) else {
        return false;
    };
    let steps = letters().count() - 1;
    let mean = (last - first) / steps as f32;
    let mut back = 0;
    let steady = letters().zip(letters().skip(1)).all(|(x, next)| {
        let step = next - x;
        back += usize::from(step <= 0.);
        step >= mean * -0.5
    });
    mean.is_finite() && mean > 0. && steady && back * 2 <= steps
}

/// Whether the spelling says that a text stands in the order in which it is read.
pub(crate) fn spelled_in_order(text: &str) -> bool {
    let (first, last) = last_letters(text);
    last > first
}

/// How many words of a text begin with a letter that only ends words, and how many end with one: teh
/// marbuta and alef maksura in Arabic, and the five letters that have a form for the end in Hebrew.
pub(crate) fn last_letters(text: &str) -> (usize, usize) {
    let last = |c: Option<char>| {
        let signs = matches!(c, Some('\u{629}' | '\u{649}'));
        signs || matches!(c, Some('ך' | 'ם' | 'ן' | 'ף' | 'ץ'))
    };
    let words = text.split(|c: char| !rtl_letter(c) && !mark(c));
    let words = words.filter(|w| w.chars().nth(1).is_some());
    words.fold((0, 0), |(first, end), word| {
        let (a, b) = (word.chars().next(), word.chars().next_back());
        (first + usize::from(last(a)), end + usize::from(last(b)))
    })
}

/// Whether the letters of a run stand on one another, by less than a tenth of
/// the font size: some producers close a joint up by the spacing of the letters.
/// Their places then show no direction, and the other runs of the page tell.
pub(crate) fn stands_still(chars_with_x: &[(char, f32)], size: f32) -> bool {
    let letters = || chars_with_x.iter().filter(|(c, _)| rtl_letter(*c));
    let first = letters().next().map_or(0., |(_, x)| *x);
    letters().nth(1).is_some() && letters().all(|(_, x)| (x - first).abs() < 0.1 * size)
}

/// A word of a single glyph, such as a lam-alef, with blanks beside it. Its one
/// origin shows no direction, but the blanks stand where they are painted.
pub(crate) fn lone_word(chars_with_x: &[(char, f32)]) -> bool {
    let letters = chars_with_x.iter().filter(|(c, _)| rtl_letter(*c)).count();
    letters == 1
        && chars_with_x.len() > 1
        && chars_with_x
            .iter()
            .all(|(c, _)| c.is_whitespace() || rtl_letter(*c))
        && chars_with_x.windows(2).all(|w| w[0].1 < w[1].1)
}

/// The existing numeric-fragment operation. Its callers can have bare
/// numbers and separators with no strong letter. Keep a digit group
/// intact, including the punctuation between two digits.
pub fn reverse_rtl_keep_numbers(s: &str) -> String {
    let digit = |c: char| matches!(c, '0'..='9' | '\u{660}'..='\u{669}' | '\u{6f0}'..='\u{6f9}');
    let mut out = String::with_capacity(s.len());
    let mut chars = s.char_indices().rev().peekable();
    while let Some((i, c)) = chars.next() {
        if !digit(c) {
            out.push(c);
            continue;
        }
        let mut first = i;
        while let Some(&(j, ch)) = chars.peek() {
            let separator = matches!(ch, '.' | ',' | ':' | '\u{66b}' | '\u{66c}')
                && s[..j].chars().next_back().is_some_and(digit);
            if !digit(ch) && !separator {
                break;
            }
            first = j;
            chars.next();
        }
        out.push_str(&s[first..i + c.len_utf8()]);
    }
    out
}

/// Turn a line known to be in left-to-right paint order into reading
/// order. UAX #9 L2 reverses odd levels and leaves the inner LTR words,
/// numbers and their separators in paint order. L3 keeps marks with bases.
pub(crate) fn logical_run(s: &str, clusters: &[std::ops::Range<usize>]) -> String {
    use unicode_bidi::{bidi_class, BidiClass, BidiDataSource, HardcodedBidiData};
    // A paragraph boundary, embedding or isolate may extend beyond this
    // show operation. Its outside context is unavailable at this level.
    if s.chars().any(|c| {
        matches!(
            c, '\r' | '\n' | '\u{061c}' | '\u{200e}' | '\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
    }) {
        return s.to_owned();
    }
    // A single replacement can already carry the complete RTL word
    // followed by the first letter of a neighbouring LTR run.
    for range in clusters {
        let Some(value) = s.get(range.clone()) else {
            return s.to_owned();
        };
        if looks_rtl(value) && value.chars().any(|c| bidi_class(c) == BidiClass::L) {
            return s.to_owned();
        }
    }
    if looks_rtl(s) && !s.chars().any(rtl_letter) {
        return s.to_owned();
    }
    // P2/P3. An initial Latin label can introduce embedded RTL words, whereas
    // visual-left sentence-ending punctuation (`.`, `!`, `?`, `؟`) followed by
    // an LTR token on a line ending in RTL letters is the logical end of an
    // RTL sentence (e.g. `.ISO 32000-1 ... الرصيد` → `الرصيد ... ISO 32000-1.`).
    // A numeric fragment gets its direction from the surrounding RTL.
    let mut strong = s
        .chars()
        .map(bidi_class)
        .filter(|class| matches!(class, BidiClass::R | BidiClass::AL | BidiClass::L));
    let first_strong = strong.next();
    let last_strong = strong.next_back().or(first_strong);
    let rtl_trailing_stop = s.trim_start().starts_with(['.', '!', '?', '\u{061F}'])
        && matches!(last_strong, Some(BidiClass::R | BidiClass::AL));
    let level = if first_strong == Some(BidiClass::L) && !rtl_trailing_stop {
        Level::ltr()
    } else {
        Level::rtl()
    };
    let mut covered = clusters.iter().peekable();
    let info = BidiInfo::new(s, Some(level));
    let mut out = String::with_capacity(s.len());
    for para in &info.paragraphs {
        let line = &s[para.range.clone()];
        let mut starts = Vec::new();
        let mut levels = Vec::new();
        for (i, c) in line.char_indices() {
            let at = para.range.start + i;
            while covered.peek().is_some_and(|r| r.end <= at) {
                covered.next();
            }
            if i != 0
                && (mark(c)
                    || covered
                        .peek()
                        .is_some_and(|r| r.contains(&at) && r.start < at))
            {
                continue;
            }
            starts.push(i);
            levels.push(info.levels[para.range.start + i]);
        }
        starts.push(line.len());
        // Inverse of UAX #9 W2/W7/N1 for signed numbers adjacent to an LTR
        // token inside an RTL paragraph: logical `RTL -42.50 USD RTL` paints
        // visually as `RTL USD 42.50- RTL`, where `USD` (L) + ` ` + `42.50`
        // (EN) fuse into a single level-2 LTR run when UAX #9 runs on the
        // visual string, while `-` stays at level 1 (producing `-USD 42.50`).
        // A level-1 sign immediately after a level-2 number proves the sign
        // led that number in logical RTL order, so the whitespace between the
        // preceding LTR run and the number is a level-1 RTL separator.
        if level.is_rtl() {
            let is_single = |idx: usize, pred: fn(char) -> bool| -> bool {
                let mut chs = line[starts[idx]..starts[idx + 1]].chars();
                matches!((chs.next(), chs.next()), (Some(c), None) if pred(c))
            };
            for sign_i in 1..levels.len() {
                if !levels[sign_i].is_rtl()
                    || !levels[sign_i - 1].is_ltr()
                    || !is_single(sign_i, |c| matches!(c, '-' | '+' | '\u{2212}'))
                    || !is_single(sign_i - 1, |c| c.is_ascii_digit() || c == '%')
                {
                    continue;
                }
                let mut num_start = sign_i;
                let mut has_digit = false;
                while num_start > 0
                    && levels[num_start - 1].is_ltr()
                    && is_single(num_start - 1, |c| {
                        c.is_ascii_digit() || matches!(c, '.' | ',' | '%')
                    })
                {
                    if is_single(num_start - 1, |c| c.is_ascii_digit()) {
                        has_digit = true;
                    }
                    num_start -= 1;
                }
                if !has_digit {
                    continue;
                }
                let mut ws_start = num_start;
                while ws_start > 0
                    && levels[ws_start - 1].is_ltr()
                    && line[starts[ws_start - 1]..starts[ws_start]]
                        .chars()
                        .all(char::is_whitespace)
                {
                    ws_start -= 1;
                }
                if ws_start < num_start && ws_start > 0 && levels[ws_start - 1].is_ltr() {
                    for lvl in &mut levels[ws_start..num_start] {
                        *lvl = level;
                    }
                }
            }
        }
        let mut order = BidiInfo::reorder_visual(&levels);
        // L4. The text is already painted. When L2 has turned a pair of
        // physical brackets, exchange the two actual marks to restore
        // their logical spelling. Do not invent an unmatched partner.
        let mut stack = Vec::new();
        for at in 0..order.len() {
            let i = order[at];
            if levels[i].is_ltr() {
                continue;
            }
            let mut chars = line[starts[i]..starts[i + 1]].chars();
            let Some(c) = chars.next() else {
                continue;
            };
            if chars.next().is_some() {
                continue;
            }
            if let Some(pair) = HardcodedBidiData.bidi_matched_opening_bracket(c) {
                if !pair.is_open {
                    stack.push((pair.opening, at, levels[i]));
                } else if let Some(&(opening, other, level)) = stack.last() {
                    if pair.opening == opening && levels[i] == level {
                        order.swap(at, other);
                        stack.pop();
                    }
                }
            }
        }
        for i in order {
            out.push_str(&line[starts[i]..starts[i + 1]]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::tree_tests::from_objects;

    #[test]
    fn require_distinct_monotone_painted_origins() {
        assert!(visual_order(&[('ג', 2.), ('ב', 3.), ('א', 4.)]));
        // A reh starts where its alef starts, or a little to the left of it.
        for reh in [8., 7.4] {
            let run = [('ر', 2.), ('ا', 8.), ('ر', reh), ('ق', 14.)];
            assert!(visual_order(&run));
        }
        // Kerning may close up to half of the joints, not most of them.
        assert!(visual_order(&[('ר', 2.), ('א', 2.), ('ס', 4.)]));
        assert!(!visual_order(&[('ר', 2.), ('א', 2.), ('ס', 2.), ('ב', 4.)]));
        for run in [
            [('א', 4.), ('ב', 3.), ('ג', 2.)],
            [('א', 2.), ('ב', 4.), ('ג', 3.)],
            [('א', 2.), ('ב', 4.), ('ג', 3.2)],
            [('א', 2.), ('ב', 8.), ('ג', 4.)],
            [('א', 2.), ('ב', f32::NAN), ('ג', 4.)],
            [('١', 2.), ('٢', 3.), ('٣', 4.)],
        ] {
            assert!(!visual_order(&run));
        }
    }

    #[test]
    fn the_same_mark_is_attached_to_the_same_letter_in_text_and_markdown() {
        let stream = |body: &str| format!("<</Length {}>>\nstream\n{body}\nendstream", body.len());
        for (mark, expected) in [(16.8, "אְבג"), (8.4, "אבְג")] {
            let doc=from_objects(&[
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 500]/Resources<</Font<</F 5 0 R>>>>/Contents 4 0 R>>".into(),
                stream(&format!("BT /F 14 Tf 40 380 Td (ABC) Tj {mark} 2 Td (D) Tj ET")),
                "<</Type/Font/Subtype/Type1/BaseFont/Orchid/ToUnicode 6 0 R/FirstChar 65/LastChar 68/Widths[600 600 600 0]>>".into(),
                stream("begincmap\n1 begincodespacerange\n<00><ff>\nendcodespacerange\n4 beginbfchar\n<41><05D2>\n<42><05D1>\n<43><05D0>\n<44><05B0>\nendbfchar\nendcmap"),
            ]);
            assert_eq!(doc.extract_text(0).unwrap().trim(), expected);
            assert_eq!(
                doc.to_markdown(0, &Default::default()).unwrap().trim(),
                expected
            );
        }
    }

    #[test]
    fn rtl_sentence_ending_in_ltr_token_and_period_keeps_rtl_paragraph_level() {
        // Visual-order RTL sentence ending in an LTR standard name + period,
        // and containing a signed number followed by an LTR currency code:
        // logical: "الرصيد الصافي بعد الخصم هو -42.50 USD وفق معيار ISO 32000-1."
        let visual = ".ISO 32000-1 رايعم قفو USD 42.50- وه مصخلا دعب يفاصلا ديصرلا";
        let got = logical_run(visual, &[]);
        assert_eq!(
            got,
            "الرصيد الصافي بعد الخصم هو -42.50 USD وفق معيار ISO 32000-1."
        );
        // Multi-word LTR unit and positive percentage also separate cleanly.
        assert_eq!(
            logical_run(".EUR 12.5%+ ةدايزب US Dollar 42.50- وه", &[]),
            "هو -42.50 US Dollar بزيادة +12.5% EUR."
        );
        // When the sign already leads the number inside an LTR run (`USD -42.50`),
        // leave the LTR run intact.
        assert_eq!(logical_run(".USD -42.50 وه", &[]), "هو USD -42.50.");
        // Plain LTR label introducing an RTL value still keeps LTR paragraph level.
        assert_eq!(logical_run("Name: ןהכ דוד", &[]), "Name: דוד כהן");
    }
}
