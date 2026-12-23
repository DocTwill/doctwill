// Added by DocTwill to pdf_oxide 0.3.78.
//! Accents that a file draws over a letter with a glyph of their own.
//!
//! TeX sets "v̂" as a "ˆ" and a "v" at one place, and many fonts have no "č". The accent of a slanted letter
//! begins behind the left edge of the letter, so by their places the two are read as "vˆ", and a name as
//! "Vlcˇková". The advances of two glyphs overlap only where the file moved the pen back: the accent belongs
//! to the letter that has its middle. An apostrophe that is typed as "´" has a place of its own.
use crate::layout::{TextChar, TextSpan};
use doctwill_core::letters::Letter;
use std::collections::{BTreeMap, HashMap};
use unicode_normalization::char::{compose, is_combining_mark};
use unicode_normalization::UnicodeNormalization;

/// How far an accent stands above the line of its letter at most, in em: over a "d" it goes up.
const RISE: f32 = 0.45;
/// How far below it: places are rounded.
const SLACK: f32 = 0.05;
/// How far a cedilla goes down.
const DROP: f32 = 0.25;
/// Two places that are nearer to each other than this are one, in em.
const SAME: f32 = 0.02;
/// A glyph without a width of its own does not show where its middle is. Letters whose places differ by less
/// are one that was drawn twice.
const LEAST_WIDTH: f32 = 0.1;
/// Letters that are nearer to each other than this have no blank between them, in em.
const BLANK: f32 = 0.12;
/// How far a run can stand from the line of its glyphs, in em: a raised one is put on the line of its word.
const LINE: f32 = 0.6;
/// The height of a row of letters, in points, and the rows that are looked at for one accent.
const ROW: f32 = 4.0;
const MOST_ROWS: usize = 16;
/// How many letters of a row are looked at on each side of the middle of an accent.
const NEAR: usize = 8;

/// The mark that stands behind its letter in the text, for an accent with a glyph of its own. "^" and "~"
/// are signs of their own in more files than they are accents.
pub(crate) fn mark(c: char) -> Option<char> {
    if c < '´' && c != '`' && c != '¨' && c != '¯' {
        return None;
    }
    Some(match c {
        '`' | 'ˋ' => '\u{300}',
        '´' | 'ˊ' => '\u{301}',
        'ˆ' => '\u{302}',
        '˜' => '\u{303}',
        '¯' | 'ˉ' => '\u{304}',
        '˘' => '\u{306}',
        '˙' => '\u{307}',
        '¨' => '\u{308}',
        '˚' => '\u{30a}',
        '˝' => '\u{30b}',
        'ˇ' => '\u{30c}',
        '¸' => '\u{327}',
        '˛' => '\u{328}',
        '\u{300}'..='\u{304}' | '\u{306}'..='\u{308}' | '\u{30a}'..='\u{30c}' => c,
        '\u{327}' | '\u{328}' | '\u{20d7}' => c,
        _ => return None,
    })
}

/// Whether a mark hangs below its letter.
fn below(mark: char) -> bool {
    matches!(mark, '\u{327}' | '\u{328}')
}

/// Whether a glyph stands upright at a place that can be compared.
fn level(c: &TextChar) -> bool {
    let known = c.origin_x.is_finite() && c.origin_y.is_finite() && c.font_size > 0.0;
    known && c.rotation_degrees == 0.0 && c.advance_width > 0.0
}

/// Whether a sign can bear these accents. Chinese phonetic letters have some of them as tones.
fn bears_accents(c: char) -> bool {
    let eastern = ('\u{2e80}'..'\u{1d000}').contains(&c) || c > '\u{1ffff}';
    c.is_letter_or_digit() && mark(c).is_none() && !eastern
}

/// The letters of a page by the height of their line, those of a row from the left.
struct Rows(HashMap<i32, Vec<usize>>);

impl Rows {
    fn of(glyphs: &[TextChar]) -> Self {
        let mut rows: HashMap<i32, Vec<usize>> = HashMap::new();
        for (i, c) in glyphs.iter().enumerate() {
            if level(c) && bears_accents(c.char) {
                rows.entry(Self::row(c.origin_y)).or_default().push(i);
            }
        }
        for row in rows.values_mut() {
            row.sort_by(|a, b| glyphs[*a].origin_x.total_cmp(&glyphs[*b].origin_x));
        }
        Self(rows)
    }

    fn row(y: f32) -> i32 {
        (y / ROW).floor() as i32
    }

    /// The letter that has the middle of an accent. None if the accent covers more than one, as a wide hat
    /// does.
    fn under(&self, glyphs: &[TextChar], accent: &TextChar) -> Option<usize> {
        let em = accent.font_size;
        let (start, end) = (accent.origin_x, accent.origin_x + accent.advance_width);
        let middle = (start + end) * 0.5;
        let (up, down) = match mark(accent.char).is_some_and(below) {
            true => (SLACK, DROP),
            false => (RISE, SLACK),
        };
        let lowest = Self::row(accent.origin_y - up * em);
        let highest = Self::row(accent.origin_y + down * em);
        let mut under: Option<(f32, usize)> = None;
        let mut covered: Option<f32> = None;
        let mut typed = [false; 2];
        for row in (lowest..=highest).take(MOST_ROWS) {
            let Some(row) = self.0.get(&row) else {
                continue;
            };
            let next = row.partition_point(|&i| glyphs[i].origin_x <= middle);
            for &i in &row[next.saturating_sub(NEAR)..(next + NEAR).min(row.len())] {
                let letter = &glyphs[i];
                let rise = (accent.origin_y - letter.origin_y) / em;
                if !(-down..=up).contains(&rise) {
                    continue;
                }
                // "don´t": it has a place of its own between two letters of its line.
                if rise.abs() < SAME {
                    let right = letter.origin_x + letter.advance_width;
                    typed[0] |= (right - start).abs() < em * SAME;
                    typed[1] |= (letter.origin_x - end).abs() < em * SAME;
                }
                let own = letter.origin_x + letter.advance_width * 0.5;
                if start < own && own < end {
                    if covered.is_some_and(|other| (other - own).abs() > em * LEAST_WIDTH) {
                        return None;
                    }
                    covered = Some(own);
                }
                let holds =
                    letter.origin_x <= middle && middle < letter.origin_x + letter.advance_width;
                if holds && under.is_none_or(|(least, _)| rise.abs() < least) {
                    under = Some((rise.abs(), i));
                }
            }
        }
        let at_its_place = |letter: &TextChar| {
            let right = letter.origin_x + letter.advance_width;
            (letter.origin_x - start).abs() < em * LEAST_WIDTH
                && (right - end).abs() < em * LEAST_WIDTH
        };
        let (_, letter) = under?;
        (typed != [true; 2] || at_its_place(&glyphs[letter])).then_some(letter)
    }

    /// The advance of the letter with this left edge, on the line of a run.
    fn advance(&self, glyphs: &[TextChar], span: &TextSpan, edge: f32) -> Option<f32> {
        let reach = span.font_size * LINE;
        let (lowest, highest) = (span.bbox.y - reach, span.bbox.y + reach);
        let rows = (Self::row(lowest)..=Self::row(highest)).take(MOST_ROWS);
        let letters = rows.filter_map(|row| {
            let row = self.0.get(&row)?;
            let at = row.partition_point(|&i| glyphs[i].origin_x < edge);
            row.get(at).map(|&i| &glyphs[i])
        });
        let there = letters.filter(|letter| letter.origin_x == edge);
        there.map(|letter| letter.advance_width).reduce(f32::max)
    }
}

/// A letter with its accents, the nearest first.
fn with(letter: char, marks: &[char]) -> String {
    let mut text = String::from(base(letter, marks));
    for mark in marks {
        if text.nfd().any(|part| part == *mark) {
            continue;
        }
        let Some(last) = text.pop() else { break };
        match compose(last, *mark) {
            Some(both) => text.push(both),
            None => text.extend([last, *mark]),
        }
    }
    text
}

/// The "ı" and "ȷ" of a font serve as "i" and "j" below an accent.
fn base(letter: char, marks: &[char]) -> char {
    let above = marks.iter().any(|mark| !below(*mark));
    match letter {
        'ı' if above => 'i',
        'ȷ' if above => 'j',
        _ => letter,
    }
}

/// Whether this sign is an accent over this letter. "`" and "´" are typed as quotation marks too: they
/// count where the two are written as one letter, as "è" is.
fn is_accent(accent: char, letter: char) -> bool {
    let Some(mark) = mark(accent) else {
        return false;
    };
    !matches!(accent, '`' | '´') || compose(base(letter, &[mark]), mark).is_some()
}

/// Where a glyph stands in the runs: the run, and the character of its text.
#[derive(Clone, Copy)]
struct Place {
    off: f32,
    run: usize,
    at: usize,
}

/// The places of these glyphs in the runs. A run knows the left edges of its glyphs. A hidden glyph is in none.
fn places(spans: &[TextSpan], wanted: &[&TextChar]) -> Vec<Option<Place>> {
    let mut by_edge: HashMap<(u32, char), Vec<(f32, usize)>> = HashMap::new();
    for (i, glyph) in wanted.iter().enumerate() {
        let edge = (glyph.origin_x.to_bits(), glyph.char);
        by_edge.entry(edge).or_default().push((glyph.origin_y, i));
    }
    for same in by_edge.values_mut() {
        same.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let mut found = vec![None; wanted.len()];
    for (run, span) in spans.iter().enumerate() {
        if span.rotation_degrees != 0.0 {
            continue;
        }
        for (at, (c, x)) in span.text.chars().zip(&span.char_x_offsets).enumerate() {
            let Some(same) = by_edge.get(&(x.to_bits(), c)) else {
                continue;
            };
            let next = same.partition_point(|(y, _)| *y < span.bbox.y);
            for &(y, i) in &same[next.saturating_sub(1)..(next + 1).min(same.len())] {
                let off = (y - span.bbox.y).abs();
                let near = off <= wanted[i].font_size * LINE;
                if near && found[i].is_none_or(|known: Place| off < known.off) {
                    found[i] = Some(Place { off, run, at });
                }
            }
        }
    }
    found
}

/// Put each accent that is drawn over a letter behind that letter in the text of the runs. The runs know the
/// left edges of their glyphs, and `glyphs` are all of the page.
pub(crate) fn join(spans: &mut [TextSpan], glyphs: &[TextChar]) {
    let accent = |c: &TextChar| {
        mark(c.char).is_some() && level(c) && c.advance_width >= c.font_size * LEAST_WIDTH
    };
    if !glyphs.iter().any(accent) {
        return;
    }
    let rows = Rows::of(glyphs);
    // By letter, its accents.
    let mut borne: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, sign) in glyphs.iter().enumerate().filter(|(_, c)| accent(c)) {
        let letter = rows.under(glyphs, sign);
        if let Some(letter) = letter.filter(|&letter| is_accent(sign.char, glyphs[letter].char)) {
            borne.entry(letter).or_default().push(i);
        }
    }
    for accents in borne.values_mut() {
        accents.sort_by(|a, b| glyphs[*a].origin_y.total_cmp(&glyphs[*b].origin_y));
    }
    if borne.is_empty() {
        return;
    }
    let of = |(letter, accents): (&usize, &Vec<usize>)| {
        let accents = accents.iter().copied();
        std::iter::once(*letter).chain(accents).collect::<Vec<_>>()
    };
    let groups: Vec<Vec<usize>> = borne.iter().map(of).collect();
    let wanted: Vec<&TextChar> = groups.iter().flatten().map(|&i| &glyphs[i]).collect();
    let places = places(spans, &wanted);

    // The characters of the runs that change.
    let mut cells: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut gone: Vec<Place> = Vec::new();
    let mut from = 0;
    for group in &groups {
        let own = &places[from..from + group.len()];
        from += group.len();
        let Some(letter) = own[0] else { continue };
        let mut marks = Vec::new();
        for (accent, place) in group.iter().zip(own).skip(1) {
            let (Some(place), Some(mark)) = (place, mark(glyphs[*accent].char)) else {
                continue;
            };
            // It stands where it belongs.
            let behind = (place.run, place.at) == (letter.run, letter.at + 1);
            if !(behind && is_combining_mark(glyphs[*accent].char)) {
                marks.push(mark);
                gone.push(*place);
            }
        }
        if marks.is_empty() {
            continue;
        }
        let taken = &gone[gone.len() - marks.len()..];
        for run in taken.iter().map(|place| place.run).chain([letter.run]) {
            let text = &spans[run].text;
            cells
                .entry(run)
                .or_insert_with(|| text.chars().map(String::from).collect());
        }
        for place in taken {
            if let Some(cell) = cells.get_mut(&place.run) {
                cell[place.at].clear();
            }
        }
        let glyph = &glyphs[group[0]];
        if let Some(cell) = cells.get_mut(&letter.run) {
            cell[letter.at] = with(glyph.char, &marks);
        }
        // Its width was cut where the accent began.
        if let Some(width) = spans[letter.run].char_widths.get_mut(letter.at) {
            *width = width.max(glyph.advance_width);
        }
    }
    for place in gone {
        let (span, Some(cells)) = (&mut spans[place.run], cells.get_mut(&place.run)) else {
            continue;
        };
        // The pen went back over the letter before the accent, and its width was cut too.
        let mut before = (0..place.at).rev().take(NEAR);
        if let Some(before) = before.find(|&i| !cells[i].trim().is_empty()) {
            let edge = span.char_x_offsets.get(before).copied();
            let advance = edge.and_then(|edge| rows.advance(glyphs, span, edge));
            if let (Some(width), Some(advance)) = (span.char_widths.get_mut(before), advance) {
                *width = width.max(advance);
            }
        }
        close(span, cells, place.at);
    }
    for (run, cells) in cells {
        write(&mut spans[run], &cells);
    }
}

/// Take out the blank beside an accent that is gone if the letters around it stand close: it was made for the
/// width of the accent. At an end of the run it goes too, since the places of two runs show what is between.
fn close(span: &TextSpan, cells: &mut [String], at: usize) {
    let (edges, widths) = (&span.char_x_offsets, &span.char_widths);
    if widths.len() != cells.len() || edges.len() != cells.len() {
        return;
    }
    for blank in [at.checked_sub(1), Some(at + 1)].into_iter().flatten() {
        if cells.get(blank).is_none_or(|cell| cell != " ") {
            continue;
        }
        let shown = |i: &usize| !cells[*i].trim().is_empty();
        let before = (0..blank).rev().take(NEAR).find(shown);
        let after = (blank + 1..cells.len()).take(NEAR).find(shown);
        let made = match (before, after) {
            (Some(before), Some(after)) => {
                edges[after] - edges[before] - widths[before] < span.font_size * BLANK
            }
            (before, after) => before.is_some() || after.is_some(),
        };
        if made {
            cells[blank].clear();
        }
    }
}

/// Give a run these characters, with the edges and widths of those that stay.
fn write(span: &mut TextSpan, cells: &[String]) {
    let (edges, widths) = (&span.char_x_offsets, &span.char_widths);
    if widths.len() == cells.len() && edges.len() == cells.len() {
        // An accent at an end of the run does not count for its width.
        let first = cells.iter().position(|cell| !cell.is_empty());
        let last = cells.iter().rposition(|cell| !cell.is_empty());
        let (mut from, mut to) = (span.bbox.x, span.bbox.right());
        if let Some(first) = first.filter(|first| *first > 0) {
            from = edges[first];
        }
        if let Some(last) = last.filter(|last| last + 1 < cells.len()) {
            to = edges[last] + widths[last];
        }
        if from < to {
            (span.bbox.x, span.bbox.width) = (from, to - from);
        }
    }
    // A mark behind its letter has no width and stands where the letter ends.
    if span.char_x_offsets.len() == cells.len() {
        let widths = span
            .char_widths
            .iter()
            .copied()
            .chain(std::iter::repeat(0.0));
        let each = span.char_x_offsets.iter().zip(widths).zip(cells);
        let edges = each.flat_map(|((edge, width), cell)| {
            (0..cell.chars().count()).map(move |i| if i == 0 { *edge } else { edge + width })
        });
        span.char_x_offsets = edges.collect();
    }
    if span.char_widths.len() == cells.len() {
        let each = span.char_widths.iter().zip(cells);
        let widths = each.flat_map(|(width, cell)| {
            (0..cell.chars().count()).map(move |i| if i == 0 { *width } else { 0.0 })
        });
        span.char_widths = widths.collect();
    }
    span.text = cells.concat();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    /// A glyph of 10 points that is half as wide.
    fn glyph(char: char, x: f32, y: f32) -> TextChar {
        TextChar {
            char,
            origin_x: x,
            origin_y: y,
            font_size: 10.0,
            advance_width: 5.0,
            ..Default::default()
        }
    }

    fn run(text: &str, edges: &[f32], y: f32) -> TextSpan {
        let end = edges.last().map_or(0.0, |x| x + 5.0);
        TextSpan {
            text: text.into(),
            bbox: Rect::new(edges[0], y, end - edges[0], 10.0),
            font_size: 10.0,
            char_x_offsets: edges.to_vec(),
            char_widths: vec![5.0; edges.len()],
            ..Default::default()
        }
    }

    #[test]
    fn an_accent_goes_behind_the_letter_that_has_its_middle() {
        // The accent stands to the right of a slanted letter, and higher over a tall one.
        for (letter, rise) in [('v', 0.0), ('d', 2.4)] {
            let glyphs = [
                glyph('ˆ', 101.0, 50.0 + rise),
                glyph(letter, 100.0, 50.0),
                glyph('=', 110.0, 50.0),
            ];
            let mut runs = [
                run(&format!("{letter}="), &[100.0, 110.0], 50.0),
                run("ˆ", &[101.0], 50.0 + rise),
            ];
            join(&mut runs, &glyphs);
            assert_eq!(runs[0].text, format!("{letter}\u{302}="));
            // The mark ends where its letter ends, or the letter would be cut there.
            assert_eq!(runs[0].char_x_offsets, [100.0, 105.0, 110.0]);
            assert_eq!(runs[0].char_widths, [5.0, 0.0, 5.0]);
            assert_eq!(runs[1].text, "");
        }
    }

    #[test]
    fn an_accent_with_a_place_of_its_own_stays() {
        // "don´t" has it between two letters, and a wide one covers two.
        let typed = [
            glyph('n', 100.0, 50.0),
            glyph('´', 105.0, 50.0),
            glyph('t', 110.0, 50.0),
        ];
        let mut runs = [run("n´t", &[100.0, 105.0, 110.0], 50.0)];
        join(
            &mut runs,
            &[&typed[..], &[glyph('e', 105.5, 50.0)]].concat(),
        );
        assert_eq!(runs[0].text, "n´t");
        let wide = TextChar {
            advance_width: 10.0,
            ..glyph('ˆ', 100.0, 50.0)
        };
        let mut runs = [run("ab", &[100.0, 105.0], 50.0), run("ˆ", &[100.0], 50.0)];
        join(
            &mut runs,
            &[wide, glyph('a', 100.0, 50.0), glyph('b', 105.0, 50.0)],
        );
        assert_eq!((runs[0].text.as_str(), runs[1].text.as_str()), ("ab", "ˆ"));
    }
}
