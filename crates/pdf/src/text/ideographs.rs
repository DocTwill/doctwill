//! Blanks between Chinese and Japanese characters.
//!
//! The words of these scripts stand side by side without a blank. A gap between
//! two characters is mostly mere room: a line is set wider, a heading of three
//! characters fills its column, a sign leaves half of its place empty. It is a
//! blank where it stands out among the gaps beside it, as between two names.

use crate::layout::TextSpan;

/// The narrowest gap that can be a blank, in sizes of the letters. Narrower ones
/// are found inside words as well.
const BLANK: f32 = 0.3;
/// The same beside a sign, whose own place can be half empty.
const BESIDE_SIGN: f32 = 0.9;
/// Characters that stand evenly are one word that is set wider, up to here.
const EVENLY: f32 = 3.0;
/// How much of a gap one beside it must have to be as wide.
const ALIKE: f32 = 2.0 / 3.0;
/// What a full line can leave free beyond the room of the letter that comes next.
const SPARE: f32 = 0.5;
/// Blanks and marks of Markdown that may stand between a letter and the end of its text. A file
/// can write millions of them, and the text of a line is asked again for each run behind it.
const LOOK: usize = 64;

/// Characters and signs of Chinese and Japanese text.
pub(crate) fn ideographic(c: char) -> bool {
    matches!(
        c,
        '\u{2e80}'..='\u{2fdf}' // radicals
            | '\u{3001}'..='\u{312f}' // signs, Hiragana, Katakana, Bopomofo
            | '\u{3190}'..='\u{31ff}' // strokes, extensions of the above
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{fe30}'..='\u{fe4f}' // vertical forms
            | '\u{ff01}'..='\u{ff9f}' // full-width and half-width forms
            | '\u{20000}'..='\u{3134f}'
    )
}

fn sign(c: char) -> bool {
    matches!(
        c,
        '\u{3001}'..='\u{3004}'
            | '\u{3008}'..='\u{3020}'
            | '\u{30fb}'
            | '\u{fe30}'..='\u{fe4f}'
            | '\u{ff01}'..='\u{ff0f}'
            | '\u{ff1a}'..='\u{ff20}'
            | '\u{ff3b}'..='\u{ff40}'
            | '\u{ff5b}'..='\u{ff65}'
    )
}

fn opens(c: char) -> bool {
    "「『（〔［｛〈《【〖｢｟".contains(c)
}

fn closes(c: char) -> bool {
    "」』）〕］｝〉》】〗｣｠、。，．；：！？､｡".contains(c)
}

/// Whether the page shows a blank between two such characters that stand `gap`
/// sizes apart. `beside` are the gaps before and behind that tell how the letters
/// around them are set.
pub(crate) fn blank(a: char, b: char, gap: f32, beside: [Option<f32>; 2]) -> bool {
    let digit = |c: char| matches!(c, '０'..='９');
    if digit(a) && digit(b) {
        // Two numbers side by side are no word.
        return gap >= BLANK;
    }
    let evenly = beside.into_iter().flatten().all(|g| g >= ALIKE * gap);
    let least = if evenly || opens(a) || closes(b) {
        EVENLY
    } else if sign(a) || sign(b) {
        BESIDE_SIGN
    } else {
        BLANK
    };
    gap >= least
}

fn level(s: &TextSpan) -> bool {
    s.wmode == 0 && s.rotation_degrees == 0. && !s.mirrored
}

/// The gap from the end of `a` to the start of `b`, in sizes of the letters.
fn gap(a: &TextSpan, b: &TextSpan) -> f32 {
    (b.bbox.x - a.bbox.right()) / a.font_size.max(b.font_size).max(1.)
}

/// The gap between two characters if it tells how the letters around are set. One
/// beside a sign does not.
pub(crate) fn tells(a: char, b: char, gap: f32) -> Option<f32> {
    let letter = |c| ideographic(c) && !sign(c);
    (letter(a) && letter(b)).then_some(gap)
}

/// The room behind a character that is `width` wide, in sizes of the letters.
fn room(c: char, width: Option<&f32>, size: f32) -> f32 {
    let own = if matches!(c, '\u{ff61}'..='\u{ff9f}') {
        0.5
    } else {
        1.
    };
    width.map_or(0., |w| (w / size.abs().max(1e-3) - own).max(0.))
}

/// The last character of a text and the gap before it that tells, if any.
pub(crate) fn end_of(text: &str, widths: &[f32], size: f32) -> Option<(char, Option<f32>)> {
    let mut chars = text.chars().rev();
    let last = chars.next().filter(|&c| ideographic(c))?;
    let before = chars.next().and_then(|c| {
        let width = widths.len().checked_sub(2).and_then(|at| widths.get(at));
        tells(c, last, room(c, width, size))
    });
    Some((last, before))
}

/// The first character of a text and the gap behind it that tells, if any.
fn start_of(text: &str, widths: &[f32], size: f32) -> Option<(char, Option<f32>)> {
    let mut chars = text.chars();
    let first = chars.next().filter(|&c| ideographic(c))?;
    let behind = (chars.next()).and_then(|c| tells(first, c, room(first, widths.first(), size)));
    Some((first, behind))
}

fn end(span: &TextSpan) -> Option<(char, Option<f32>)> {
    end_of(&span.text, &span.char_widths, span.font_size)
}

fn start(span: &TextSpan) -> Option<(char, Option<f32>)> {
    start_of(&span.text, &span.char_widths, span.font_size)
}

/// The small kana above the lines of a page that tell how a word is read. They
/// can be wider than the word, which then has room at both sides.
struct Ruby<'a> {
    from_bottom: Vec<&'a TextSpan>,
    /// How many runs may still be looked at, whatever the page holds.
    looks: usize,
}

impl<'a> Ruby<'a> {
    fn of(spans: &'a [TextSpan]) -> Self {
        let kana = |c: char| matches!(c, '\u{3041}'..='\u{30ff}');
        let mut from_bottom: Vec<_> = (spans.iter())
            .filter(|s| level(s) && !s.text.is_empty() && s.text.chars().all(kana))
            .collect();
        from_bottom.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y));
        let looks = 1_000_000;
        Self { from_bottom, looks }
    }

    /// Whether such letters stand right above the gap between two runs.
    fn fills(&mut self, a: &TextSpan, b: &TextSpan) -> bool {
        let size = a.font_size.max(b.font_size);
        let from = |y: f32| self.from_bottom.partition_point(|s| s.bbox.y < y);
        let near = from(a.bbox.y + 0.6 * size)..from(a.bbox.y + 1.4 * size);
        let near = &self.from_bottom[near.start.min(near.end)..near.end];
        let near = &near[..near.len().min(self.looks)];
        self.looks -= near.len();
        let middle = (a.bbox.right() + b.bbox.x) / 2.;
        near.iter().any(|s| {
            let covers = s.bbox.x <= middle && middle <= s.bbox.right();
            covers && s.font_size <= 0.7 * size
        })
    }
}

/// Whether a blank stands before each run, for the runs that meet the one before
/// them on their line with two such characters. The runs of a line follow each
/// other from the left. Nothing for a page without them.
pub(crate) fn blanks_before(spans: &[TextSpan]) -> Vec<Option<bool>> {
    if !spans.iter().any(|s| s.text.starts_with(ideographic)) {
        return Vec::new();
    }
    let meet = |pair: &[TextSpan]| {
        let (a, b) = (&pair[0], &pair[1]);
        let (left, right) = (end(a)?, start(b)?);
        let line = level(a) && level(b) && (a.bbox.y - b.bbox.y).abs() < 1.;
        let gap = gap(a, b);
        // A character that is drawn twice stands beside none.
        (line && gap > -0.5).then_some((left, right, gap))
    };
    let pairs: Vec<_> = spans.windows(2).map(meet).collect();
    let around = |at: usize| {
        let ((a, _), (b, _), gap) = pairs.get(at).copied().flatten()?;
        tells(a, b, gap)
    };
    let one = |s: &TextSpan| s.text.chars().nth(1).is_none();
    let mut ruby = None;
    let mut out = vec![None; spans.len()];
    for (at, pair) in pairs.iter().enumerate() {
        let Some(((left, before), (right, behind), gap)) = *pair else {
            continue;
        };
        let (a, b) = (&spans[at], &spans[at + 1]);
        // The gaps beside a run of one character are those to the other runs.
        let before = if one(a) {
            at.checked_sub(1).and_then(around)
        } else {
            before
        };
        let behind = if one(b) { around(at + 1) } else { behind };
        out[at + 1] = Some(
            blank(left, right, gap, [before, behind])
                && !(ruby.get_or_insert_with(|| Ruby::of(spans))).fills(a, b),
        );
    }
    out
}

/// Whether the text of `a` goes on in `b`, the next run of its line, without a
/// blank. Only for level runs that meet with two such characters.
pub fn runs_on(a: &TextSpan, b: &TextSpan) -> Option<bool> {
    let ((left, before), (right, behind)) = (end(a)?, start(b)?);
    (level(a) && level(b)).then(|| {
        let gap = gap(a, b);
        let blank = match b.blank_before {
            // The whole line told. A part of a run touches the one before it.
            Some(blank) => blank && gap >= BLANK || gap >= EVENLY,
            None => blank(left, right, gap, [before, behind]),
        };
        // What ends before the other begins was not written behind it.
        !blank && b.bbox.right() > a.bbox.x
    })
}

/// Whether the text of `a` goes on in `b` on a line below it, in a cell whose
/// lines reach up to `edge`.
pub(crate) fn runs_on_below(a: &TextSpan, b: &TextSpan, edge: f32) -> bool {
    line_runs_on(&a.text, &b.text)
        && !b.text.starts_with(char::is_whitespace)
        && (b.bbox.y < a.bbox.y && b.bbox.x < a.bbox.right())
        && !had_room(&b.text, (edge - a.bbox.right()) / a.font_size.max(1.))
}

/// Whether a line that ends `room` sizes before the edge had room for the first
/// letter of the next one, so that the text was parted there on purpose.
pub fn had_room(next: &str, room: f32) -> bool {
    room >= needed(next)
}

/// The room in which the first letter of a text would have stood on the line above,
/// in sizes of the letters. No line begins with a closing sign or ends with an
/// opening one: those stay with their letter.
pub(crate) fn needed(text: &str) -> f32 {
    let mut before = 0;
    let mut chars = text.chars().filter(ink).skip_while(|&c| {
        before += usize::from(opens(c));
        opens(c)
    });
    chars.next();
    let behind = chars.take_while(|&c| closes(c)).count();
    (before + 1 + behind) as f32 + SPARE
}

/// Whether a text that ends a line goes on in the next one without a blank. The
/// page does not show a blank there that the file writes.
pub fn line_runs_on(line: &str, next: &str) -> bool {
    ends(line) && first(next.chars()).is_some_and(ideographic) && !begins(line, next)
}

/// Whether a text of its own begins with a line, by what stands in it: the next item of a list or
/// a number below another one.
pub fn begins(line: &str, next: &str) -> bool {
    numbered(line, next) || values(line, next)
}

/// Whether a line is nothing but a number, and the next one begins with one: two values stand
/// below each other then.
fn values(line: &str, next: &str) -> bool {
    let digit = |c: char| matches!(c, '０'..='９');
    let near = || line.chars().rev().take(LOOK);
    let number = |c: char| digit(c) || matches!(c, '，' | '．' | '％');
    first(next.chars()).is_some_and(digit)
        && first(near()).is_some_and(number)
        && near()
            .skip_while(|c| !ink(c))
            .find(|&c| !number(c))
            .is_none_or(|c| !ink(&c))
}

/// Whether a line begins with the number of an item, as `（２）` or `三、` does: a
/// text of its own starts there. A number that the line above begins goes on.
fn numbered(line: &str, next: &str) -> bool {
    let numeral = |c: &char| {
        matches!(c, '0'..='9' | '０'..='９')
            || "〇一二三四五六七八九十百壹貳參肆伍陸柒捌玖拾".contains(*c)
    };
    let mut chars = next.chars().take(LOOK).filter(ink).peekable();
    let bracket = chars.next_if(|c| matches!(c, '（' | '〔')).is_some();
    let mut digits = 0;
    while digits < 4 && chars.next_if(numeral).is_some() {
        digits += 1;
    }
    let closed = match chars.next() {
        Some('）' | '〕') => bracket,
        Some('、' | '．') => {
            let amount = chars.peek().is_some_and(numeral);
            !bracket && !amount && !first(line.chars().rev()).is_some_and(|c| numeral(&c))
        }
        _ => false,
    };
    (1..4).contains(&digits) && closed
}

/// Whether the last character of a text is one of these scripts.
pub(crate) fn ends(text: &str) -> bool {
    first(text.chars().rev()).is_some_and(ideographic)
}

/// The first character that is no blank and no mark of Markdown, if it stands near.
fn first(chars: impl Iterator<Item = char>) -> Option<char> {
    chars.take(LOOK).find(ink)
}

/// Whether a character is no blank and no mark of Markdown.
fn ink(c: &char) -> bool {
    !matches!(c, '*' | '_') && !c.is_whitespace()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page can write rows of "_" without end, and each run behind them asks for the text before.
    #[test]
    fn the_look_back_over_marks_has_a_limit() {
        for (marks, seen) in [(1, true), (LOOK - 1, true), (LOOK, false)] {
            for mark in ["*", "_", " "] {
                let line = format!("中{}", mark.repeat(marks));
                assert_eq!(ends(&line), seen, "{marks} of {mark:?}");
                assert_eq!(line_runs_on(&line, "文"), seen, "{marks} of {mark:?}");
                let next = format!("{}文", mark.repeat(marks));
                assert_eq!(line_runs_on("中", &next), seen, "{marks} of {mark:?}");
            }
        }
    }
}
