// Added by DocTwill to pdf_oxide 0.3.78.
//! Glyphs without a letter that are the signs of a list.
//!
//! A font of signs can hold the glyphs of a file and nothing that says which
//! signs they are. The sign in front of an item then leaves the text, and the
//! items of a list look like lines of one text. Which sign it was does not
//! matter there. One and the same glyph at one place in front of the words of
//! three lines or more marks a list, so the text has a point for it, wherever
//! it stands on the page.
//!
//! Different glyphs at one place say something, such as boxes with and without
//! a tick. A glyph that touches a number can be a minus, one that touches a word
//! a bracket or a letter where its font has letters, one inside of sentences a
//! letter of formulas, and the pieces of a tall bracket also stand between the
//! lines. All these stay missing, and the reader hears of them.
use crate::fonts::PageFont;
use crate::layout::TextSpan;
use std::collections::{HashMap, HashSet};

/// So many lines make a list whose sign nobody can read.
const LINES: usize = 3;
/// How far behind a sign its words end the place for it, in em.
const BEHIND: f32 = 4.0;
/// From the start of a sign to its words at least, in em.
const WIDE: f32 = 0.4;
/// A gap that parts a sign from what it does not belong to, in em.
const APART: f32 = 0.1;
/// How far other text ends before a sign at least, in em.
const BEFORE: f32 = 3.0;
/// The gap between two words of one sentence at most, in em.
const SPACE: f32 = 1.0;
/// Two base lines of one line of text, and two places that are one, in em.
const SAME: f32 = 0.2;
/// The characters behind a sign among which a word begins.
const WORD: usize = 24;

/// Where a glyph without a letter stands in its line.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// In front of the first word.
    Leads,
    /// Behind a word, as another word would.
    Inside,
    Elsewhere,
}

/// Writes a point for each glyph without a letter that marks the items of the
/// page. `codes` has the code of each run that shows one such glyph and nothing
/// else, by the number of the run in `fonts`.
pub(super) fn mark(
    spans: &mut [TextSpan],
    codes: &HashMap<usize, u32>,
    fonts: &[Option<PageFont>],
) {
    if codes.len() < LINES {
        return;
    }
    let glyph = |n: usize| {
        let code = codes.get(&spans[n].sequence)?;
        Some((*code, id(fonts, &spans[n])?))
    };
    let left = |n: usize| spans[n].bbox.x;
    let mut signs = lone(spans, codes, fonts);
    signs.sort_by(|a, b| left(a.0).total_cmp(&left(b.0)));
    let mut inside = HashMap::new();
    for (n, _) in signs.iter().filter(|sign| sign.1 == Place::Inside) {
        *inside.entry(glyph(*n)).or_insert(0) += 1;
    }
    let one_place = |a: &(usize, Place), b: &(usize, Place)| {
        left(b.0) - left(a.0) <= SAME * spans[a.0].font_size.abs()
    };
    let mut proven = HashSet::new();
    for place in signs.chunk_by(one_place) {
        let glyphs = |leading: bool| {
            let there = place
                .iter()
                .filter(move |s| (s.1 == Place::Leads) == leading);
            there.map(|sign| glyph(sign.0))
        };
        let Some(Some(first)) = glyphs(true).next() else {
            continue;
        };
        let begins = glyphs(true).count();
        let others = glyphs(false).filter(|&other| other == Some(first)).count();
        let inside = inside.get(&Some(first)).copied().unwrap_or(0);
        if begins >= LINES.max(others * 4).max(inside)
            && glyphs(true).all(|other| other == Some(first))
        {
            proven.insert(first);
        }
    }
    if proven.is_empty() {
        return;
    }
    let shown = |&n: &usize| glyph(n).is_some_and(|glyph| proven.contains(&glyph));
    let marks: Vec<usize> = (0..spans.len()).filter(shown).collect();
    for n in marks {
        spans[n].text = spans[n].text.replace('\u{fffd}', "•");
    }
}

/// What tells the font of a run from the others of the page.
fn id(fonts: &[Option<PageFont>], span: &TextSpan) -> Option<usize> {
    let font = fonts.get(span.sequence)?.as_ref()?;
    Some(std::sync::Arc::as_ptr(font.shared()) as usize)
}

/// The runs among `codes` by their places in `spans`, each with its place in
/// its line.
fn lone(
    spans: &[TextSpan],
    codes: &HashMap<usize, u32>,
    fonts: &[Option<PageFont>],
) -> Vec<(usize, Place)> {
    let level = |s: &TextSpan| s.wmode == 0 && s.rotation_degrees == 0.0;
    let mut runs: Vec<usize> = (0..spans.len())
        .filter(|&n| level(&spans[n]) && !spans[n].text.trim().is_empty())
        .collect();
    let base = |n: usize| spans[n].bbox.y;
    runs.sort_by(|&a, &b| base(b).total_cmp(&base(a)));
    let letters: HashSet<usize> = spans
        .iter()
        .filter(|s| s.text.contains(char::is_alphabetic))
        .filter_map(|s| id(fonts, s))
        .collect();
    let of_letters = |s: &TextSpan| id(fonts, s).is_none_or(|font| letters.contains(&font));
    let mut signs = Vec::new();
    let mut rest = runs.as_mut_slice();
    while let [first, ..] = rest {
        let floor = base(*first) - SAME * spans[*first].font_size.abs();
        let end = rest.iter().position(|&n| base(n) < floor);
        let (line, below) = rest.split_at_mut(end.unwrap_or(rest.len()).max(1));
        rest = below;
        line.sort_by(|&a, &b| spans[a].bbox.x.total_cmp(&spans[b].bbox.x));
        for (at, &n) in line.iter().enumerate() {
            if codes.contains_key(&spans[n].sequence) {
                signs.push((n, place(spans, line, at, of_letters(&spans[n]))));
            }
        }
    }
    signs
}

/// The place of the run at `at` in its line. `letters`: the page has letters in
/// its font.
fn place(spans: &[TextSpan], line: &[usize], at: usize, letters: bool) -> Place {
    let sign = &spans[line[at]];
    let ends = |s: &TextSpan| s.bbox.x + s.bbox.width;
    let em = sign.font_size.abs();
    if let Some(before) = at
        .checked_sub(1)
        .map(|n| sign.bbox.x - ends(&spans[line[n]]))
    {
        if before < SPACE * em {
            return Place::Inside;
        }
        if before < BEFORE * em {
            return Place::Elsewhere;
        }
    }
    let behind = &line[at + 1..];
    let Some(next) = behind.first().map(|&n| &spans[n]) else {
        return Place::Elsewhere;
    };
    let em = em.max(next.font_size.abs());
    let gap = next.bbox.x - ends(sign);
    if next.bbox.x - sign.bbox.x < WIDE * em || gap > BEHIND * em {
        return Place::Elsewhere;
    }
    let blank = next.text.starts_with(char::is_whitespace) || sign.text.ends_with(' ');
    let touches = !blank && gap < APART * em;
    if touches && (letters || next.text.starts_with(|c: char| c.is_numeric() || c == '.')) {
        return Place::Elsewhere;
    }
    // Three letters in a row are a word, and so are two of a script that
    // writes a syllable with each.
    let (mut letters, mut end) = (0, next.bbox.x);
    let words = behind
        .iter()
        .map(|&n| &spans[n])
        .take_while(|s| {
            let near = s.bbox.x - end <= SPACE * em;
            end = ends(s);
            near
        })
        .flat_map(|s| s.text.chars())
        .take(WORD)
        .any(|c| {
            letters = match c.is_alphabetic() {
                true if super::text::spaced_script(c) => letters + 1,
                true => letters + 2,
                false => 0,
            };
            letters > 2
        });
    if words {
        Place::Leads
    } else {
        Place::Elsewhere
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    /// Runs of 10 points with the places of their ends, from the left.
    fn runs(parts: &[(&str, f32, f32)]) -> Vec<TextSpan> {
        let spans = parts.iter().enumerate().map(|(sequence, part)| TextSpan {
            text: part.0.to_owned(),
            bbox: Rect::new(part.1, 700.0, part.2 - part.1, 10.0),
            font_size: 10.0,
            sequence,
            ..Default::default()
        });
        spans.collect()
    }

    #[test]
    fn a_glyph_leads_the_words_behind_it() {
        let at = |parts: &[(&str, f32, f32)], sign: usize, letters: bool| {
            let line: Vec<usize> = (0..parts.len()).collect();
            place(&runs(parts), &line, sign, letters)
        };
        let sign = ("\u{fffd}", 72.0, 77.0);
        let behind = |text: &'static str, x: f32| at(&[sign, (text, x, 300.0)], 0, true);
        assert!(behind("Return the unit", 88.0) == Place::Leads);
        assert!(behind("4 of the units", 88.0) == Place::Leads);
        // Two letters of a script that writes a syllable with each are a word.
        assert!(behind("用户", 88.0) == Place::Leads);
        // Words that begin over the glyph or far behind it are not its words,
        assert!(behind("Return the unit", 74.0) == Place::Elsewhere);
        assert!(behind("Return the unit", 120.0) == Place::Elsewhere);
        // and formulas have none.
        assert!(behind("f(x) = 2 x", 88.0) == Place::Elsewhere);
        // Of what touches a glyph only a word is its text, and only behind a font without letters.
        let touching = |text: &'static str, letters| at(&[sign, (text, 77.0, 300.0)], 0, letters);
        assert!(touching("Return the unit", false) == Place::Leads);
        assert!(touching("Return the unit", true) == Place::Elsewhere);
        assert!(touching("4.50 for the unit", false) == Place::Elsewhere);
        assert!(touching(" Return the unit", true) == Place::Leads);
        // Other text stands far away on the left, as that of another column does.
        let before = |end: f32| {
            at(
                &[
                    ("Send it back", 10.0, end),
                    sign,
                    ("Return the unit", 88.0, 300.0),
                ],
                1,
                true,
            )
        };
        assert!(before(40.0) == Place::Leads);
        assert!(before(55.0) == Place::Elsewhere);
        assert!(before(69.0) == Place::Inside);
    }

    #[test]
    fn a_glyph_belongs_to_the_line_that_it_stands_on() {
        let mut spans = runs(&[
            ("\u{fffd}", 72.0, 77.0),
            ("Return the unit", 88.0, 200.0),
            ("Send it back", 20.0, 70.0),
        ]);
        let codes = HashMap::from([(0, 2)]);
        assert!(lone(&spans, &codes, &[]) == [(0, Place::Inside)]);
        // The words on the left stand on the line below.
        spans[2].bbox.y -= 12.0;
        assert!(lone(&spans, &codes, &[]) == [(0, Place::Leads)]);
    }
}
