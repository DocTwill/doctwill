//! Vowel signs and tone marks that a file draws by themselves, in Thai, Lao and
//! the scripts of India and its neighbours.
//!
//! Such a glyph has no width. Word gives each glyph a show of its own and
//! rounds the moves of the pen between them, so that the next letter can begin
//! a little further left than the sign. By their places the sign would follow
//! that letter: "จงัหวดั" for "จังหวัด". In the order of the file it stands right.
//!
//! The vowel "ำ" is drawn as a ring above its consonant and an "า" behind it.
//! Word has no name for the ring alone and calls it a blank: "ท างาน" for
//! "ทำงาน". A blank with no width is none, and no word begins with an "า".
//!
//! The glyph of the "า" can have the name of the whole vowel wherever it stands:
//! "กำร" for "การ". Then the ring alone tells which of the two is meant.
use super::TextCharIter;
use crate::{
    content::operators::TextElement,
    fonts::{FontInfo, PageFont},
    layout::TextSpan,
};
use std::{collections::HashMap, sync::Arc};
use unicode_normalization::char::is_combining_mark;

/// What is drawn next begins at the end of a letter, up to this share of the em.
const NEAR: f32 = 0.2;
/// A glyph narrower than this share of the em has no width.
const NARROW: f32 = 0.1;
/// A blank is up to this share of the em wide.
const WIDE: f32 = 0.5;
/// The part of a font that a file needs has fewer glyphs than this.
const PART: usize = 2000;
/// No letter carries more signs than this.
const SIGNS: usize = 8;

/// Whether a character is of one of these scripts.
fn of_these(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{109f}' | '\u{1780}'..='\u{17ff}')
}

/// The ring above a consonant, and the vowel that it is together with the letter
/// behind it. A font can call that letter alone by the name of both.
fn parts(c: char) -> Option<(char, char)> {
    match c {
        '\u{e32}' | '\u{e33}' => Some(('\u{e4d}', '\u{e33}')),
        '\u{eb2}' | '\u{eb3}' => Some(('\u{ecd}', '\u{eb3}')),
        _ => None,
    }
}

fn vowel(c: char) -> bool {
    parts(c).is_some()
}

fn tone(c: char) -> bool {
    matches!(c, '\u{e47}'..='\u{e4c}' | '\u{ec8}'..='\u{ecc}')
}

/// A consonant that can carry the ring, or a tone mark on it.
fn carries(c: char) -> bool {
    matches!(c, '\u{e01}'..='\u{e2e}' | '\u{e81}'..='\u{eae}' | '\u{edc}'..='\u{edf}') || tone(c)
}

/// Whether a font has the ring and no name for the "า" alone: Word gives each
/// glyph one name, that of the vowel or that of its half.
fn names_whole(font: &FontInfo, whole: char) -> bool {
    let (half, sign) = match whole {
        '\u{e33}' => ('\u{e32}', '\u{e4d}'),
        _ => ('\u{eb2}', '\u{ecd}'),
    };
    let map = font.to_unicode.as_ref().and_then(|map| map.get());
    let Some(map) = map.filter(|map| map.len() < PART) else {
        return false;
    };
    let thin = |code: u32| {
        let code = u16::try_from(code);
        code.is_ok_and(|code| font.get_glyph_width(code) < 1000. * NARROW)
    };
    map.codes(half).next().is_none() && map.codes(sign).chain(map.codes(' ')).any(thin)
}

/// Calls each "ำ" an "า" where the font does not tell the two apart.
fn name_halves(spans: &mut [TextSpan], fonts: &[Option<PageFont>]) {
    let mut known = HashMap::new();
    for run in spans {
        let whole = run
            .text
            .chars()
            .find(|c| matches!(c, '\u{e33}' | '\u{eb3}'));
        let font = fonts.get(run.sequence).and_then(Option::as_ref);
        let (Some(whole), Some(font)) = (whole, font) else {
            continue;
        };
        let key = (Arc::as_ptr(font.shared()), whole);
        if *known.entry(key).or_insert_with(|| names_whole(font, whole)) {
            let half = if whole == '\u{e33}' {
                "\u{e32}"
            } else {
                "\u{eb2}"
            };
            run.text = run.text.replace(whole, half);
        }
    }
}

/// How far behind the end of a run the next one begins, as a share of the em, if
/// both stand on one line and are of one kind.
fn gap(run: &TextSpan, next: &TextSpan) -> Option<f32> {
    let em = run.font_size.max(next.font_size);
    let level = |run: &TextSpan| run.wmode == 0 && run.rotation_degrees == 0.;
    let beside = level(run)
        && level(next)
        && (next.bbox.y - run.bbox.y).abs() <= 0.5 * em
        && next.bbox.x >= run.bbox.x - NEAR * em;
    let alike = (next.mcid, next.color, next.is_invisible)
        == (run.mcid, run.color, run.is_invisible)
        && (&next.mcid_scope, &next.artifact_type) == (&run.mcid_scope, &run.artifact_type);
    (beside && alike).then(|| (next.bbox.x - run.bbox.right()) / em)
}

/// Moves the end of a run of `count` characters. Its last letter becomes wider
/// or narrower by that.
fn end_at(run: &mut TextSpan, count: usize, x: f32) {
    let room = x - run.bbox.right();
    run.bbox.width += room;
    run.char_x_offsets.clear();
    if run.char_widths.len() == count {
        let letter = |c: char| c != ' ' && !is_combining_mark(c);
        let back = run.text.chars().rev().take(SIGNS).position(letter);
        let width = &mut run.char_widths[count - 1 - back.unwrap_or(0)];
        *width = (*width + room).max(0.);
    }
}

/// The characters of a run with their widths. If these are not known none is
/// narrow.
pub(super) fn read(run: &TextSpan) -> Vec<(char, f32)> {
    let known = run.char_widths.len() == run.text.chars().count();
    let width = |i: usize| if known { run.char_widths[i] } else { f32::MAX };
    let chars = run.text.chars().enumerate();
    chars.map(|(i, c)| (c, width(i))).collect()
}

/// Gives a run these characters. The places of its old ones are lost.
pub(super) fn write(run: &mut TextSpan, chars: &[(char, f32)]) {
    if run.char_widths.len() == run.text.chars().count() {
        run.char_widths = chars.iter().map(|(_, width)| *width).collect();
    }
    run.text = chars.iter().map(|(c, _)| c).collect();
    run.char_x_offsets.clear();
}

/// What an "า" is behind these characters: the whole vowel if the ring stands
/// before it, or the letter alone if an ordinary blank parts it from its
/// consonant. Ring and blank go. A tone mark can be drawn before them or behind.
fn close(chars: &mut Vec<(char, f32)>, c: char, em: f32) -> Option<char> {
    let (ring, whole) = parts(c)?;
    let marks = chars.iter().rev().take_while(|(c, _)| tone(*c)).count();
    let at = (chars.len() - marks).checked_sub(1).filter(|at| *at > 0)?;
    let (sign, width) = chars[at];
    let joined = match sign {
        _ if !carries(chars[at - 1].0) => return None,
        _ if sign == ring => whole,
        ' ' if width < NARROW * em => whole,
        ' ' if width <= WIDE * em => c,
        _ => return None,
    };
    chars.remove(at);
    chars[at - 1].1 += width;
    Some(joined)
}

/// Joins each "า" of a run with what stands before it, also at the end of the
/// run before.
fn join_vowels(before: Option<&mut TextSpan>, run: &mut TextSpan) {
    let em = run.font_size;
    let mut chars = read(run);
    let mut changed = false;
    let touches = |before: &TextSpan| gap(before, run).is_some_and(|gap| gap <= NEAR);
    if let Some(before) = before.filter(|before| vowel(chars[0].0) && touches(before)) {
        let mut kept = read(before);
        if let Some(c) = close(&mut kept, chars[0].0, em) {
            write(before, &kept);
            changed = chars[0].0 != c;
            chars[0].0 = c;
        }
    }
    let mut kept: Vec<(char, f32)> = Vec::with_capacity(chars.len());
    for (c, width) in chars {
        let joined = close(&mut kept, c, em);
        changed |= joined.is_some();
        kept.push((joined.unwrap_or(c), width));
    }
    if changed {
        write(run, &kept);
    }
}

/// Whether a move `by` thousandths of the em behind a sign only takes the pen to
/// the end of the letter that carries it, and is no `space`. A move back stands
/// before such a sign, or the character `spacing` takes the pen back: once for the
/// letter and once for each sign (ISO 32000-1, 9.3.2).
pub(super) fn back_to_letter(
    before: &[TextElement],
    by: f32,
    spacing: f32,
    font: Option<&FontInfo>,
    space: f32,
) -> bool {
    let (Some(TextElement::String(string)), Some(font)) = (before.last(), font) else {
        return false;
    };
    let (mut signs, mut all) = (0, 0);
    for (code, bytes) in TextCharIter::new(string, Some(font)) {
        let text = font.glyph_text(u32::from(code), bytes);
        // In a line that is read from the right the letter of a sign is painted behind it.
        let mark = |c: char| of_these(c) && is_combining_mark(c);
        let sign = text.is_some_and(|text| text.chars().all(mark))
            && font.width_for_code(code, bytes) < 1000. * NARROW;
        signs = if sign { signs + 1 } else { 0 };
        all += 1;
    }
    let there = match before {
        [.., TextElement::Offset(there), _] if signs == all => *there,
        _ => 0.,
    };
    let taken = there - spacing.min(0.) * (signs.min(SIGNS) + 1) as f32;
    signs > 0 && by + taken >= space
}

/// Joins each glyph that has no width with the letter before it, and each "า"
/// with its consonant.
pub(super) fn join(spans: &mut Vec<TextSpan>, fonts: &[Option<PageFont>]) {
    let concerns = |run: &TextSpan| !run.text.is_ascii() && run.text.contains(of_these);
    if !spans.iter().any(concerns) {
        return;
    }
    name_halves(spans, fonts);
    let mut kept: Vec<TextSpan> = Vec::with_capacity(spans.len());
    // The number of characters of the last run, and whether a ring has been put behind them.
    let (mut count, mut ring) = (0, false);
    let mut rest = std::mem::take(spans).into_iter().peekable();
    while let Some(mut run) = rest.next() {
        let own = run.text.chars().count();
        let touches = |last: &&mut TextSpan| gap(last, &run).is_some_and(|gap| gap <= NEAR);
        if let Some(last) = kept.last_mut().filter(touches) {
            let next = rest.peek().and_then(|next| Some((next, gap(last, next)?)));
            let thin = run.bbox.width < NARROW * run.font_size;
            let blank = |begins: fn(char) -> bool| {
                run.text == " "
                    && last.text.ends_with(carries)
                    && next.is_some_and(|(next, gap)| gap <= WIDE && next.text.starts_with(begins))
            };
            // The letter ends where the next one begins, and not behind the glyph itself.
            let end = last.bbox.right();
            let begin = next.filter(|(_, gap)| *gap > -NEAR);
            let begin = begin.map_or(end, |(next, _)| next.bbox.x);
            if !thin && blank(vowel) {
                end_at(last, count, begin);
                continue;
            }
            let is_ring = thin && blank(|c| tone(c) || vowel(c));
            let signs = thin && own > 0 && run.text.chars().all(of_these);
            if is_ring || signs && (ring || last.text.ends_with(of_these)) {
                end_at(last, count, begin.min(run.bbox.right().max(end)));
                last.text.push_str(&run.text);
                if last.char_widths.len() == count {
                    last.char_widths.resize(count + own, 0.);
                }
                count += own;
                ring |= is_ring;
                continue;
            }
        }
        if run.text.contains(vowel) {
            join_vowels(kept.last_mut(), &mut run);
        }
        (count, ring) = (run.text.chars().count(), false);
        kept.push(run);
    }
    *spans = kept;
}
