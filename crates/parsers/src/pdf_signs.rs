//! Signs that the Markdown conversion leaves out.
//!
//! It takes a run of one or two signs without a letter or digit for an
//! ornament and skips it. Where a sign has a font of its own, "8.45 ± 0.05"
//! becomes "8.45 0.05" and "SVA ≥ 40 mm" becomes "SVA 40 mm". Put such signs
//! back between the words they stand between on the page.
use super::pdf_evidence::right_to_left;
use doctwill_core::letters::Letter;
use doctwill_pdf::extractors::forms::{EMPTY, TICKED};
use doctwill_pdf::layout::TextSpan;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Larger pages keep their text as it is.
const MAX_SPANS: usize = 20_000;
const MAX_TEXT: usize = 1 << 18;
/// Bytes to search on one page.
const MAX_WORK: usize = 1 << 26;
/// Letters and digits that identify a place.
const CONTEXT: usize = 6;

struct Sign {
    c: char,
    /// Drawn apart from all words.
    alone: bool,
    /// Follows white space.
    space: bool,
    /// Closer to the word before it than to the one after it.
    left: bool,
    /// Far from both: a dash in a cell of its own is no minus sign.
    apart: bool,
}

/// The signs between two neighbouring letters or digits of a line.
#[derive(Default)]
struct Gap {
    signs: Vec<Sign>,
    /// The letter after the signs follows white space.
    space: bool,
}

impl Gap {
    fn same(&self, other: &Self) -> bool {
        let signs = self.signs.iter().map(|sign| sign.c);
        signs.eq(other.signs.iter().map(|sign| sign.c))
    }
}

/// The letters and digits of a page line by line, and what stands between.
#[derive(Default)]
struct Page {
    letters: String,
    /// By the place in the letters that follows the gap.
    gaps: HashMap<usize, Gap>,
    /// Where a wide space divides a line.
    cuts: Vec<usize>,
}

fn right(span: &TextSpan) -> f32 {
    span.bbox.x + span.bbox.width
}

/// A run that the conversion skips.
fn alone(span: &TextSpan) -> bool {
    let text = span.text.trim();
    text.chars().count() <= 2 && !text.chars().any(char::is_letter_or_digit)
}

/// List markers have a form of their own in Markdown.
pub(super) fn marker(c: char) -> bool {
    matches!(
        c,
        '►' | '•'
            | '▪'
            | '▸'
            | '‣'
            | '◦'
            | '●'
            | '■'
            | '◆'
            | '○'
            | '□'
            | '❍'
            | '❖'
            | '➢'
            | '➤'
    )
}

/// Scripts that part their words with spaces.
pub(super) fn spaced(c: char) -> bool {
    !matches!(
        c,
        '\u{e00}'..='\u{eff}'
            | '\u{1000}'..='\u{109f}'
            | '\u{1780}'..='\u{17ff}'
            | '\u{2e80}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{ff00}'..='\u{ffef}'
            | '\u{20000}'..='\u{3ffff}'
    )
}

fn dash(c: char) -> bool {
    matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}')
}

/// Private and invisible characters tell a reader nothing. The conversion keeps the boxes to tick.
pub(super) fn readable(c: char) -> bool {
    !c.is_control()
        && !matches!(c, TICKED | EMPTY)
        && !matches!(
            c,
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}' | '\u{fffd}'
        )
        && !matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{300}'..='\u{36f}' | '*' | '_' | '|' | '#' | '`')
}

/// Whether the library has put both runs in order as one stretch of a line of
/// right-to-left text.
fn ordered(a: &TextSpan, b: &TextSpan) -> bool {
    let stretch = |s: &TextSpan| s.rtl_place.map(|place| place.0);
    stretch(a).is_some() && stretch(a) == stretch(b)
}

/// How far a run stands from the one before it.
fn distance(last: &TextSpan, span: &TextSpan) -> f32 {
    let behind = span.bbox.x - right(last);
    match ordered(last, span) {
        true => behind.max(last.bbox.x - right(span)),
        false => behind,
    }
}

/// Lines from left to right, right-to-left text in the order in which it is
/// read. Raised and lowered runs stay with the line whose words they follow.
pub(super) fn lines(spans: &[TextSpan]) -> Vec<Vec<&TextSpan>> {
    let mut items: Vec<_> = spans
        .iter()
        .filter(|s| s.artifact_type.is_none() && !s.text.trim().is_empty())
        .filter(|s| s.rotation_degrees.abs() < 1. && s.bbox.x.is_finite() && s.bbox.y.is_finite())
        .collect();
    items.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
    let mut rows: Vec<Vec<&TextSpan>> = Vec::new();
    for item in items {
        match rows.last_mut() {
            Some(row) if row[0].bbox.y - item.bbox.y < row[0].font_size * 0.2 => row.push(item),
            _ => rows.push(vec![item]),
        }
    }
    // A row of smaller type just above or below a line is part of it.
    let size = |row: &[&TextSpan]| row.iter().map(|s| s.font_size).fold(0., f32::max);
    let rise = |row: &[&TextSpan], host: Option<&Vec<&TextSpan>>| {
        let host = host?;
        let (em, rise) = (size(host), row[0].bbox.y - host[0].bbox.y);
        let fits = size(row) < em * 0.85 && rise > em * -0.35 && rise < em * 0.65;
        fits.then_some(rise.abs())
    };
    let mut lines: Vec<Vec<&TextSpan>> = Vec::new();
    let mut rows = rows.into_iter().peekable();
    while let Some(row) = rows.next() {
        let above = rise(&row, lines.last());
        let below = rise(&row, rows.peek());
        let host = match (above, below) {
            (Some(above), below) if below.is_none_or(|below| above <= below) => lines.last_mut(),
            (_, Some(_)) => rows.peek_mut(),
            _ => None,
        };
        match host {
            Some(host) => host.extend(&row),
            None => lines.push(row),
        }
    }
    for line in &mut lines {
        line.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        for stretch in line.chunk_by_mut(|a, b| ordered(a, b)) {
            stretch.sort_by_key(|span| span.rtl_place);
        }
    }
    lines
}

impl Page {
    fn of(spans: &[TextSpan]) -> Self {
        let mut page = Self::default();
        for line in lines(spans) {
            page.line(&line);
            page.letters.push('\n');
        }
        page
    }

    fn line(&mut self, line: &[&TextSpan]) {
        let mut gap = Gap::default();
        let mut space = false;
        let mut end: Option<f32> = None;
        for (i, span) in line.iter().enumerate() {
            let em = span.font_size;
            let (last, next) = (i.checked_sub(1).map(|i| line[i]), line.get(i + 1));
            let wide = match last.filter(|last| ordered(last, span)) {
                Some(last) => distance(last, span),
                None => end.map_or(f32::MAX, |end| span.bbox.x - end),
            };
            let far = next.map_or(f32::MAX, |next| distance(span, next));
            // An accent or a second copy lies on top of its neighbours.
            let clear = wide > em * -0.15 && far > em * -0.15;
            let alone = alone(span);
            if alone && !clear {
                continue;
            }
            space |= last.is_some() && wide > em * 0.13;
            // White space can be part of the words.
            let blank = |known: bool| if known { em * 0.25 } else { 0. };
            let wide = wide + blank(last.is_some_and(|s| s.text.ends_with(char::is_whitespace)));
            let far = far + blank(next.is_some_and(|s| s.text.starts_with(char::is_whitespace)));
            let digit =
                next.is_some_and(|s| s.text.trim().starts_with(|c: char| c.is_ascii_digit()));
            let money = digit && span.text.trim().starts_with(['$', '€', '£', '¥']);
            let left = last.is_some() && wide <= far && !money;
            let apart = wide > em && far > em;
            if last.is_some() && wide > em * 2. && self.letters.ends_with(char::is_letter_or_digit)
            {
                self.cuts.push(self.letters.len());
            }
            let first = span.text.find(char::is_letter_or_digit);
            for (at, c) in span.text.char_indices() {
                if c.is_whitespace() {
                    space = true;
                } else if c.is_letter_or_digit() {
                    gap.space = space;
                    if !gap.signs.is_empty() {
                        self.gaps
                            .insert(self.letters.len(), std::mem::take(&mut gap));
                    }
                    self.letters.push(c);
                    space = false;
                } else {
                    let left = if alone {
                        left
                    } else {
                        first.is_some_and(|first| at > first)
                    };
                    gap.signs.push(Sign {
                        c,
                        alone,
                        space,
                        left,
                        apart,
                    });
                    space = false;
                }
            }
            end = Some(end.map_or(right(span), |end| end.max(right(span))));
        }
        if !gap.signs.is_empty() {
            self.gaps.insert(self.letters.len(), gap);
        }
    }
}

/// Where the links of a text name their targets. A reader does not see these
/// letters, and the page does not show them there.
fn targets(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("](") {
        let start = from + at + 1;
        let end = text[start..]
            .find([')', '\n'])
            .map_or(text.len(), |end| start + end + 1);
        found.push(start..end);
        from = end;
    }
    found
}

/// The letters and digits of a text and where each of them is.
pub(super) struct Text {
    pub(super) letters: String,
    /// By the byte in the letters.
    pub(super) places: Vec<usize>,
}

impl Text {
    pub(super) fn of(text: &str) -> Self {
        let mut found = Self {
            letters: String::with_capacity(text.len()),
            places: Vec::with_capacity(text.len()),
        };
        let hidden = targets(text);
        let mut hidden = hidden.iter().peekable();
        for (at, c) in text.char_indices().filter(|(_, c)| c.is_letter_or_digit()) {
            while hidden.next_if(|range| range.end <= at).is_some() {}
            if hidden.peek().is_some_and(|range| range.contains(&at)) {
                continue;
            }
            found.letters.push(c);
            found.places.resize(found.letters.len(), at);
        }
        found
    }

    /// What stands before the letter at this place, up to the one before it.
    pub(super) fn gap(&self, text: &str, place: usize) -> Range<usize> {
        let before = place.checked_sub(1).map(|last| self.places[last]);
        let start = before.map_or(0, |at| {
            at + text[at..].chars().next().map_or(0, char::len_utf8)
        });
        start..self.places.get(place).copied().unwrap_or(text.len())
    }
}

/// Whether a character of the text is this sign of the page. The hyphen that a
/// font calls a soft one shows as a hyphen on the page.
fn stands_for(c: char, sign: char) -> bool {
    c == sign || c == '\u{ad}' && dash(sign)
}

fn leading(text: &str, signs: &[char]) -> usize {
    text.len() - text.trim_start_matches(signs).len()
}

/// The text after a word with the signs that follow the word on the page, and
/// the rest after them. None if other signs stand there or none is missing.
fn after<'a>(text: &'a str, signs: &[Sign]) -> Option<(String, &'a str)> {
    // Emphasis ends with the word.
    let (mut new, mut rest) = (String::new(), text);
    let end = leading(rest, &['*', '_']);
    new.push_str(&rest[..end]);
    rest = &rest[end..];
    let mut changed = false;
    for sign in signs {
        let at = leading(rest, &[' ']);
        let next = rest[at..].chars().next();
        if let Some(c) = next.filter(|c| stands_for(*c, sign.c)) {
            let end = at + c.len_utf8();
            new.push_str(&rest[..end]);
            rest = &rest[end..];
        } else if !sign.alone {
            return None;
        } else {
            if marker(sign.c) && rest[at..].starts_with("- ") {
                rest = &rest[at + 1..];
            }
            if sign.space {
                new.push(' ');
            }
            new.push(sign.c);
            changed = true;
        }
    }
    changed.then_some((new, rest))
}

/// Whether a line has only the star of a list so far. It stands for the sign of the item, as a dash does
/// where no amount follows.
fn starred(text: &str) -> bool {
    text.rsplit('\n').next().map(str::trim) == Some("*")
}

/// The text before a word with the signs that the word follows on the page,
/// and the rest before them.
fn before<'a>(text: &'a str, gap: &Gap, signs: &[Sign]) -> Option<(&'a str, String)> {
    let start = text.trim_end_matches(['*', '_']);
    let mut new = text[start.len()..].to_owned();
    let mut rest = start;
    let mut space = gap.space;
    let mut changed = false;
    for sign in signs.iter().rev() {
        let end = rest.trim_end_matches(' ');
        let last = end.chars().next_back();
        if let Some(c) = last.filter(|c| stands_for(*c, sign.c)) {
            let at = end.len() - c.len_utf8();
            new.insert_str(0, &rest[at..]);
            rest = &rest[..at];
        } else if !sign.alone || marker(sign.c) || end.ends_with(dash) || starred(end) {
            return None;
        } else {
            if space {
                new.insert(0, ' ');
            }
            new.insert(0, sign.c);
            changed = true;
        }
        space = sign.space;
    }
    changed.then_some((rest, new))
}

struct Restorer<'a> {
    text: &'a str,
    found: Text,
    page: Page,
    edits: Vec<(Range<usize>, String)>,
    /// Sides of the gaps in the text that are complete.
    done: HashSet<(usize, bool)>,
    work: usize,
}

impl Restorer<'_> {
    /// Places in the text whose letters around them are those around this place
    /// of the page. None if the same letters surround different signs there, or
    /// if the text has them more often.
    fn places(&mut self, at: usize, around: Range<usize>) -> Option<Vec<usize>> {
        let letters = &self.page.letters;
        let (needle, before) = (&letters[around.clone()], at - around.start);
        self.work += letters.len() + self.found.letters.len();
        let gap = &self.page.gaps[&at];
        let mut count = 0;
        for (start, _) in letters.match_indices(needle) {
            let other = self.page.gaps.get(&(start + before))?;
            if !other.same(gap) {
                return None;
            }
            count += 1;
        }
        let found = self.found.letters.match_indices(needle);
        let found: Vec<_> = found.map(|(start, _)| start + before).collect();
        (found.len() <= count).then_some(found)
    }

    /// Widen the context until it is clear. Empty if the text has no such place.
    fn search(&mut self, at: usize, line: Range<usize>, least: usize) -> Vec<usize> {
        let letters = &self.page.letters;
        let left = letters[line.start..at].char_indices().rev();
        let left = left.map(|(i, _)| line.start + i);
        let right = letters[at..line.end].char_indices().skip(1);
        let right = right.map(|(i, _)| at + i).chain([line.end]);
        let widths = [4, 8, 16, 40];
        let left: Vec<_> = left.take(widths[3]).collect();
        let right: Vec<_> = right.take(widths[3]).collect();
        let mut size = 0;
        for width in widths {
            let (before, after) = (left.len().min(width), right.len().min(width));
            let after = if at == line.end { 0 } else { after };
            if before + after < least || before + after == size || self.work > MAX_WORK {
                continue;
            }
            size = before + after;
            let start = if before > 0 { left[before - 1] } else { at };
            let end = if after > 0 { right[after - 1] } else { at };
            if let Some(found) = self.places(at, start..end) {
                return found;
            }
        }
        Vec::new()
    }

    fn restore(&mut self, at: usize) {
        let letters = &self.page.letters;
        let start = letters[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = at + letters[at..].find('\n').unwrap_or(letters.len() - at);
        let cut = self.page.cuts.partition_point(|cut| *cut <= at);
        let last = cut.checked_sub(1).map_or(0, |i| self.page.cuts[i]);
        let next = self.page.cuts.get(cut).copied().unwrap_or(usize::MAX);
        let part = start.max(if last == at { 0 } else { last })..end.min(next);
        if at > start && at < end {
            for line in [part.clone(), start..end] {
                let places = self.search(at, line, CONTEXT);
                if !places.is_empty() {
                    places.into_iter().for_each(|place| self.between(at, place));
                    return;
                }
            }
        }
        // The text can continue elsewhere than the line does.
        let signs = &self.page.gaps[&at].signs;
        let (left, count) = (
            signs.iter().take_while(|sign| sign.left).count(),
            signs.len(),
        );
        let least = CONTEXT + 2;
        if left > 0 && at > start {
            for place in self.search(at, part.start..at, least) {
                self.one_side(at, place, true);
            }
        }
        if left < count && at < end {
            for place in self.search(at, at..part.end, least) {
                self.one_side(at, place, false);
            }
        }
    }

    fn between(&mut self, at: usize, place: usize) {
        let range = self.found.gap(self.text, place);
        let text = &self.text[range.clone()];
        // Signs do not go into a link.
        if text.contains("](") {
            return;
        }
        if text.contains(['\n', '|']) {
            self.one_side(at, place, true);
            self.one_side(at, place, false);
            return;
        }
        let gap = &self.page.gaps[&at];
        let Some((mut new, rest)) = after(text, &gap.signs) else {
            return;
        };
        let opening = rest.trim_start_matches(' ');
        if !opening.trim_matches(['*', '_']).is_empty()
            || self.done.contains(&(place, true))
            || self.done.contains(&(place, false))
        {
            return;
        }
        self.done.extend([(place, true), (place, false)]);
        if gap.space {
            new.push(' ');
        }
        new.push_str(opening);
        self.edits.push((range, new));
    }

    fn one_side(&mut self, at: usize, place: usize, left: bool) {
        let range = self.found.gap(self.text, place);
        let text = &self.text[range.clone()];
        // One side does not show where a word of the text goes on: "2/3" on
        // the page tells nothing about "2025" in the text.
        let letters = &self.found.letters;
        let last = letters[..place].chars().next_back();
        let next = letters[place..].chars().next();
        let word = range.is_empty() && last.zip(next).is_some_and(|(a, b)| spaced(a) && spaced(b));
        if word || text.contains("](") {
            return;
        }
        let gap = &self.page.gaps[&at];
        let split = gap.signs.iter().take_while(|sign| sign.left).count();
        let signs = if left {
            &gap.signs[..split]
        } else {
            &gap.signs[split..]
        };
        // RTL layout can put the percent glyph to the left of its digits
        // even when the logical text already has the sign on the right.
        if !left
            && let [sign] = signs
            && matches!(sign.c, '%' | '٪' | '％' | '‰')
        {
            let number = &self.text[range.end..];
            let numeric = |c: char| c.is_numeric() || matches!(c, '.' | ',' | '٫' | '٬');
            if number.starts_with(char::is_numeric)
                && number
                    .trim_start_matches(numeric)
                    .trim_start_matches(' ')
                    .starts_with(sign.c)
            {
                return;
            }
        }
        let there = |sign: &Sign| text.contains(|c| stands_for(c, sign.c));
        let own = |sign: &Sign| there(sign) || !left && sign.apart && dash(sign.c);
        if signs.iter().any(|sign| sign.alone && own(sign)) {
            return;
        }
        if left {
            let text = &text[..text.find(['\n', '|']).unwrap_or(text.len())];
            if let Some((mut new, rest)) = after(text, signs)
                && self.done.insert((place, left))
            {
                if !rest.is_empty() && !rest.starts_with(' ') {
                    new.push(' ');
                }
                let end = range.start + text.len() - rest.len();
                self.edits.push((range.start..end, new));
            }
        } else {
            let from = text.rfind(['\n', '|']).map_or(0, |i| i + 1);
            if let Some((rest, mut new)) = before(&text[from..], gap, signs)
                && self.done.insert((place, left))
            {
                if !rest.is_empty() && !rest.ends_with(' ') {
                    new.insert(0, ' ');
                }
                let start = range.start + from + rest.len();
                self.edits.push((start..range.end, new));
            }
        }
    }
}

/// The text of a page with the signs that it lacks. None if it has them all.
pub fn restore(spans: &[TextSpan], text: &str) -> Option<String> {
    if spans.len() > MAX_SPANS || text.len() > MAX_TEXT || !spans.iter().any(alone) {
        return None;
    }
    let page = Page::of(spans);
    let mut places: Vec<_> = page
        .gaps
        .iter()
        .filter(|(at, gap)| {
            // The lines are read from left to right here. In a word that is
            // read from the right, a sign would come to stand at its other end.
            let sides = page.letters[..**at].chars().next_back().into_iter();
            if sides
                .chain(page.letters[**at..].chars().next())
                .any(right_to_left)
            {
                return false;
            }
            let mut alone = gap.signs.iter().filter(|sign| sign.alone);
            // Many signs in a row lead the eye to the next column.
            alone.clone().count() < 4
                && alone.clone().next().is_some()
                && alone.all(|sign| readable(sign.c))
        })
        .map(|(at, _)| *at)
        .collect();
    places.sort_unstable();
    let mut restorer = Restorer {
        text,
        found: Text::of(text),
        page,
        edits: Vec::new(),
        done: HashSet::new(),
        work: 0,
    };
    for place in places {
        restorer.restore(place);
    }
    let mut edits = restorer.edits;
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let (mut new, mut last) = (String::with_capacity(text.len() + edits.len() * 4), 0);
    for (range, part) in &edits {
        if range.start >= last {
            new.push_str(&text[last..range.start]);
            new.push_str(part);
            last = range.end;
        }
    }
    new.push_str(&text[last..]);
    (last > 0).then_some(new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_pdf::geometry::Rect;

    /// Runs of 10 pt type in which every character is 5 pt wide.
    fn page(runs: &[(f32, f32, &str)]) -> Vec<TextSpan> {
        let span = |&(x, y, text): &(f32, f32, &str)| TextSpan {
            text: text.into(),
            bbox: Rect::new(x, y, text.chars().count() as f32 * 5., 10.),
            font_size: 10.,
            ..TextSpan::default()
        };
        runs.iter().map(span).collect()
    }

    #[test]
    fn a_printed_percent_before_rtl_digits_is_already_in_the_text_after_them() {
        let spans = page(&[(40., 700., "%"), (45., 700., "72"), (55., 700., "الحساب")]);
        // The next line starts with the same word that ends this line in x order.
        assert_eq!(restore(&spans, "الحساب 72%\nالحساب"), None);
        let missing = "الحساب 72\nالحساب";
        assert!(restore(&spans, missing).is_some_and(|s| s.contains('%')));
    }

    #[test]
    fn signs_return_to_the_sides_of_a_table_row() {
        let spans = page(&[
            (50., 700., "Deposits held"),
            (150., 700., "$"),
            (170., 700., "1250418"),
            (230., 700., "—"),
            (260., 700., "97310264"),
        ]);
        // The dash of an empty cell does not turn the next number negative.
        let text = "Deposits held\n1250418\n97310264";
        let restored = restore(&spans, text).unwrap();
        assert_eq!(restored, "Deposits held\n$ 1250418 —\n97310264");
        assert_eq!(restore(&spans, &restored), None);
        let row = "| Deposits held | $ | 1250418 | — | 97310264 |";
        assert_eq!(restore(&spans, row), None);
    }

    #[test]
    fn the_star_of_a_list_stands_for_the_sign_of_its_item() {
        let spans = page(&[(50., 700., "❏"), (70., 700., "$10.00 for the school")]);
        assert_eq!(restore(&spans, "Bring:\n\n* $10.00 for the school"), None);
        assert_eq!(restore(&spans, "- $10.00 for the school"), None);
    }

    #[test]
    fn raised_words_belong_to_their_line() {
        let spans = page(&[
            (50., 700., "cells per ml 10"),
            (126., 700., "±"),
            (132., 700., "2 at the start"),
            (50., 688., "of every test"),
        ]);
        let mut raised = page(&[(202., 704., "a"), (207., 704., ",")]);
        raised.iter_mut().for_each(|span| span.font_size = 6.);
        let spans = [spans, raised].concat();
        let text = "cells per ml 10 2 at the starta\nof every test";
        let restored = "cells per ml 10±2 at the starta,\nof every test";
        assert_eq!(restore(&spans, text).as_deref(), Some(restored));
    }

    #[test]
    fn signs_known_on_one_side_stay_out_of_words() {
        // The text moved "2 3 of gross income" away; its "2025" stays a year.
        let spans = page(&[
            (50., 700., "more than 150000 and less than 2"),
            (210., 700., "/"),
            (215., 700., "3 of gross income"),
        ]);
        let text = "more than 150000 and less than 2025 and 2026\n\n2 3 of gross income";
        assert_eq!(restore(&spans, text), None);
    }

    #[test]
    fn scripts_without_spaces_keep_their_signs() {
        // Each of these characters is a word, so the place after them is clear.
        let spans = page(&[(50., 700., "甲乙丙丁戊己庚辛"), (90., 700., "，")]);
        let restored = restore(&spans, "甲乙丙丁戊己庚辛壬癸");
        assert_eq!(restored.as_deref(), Some("甲乙丙丁戊己庚辛，壬癸"));
    }

    #[test]
    fn signs_stay_out_of_links() {
        let spans = page(&[
            (50., 700., "results 10"),
            (102., 700., "±"),
            (109., 700., "2 units"),
        ]);
        let text = "[See the table](https://example.org/results102units)";
        assert_eq!(restore(&spans, text), None);
    }

    #[test]
    fn unclear_places_stay_as_they_are() {
        // The same words with two signs, and words that the text has more often.
        let spans = page(&[
            (50., 700., "between 10"),
            (102., 700., "±"),
            (109., 700., "20 units"),
            (50., 688., "between 10"),
            (102., 688., "–"),
            (109., 688., "20 units"),
            (50., 676., "result 30"),
            (97., 676., "<"),
            (104., 676., "40 units"),
        ]);
        let text =
            "between 10 20 units\nbetween 10 20 units\nresult 30 40 units\nresult 30 40 units";
        assert_eq!(restore(&spans, text), None);
    }
}
