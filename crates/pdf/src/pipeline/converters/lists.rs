//! Nested lists: how far an item is indented, from where its text starts on the page.
//!
//! The clean-up of a page trims the blanks at the start of each paragraph. Until it is done, a
//! code point that no text has stands for each blank before an item.
use super::{baseline_distance, paragraphs::DOTS};
use crate::layout::TextSpan;
use crate::pipeline::OrderedTextSpan;

const BLANK: char = '\u{FDD0}';
/// Dashes and stars that mark the items of a list inside another one.
const SIGNS: [char; 8] = ['–', '—', '-', '−', '*', '∗', '·', '⋅'];
/// The dot, squares, arrow, tick and diamonds of the fonts Symbol and Wingdings.
const SYMBOLS: [char; 12] = [
    '\u{f0b7}', '\u{f0a7}', '\u{f0d8}', '\u{f0fc}', '\u{f076}', '\u{f06c}', '\u{f06e}', '\u{f06f}',
    '\u{f071}', '\u{f075}', '\u{f0a8}', '\u{f09f}',
];
/// How many spans above and below a marker can hold the next one like it.
const NEAR: usize = 200;

/// The items that are open, from the outermost one.
#[derive(Default)]
pub(super) struct Levels {
    open: Vec<Level>,
    y: f32,
}

struct Level {
    /// Where its marker starts.
    left: f32,
    /// Where the text of its first item starts, and that of its last one.
    x: f32,
    text: f32,
    /// The columns of its marker in Markdown: `- ` has two, `12. ` has four.
    marker: usize,
    /// Whether it has a number or a letter and its line is bold.
    heading: bool,
}

impl Levels {
    /// Opens the item that begins with a span, and gives the indentation of its line.
    pub fn item(&mut self, spans: &[&OrderedTextSpan], at: usize) -> String {
        let span = &spans[at].span;
        let (skip, marker) = marker(&span.text).unwrap_or((0, 2));
        // On slides a sign can be much larger than the text behind it.
        let text = beside(spans, at).filter(|_| skip >= span.text.chars().count());
        let em = text.unwrap_or(span).font_size.max(1.);
        // A list that goes on further up stands in the next column.
        if span.bbox.y > self.y + em {
            self.open.clear();
        }
        self.y = span.bbox.y;
        // "B. Changes" in bold type over "12. The aim was kept" is a heading, not an item with a
        // list inside. A bullet always marks an item.
        let heading = marker > 2 && bold(spans, at);
        self.open.retain(|level| heading || !level.heading);
        let (left, x) = (start(spans, at, 0), start(spans, at, skip));
        self.leave(x, em);
        // The text behind "10." can start further in than the one behind "9.".
        let beside = |level: &Level| level.left > left - 0.3 * em && level.x < x - 0.5 * em;
        while self.open.last().is_some_and(beside) {
            self.open.pop();
        }
        // The items of a list beside this one are further away than those of a list inside.
        if self.open.last().is_some_and(|level| x > level.x + 6. * em) {
            self.open.clear();
        }
        match self.open.last_mut() {
            Some(level) if x <= level.x + 0.5 * em => {
                level.text = x;
                level.marker = marker;
                level.heading = heading;
            }
            _ => self.open.push(Level {
                left,
                x,
                text: x,
                marker,
                heading,
            }),
        }
        let outer = &self.open[..self.open.len() - 1];
        let columns = outer.iter().map(|level| level.marker).sum();
        std::iter::repeat_n(BLANK, columns).collect()
    }

    /// Closes the items whose text starts to the right of a place.
    fn leave(&mut self, x: f32, em: f32) {
        while self.open.last().is_some_and(|level| level.x > x + 0.5 * em) {
            self.open.pop();
        }
    }

    /// A paragraph that is no item closes the items that it does not stand in.
    pub fn paragraph(&mut self, spans: &[&OrderedTextSpan], at: usize) {
        self.leave(start(spans, at, 0), spans[at].span.font_size.max(1.));
    }

    /// Whether a line below an item goes on with it, however large its type is and whatever stands
    /// beside it: it starts where the text of the item starts, right below the last line, in type of
    /// the same size and without a sign or number, also without the middle dot of Japanese. Slides
    /// often have lines 1.5 em apart, and paragraphs are further apart.
    pub fn goes_on(&self, spans: &[&OrderedTextSpan], at: usize) -> bool {
        let span = &spans[at].span;
        let em = span.font_size.max(1.);
        let (Some(level), Some(last)) = (self.open.last(), last(spans, at)) else {
            return false;
        };
        let first = span.text.split_whitespace().next().unwrap_or_default();
        (last.font_size - em).abs() < 0.1 * em
            && marker(first).is_none()
            && !first.starts_with(DOTS)
            && (0.5 * em..1.6 * em).contains(&(last.bbox.y - span.bbox.y))
            && (start(spans, at, 0) - level.text).abs() < 0.5 * em
    }

    /// Whether a line below an item in large type is smaller and starts elsewhere than the text of
    /// the item, as the number of a slide does.
    pub fn apart(&self, spans: &[&OrderedTextSpan], at: usize, body: f32) -> bool {
        let (Some(level), Some(last)) = (self.open.last(), last(spans, at)) else {
            return false;
        };
        last.font_size > 1.2 * body.max(spans[at].span.font_size)
            && (start(spans, at, 0) - level.text).abs() > 0.5 * last.font_size
    }

    /// The characters of a sign that marks an item although it can also be part of a text: a dash, a
    /// star, or the letter o of a typewriter font, which word processors take for a small circle.
    ///
    /// Another line has to begin with the same sign at the same place, or the item stands inside
    /// another one. At the margin one such sign can open a line of dialogue, and where the text of
    /// an open item starts it can be the first one of a wrapped line.
    pub fn sign(&self, spans: &[&OrderedTextSpan], at: usize) -> Option<usize> {
        let span = &spans[at].span;
        if !span.text.starts_with(SIGNS) && span.text.trim_end() != "o" {
            return None;
        }
        let (skip, _) = marker(&span.text)?;
        let em = span.font_size.max(1.);
        let above = above(spans, at).unwrap_or(f32::MAX);
        if above < 0.5 * em || start(spans, at, skip) < span.bbox.x + 0.3 * em {
            return None;
        }
        let inside = || {
            self.open.first().is_some_and(|level| span.bbox.x > level.x)
                && (self.open.iter()).all(|level| (span.bbox.x - level.x).abs() > 0.3 * em)
                && above < 3.5 * em
                && span.bbox.y <= self.y + em
                && !span.text.starts_with('o')
        };
        (repeated(spans, at) || inside()).then_some(skip)
    }

    /// Whether a line below an item is not the rest of it: it starts further out than the text of
    /// the item, as the wrapped lines of a numbered paragraph can do too, but the line above has
    /// ended early.
    pub fn over(&self, spans: &[&OrderedTextSpan], at: usize) -> bool {
        let span = &spans[at].span;
        let em = span.font_size.max(1.);
        let Some(level) = self.open.last() else {
            return false;
        };
        let Some(last) = last(spans, at) else {
            return false;
        };
        let goes_on = last.text.trim_end().ends_with(['-', '\u{ad}'])
            || span.text.trim_start().starts_with(char::is_lowercase);
        if goes_on || start(spans, at, 0) > level.x - 0.5 * em {
            return false;
        }
        early(spans, at)
    }
}

/// Whether a line can be the rest of the line above it also where the two are parted: that line has
/// not ended early and does not end a sentence.
pub(super) fn wraps(spans: &[&OrderedTextSpan], at: usize) -> bool {
    const ENDS: [char; 8] = ['.', '!', '?', ':', '。', '！', '？', '：'];
    let lower = (spans[at].span.text.trim_start()).starts_with(char::is_lowercase);
    let ends = last(spans, at).is_some_and(|last| last.text.trim_end().ends_with(ENDS));
    !early(spans, at) && (lower || !ends)
}

/// Whether the line above a line has ended although the first word of this line fits there. No typist
/// leaves a quarter of a line free.
pub(super) fn early(spans: &[&OrderedTextSpan], at: usize) -> bool {
    let span = &spans[at].span;
    let em = span.font_size.max(1.);
    let Some(last) = last(spans, at) else {
        return false;
    };
    let rtl = crate::text::bidi::looks_rtl(&span.text);
    let end = |line: &TextSpan, spans: &mut dyn Iterator<Item = &&OrderedTextSpan>| {
        spans
            .map(|s| &s.span)
            .take_while(|s| baseline_distance(s, line) < 0.5 * em)
            .filter(|s| !s.text.trim().is_empty())
            .map(|s| {
                if rtl {
                    -s.bbox.x
                } else {
                    s.bbox.x + s.bbox.width
                }
            })
            .fold(f32::MIN, f32::max)
    };
    let above = end(last, &mut spans[..at].iter().rev());
    let word = span.text.split_whitespace().next().unwrap_or_default();
    let word = match word.starts_with(|c: char| c >= '\u{2e80}') {
        true => em,
        false => 0.6 * em * word.chars().count() as f32,
    };
    let right = end(span, &mut spans[at..].iter());
    let free = right - above - word;
    free > em && free > 0.25 * (right - start(spans, at, 0))
}

/// The last span with text before another one.
fn last<'a>(spans: &[&'a OrderedTextSpan], at: usize) -> Option<&'a TextSpan> {
    let last = spans[..at].iter().rfind(|s| !s.span.text.trim().is_empty());
    last.map(|s| &s.span)
}

/// Whether the line that begins with a span is bold from end to end.
pub(super) fn bold(spans: &[&OrderedTextSpan], at: usize) -> bool {
    let line = &spans[at].span;
    let em = line.font_size.max(1.);
    (spans[at..].iter().map(|s| &s.span))
        .take_while(|s| baseline_distance(s, line) < 0.5 * em)
        .all(|s| s.font_weight.is_bold() || s.text.trim().is_empty())
}

/// The distance of a span from the line above it. None if it is the first one.
pub(super) fn above(spans: &[&OrderedTextSpan], at: usize) -> Option<f32> {
    last(spans, at).map(|last| baseline_distance(last, &spans[at].span))
}

/// Whether a line begins with a sign that another line near it begins with at the same place.
fn repeated(spans: &[&OrderedTextSpan], at: usize) -> bool {
    let head = |at: usize| {
        let span = &spans[at].span;
        let sign = span.text.chars().next()?;
        let em = span.font_size.max(1.);
        let apart = match sign {
            '-' | '*' => marker(&span.text).is_some(),
            'o' if span.text.trim_end() == "o" => beside(spans, at).is_some_and(|next| {
                next.font_name != span.font_name && next.bbox.x - span.bbox.x > 1.1 * em
            }),
            _ => false,
        };
        let opens = apart && above(spans, at).is_none_or(|above| above >= 0.5 * em);
        opens.then_some((sign, span.bbox.x, em))
    };
    let Some((sign, x, em)) = head(at) else {
        return false;
    };
    let same = |(other, y, _): (char, f32, f32)| other == sign && (x - y).abs() < 0.3 * em;
    near(spans, at).any(|other| head(other).is_some_and(same))
}

/// The places above and below a marker where another one can stand, the closest first.
fn near(spans: &[&OrderedTextSpan], at: usize) -> impl Iterator<Item = usize> {
    let end = spans.len();
    (1..NEAR)
        .flat_map(move |n| [at.checked_sub(n), Some(at + n).filter(|at| *at < end)])
        .flatten()
}

/// The text beside a span that holds only a marker.
fn beside<'a>(spans: &[&'a OrderedTextSpan], at: usize) -> Option<&'a TextSpan> {
    let span = &spans[at].span;
    let mut after = spans[at + 1..].iter().take(4).map(|s| &s.span);
    after
        .find(|s| !s.text.trim().is_empty())
        .filter(|s| baseline_distance(span, s) < 0.5 * span.font_size.max(1.))
}

/// Whether a span holds only the number of an item, and the text of the item starts beside it.
/// One such line is no list, so another number has to stand above or below it.
pub(super) fn number(spans: &[&OrderedTextSpan], at: usize) -> bool {
    let text_at = |at: usize| {
        let span = &spans[at].span;
        super::is_standalone_ordered_list_marker(&span.text)?;
        let em = span.font_size.max(1.);
        let opens = above(spans, at).is_none_or(|above| above >= 0.5 * em);
        let next = beside(spans, at).filter(|_| opens)?;
        let gap = (next.bbox.x - span.bbox.x - span.bbox.width) / em;
        (0.1..4.).contains(&gap).then_some(next.bbox.x)
    };
    let Some(x) = text_at(at) else {
        return false;
    };
    let close = 0.5 * spans[at].span.font_size.max(1.);
    near(spans, at).any(|other| text_at(other).is_some_and(|y| (x - y).abs() < close))
}

/// Whether a text begins with the sign of an item. Some symbol fonts give theirs a code for private
/// use. Other signs with such a code are pictures, as that of a telephone before a title.
pub(super) fn signed(text: &str) -> bool {
    let mut letters = text.trim_start().chars();
    let (sign, next) = (letters.next(), letters.next());
    super::starts_with_bullet(text)
        || sign.is_some_and(|c| SYMBOLS.contains(&c))
        || sign.is_some_and(|c| SIGNS.contains(&c)) && next.is_none_or(char::is_whitespace)
}

/// Whether a run stands on the line of the run before it, which is the sign of an item.
pub(super) fn behind_sign(spans: &[&OrderedTextSpan], at: usize) -> bool {
    let run = &spans[at].span;
    let before = spans[..at].iter().rev().map(|other| &other.span);
    let mut before = before.take(3).filter(|other| !other.text.trim().is_empty());
    before.next().is_some_and(|sign| {
        signed(&sign.text)
            && sign.text.trim().chars().count() == 1
            && sign.bbox.x < run.bbox.x
            && (sign.bbox.y - run.bbox.y).abs() < 0.5 * sign.font_size.max(run.font_size)
    })
}

/// The characters of the marker at the start of a text, with its blanks, and its columns.
fn marker(text: &str) -> Option<(usize, usize)> {
    let blank = |c: &char| c.is_whitespace();
    let lead = text.chars().take_while(blank).count();
    let rest = &text.trim_start();
    let mut chars = rest.chars();
    let sign = if super::starts_with_bullet(rest)
        || rest.trim_end() == "o"
        || chars.next().is_some_and(|c| SIGNS.contains(&c))
            && chars.next().is_none_or(|c| blank(&c))
    {
        1
    } else if super::is_ordered_list_marker(rest).is_some()
        || super::is_standalone_ordered_list_marker(rest).is_some()
    {
        rest.chars().take_while(|c| !blank(c)).count()
    } else {
        return None;
    };
    let after = rest.chars().skip(sign).take_while(blank).count();
    Some((lead + sign + after, sign + 1))
}

/// Where the text of a line starts behind the first characters of a span. Texts that run from
/// right to left start at the other end.
fn start(spans: &[&OrderedTextSpan], at: usize, skip: usize) -> f32 {
    let span = &spans[at].span;
    let count = span.text.chars().count();
    let next = beside(spans, at).filter(|_| skip >= count);
    if crate::text::bidi::looks_rtl(&next.unwrap_or(span).text) {
        return -(span.bbox.x + span.bbox.width);
    }
    if let Some(next) = next.filter(|next| next.bbox.x > span.bbox.x) {
        return next.bbox.x;
    }
    // The space before a line can be painted as blanks.
    let lead = span.text.chars().take_while(|c| c.is_whitespace()).count();
    let skip = if lead < count { skip.max(lead) } else { skip };
    let skipped = match span.char_widths.len() == count {
        true => span.char_widths[..skip].iter().sum(),
        false => 0.5 * span.font_size * skip as f32,
    };
    span.bbox.x + skipped
}

/// A line without the indentation of an item.
pub(super) fn bare(line: &str) -> &str {
    line.trim_start_matches(|c: char| c == BLANK || c.is_whitespace())
}

/// Writes the indentation. The first line of a paragraph has none, and the others are indented
/// against the outermost item above them.
pub(super) fn indented(text: &str) -> String {
    if !text.contains(BLANK) {
        return text.to_owned();
    }
    let mut outer = None;
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let rest = line.trim_start_matches(BLANK);
        let own = line.chars().count() - rest.chars().count();
        if rest.trim().is_empty() {
            outer = None;
        } else {
            outer = Some(outer.map_or(own, |outer: usize| outer.min(own)));
        }
        let blanks = own - outer.unwrap_or(own);
        lines.push(" ".repeat(blanks) + &rest.replace(BLANK, ""));
    }
    lines.join("\n")
}
