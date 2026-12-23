//! Which runs of a page stand raised or lowered beside a word.
//!
//! "10" and a small 3 above the line is a thousand, not 103. The extractor puts
//! such a run on the line of its word, so that the word stays whole, and the
//! height is lost with it. This is the list of them, taken before: what each
//! run shows, and the letters of its line around it, by which its place can be
//! found again in any text made of the page.
//!
//! A run counts only where the page leaves no doubt. It is smaller than the
//! word it touches, or the file itself raises it (`Ts`), or it stands half an em
//! off to the point. It is off the base line of that word by a share of its em,
//! and no other text of its size goes on beside it. The mark of a note can stand
//! a word space behind its word. Numbers of fractions, small capitals,
//! initials, labels, phrases and the text of scans are no such runs.
//!
//! The upper number of a fraction right behind a whole one is in the list too,
//! and is told from the others there: 33⅓ reads 33 1/3 and not 331/3. A font can
//! have digits of its own for fractions, on the line and in the size of the text.
//! They are known by their width.
//!
//! A program that reads a picture has measured the text layer of a scan. Small
//! numbers off the line are listed there too, but only the whole file can tell
//! whether they are those of notes, see [`Scripts::scan`].
use crate::geometry::Rect;
use crate::layout::{Color, TextSpan};
use crate::text::rtl_detector::is_rtl_text;
use doctwill_core::letters::Letter;
use std::collections::HashMap;
use std::ops::Range;

/// A raised run stands at least and at most this share of the em of its word
/// above the base line. A line of text above another is farther off.
const RAISED: [f32; 2] = [0.1, 0.62];
/// A number that nothing else explains can stand this high: 1970¹ in files that lift
/// their notes by a third of a line. It has this much room on its own height at both
/// sides, in em of its word, for it is no piece of another line.
const HIGH: f32 = 0.8;
const ROOM: f32 = 2.0;
/// The same for a lowered run, below the line.
const LOWERED: [f32; 2] = [0.06, 0.5];
/// Its size as a share of that of its word: larger than the words beside an
/// initial or a brace, and smaller than small capitals.
const SIZE: [f32; 2] = [0.4, 0.87];
/// Half an em off the line is meant to the point, but for rounding.
const HALF: f32 = 0.05;
/// A run up to nearly the size of its word counts if it stands this far off: no
/// letter of the line has its foot there.
const NEARLY: (f32, f32) = (0.95, 0.25);
/// Where it begins behind its word, in em of the word. A word space is wider.
const BEHIND: [f32; 2] = [-0.3, 0.16];
/// The same for one as large as its word, half an em off its line: WeasyPrint
/// and groff write such ones.
const TOUCH: [f32; 2] = [-0.06, 0.06];
/// The mark of a note, a word space behind its word.
const APART: f32 = 0.45;
/// The number of an address behind the icon that a journal draws at the name.
const ICON: f32 = 1.5;
/// Other numbers of such a line of names stand so many em above or below it.
const LINES: f32 = 3.0;
/// Where its word begins behind it: "¹ Department" has a space.
const BEFORE: [f32; 2] = [-0.1, 0.4];
/// The same where the number opens its line: a tab stands between it and its note.
/// Two columns are farther apart. A letter there can be one of a formula.
const TAB: f32 = 3.0;
const TAB_LETTER: f32 = 1.0;
/// It stands at least this far above the line. The number of a list or of a cell
/// that is set in the middle of a line of larger letters stands lower.
const CLEAR: f32 = 0.2;
/// It is smaller than its text by this much. The number of an equation is not, nor is
/// that of a pin in a circuit, and both can stand half a line higher than other text.
const SMALLER: f32 = 0.85;
/// The number of an item with a bracket is as small as this.
const ITEM: f32 = 0.8;
/// And it stands at least this far behind what has its own height, or it is the last
/// number of a row, such as the price or the page behind a name.
const ALONE: f32 = 8.0;
/// Two lines that stand closer, in em of the smaller one, are one label: "STEP" above
/// its number, a day above its year, the scale of a chart.
const STACK: f32 = 1.3;
const STACKED: [f32; 2] = [0.7, 1.15];
/// The most signs of such a run, and of one that lists the numbers of references:
/// 6,8–10,12,15,16,18,27.
const SIGNS: usize = 16;
const LISTED: usize = 96;
/// The most letters of an index. A longer word stands beside an initial or in
/// another line of a heading.
const LETTERS: usize = 6;
/// Two colours that differ by less in red, green and blue look like one: many files
/// set their text in two blacks, 0 and #231F20.
const SHADE: f32 = 0.2;
/// Runs of one line stand on one height, up to this share of their em.
const LEVEL: f32 = 0.02;
/// Space between the glyphs of one run, in em of its own.
const WITHIN: [f32; 2] = [-0.3, 0.35];
/// Two sizes that differ by less are the same: a minus comes from another font
/// than its number. Of glyphs that touch, more is allowed.
const ALIKE: f32 = 0.08;
const BESIDE: f32 = 0.3;
/// Space that divides a line into parts: columns, and cells of a table.
const PART: f32 = 1.0;
/// The digits that a font has for fractions are at most this share as wide as the
/// others of it.
const NARROW: f32 = 0.85;
/// Widths that differ by less, in em, are the same.
const WIDTH: f32 = 0.01;
/// The most digits of a number in such a fraction.
const DIGITS: usize = 4;
/// The most lines that are tried for one run. A line of print has one or two
/// neighbours within reach; a page that puts more there is no text.
const TRIES: usize = 48;
/// Two rows farther apart than this share of the em of their largest letters
/// have no word and script of each other: [`HIGH`] and [`LOWERED`], and
/// [`LEVEL`] for each of the two runs.
const CLOSE: f32 = 0.85;
/// Larger pages are drawings.
const MAX_RUNS: usize = 60_000;
/// How many runs of a scan are looked at for the pieces of its numbers.
const MAX_PIECES: usize = 1 << 24;

/// A raised or lowered run.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    pub raised: bool,
    /// The upper number of a fraction right behind a whole number.
    pub mixed: bool,
    /// What it shows, without spaces.
    pub shown: String,
    /// Its letters and digits in [`Scripts::text`]. Empty if it has none.
    pub at: Range<usize>,
    /// The signs between the letter before it and the run, without spaces.
    pub after: String,
    /// The line that it stands in, in the same text, and the part of that line:
    /// a column, or a cell of a table.
    pub line: Range<usize>,
    pub part: Range<usize>,
    /// The word it belongs to follows it, as at the beginning of a note.
    pub before: bool,
    /// Its place as drawn, and the size of its word.
    pub bbox: Rect,
    pub em: f32,
}

/// The raised and lowered runs of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scripts {
    /// The letters and digits of the page as [`letters`] gives them, line by
    /// line.
    pub text: String,
    /// Where the parts of the lines begin in the text.
    pub parts: Vec<usize>,
    /// In the order of the text.
    pub runs: Vec<Script>,
    /// The page is a scan, and these are the small numbers of its text layer. They are
    /// notes only where they count up through the file.
    pub scan: bool,
    /// The spans of the runs that are signs only, and those of the numbers that go to the
    /// line of their note: the number of each, the line of its word, and its height above
    /// that line in em of its own.
    signs: Vec<(usize, f32, f32)>,
    /// The place of the span of each run behind a word in the page's list, and of
    /// that of the word.
    bases: Vec<(usize, usize)>,
}

impl Scripts {
    /// Give each run its word as the base, where it has none yet: a run that is not
    /// put on the line of its word stands behind all of that line.
    pub(crate) fn complete(&mut self, base_of: &mut Vec<Option<usize>>, spans: usize) {
        for (run, base) in std::mem::take(&mut self.bases) {
            base_of.resize(spans, None);
            base_of[run].get_or_insert(base);
        }
    }

    /// Put the signs on the line of their word and note their rise there, as a
    /// file can do it itself (`Ts`). A sign alone on a height of its own is an
    /// ornament to the readers of the page, and they leave it out. The number of a
    /// note stands on its line already, but only its rise tells that it is one.
    pub(crate) fn settle(&mut self, spans: &mut [TextSpan]) {
        let mut signs = std::mem::take(&mut self.signs);
        if signs.is_empty() {
            return;
        }
        signs.sort_by_key(|sign| sign.0);
        for span in spans {
            let Ok(at) = signs.binary_search_by_key(&span.sequence, |sign| sign.0) else {
                continue;
            };
            let (_, line, rise) = signs[at];
            let moved = (span.bbox.y - line).abs() <= span.font_size * LEVEL;
            let sign = !span.text.contains(char::is_letter_or_digit);
            if span.text_rise == 0.0 && (sign || moved) {
                (span.bbox.y, span.text_rise) = (line, rise);
            }
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        let shown = |run: &Script| run.shown.len() + run.after.len();
        self.text.len()
            + self.runs.iter().map(shown).sum::<usize>()
            + std::mem::size_of_val(&self.runs[..])
            + std::mem::size_of_val(&self.parts[..])
    }

    /// Whether a part of a line begins with these letters.
    pub fn begins(&self, letters: &str) -> bool {
        let mut found = self.text.match_indices(letters);
        found.any(|(at, _)| self.parts.binary_search(&at).is_ok())
    }

    /// Whether a part of a line ends with these letters.
    pub fn ends(&self, letters: &str) -> bool {
        self.text.match_indices(letters).any(|(at, _)| {
            let end = at + letters.len();
            self.text[end..].starts_with('\n') || self.parts.binary_search(&end).is_ok()
        })
    }

    /// Whether this range of the text is a whole part of a line.
    pub fn whole(&self, range: Range<usize>) -> bool {
        let part = self.parts.partition_point(|start| *start <= range.start);
        let next = self.parts.get(part).copied().unwrap_or(self.text.len());
        part.checked_sub(1).map(|part| self.parts[part]) == Some(range.start)
            && self.text[..next].trim_end_matches('\n').len() == range.end
    }
}

/// A digit that has its height in its own form, as the plain digit.
pub fn plain(c: char) -> char {
    match c {
        '²' => '2',
        '³' => '3',
        '¹' => '1',
        '⁰' | '⁴'..='⁹' => char::from(b'0' + (c as u32 - '⁰' as u32) as u8),
        '₀'..='₉' => char::from(b'0' + (c as u32 - '₀' as u32) as u8),
        'ⁿ' => 'n',
        'ⁱ' => 'i',
        _ => c,
    }
}

/// A letter without its accents: old fonts draw those as glyphs of their own.
fn bare(c: char) -> char {
    match c {
        '\u{b5}' => 'μ',
        'ı' => 'i',
        'ȷ' => 'j',
        '\u{c0}'..='\u{52f}' | '\u{1e00}'..='\u{1fff}' => {
            let mut base = None;
            unicode_normalization::char::decompose_canonical(c, |part| {
                base.get_or_insert(part);
            });
            base.unwrap_or(c)
        }
        _ => c,
    }
}

/// The letters and digits of a text, each in the form that is compared.
pub fn letters(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().flat_map(|c| {
        let spelled = match c {
            'ﬀ' => "ff",
            'ﬁ' => "fi",
            'ﬂ' => "fl",
            'ﬃ' => "ffi",
            'ﬄ' => "ffl",
            'ﬅ' | 'ﬆ' => "st",
            _ => "",
        };
        // These are accents by themselves.
        let letter = c.is_letter_or_digit() && !matches!(c, 'ˆ' | 'ˇ' | 'ˉ' | 'ˊ' | 'ˋ');
        let own = (spelled.is_empty() && letter).then(|| bare(plain(c)));
        spelled.chars().chain(own)
    })
}

/// Signs that stand raised beside a word: marks of notes and of trade, charges.
fn sign(c: char) -> bool {
    matches!(
        c,
        '*' | '∗'
            | '†'
            | '‡'
            | '§'
            | '¶'
            | '#'
            | '®'
            | '™'
            | '℠'
            | '©'
            | '+'
            | '−'
            | '-'
            | '\u{2010}'..='\u{2013}' | '±' | '°' | '∘' | '′' | '″' | '⊤' | '⊥'
    )
}

/// Ideographs and kana: a small one beside a large one is its reading.
fn wide(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ff9f}' | '\u{20000}'..='\u{3ffff}')
}

/// Characters without ink: spaces, soft hyphens and marks of direction.
pub fn unseen(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}'
        )
}

/// Whether a run is the head of a note: fonts of sheet music have it at the
/// place of the letter œ, and no word is only that.
fn music(text: &str) -> bool {
    let head = |c: char| matches!(c, 'œ' | 'Œ');
    text.contains(head) && !text.contains(|c: char| c.is_alphanumeric() && !head(c))
}

/// The bracket that closes the one at the end of a text.
fn closing(text: &str) -> Option<char> {
    match text.chars().next_back()? {
        '(' => Some(')'),
        '[' => Some(']'),
        '（' => Some('）'),
        '［' => Some('］'),
        _ => None,
    }
}

/// Signs that fill the left half of a square of their own. What follows can
/// stand in the other half: ［1，2］.
fn half_filled(c: char) -> bool {
    "，、。．；：！？）］｝〕〉》」』】".contains(c)
}

/// The space from the end of a text to what begins at `left`, in `em`. A run in the empty half of
/// a square stands beside the sign and not on it.
fn space(text: &str, right: f32, left: f32, em: f32) -> f32 {
    let gap = (left - right) / em;
    match gap < 0.0 && text.ends_with(half_filled) {
        true => (gap + 0.5).min(0.0),
        false => gap,
    }
}

/// Whether a run is one sign in a square of its own.
fn square(run: &Run) -> bool {
    let mut signs = run.text.chars();
    let sign = |c: char| !c.is_alphanumeric() && !unseen(c) && !half_filled(c);
    run.right - run.left > run.size * 0.9
        && signs.next().is_some_and(sign)
        && signs.next().is_none()
}

fn slash(c: char) -> bool {
    matches!(c, '/' | '\u{2044}' | '\u{2215}')
}

/// Accents that are drawn by themselves, over the letter before or behind them.
pub fn accent(c: char) -> bool {
    matches!(
        c,
        'ˆ' | '^' | '˜' | '~' | '¯' | '‾' | '˙' | '¨' | 'ˇ' | '˘' | '´' | '`'
    )
}

/// Whether `over` is an accent on the `letter`: the two of x̂.
fn accented(letter: &Run, over: &Run) -> bool {
    let mut signs = over.text.chars();
    let one = signs.next().is_some_and(accent) && signs.next().is_none();
    let middle = (over.left + over.right) * 0.5;
    let reach = letter.size * BEHIND[1];
    one && letter.text.ends_with(char::is_alphanumeric)
        && between(middle, [letter.left, letter.right + reach])
}

/// A run of glyphs between two spaces, as the file draws it.
struct Run<'a> {
    text: &'a str,
    left: f32,
    right: f32,
    /// The height of its base line, the rise included.
    y: f32,
    size: f32,
    /// The file raises or lowers it itself.
    set: bool,
    /// The number of its span.
    sequence: usize,
    /// The place of its span in the page's list.
    span: usize,
    color: Color,
    row: usize,
    /// The run it belongs to, and on which side of it that one stands.
    base: Option<(usize, bool)>,
    /// The upper numbers of the fractions in it that stand right behind a whole
    /// number and are drawn by its font alone, see [`Digits::fractions`].
    upper: Vec<Range<usize>>,
}

/// How wide each font of a page draws each digit at most, in em. It is read only
/// if a slash stands between digits.
struct Digits<'a> {
    spans: &'a [TextSpan],
    widest: Option<HashMap<&'a str, [f32; 10]>>,
}

/// The value of a digit from 0 to 9.
fn value(c: char) -> Option<usize> {
    c.to_digit(10).map(|value| value as usize)
}

impl<'a> Digits<'a> {
    fn widest(&mut self, font: &str) -> [f32; 10] {
        let spans = self.spans.iter().filter(|span| span.font_size > 0.0);
        let widest = self.widest.get_or_insert_with(|| {
            let mut widest = HashMap::new();
            for span in spans {
                let most: &mut [f32; 10] = widest.entry(&*span.font_name).or_default();
                for (c, width) in span.text.chars().zip(&span.char_widths) {
                    if let Some(value) = value(c) {
                        most[value] = most[value].max(width / span.font_size);
                    }
                }
            }
            widest
        });
        widest.get(font).copied().unwrap_or_default()
    }

    /// The upper numbers of the fractions of a span that stand right behind a
    /// whole number, as ranges of its text. Their font draws them: with digits
    /// smaller than those of the whole number, or with one glyph for all of the
    /// fraction, so that its signs share one width. Nothing else tells them.
    fn fractions(&mut self, span: &TextSpan) -> Vec<Range<usize>> {
        let text = &*span.text;
        let mut found = Vec::new();
        // The first byte of each slash.
        if memchr::memchr2(b'/', 0xe2, text.as_bytes()).is_none() {
            return found;
        }
        let digit = |b: Option<&u8>| b.is_some_and(u8::is_ascii_digit);
        let mut bars = text.match_indices(slash).filter(|(at, bar)| {
            let (left, right) = (&text.as_bytes()[..*at], &text.as_bytes()[at + bar.len()..]);
            digit(left.last()) && digit(left.iter().nth_back(1)) && digit(right.first())
        });
        let Some(first) = bars.next() else {
            return found;
        };
        let signs: Vec<(usize, char)> = text.char_indices().collect();
        if signs.len() != span.char_widths.len() {
            return found;
        }
        let widest = self.widest(&span.font_name);
        let width = |i: usize| span.char_widths[i] / span.font_size;
        let own = |i: usize| signs.get(i).and_then(|(_, c)| value(*c));
        let digit = |i: usize| own(i).is_some();
        // A 1 is narrow in many fonts.
        let one = |i: usize| own(i) == Some(1);
        // The page has this digit wider.
        let small = |i: usize| own(i).is_some_and(|value| width(i) <= widest[value] * NARROW);
        for (at, _) in std::iter::once(first).chain(bars) {
            let bar = signs.partition_point(|(place, _)| *place < at);
            let under = (bar + 1..=bar + DIGITS).take_while(|i| digit(*i));
            let under = bar + 1..=bar + under.count();
            // The last digit of the whole number is wider than all of the fraction.
            let less = |whole: usize| {
                let mut numbers = (whole + 1..bar).chain(under.clone());
                numbers.all(|i| width(i) <= width(whole) * NARROW)
            };
            let wholes = (bar.saturating_sub(DIGITS + 1)..bar - 1).rev();
            let Some(whole) = wholes.take_while(|i| digit(*i)).find(|i| less(*i)) else {
                continue;
            };
            // Any other digit narrower than a 1 is a second drawing of it.
            let alike = |i: usize| (width(i) - width(bar)).abs() <= WIDTH;
            let glyph = alike(bar - 1) && alike(bar + 1);
            let told = |i| glyph || one(whole) || small(i) && !small(whole);
            let mut numbers = (whole + 1..bar).chain(under.clone());
            if numbers.any(|i| !one(i) && told(i)) {
                found.push(signs[whole + 1].0..at);
            }
        }
        found
    }
}

/// The runs that can be compared: upright, visible, with ink, or those of the text
/// layer of a `scan`. Spaces at their ends are cut off.
fn runs<'a>(spans: &'a [TextSpan], after: &HashMap<usize, f32>, scan: bool) -> Vec<Run<'a>> {
    let mut found = Vec::with_capacity(spans.len());
    let mut digits = Digits {
        spans,
        widest: None,
    };
    for (place, span) in spans.iter().enumerate() {
        let (size, b) = (span.font_size, &span.bbox);
        let known = [size, b.x, b.y, b.width, span.text_rise];
        if span.rotation_degrees != 0.0
            || span.wmode != 0
            || span.is_invisible != scan
            || span.mirrored
            || size <= 0.0
            || known.iter().any(|v| !v.is_finite())
        {
            continue;
        }
        let text = span.text.trim_end();
        let tail = span.text[text.len()..].chars().count();
        let shown = text.trim_start();
        // A soft hyphen can lie on the word that it could divide.
        if shown.chars().all(unseen) {
            continue;
        }
        let head = text[..text.len() - shown.len()].chars().count();
        let widths = &span.char_widths;
        let measured = (head + tail > 0) && widths.len() == span.text.chars().count();
        let blank = |of: &[f32], count: usize| match measured {
            true => of.iter().sum(),
            false => count as f32 * size * 0.25,
        };
        let lead = blank(&widths[..head.min(widths.len())], head);
        let rest = blank(&widths[widths.len().saturating_sub(tail)..], tail);
        let spacing = after.get(&span.sequence).copied().unwrap_or(0.0);
        let rise = span.text_rise * size;
        let mut upper = digits.fractions(span);
        let blanks = text.len() - shown.len();
        for range in &mut upper {
            *range = range.start - blanks..range.end - blanks;
        }
        found.push(Run {
            text: shown,
            left: b.x + lead,
            right: b.x + b.width - rest - spacing,
            y: b.y + rise,
            size,
            set: span.text_rise.abs() >= RAISED[0],
            sequence: span.sequence,
            span: place,
            color: span.color,
            row: 0,
            base: None,
            upper,
        });
    }
    found
}

/// A group of runs that are one: the same height and size, side by side.
struct Group {
    runs: Range<usize>,
    left: f32,
    right: f32,
    /// The largest size in it.
    size: f32,
}

struct Rows {
    /// The height of each row, and its runs.
    rows: Vec<(f32, Range<usize>)>,
}

impl Rows {
    /// Sort the runs from the top of the page down and from left to right.
    fn of(runs: &mut [Run]) -> Self {
        runs.sort_by(|a, b| b.y.total_cmp(&a.y));
        let mut rows: Vec<(f32, Range<usize>)> = Vec::new();
        for (i, run) in runs.iter_mut().enumerate() {
            match rows.last_mut() {
                Some((y, row)) if *y - run.y <= run.size * LEVEL => row.end = i + 1,
                _ => rows.push((run.y, i..i + 1)),
            }
            run.row = rows.len() - 1;
        }
        for (_, row) in &rows {
            runs[row.clone()].sort_by(|a, b| a.left.total_cmp(&b.left));
        }
        Self { rows }
    }

    /// The rows beside this one, up to `above` and down to `below`, the nearest
    /// of each side first.
    fn near(&self, row: usize, above: f32, below: f32) -> impl Iterator<Item = &Range<usize>> {
        let y = self.rows[row].0;
        let up = self.rows[..row].iter().rev().take(TRIES);
        let down = self.rows[row + 1..].iter().take(TRIES);
        up.take_while(move |(line, _)| line - y <= above)
            .chain(down.take_while(move |(line, _)| y - line <= below))
            .map(|(_, runs)| runs)
    }

    /// Whether each row has another one so close that a run of one can be a
    /// script beside a word of the other. The lines of a plain text have none.
    fn close(&self, runs: &[Run]) -> Vec<bool> {
        let largest = |sizes: &mut dyn Iterator<Item = f32>| sizes.fold(0.0, f32::max);
        let row = |(_, row): &(f32, Range<usize>)| {
            largest(&mut runs[row.clone()].iter().map(|run| run.size))
        };
        let sizes: Vec<f32> = self.rows.iter().map(row).collect();
        let most = largest(&mut sizes.iter().copied()) * CLOSE;
        let mut close = vec![false; sizes.len()];
        for (i, (y, _)) in self.rows.iter().enumerate() {
            let below = self.rows.iter().enumerate().skip(i + 1).take(TRIES);
            for (k, (line, _)) in below.take_while(|(_, (line, _))| y - line <= most) {
                if y - line <= sizes[i].max(sizes[k]) * CLOSE {
                    (close[i], close[k]) = (true, true);
                }
            }
        }
        close
    }

    /// Whether a run off the height of this row stands in a gap of it: the 2
    /// between the letters of H₂O.
    fn parted(&self, runs: &[Run], row: usize, (from, to): (f32, f32), em: f32) -> bool {
        self.near(row, em * SIZE[0].recip(), em * SIZE[0].recip())
            .any(|line| {
                let line = &runs[line.clone()];
                let middle = |run: &Run| (run.left + run.right) * 0.5;
                let at = line.partition_point(|run| run.left < from - em * 0.2);
                line.get(at)
                    .is_some_and(|run| between(middle(run), [from, to]))
            })
    }
}

/// Where two glyphs of one line meet.
fn between(value: f32, [least, most]: [f32; 2]) -> bool {
    (least..=most).contains(&value)
}

/// Where a group of this size and height can begin behind a word, if it can
/// belong to one like this. Raised it stands at most `high` em above the line.
fn fits(group: &Group, first: &Run, word: &Run, high: f32) -> Option<[f32; 2]> {
    let (off, share) = ((first.y - word.y) / word.size, group.size / word.size);
    let height = between(off, [RAISED[0], high]) || between(-off, LOWERED);
    if !height || share < SIZE[0] {
        return None;
    }
    let half = |size: f32| (off.abs() - size / word.size * 0.5).abs() <= HALF;
    match share {
        _ if share <= SIZE[1] => Some(BEHIND),
        _ if share <= NEARLY.0 && off.abs() >= NEARLY.1 => Some(TOUCH),
        ..=1.02 if first.set && !word.set => Some(BEHIND),
        ..=1.02 if half(group.size) || half(word.size) => Some(TOUCH),
        _ => None,
    }
}

/// Letters in the order of the alphabet, as they mark the means that do not
/// differ in a table: 28.81 ab.
fn ordered(mut signs: impl Iterator<Item = char> + Clone) -> bool {
    signs.clone().take(5).count() < 5
        && signs.clone().all(|c| c.is_ascii_lowercase())
        && signs
            .next()
            .is_some_and(|mut last| signs.all(|c| std::mem::replace(&mut last, c) < c))
}

/// Whether a run can be the mark of the word behind it: numbers, signs, single
/// letters and Roman numerals. Two letters are a word or a label themselves.
fn leads(signs: impl Iterator<Item = char> + Clone) -> bool {
    let roman = |c: char| matches!(c, 'i' | 'v' | 'x' | 'l');
    let letters = || signs.clone().filter(|c| c.is_alphabetic());
    let pair = signs.clone().zip(signs.clone().skip(1));
    letters().all(roman)
        || !pair
            .into_iter()
            .any(|(a, b)| a.is_alphabetic() && b.is_alphabetic())
}

/// Whether a run can be the number of a note that stands a tab before it: up to three
/// digits, a small letter, or signs. `j=1` below a sum is none, and neither is 0.1.
fn numbers(signs: impl Iterator<Item = char>) -> bool {
    let text: String = signs.take(SIGNS).collect();
    let own = text.trim_matches(|c| "()[]（）［］.,*∗†‡§¶#".contains(c));
    let digit = |c: char| c.is_ascii_digit() || ('①'..='⑳').contains(&c);
    match own.chars().count() {
        0 => !text.is_empty(),
        1 => own.contains(|c: char| digit(c) || c.is_ascii_lowercase()),
        2..=3 => own.chars().all(digit),
        _ => false,
    }
}

/// Whether a number is a piece of a label or of a scale: a line of its size stands close
/// above or below it.
fn stacked(runs: &[Run], rows: &Rows, group: &Group) -> bool {
    let reach = group.size * STACK;
    let mut near = rows.near(runs[group.runs.start].row, reach, reach);
    near.any(|row| {
        let line = &runs[row.clone()];
        let at = line.partition_point(|run| run.left < group.right);
        let last = at.checked_sub(1).map(|i| &line[i]);
        last.is_some_and(|run| run.right > group.left && between(run.size / group.size, STACKED))
    })
}

/// Whether one of two runs is white and the other is not: it has a ground of its own, as a
/// label has.
fn on_ground(a: &Run, b: &Run) -> bool {
    let white = |color: Color| color.r.min(color.g).min(color.b) > 1.0 - SHADE;
    white(a.color) != white(b.color)
}

/// Whether a run shows the numbers or signs behind the name of an author: 1,2 or a,c or 3*.
fn affiliation(signs: impl Iterator<Item = char>) -> bool {
    let text: String = signs.take(SIGNS + 1).collect();
    let part = |part: &str| {
        let part = part.trim_matches(|c| "*∗†‡§¶#✉".contains(c));
        let digits = part.len() <= 2 && part.bytes().all(|c| c.is_ascii_digit());
        digits || part.len() == 1 && part.bytes().all(|c| c.is_ascii_lowercase())
    };
    !text.is_empty() && text.trim_end_matches(',').split(',').all(part)
}

/// Whether a text goes on from one name to the next: "and John Poe". The number before
/// it belongs to the name before that.
fn joins_names(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default();
    matches!(
        first,
        "and" | "&" | "und" | "et" | "y" | "e" | "en" | "og" | "och" | "и"
    )
}

/// The icon of a register of authors, where the file draws it with letters. "Id." is a
/// word of notes.
fn icon(text: &str) -> bool {
    matches!(text, "ID" | "iD")
}

/// Whether a run is a phrase: two words, or more, of two letters or more. Each letter
/// of them can be a run of its own.
fn phrase(runs: &[Run]) -> bool {
    let mut words = 0;
    let (mut letter, mut word) = (false, false);
    for (i, run) in runs.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| &runs[i]);
        let apart = before.is_some_and(|last| run.left - last.right > last.size * BEHIND[1]);
        for c in apart.then_some(' ').into_iter().chain(run.text.chars()) {
            if c.is_whitespace() {
                words += usize::from(word);
                word = false;
            }
            word |= letter && c.is_alphabetic();
            letter = c.is_alphabetic();
        }
    }
    words + usize::from(word) > 1
}

/// The word that a group belongs to: the one that it touches behind, or else
/// the one that it stands before. A number that has none can stand higher above the
/// word before it.
fn word(runs: &[Run], rows: &Rows, group: &Group) -> Option<(usize, bool)> {
    // A height of a plan and a price have more digits, or a fraction.
    let number = || {
        let mut long = 0;
        let sign = |c: char| {
            long = if c.is_ascii_digit() { long + 1 } else { 0 };
            long <= 3 && (long > 0 || ",-−–+()[]".contains(c))
        };
        signs(runs, group).any(|c| c.is_ascii_digit()) && signs(runs, group).all(sign)
    };
    // The letters of an ordinal behind its number: XVIᵉ.
    let ordinal = |word: &Run| {
        let letters: String = signs(runs, group).take(3).collect();
        let last = word.text.split_whitespace().next_back().unwrap_or_default();
        matches!(
            &*letters,
            "e" | "er" | "re" | "o" | "a" | "st" | "nd" | "rd" | "th"
        ) && !last.is_empty()
            && (last.bytes().all(|c| c.is_ascii_digit())
                || last.bytes().all(|c| b"IVXLC".contains(&c)))
    };
    let high = || {
        seek(runs, rows, group, HIGH).filter(|(word, before)| {
            let own = &rows.rows[runs[group.runs.start].row].1;
            let (word, room) = (&runs[*word], runs[*word].size * ROOM);
            let left = runs[own.start..group.runs.start].last();
            let right = runs[group.runs.end..own.end].first();
            !before
                && (number() || ordinal(word))
                && group.left - word.right <= word.size * BEHIND[1]
                && left.is_none_or(|run| group.left - run.right > room)
                && right.is_none_or(|run| run.left - group.right > room)
        })
    };
    let short = || signs(runs, group).take(4).count() < 4;
    let usual = seek(runs, rows, group, RAISED[1]);
    usual.or_else(|| (number() || short()).then(high).flatten())
}

/// The same, for a group that stands at most `high` em above the line of its word.
fn seek(runs: &[Run], rows: &Rows, group: &Group, high: f32) -> Option<(usize, bool)> {
    let first = &runs[group.runs.start];
    let em = group.size / SIZE[0];
    let near = || rows.near(first.row, em * LOWERED[1], em * high);
    // An index and an exponent can follow each other: the second one touches
    // the first, and that one the word.
    let link = near().find_map(|row| {
        let line = &runs[row.clone()];
        let last = line.partition_point(|run| run.left < group.left);
        let last = last.checked_sub(1).map(|i| &line[i])?;
        let alike = (last.size - group.size).abs() <= group.size * ALIKE;
        (alike && between((group.left - last.right) / group.size, BEHIND)).then_some(last.left)
    });
    let tab = || match signs(runs, group).any(char::is_alphabetic) {
        true => TAB_LETTER,
        false => TAB,
    };
    let mut best: Option<(bool, f32, usize)> = None;
    for row in near() {
        let line = &runs[row.clone()];
        let at = line.partition_point(|run| run.left < group.left);
        // The last run that begins before the group, and the first after it.
        let last = at.checked_sub(1).map(|i| match i.checked_sub(1) {
            Some(letter) if accented(&line[letter], &line[i]) => (letter, false),
            _ => (i, false),
        });
        let sides = [last, (at < line.len()).then_some((at, true))];
        // Nothing stands before the group in this line and on its own height, or between
        // it and the word.
        let opens = |last: Option<(usize, bool)>, word: &Run| {
            let clear = |run: Option<&Run>, space: f32| {
                run.is_none_or(|run| group.left - run.right > word.size * space)
            };
            let own = group.runs.start.checked_sub(1).map(|i| &runs[i]);
            clear(last.map(|(i, _)| &line[i]), PART)
                && clear(own.filter(|run| run.row == first.row), ALONE)
                && !rows.parted(runs, word.row, (group.right, word.left), word.size)
        };
        // The space up to what follows on this line.
        let next = |em: f32| line.get(at).map(|next| (next.left - group.right) / em);
        // A stop has no mark before it, and neither has the "and" behind a name.
        let other = |next: &Run| {
            let named = |(i, _): (usize, bool)| {
                group.left - line[i].right <= line[i].size * ICON && name(runs, row.start + i)
            };
            joins_names(next.text) && last.is_some_and(named)
        };
        let bears = |next: &Run| next.text.starts_with(char::is_alphanumeric) && !other(next);
        let rival = line.get(at).filter(|next| bears(next));
        for (i, before) in sides.into_iter().flatten() {
            let word = &line[i];
            let Some(behind) = fits(group, first, word, high) else {
                continue;
            };
            let (gap, reach) = match before {
                false => (space(word.text, word.right, group.left, word.size), behind),
                true => {
                    let gap = (word.left - group.right) / word.size;
                    let small = group.size <= word.size * SMALLER;
                    let clear = first.y - word.y >= word.size * CLEAR;
                    // The next cell of a table has often no letters.
                    let note = word.text.contains(char::is_alphabetic);
                    let item = group.size > word.size * ITEM
                        && signs(runs, group).last().is_some_and(|c| c == ')');
                    let far = gap > BEFORE[1] && small && clear && note && !item;
                    let number = || numbers(signs(runs, group));
                    let piece = || !on_ground(first, word) && stacked(runs, rows, group);
                    match far && number() && opens(last, word) && !piece() {
                        true => (gap, [BEFORE[0], tab()]),
                        false => (gap, BEFORE),
                    }
                }
            };
            let gap = match link {
                Some(left) if !before && gap > reach[1] => (left - word.right) / word.size,
                _ => gap,
            };
            let number = word.text.ends_with(char::is_numeric);
            let mark = || {
                let signs = signs(runs, group);
                leads(signs.clone()) || !before && number && ordered(signs)
            };
            // Apart from its word it is the mark of a note, if no word is nearer. A
            // Greek letter is none: it belongs to a single letter, or to δ/δt.
            let single = || word.text.chars().rev().take_while(|c| c.is_alphabetic());
            let apart = !before
                && gap > reach[1]
                && gap <= APART
                && first.y > word.y
                && (rival.is_none() || next(word.size).is_none_or(|next| gap <= next + LEVEL))
                && !word.text.ends_with([',', ';'])
                && (!signs(runs, group).any(greek) || single().count() == 1)
                && mark();
            // Between brackets of its own: (¹).
            let closed = |c: char| {
                let shut = next(word.size).is_some_and(|gap| between(gap, BEHIND));
                shut && line[at].text.starts_with(c)
            };
            let bears = match before {
                // An opening bracket or a sum bears nothing at its right. A slash
                // bears the lower number of a fraction, which is no script.
                false => {
                    // Behind the square of a comma or a stop begins the next sentence, but a
                    // bracket bears what stands behind its square as well.
                    let inside = group.left < word.right;
                    let ends = |c: char| {
                        let sign =
                            sign(c) || ".,;:!?)]}\"'”’»%‰€$£…|∂∇∞‖）］｝〕〉》」』】".contains(c);
                        c.is_alphanumeric() || sign || inside && half_filled(c)
                    };
                    let lower = word.text.ends_with(slash) && first.y < word.y;
                    word.text.ends_with(ends)
                        || closing(word.text).is_some_and(closed)
                        || lower && signs(runs, group).all(char::is_numeric)
                }
                // The text of a note can begin with a quotation.
                true => {
                    let opens = |c: char| gap > BEFORE[1] && "“”\"„«»‘([<".contains(c);
                    let begins = |c: char| c.is_alphanumeric() || opens(c);
                    word.text.starts_with(begins) && mark() && !other(word)
                }
            };
            let bears = bears && !music(word.text) && !icon(word.text);
            let nearer = best.is_none_or(|b| (before, gap.abs()) < (b.0, b.1));
            if (between(gap, reach) || apart) && bears && nearer {
                best = Some((before, gap.abs(), row.start + i));
            }
        }
    }
    best.map(|(before, _, word)| (word, before))
}

/// The name of an author before the numbers of a line of names, if an icon stands between:
/// nothing but a comma or "and" follows them there.
fn far(runs: &[Run], rows: &Rows, group: &Group, named: &[Option<f32>]) -> Option<usize> {
    let own = &runs[group.runs.start];
    if !affiliation(signs(runs, group)) {
        return None;
    }
    let em = group.size / SIZE[0];
    let mut lines = rows.near(own.row, 0.0, em * RAISED[1]);
    lines.find_map(|row| {
        let line = &runs[row.clone()];
        let next = line.partition_point(|run| run.left < group.left);
        let mut last = (0..next).rev().take(2);
        let at = last.find(|i| !icon(line[*i].text))?;
        let word = &line[at];
        let gap = (group.left - word.right) / word.size;
        let ends = |c: char| matches!(c, ',' | ';' | '*');
        let near = |next: &&Run| next.left - group.right < word.size * PART;
        let next = line.get(next).filter(near).map(|next| next.text);
        let and = next.is_some_and(joins_names);
        let goes_on = next.is_some_and(|text| !text.starts_with(ends)) && !and;
        let height = (own.y - word.y) / word.size;
        let fits = between(height, [CLEAR, RAISED[1]])
            && between(group.size / word.size, SIZE)
            && between(gap, [APART, ICON]);
        let word = row.start + at;
        let others = || and || names(rows, group, own.row, named);
        (fits && !goes_on && name(runs, word) && others()).then_some(word)
    })
}

/// The sign of a letter behind the number of an author, on a height and in a size of its own.
fn letter(runs: &[Run], rows: &Rows, group: &Group) -> Option<usize> {
    let row = runs[group.runs.start].row;
    let reach = group.size * CLEAR;
    let own = std::iter::once(&rows.rows[row].1);
    own.chain(rows.near(row, reach, reach)).find_map(|row| {
        let line = &runs[row.clone()];
        let next = line.partition_point(|run| run.left < group.right - reach);
        let gap = (line.get(next)?.left - group.right) / group.size;
        (line[next].text == "✉" && gap < WITHIN[1]).then_some(row.start + next)
    })
}

/// Whether a run ends with a name: a capital or a letter of a script without them begins its
/// last word, of which the file can write each piece by itself.
fn name(runs: &[Run], at: usize) -> bool {
    let mut left = runs[at].left;
    let before = (0..at).rev().take(TRIES).map_while(|i| {
        let touches =
            runs[i].row == runs[at].row && (left - runs[i].right).abs() < runs[at].size * TOUCH[1];
        left = runs[i].left;
        touches.then_some(runs[i].text)
    });
    let text = runs[at].text.trim_end_matches([',', '.', ' ']);
    let mut word = String::new();
    for text in std::iter::once(text).chain(before) {
        let last = text.rsplit(char::is_whitespace).next().unwrap_or(text);
        word.insert_str(0, last);
        if last.len() < text.len() {
            break;
        }
    }
    let first = word
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() && !c.is_lowercase());
    first && word.chars().filter(|c| c.is_alphabetic()).nth(1).is_some()
}

/// Whether this line or one of the next has numbers of this size behind names.
fn names(rows: &Rows, group: &Group, row: usize, named: &[Option<f32>]) -> bool {
    let like =
        |row: usize| named[row].is_some_and(|size| (size - group.size).abs() <= group.size * ALIKE);
    let (y, reach) = (rows.rows[row].0, group.size / SIZE[1] * LINES);
    let near = |row: &usize| (rows.rows[*row].0 - y).abs() <= reach;
    let above = (0..=row).rev().take(TRIES).take_while(near);
    let below = (row + 1..rows.rows.len()).take(TRIES).take_while(near);
    above.chain(below).any(like)
}

/// Whether text of the same size goes on beside a group on its own height. The
/// runs of two words may stand close, but then one of the words is between.
fn goes_on(runs: &[Run], rows: &Rows, group: &Group, word: usize) -> bool {
    let own = &runs[group.runs.start];
    let row = &rows.rows[own.row].1;
    let same = |run: &&Run| (run.size - group.size).abs() <= group.size * ALIKE;
    let line = &runs[rows.rows[runs[word].row].1.clone()];
    let parted = |from: f32, to: f32| {
        let at = line.partition_point(|run| run.left < from - own.size * 0.2);
        line.get(at).is_some_and(|run| run.left < to)
    };
    let mut left = runs[row.start..group.runs.start].iter().rev().take(TRIES);
    let mut right = runs[group.runs.end..row.end].iter().take(TRIES);
    let left = left.find(same).map(|run| (run.right, group.left));
    let right = right.find(same).map(|run| (group.right, run.left));
    let near = |(from, to): (f32, f32)| to - from < own.size && !parted(from, to);
    left.is_some_and(near) || right.is_some_and(near)
}

/// The word of the raised number that a slash touches, if the slash stands lower
/// than that number and higher than the word.
fn bar(runs: &[Run], rows: &Rows, group: &Group) -> Option<(usize, bool)> {
    let own = &runs[group.runs.start];
    let above = rows.near(own.row, group.size / SIZE[0] * RAISED[1], 0.0);
    above
        .filter_map(|row| {
            let line = &runs[row.clone()];
            let last = line.partition_point(|run| run.left < group.left);
            let last = &line[last.checked_sub(1)?];
            let touches = between((group.left - last.right) / group.size, BEHIND);
            let word = last
                .base
                .filter(|(word, before)| !before && runs[*word].y < own.y && last.y > own.y);
            word.filter(|_| touches && last.text.ends_with(char::is_numeric))
        })
        .next()
}

/// The raised and lowered runs among the runs of a page. None if it has none.
pub(crate) fn find(spans: &[TextSpan], after: &HashMap<usize, f32>) -> Option<Scripts> {
    let unseen = spans.iter().filter(|span| span.is_invisible).count();
    match unseen > 0 && unseen * 10 >= spans.len() * 9 {
        true => scanned(spans, after),
        false => search(spans, after, false, Rows::close),
    }
}

/// The small numbers behind the words of a scan, where they can be those of notes.
/// Nothing of the page is moved for them.
fn scanned(spans: &[TextSpan], after: &HashMap<usize, f32>) -> Option<Scripts> {
    let mut found = search(spans, after, true, Rows::close)?;
    found.scan = true;
    found.signs.clear();
    found.bases.clear();
    let digits = |run: &Script| run.shown.bytes().all(|c| c.is_ascii_digit());
    let note = |run: &Script| run.raised && !run.before && !run.mixed && digits(run);
    // A number can be read as two words: 1 and 57.
    found.runs.dedup_by(|next, last| {
        let one = note(next) && note(last) && next.at.start == last.at.end;
        if one {
            last.at.end = next.at.end;
            last.shown.push_str(&next.shown);
        }
        one
    });
    // Its last digit can be read in the size of the text: 13 and 9.
    let mut left = MAX_PIECES;
    for run in &mut found.runs {
        let rest = &found.text[run.at.end..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if !note(run) || digits == 0 || run.shown.len() + digits > 3 || left < spans.len() {
            continue;
        }
        left -= spans.len();
        let (end, em) = (run.bbox.x + run.bbox.width, run.bbox.height);
        let piece = |span: &TextSpan| {
            span.text.trim() == &rest[..digits]
                && (span.bbox.x - end).abs() < em * WITHIN[1]
                && (span.bbox.y - run.bbox.y).abs() < em
        };
        if spans.iter().any(piece) {
            run.shown.push_str(&rest[..digits]);
            run.at.end += digits;
        }
    }
    let text = &found.text;
    found.runs.retain(|run| {
        // A note is told behind a word or the sign that ends a part of a sentence.
        let last = text[run.line.start..run.at.start].chars().next_back();
        let word = match run.after.chars().next_back() {
            None => last.is_some_and(char::is_alphabetic),
            Some(sign) => last.is_some() && ".,;:!?'\"’”»)]*".contains(sign),
        };
        note(run) && word && run.shown.len() <= 3 && !run.shown.starts_with('0')
    });
    (!found.runs.is_empty()).then_some(found)
}

/// The same, among the rows that `close` leaves.
fn search(
    spans: &[TextSpan],
    after: &HashMap<usize, f32>,
    scan: bool,
    close: fn(&Rows, &[Run]) -> Vec<bool>,
) -> Option<Scripts> {
    if spans.len() > MAX_RUNS {
        return None;
    }
    let mut all = runs(spans, after, scan);
    let rows = Rows::of(&mut all);
    let close = close(&rows, &all);
    let mut found = all.iter().any(|run| !run.upper.is_empty());
    if !found && !close.contains(&true) {
        return None;
    }
    let mut groups: Vec<Group> = Vec::new();
    for (_, row) in &rows.rows {
        let mut last: Option<Group> = None;
        for i in row.clone() {
            let run = &all[i];
            if let Some(group) = &mut last {
                let own = &all[group.runs.start];
                let gap = space(all[i - 1].text, group.right, run.left, own.size);
                let other = (run.size - own.size).abs() / own.size;
                let touch = between(gap, TOUCH) && other <= BESIDE;
                // The ink of a sign can stand in the middle of its square, with a
                // lowered run before it: Cl₃·6H₂O.
                let boxed = square(run);
                let start = match boxed {
                    true => (run.left + run.right) * 0.5,
                    false => run.left,
                };
                let parted = || rows.parted(&all, run.row, (group.right, start), own.size);
                if touch && !(boxed && parted())
                    || other <= ALIKE && between(gap, WITHIN) && !parted()
                {
                    group.runs.end = i + 1;
                    group.right = group.right.max(run.right);
                    group.size = group.size.max(run.size);
                    continue;
                }
            }
            groups.extend(last.replace(Group {
                runs: i..i + 1,
                left: run.left,
                right: run.right,
                size: run.size,
            }));
        }
        groups.extend(last);
    }
    for group in &groups {
        let own = &all[group.runs.clone()];
        if !close[own[0].row] {
            continue;
        }
        let signs = || own.iter().flat_map(|run| run.text.chars());
        let ink = signs().filter(|c| !unseen(*c));
        let foreign = |c: char| wide(c) || is_rtl_text(c as u32) || c.is_control();
        let listed = |c: char| c.is_ascii_digit() || ",;-‐–—−()[]".contains(c);
        let most = if ink.clone().take(LISTED).all(listed) {
            LISTED
        } else {
            SIGNS
        };
        if ink.take(most + 1).count() > most
            || !signs().any(|c| c.is_alphanumeric() || sign(c))
            || signs().any(foreign)
            || own.iter().any(|run| music(run.text))
            || phrase(own)
        {
            continue;
        }
        let Some((base, before)) = word(&all, &rows, group) else {
            continue;
        };
        if goes_on(&all, &rows, group, base) {
            continue;
        }
        for i in group.runs.clone() {
            all[i].base = Some((base, before));
        }
        found = true;
    }
    // The rows with numbers of the names before them, and the size of these.
    let mut named: Vec<Option<f32>> = vec![None; rows.rows.len()];
    for group in &groups {
        let own = &all[group.runs.start];
        if let Some((word, false)) = own.base.filter(|(word, _)| own.y > all[*word].y) {
            if affiliation(signs(&all, group)) && name(&all, word) {
                named[own.row] = Some(group.size);
            }
        }
    }
    for group in &groups {
        if all[group.runs.start].base.is_some() || !close[all[group.runs.start].row] {
            continue;
        }
        let base = far(&all, &rows, group, &named);
        let base = base.filter(|word| !goes_on(&all, &rows, group, *word));
        let Some(word) = base else { continue };
        for i in group.runs.clone().chain(letter(&all, &rows, group)) {
            all[i].base = Some((word, false));
        }
        found = true;
    }
    // A slash can stand between the heights of its two numbers, on a line of its
    // own. It is read in the line of the upper one.
    for group in &groups {
        if signs(&all, group).all(slash) && all[group.runs.start].base.is_none() {
            let base = bar(&all, &rows, group);
            for i in group.runs.clone() {
                all[i].base = base;
            }
        }
    }
    let scripts = found.then(|| lines(&all, &groups))?;
    (!scripts.runs.is_empty()).then_some(scripts)
}

/// The line that a run is read in: that of its word, or of the word of that.
fn home(runs: &[Run], mut i: usize) -> usize {
    for _ in 0..4 {
        match runs[i].base {
            Some((base, _)) => i = base,
            None => break,
        }
    }
    runs[i].row
}

/// The text of the page line by line, each raised or lowered run in the line of
/// its word.
fn lines(runs: &[Run], groups: &[Group]) -> Scripts {
    // The groups in the order in which they are read: of two that begin at one
    // place, the lower one first.
    let place = |group: &Group| {
        let first = &runs[group.runs.start];
        let raised = first.base.is_some_and(|(base, _)| first.y > runs[base].y);
        (home(runs, group.runs.start), group.left, raised)
    };
    let mut order: Vec<_> = groups.iter().map(|group| (place(group), group)).collect();
    order.sort_by(|((a, x, up), _), ((b, z, down), _)| {
        a.cmp(b).then(x.total_cmp(z)).then(up.cmp(down))
    });
    let mut out = Scripts::default();
    for line in order.chunk_by(|a, b| a.0 .0 == b.0 .0) {
        let items: Vec<&Group> = line.iter().map(|item| item.1).collect();
        out.line(runs, &items);
    }
    out
}

fn signs<'a>(runs: &'a [Run], group: &Group) -> impl Iterator<Item = char> + Clone + 'a {
    let runs = &runs[group.runs.clone()];
    let signs = runs.iter().flat_map(|run| run.text.chars());
    signs.filter(|c| !unseen(*c))
}

/// Whether a sign is a letter of formulas.
fn greek(c: char) -> bool {
    matches!(c, '\u{370}'..='\u{3ff}' | '\u{1d6a8}'..='\u{1d7cb}')
}

/// Whether two runs have colours that a reader tells apart. Two greys say nothing: an
/// ink with a name of its own, as the black of many papers, is read as a grey.
fn tinted_apart(a: Color, b: Color) -> bool {
    let [a, b] = [a, b].map(|color| [color.r, color.g, color.b]);
    let far = |x: [f32; 3], y: [f32; 3]| x.iter().zip(y).any(|(x, y)| (x - y).abs() > SHADE);
    let tinted = |[r, g, b]: [f32; 3]| far([r, g, b], [g, b, r]);
    far(a, b) && (tinted(a) || tinted(b))
}

/// Whether a group is read on the line of the word before it even if the page does
/// not say so by itself. One nearly as large as its word can be a piece of another
/// row, and behind an operator, a divider or ® stands no index: a number there is
/// that of a fraction. An index has room of its own in the line: a smaller line close
/// to that one has letters above most of itself. The box of a sign, `）`, says nothing.
/// Letters in another colour are a label or an icon beside the word.
fn joins(runs: &[Run], group: &Group, base: usize) -> bool {
    let word = &runs[base];
    let line = runs[base + 1..].iter().take(TRIES);
    let above = line
        .take_while(|run| run.row == word.row)
        .filter(|run| run.text.contains(char::is_alphanumeric));
    let shared = |run: &Run| run.right.min(group.right) - run.left.max(group.left);
    let covered: f32 = above.map(|run| shared(run).max(0.0)).sum();
    let room = covered <= (group.right - group.left) * 0.5;
    let sign = |c: char| ".,;:!?…)]}\"'”’»%‰°′″".contains(c) || half_filled(c);
    let ends = |c: char| c.is_alphanumeric() || sign(c);
    let mut letters = 0;
    let long = signs(runs, group).any(|c| {
        letters = if c.is_alphabetic() { letters + 1 } else { 0 };
        letters > LETTERS
    });
    let label = signs(runs, group).any(char::is_alphabetic)
        && tinted_apart(runs[group.runs.start].color, word.color);
    room && !label
        && group.size <= word.size * SIZE[1]
        && word.text.trim_end().ends_with(ends)
        && signs(runs, group).any(char::is_alphanumeric)
        && !long
}

/// The lower number of a fraction, if a slash and a small number follow this group
/// in its line. The slash can be a run of its own or a sign of one of the numbers,
/// and the lower number can be one group with the text behind it.
fn under(runs: &[Run], items: &[&Group], at: usize, word: &Run) -> Option<usize> {
    let own = items[at];
    let reach = runs[own.runs.start].size * 0.5;
    let mut end = own.right;
    let rest = items[at + 1..].iter().flat_map(|group| group.runs.clone());
    let mut rest = rest.map_while(|i| {
        let gap = runs[i].left - end;
        end = runs[i].right;
        (gap < reach).then_some(i)
    });
    let mut lower = rest.next()?;
    if !signs(runs, own).last().is_some_and(slash) {
        if !runs[lower].text.starts_with(slash) {
            return None;
        }
        if runs[lower].text.chars().all(slash) {
            lower = rest.next()?;
        }
    }
    let run = &runs[lower];
    let number = run.text.chars().all(|c| c.is_numeric() || slash(c));
    (number && run.size <= word.size * SIZE[1]).then_some(lower)
}

/// Runs of one line that are the numbers of a fraction: a raised one, a slash
/// and a small one, or one above the other behind a number or apart from the
/// word. And whether this is the first of them, right behind a whole number.
fn fraction(runs: &[Run], items: &[&Group], at: usize) -> Option<bool> {
    let own = items[at];
    let first = &runs[own.runs.start];
    let (base, before) = first.base?;
    let word = &runs[base];
    if !before && word.text.ends_with(slash) {
        return Some(false);
    }
    if signs(runs, own).all(slash) {
        return Some(false);
    }
    let digits = |c: char| c.is_numeric() || slash(c);
    let number = |group: &Group| signs(runs, group).all(digits);
    let lower = |at: usize| {
        let up = |run: &Run| run.y - word.y > word.size * RAISED[0];
        let upper = number(items[at]) && up(&runs[items[at].runs.start]);
        upper.then(|| under(runs, items, at, word)).flatten()
    };
    if let Some(lower) = lower(at) {
        // Two notes with a slash between them stand on one height.
        let below = first.y - runs[lower].y > word.size * RAISED[0];
        let whole = !before && word.text.ends_with(|c: char| c.is_ascii_digit());
        return Some(whole && below);
    }
    let small = |at: &usize| items[*at].size <= word.size * SIZE[1];
    let pair = || {
        let mut upper = (at.saturating_sub(2)..at).filter(small);
        upper.any(|at| lower(at).is_some_and(|run| own.runs.contains(&run)))
    };
    if number(own) && pair() {
        return Some(false);
    }
    let raised = |run: &Run| run.base.map(|(base, _)| run.y > runs[base].y);
    let near = at.saturating_sub(2)..items.len().min(at + 3);
    let stacked = items[near].iter().any(|other| {
        let from = other.left.max(own.left);
        let apart = (from.min(own.left).min(other.left) - word.right) / word.size;
        let up = raised(&runs[other.runs.start]);
        from < other.right.min(own.right)
            && up.is_some()
            && up != raised(first)
            && (before
                || apart > 0.08
                || number(own) && number(other) && word.text.ends_with(char::is_numeric))
    });
    stacked.then_some(false)
}

impl Scripts {
    /// End a part of a line that begins here in the text, with its first run.
    fn close(&mut self, (part, first): (usize, usize)) -> (usize, usize) {
        let end = self.text.len();
        self.runs[first..]
            .iter_mut()
            .for_each(|run| run.part = part..end);
        if end > part {
            self.parts.push(part);
        }
        (end, self.runs.len())
    }

    /// Append the upper number of a fraction that its font alone draws.
    fn upper(&mut self, run: &Run, upper: Range<usize>) {
        let shown = &run.text[upper];
        let start = self.text.len();
        self.text.push_str(shown);
        self.runs.push(Script {
            raised: true,
            mixed: true,
            shown: shown.to_owned(),
            at: start..self.text.len(),
            after: String::new(),
            line: 0..0,
            part: 0..0,
            before: false,
            bbox: Rect::new(run.left, run.y, run.right - run.left, run.size),
            em: run.size,
        });
    }

    /// Append one line, and its raised and lowered runs to the list.
    fn line(&mut self, runs: &[Run], items: &[&Group]) {
        let line = (self.text.len(), self.runs.len());
        let mut part = line;
        let mut end = items[0].right;
        // The signs since the last letter.
        let mut after = String::new();
        // Letters that are read from right to left stand in another order.
        let bears = items
            .iter()
            .any(|group| runs[group.runs.start].base.is_some());
        let drawn = items.iter().any(|group| {
            let runs = &runs[group.runs.clone()];
            runs.iter().any(|run| !run.upper.is_empty())
        });
        let rtl = |group: &&Group| signs(runs, group).any(|c| is_rtl_text(c as u32));
        let skip = !(bears || drawn) || items.iter().any(rtl);
        // Whether a group is the word before another one.
        let word_of = |group: &Group, script: &Group| {
            let base = runs[script.runs.start].base;
            base.is_some_and(|(word, before)| !before && group.runs.contains(&word))
        };
        for (at, group) in items.iter().enumerate() {
            let own = &runs[group.runs.start];
            // The number of a note belongs to it across the tab, and that of an author to the
            // name across the icon, which is no text.
            let (last, last_but_one) = (at.checked_sub(1), at.checked_sub(2));
            let note = last
                .and_then(|i| runs[items[i].runs.start].base)
                .is_some_and(|(word, before)| before && group.runs.contains(&word));
            let named = [last, last_but_one]
                .into_iter()
                .flatten()
                .any(|i| word_of(items[i], group));
            let next = items.get(at + 1);
            if icon(own.text)
                && last
                    .zip(next)
                    .is_some_and(|(i, next)| word_of(items[i], next))
            {
                continue;
            }
            if group.left - end > own.size * PART && !note && !named {
                part = self.close(part);
            }
            end = end.max(group.right);
            let start = self.text.len();
            let lead = after.clone();
            for run in &runs[group.runs.clone()] {
                let mut from = 0;
                let upper = run.upper.iter().filter(|_| !skip && own.base.is_none());
                for upper in upper {
                    self.text.extend(letters(&run.text[from..upper.start]));
                    self.upper(run, upper.clone());
                    from = upper.end;
                }
                self.text.extend(letters(&run.text[from..]));
            }
            for c in signs(runs, group) {
                match c.is_alphanumeric() {
                    true => after.clear(),
                    false if after.len() < SIGNS * 4 => after.push(c),
                    false => (),
                }
            }
            let Some((base, before)) = own.base.filter(|_| !skip) else {
                continue;
            };
            let share = fraction(runs, items, at);
            if share == Some(false) {
                continue;
            }
            let word = &runs[base];
            // The number before a note or an address keeps its own height: there it
            // has a space before the text. Before a tab it needs none.
            let goes = match before {
                true => word.left - group.right > word.size * BEFORE[1],
                false => share.is_none() && joins(runs, group, base),
            };
            if goes {
                let own = runs[group.runs.clone()].iter();
                self.bases
                    .extend(own.clone().map(|run| (run.span, word.span)));
                if before {
                    let height = |run: &Run| (run.sequence, word.y, (run.y - word.y) / run.size);
                    self.signs.extend(own.map(height));
                }
            }
            if before && goes && on_ground(own, word) {
                continue;
            }
            if word.base.is_some() {
                // A sign on a sign is part of it.
                let last = self.runs[part.1..].last_mut();
                if let Some(last) = last.filter(|last| last.at.end == start) {
                    last.shown.extend(signs(runs, group));
                    last.at.end = self.text.len();
                }
                continue;
            }
            // Before a word, only the mark of a note is no ornament.
            let note = |c: char| "*∗†‡§¶#".contains(c) || c.is_whitespace();
            for run in &runs[group.runs.clone()] {
                let sign = match before {
                    true => run.text.chars().all(note),
                    false => !run.text.contains(char::is_letter_or_digit),
                };
                if sign {
                    let rise = (run.y - word.y) / run.size;
                    self.signs.push((run.sequence, word.y, rise));
                }
            }
            self.runs.push(Script {
                raised: own.y > word.y,
                mixed: share.is_some(),
                shown: signs(runs, group).collect(),
                at: start..self.text.len(),
                after: lead,
                line: 0..0,
                part: 0..0,
                before,
                bbox: Rect::new(group.left, own.y, group.right - group.left, own.size),
                em: word.size,
            });
        }
        self.close(part);
        let end = self.text.len();
        self.runs[line.1..]
            .iter_mut()
            .for_each(|run| run.line = line.0..end);
        if end > line.0 {
            self.text.push('\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs side by side: text, size, height above the line at 700, space before.
    fn page(parts: &[(&str, f32, f32, f32)]) -> Vec<TextSpan> {
        let mut x = 72.0;
        let spans = parts.iter().enumerate().map(|(sequence, part)| {
            let (text, size, rise, gap) = *part;
            x += gap;
            let width = text.chars().count() as f32 * size * 0.5;
            let span = TextSpan {
                text: text.to_owned(),
                bbox: Rect::new(x, 700.0 + rise, width, size),
                font_size: size,
                sequence,
                ..Default::default()
            };
            x += width;
            span
        });
        spans.collect()
    }

    fn shown(spans: &[TextSpan]) -> Vec<(bool, String, String)> {
        let found = find(spans, &HashMap::new()).unwrap_or_default();
        let around = |run: &Script| {
            let text = &found.text[run.part.clone()];
            let at = run.at.start - run.part.start..run.at.end - run.part.start;
            format!(
                "{}[{}]{}",
                &text[..at.start],
                &text[at.clone()],
                &text[at.end..]
            )
        };
        let runs = found.runs.iter();
        runs.map(|run| (run.raised, run.shown.clone(), around(run)))
            .collect()
    }

    /// Whether the page has a fraction behind a whole number, and nothing else.
    fn mixed(spans: &[TextSpan]) -> bool {
        let found = find(spans, &HashMap::new()).unwrap_or_default();
        !found.runs.is_empty() && found.runs.iter().all(|run| run.mixed)
    }

    #[test]
    fn a_small_run_off_the_line_belongs_to_the_word_it_touches() {
        let up = page(&[
            ("about 10", 10., 0., 0.),
            ("3", 7., 3.6, 0.),
            (" cells", 10., 0., 0.),
        ]);
        assert_eq!(shown(&up), [(true, "3".into(), "about10[3]cells".into())]);
        let down = page(&[("H", 10., 0., 0.), ("2", 7., -1.5, 0.), ("O", 10., 0., 0.)]);
        assert_eq!(shown(&down), [(false, "2".into(), "H[2]O".into())]);
        let before = page(&[("1", 7., 3.6, 0.), ("Department", 10., 0., 1.)]);
        assert_eq!(shown(&before), [(true, "1".into(), "[1]Department".into())]);
    }

    #[test]
    fn an_index_belongs_to_the_letter_below_the_accent_before_it() {
        // The accent begins behind its letter and ends beside the index.
        let page = |over, gap| {
            page(&[
                ("as z", 10., 0., 0.),
                (over, 10., 0., gap),
                ("0", 7., -1.5, 0.),
                (" = 1", 10., 0., 1.),
            ])
        };
        let wanted = [(false, "0".to_owned(), "asz[0]1".to_owned())];
        assert_eq!(shown(&page("˜", -4.5)), wanted);
        assert_eq!(shown(&page("ˆ", -3.5)), wanted);
        // A sign behind the letter is no accent, and one apart from it lies on nothing.
        assert_eq!(shown(&page("(", -3.5)), []);
        assert_eq!(shown(&page("˜", 4.)), []);
    }

    #[test]
    fn an_index_with_room_in_the_line_goes_to_its_word() {
        // The runs that the finder tells, and those of them that go to a word.
        let joined = |spans: &[TextSpan]| {
            let found = find(spans, &HashMap::new()).unwrap_or_default();
            let text = |i: usize| spans[i].text.clone();
            let bases = found
                .bases
                .iter()
                .map(|&(run, word)| (text(run), text(word)));
            (found.runs.len(), bases.collect::<Vec<_>>())
        };
        let index = page(&[
            ("(OD", 10., 0., 0.),
            ("600", 7., -2., 0.),
            (" = 0.01)", 10., 0., 0.),
        ]);
        assert_eq!(joined(&index), (1, vec![("600".into(), "(OD".into())]));
        let none: [&[(&str, f32, f32, f32)]; 4] = [
            // the number before an address
            &[("1", 7., 3.6, 0.), ("Department", 10., 0., 1.)],
            // the second line beside an initial
            &[("M", 72., 0., 0.), ("NOTICES", 36., -30., 0.)],
            // the upper number of a fraction
            &[
                ("u −", 10., 0., 0.),
                ("161", 7., 4., 0.),
                ("u", 10., 0., 1.),
            ],
            // nearly as large as its word
            &[("742", 10., 0., 0.), ("762", 9., 4.5, 0.)],
        ];
        for parts in none {
            assert_eq!(joined(&page(parts)), (1, vec![]), "{parts:?}");
        }
        // A smaller line below the last letters of a large one, or behind them.
        let below = |gap: f32| {
            let mut spans = page(&[("Weihn", 27., 0., 0.), ("achten", 27., 0., 0.)]);
            let mut line = page(&[("Jahr!", 17., -12.9, 5. * 13.5 + gap)]);
            line[0].sequence = 2;
            spans.append(&mut line);
            joined(&spans).1.len()
        };
        assert_eq!((below(0.), below(6. * 13.5)), (0, 1));
        // The box of a wide bracket.
        let wide = page(&[
            ("R", 10., 0., 0.),
            ("2", 7., 3.6, 0.),
            ("），", 10., 0., -2.),
        ]);
        assert_eq!(joined(&wide).1.len(), 1);
        // A label in another colour, a number in one, an index in another black and
        // one in an ink that has a name.
        let painted = |text: &str, red: f32, others: f32| {
            let mut spans = page(&[("Khanal", 10., 0., 0.), (text, 7., -2., 0.)]);
            spans[1].color = Color::new(red, others, others);
            joined(&spans).1.len()
        };
        assert_eq!((painted("ID", 1., 0.), painted("ID", 0.14, 0.)), (0, 1));
        assert_eq!((painted("2", 1., 0.), painted("ID", 1., 1.)), (1, 1));
    }

    #[test]
    fn a_phrase_set_letter_by_letter_is_no_index() {
        // Below the word, with a narrow space between its own words.
        let below = |text: &str| {
            let mut parts = vec![("Weihnachten", 27., 0., 0.)];
            let mut gap = 0.;
            for at in 0..text.len() {
                match &text[at..=at] {
                    " " => gap = 3.4,
                    letter => parts.push((letter, 17., -12.9, std::mem::take(&mut gap))),
                }
            }
            shown(&page(&parts)).len()
        };
        assert_eq!(
            (below("und ein gutes"), below("und"), below("a und")),
            (0, 1, 1)
        );
        // One word in two runs.
        let words = page(&[
            ("R", 10., 0., 0.),
            ("a,", 7., -1.5, 0.),
            (" solvent/", 7., -1.5, 0.),
            ("water", 7., -1.5, 0.),
        ]);
        assert_eq!(shown(&words).len(), 1);
    }

    // The rows that have no other one close by are left out.
    #[test]
    fn rows_apart_from_all_others_have_no_script() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        let (mut some, mut none) = (0, 0);
        for _ in 0..4_000 {
            let runs = 2 + next(14);
            let mut parts = Vec::new();
            for _ in 0..runs {
                let text = ["word", "2", "−", "a", "(3)", "H", "and so on", "*"][next(8)];
                let size = [5., 7., 7., 8., 10., 10., 10., 24.][next(8)];
                let line = [0., 0., 0., 9., 12., 14., 30., 60.][next(8)];
                let rise = [0., 0., 0.1, 3.6, -1.5, 5., 6.2, 6.8, 7.9, -5.][next(10)];
                let gap = [0., 0., 0.1, 1., 4., -60.][next(6)];
                parts.push((text, size, rise - line, gap));
            }
            let page = page(&parts);
            let short = find(&page, &HashMap::new());
            let whole = search(&page, &HashMap::new(), false, |rows, _| {
                vec![true; rows.rows.len()]
            });
            assert_eq!(short, whole, "{parts:?}");
            let mut runs = super::runs(&page, &HashMap::new(), false);
            let rows = Rows::of(&mut runs);
            some += usize::from(whole.is_some());
            none += usize::from(rows.close(&runs).contains(&false));
        }
        assert!(some > 1_000 && none > 1_000, "{some} {none}");
    }

    #[test]
    fn letters_count_without_their_accents() {
        let text = |text: &str| letters(text).collect::<String>();
        assert_eq!(text("g´en´erale ˇc ﬁ 10²"), text("générale č fi 102"));
        assert_eq!(text("µg ı´ Ωά ї 한글 漢"), "μgiΩαі한글漢");
    }

    #[test]
    fn the_glyphs_of_one_run_are_one() {
        let set = page(&[
            ("cm", 10., 0., 0.),
            ("−", 7., 3.6, 0.),
            ("1", 7., 3.6, 0.),
            (" and x", 10., 0., 0.),
            ("i", 7., -1.5, 0.),
            ("2", 7., 3.6, -3.5),
        ]);
        let wanted = [
            (true, "−1".to_owned(), "cm[1]andxi2".to_owned()),
            (false, "i".into(), "cm1andx[i]2".into()),
            (true, "2".into(), "cm1andxi[2]".into()),
        ];
        assert_eq!(shown(&set), wanted);
    }

    #[test]
    fn signs_in_a_square_of_their_own_part_no_run() {
        let square = |mut spans: Vec<TextSpan>, signs: &[usize]| {
            for &i in signs {
                spans[i].bbox.width = spans[i].font_size;
            }
            spans
        };
        // The digit stands in the half of the square that the comma leaves.
        let note = page(&[
            ("化学", 10., 0., 0.),
            ("［", 5., 4., -1.3),
            ("1", 5., 4., 2.1),
            ("，", 5., 4., 0.2),
            ("2", 5., 4., 0.3),
            ("］", 5., 4., -0.6),
        ]);
        let note = shown(&square(note, &[1, 3, 5]));
        assert_eq!(note, [(true, "［1，2］".into(), "化学[12]".into())]);
        // And the note itself in that of a bracket or of a stop.
        for before in ["）", "。", "」"] {
            let note = page(&[
                ("HS", 10., 0., 0.),
                (before, 10., 0., 0.),
                ("［", 5., 4., 0.),
                ("11", 5., 4., 2.5),
                ("］", 5., 4., 0.),
                ("等", 10., 0., 2.5),
            ]);
            let note = shown(&square(note, &[1, 2, 4]));
            assert_eq!(note, [(true, "［11］".into(), "HS[11]等".into())]);
        }
        // A label behind the whole square of a stop is none.
        let label = page(&[
            ("時間です", 10., 0., 0.),
            ("。", 10., 0., 0.),
            ("12", 6., 2., 7.),
        ]);
        assert_eq!(shown(&square(label, &[1])), []);
        // The square of the dot begins under the digit, its ink behind it.
        let water = page(&[
            ("FeCl", 10., 0., 0.),
            ("3", 5., -2., 0.),
            ("·", 10., 0., -2.),
            ("6H", 10., 0., 6.),
        ]);
        let water = find(&square(water, &[2]), &HashMap::new()).unwrap();
        assert_eq!(
            (water.text.as_str(), water.runs[0].after.as_str()),
            ("FeCl36H\n", "")
        );
    }

    #[test]
    fn a_sign_on_a_sign_is_part_of_it() {
        let deep = page(&[("n", 10., 0., 0.), ("i", 7., -1.5, 0.), ("1", 5., -2.5, 0.)]);
        assert_eq!(shown(&deep), [(false, "i1".into(), "n[i1]".into())]);
    }

    #[test]
    fn an_index_and_an_exponent_follow_each_other() {
        let mut ion = page(&[
            ("SO", 10., 0., 0.),
            ("4", 7., -1.5, 0.),
            ("2−", 7., 3.6, 0.),
            (" too", 10., 0., 0.),
        ]);
        let wanted = [
            (false, "4".to_owned(), "SO[4]2too".to_owned()),
            (true, "2−".into(), "SO4[2]too".into()),
        ];
        assert_eq!(shown(&ion), wanted);
        // The same with the rise of the file.
        for (at, rise) in [(1, -1.5), (2, 3.6)] {
            ion[at].bbox.y = 700.0;
            ion[at].text_rise = rise / 7.0;
        }
        assert_eq!(shown(&ion), wanted);
    }

    #[test]
    fn half_an_em_counts_at_nearly_the_size_of_the_word() {
        let line = |size, rise| {
            shown(&page(&[
                ("ten", 12., 0., 0.),
                ("3", size, rise, 0.),
                (" of", 12., 0., 0.),
            ]))
        };
        let wanted = [(true, "3".to_owned(), "ten[3]of".to_owned())];
        assert_eq!(line(12.0, 6.0), wanted);
        assert_eq!(line(12.0, 5.0), []);
        // A little smaller than the word: a quarter of an em is enough.
        assert_eq!(line(10.8, 5.0), wanted);
        assert_eq!(line(10.8, 3.2), wanted);
        assert_eq!(line(10.8, 2.0), []);
    }

    #[test]
    fn a_number_that_nothing_else_explains_can_stand_higher() {
        let line = |mark, rise, gap| {
            shown(&page(&[
                ("mars 1970", 12., 0., 0.),
                (mark, 7.6, rise, gap),
                ("; et", 12., 0., 0.),
            ]))
        };
        let wanted = [(true, "1".to_owned(), "mars1970[1]et".to_owned())];
        assert_eq!(line("1", 7.6, 0.), wanted);
        let century = page(&[
            ("aux XVI", 11., 0., 0.),
            ("e", 9., 7., 0.),
            ("et", 11., 0., 3.),
        ]);
        assert_eq!(shown(&century)[0].2, "auxXVI[e]et");
        // A letter, a height, a number of the line above and one apart from the word.
        assert_eq!(line("k", 7.6, 0.), []);
        assert_eq!(line("62.6", 7.6, 0.), []);
        assert_eq!(line("1", 10.5, 0.), []);
        assert_eq!(line("1", 7.6, 4.), []);
        // Text goes on beside it on its own height.
        let beside = page(&[
            ("mars 1970", 12., 0., 0.),
            ("1", 7.6, 7.6, 0.),
            ("of 2019", 7.6, 7.6, 10.),
        ]);
        assert_eq!(shown(&beside), []);
        // The index of a letter of the line above.
        let above = page(&[
            ("x", 12., 10.6, 0.),
            ("0", 7., 8.2, 0.),
            ("or", 12., 0., -15.5),
        ]);
        assert_eq!(shown(&above), [(false, "0".into(), "x[0]".into())]);
    }

    #[test]
    fn the_numbers_of_a_scan_are_listed_and_nothing_is_moved() {
        let mut page = page(&[
            ("in its effect.", 10., 0., 0.),
            ("1", 7., 3.2, 0.),
            ("57", 7., 3.2, 1.),
            ("We say", 10., 0., 4.),
            ("4", 7., 3.2, 0.),
            ("8", 10., 0., 0.5),
            ("and 10", 10., 0., 4.),
            ("3", 7., 3.2, 0.),
            ("and H", 10., 0., 4.),
            ("2", 7., -2., 0.),
            ("1", 7., 3.2, 30.),
            ("Department", 10., 0., 1.),
            ("dl -", 10., 0., 30.),
            ("5", 7., 3.2, 0.),
        ]);
        assert!(!find(&page, &HashMap::new()).unwrap().scan);
        for span in &mut page {
            span.is_invisible = true;
        }
        let found = find(&page, &HashMap::new()).unwrap();
        let numbers: Vec<_> = found.runs.iter().map(|run| &*run.shown).collect();
        assert_eq!((found.scan, numbers), (true, vec!["157", "48"]));
        assert_eq!(&found.text[found.runs[1].at.clone()], "48");
        assert!(found.bases.is_empty() && found.signs.is_empty());
    }

    #[test]
    fn a_list_of_references_can_be_long() {
        let line = |text| {
            shown(&page(&[
                ("in the trials", 10., 0., 0.),
                (text, 7., 3.6, 0.),
                (" of", 10., 0., 0.),
            ]))
        };
        let long = "6,8–10,12,15,16,18,27,30,31,33–37,40,42";
        assert_eq!(line(long)[0].1, long);
        assert_eq!(line("held in the long summer"), []);
        assert_eq!(line(&"1,".repeat(60)), []);
    }

    #[test]
    fn the_number_of_an_author_can_stand_behind_an_icon() {
        // Two names, the second with a gap before its number and something behind it.
        let line = |mark, gap, behind| {
            let found = shown(&page(&[
                ("Ann Lee", 10., 0., 0.),
                ("2,3", 7., 4.4, 0.),
                (", Tom Roe", 10., 0., 0.),
                (mark, 7., 4.4, gap),
                (behind, 10., 0., 0.),
            ]));
            found.last().map(|run| (run.1.clone(), run.2.clone()))
        };
        let wanted = |mark: &str, line: &str| Some((mark.to_owned(), line.to_owned()));
        assert_eq!(line("1", 10., ", May"), wanted("1", "AnnLee23TomRoe[1]May"));
        // Blanks of every kind part the words of a name.
        for blank in ['\u{a0}', '\u{2009}', '\u{3000}'] {
            let own = page(&[
                (&*format!("Ann{blank}Lee"), 10., 0., 0.),
                ("2", 7., 4.4, 0.),
                (&*format!(", Tom{blank}Roe"), 10., 0., 0.),
                ("1", 7., 4.4, 10.),
            ]);
            assert_eq!(shown(&own).len(), 2);
        }
        assert_eq!(line("1*", 10., " "), wanted("1*", "AnnLee23TomRoe[1]"));
        assert_eq!(line("1", 10., " and"), wanted("1", "AnnLee23TomRoe[1]and"));
        // A blank behind a name and nearer to the next word, that word can be no "and".
        let near = |next| {
            let spans = page(&[
                ("Ann Lee", 10., 0., 0.),
                ("1", 7., 4.4, 3.2),
                (next, 10., 0., 2.8),
            ]);
            shown(&spans)[0].2.clone()
        };
        assert_eq!(near("and May"), "AnnLee[1]andMay");
        // The last line of the column beside it, over a narrow gap.
        let beside = page(&[
            ("held by the court", 10., 0., 0.),
            ("25", 7., 4.4, 9.),
            ("and adopted", 10., 0., 0.),
        ]);
        assert_eq!(shown(&beside)[0].2, "[25]andadopted");
        let first = page(&[("2", 7., 4.4, 0.), ("and May", 10., 0., 2.8)]);
        assert_eq!(shown(&first).len(), 1);
        // It touches a word behind it, it stands too far off, or it is no such number.
        assert_eq!(line("1", 10., "Harbour"), wanted("1", "[1]Harbour"));
        assert_eq!(line("1", 18., ", May").unwrap().0, "2,3");
        assert_eq!(line("1.5", 10., ", May").unwrap().0, "2,3");
        // No name stands before it, and no other name has a number.
        let word = page(&[
            ("Ann Lee", 10., 0., 0.),
            ("2,3", 7., 4.4, 0.),
            (", with a margin of", 10., 0., 0.),
            ("1", 7., 4.4, 10.),
        ]);
        assert_eq!(shown(&word).len(), 1);
        let alone = page(&[("Tom Roe", 10., 0., 0.), ("1", 7., 4.4, 10.)]);
        assert_eq!(shown(&alone), []);
        // The file can draw the icon with letters.
        let drawn = page(&[
            ("Ann Lee", 10., 0., 0.),
            ("2,3", 7., 4.4, 0.),
            (", Tom Roe", 10., 0., 0.),
            ("ID", 5., 1., 1.),
            ("1,2", 7., 4.4, 2.),
            (", May", 10., 0., 0.),
        ]);
        let last = shown(&drawn).pop().unwrap();
        assert_eq!((&*last.1, &*last.2), ("1,2", "AnnLee23TomRoe[12]May"));
        // The last letter of the name is a run of its own, and the sign of a letter follows.
        let pieces = page(&[
            ("Ann Lee", 10., 0., 0.),
            ("2", 7., 4.4, 0.),
            (", Tom Puzovi", 10., 0., 0.),
            ("ć", 10., 0., 0.),
            ("1", 7., 4.4, 10.),
            ("✉", 9., 5., 1.),
            (", May", 10., 0., 0.),
        ]);
        let last = shown(&pieces);
        let last = last[1..].iter().map(|run| (&*run.1, &*run.2));
        let wanted = [
            ("1", "AnnLee2TomPuzovic[1]May"),
            ("✉", "AnnLee2TomPuzovic1[]May"),
        ];
        assert_eq!(last.collect::<Vec<_>>(), wanted);
    }

    #[test]
    fn the_piece_of_a_label_is_no_number_of_a_note() {
        let line = |number, size, rise, gap| {
            page(&[(number, size, rise, 0.), ("Fill the bottle", 10., 0., gap)])
        };
        let marked = |spans: &[TextSpan]| shown(spans).len();
        assert_eq!(marked(&line("3", 7., 3.6, 8.)), 1);
        // "STEP" above it, and a year below it.
        for (text, y, size) in [("STEP", 710.6, 6.), ("2021", 700.3, 5.)] {
            let mut spans = line("3", 7., 3.6, 8.);
            spans.push(TextSpan {
                text: text.to_owned(),
                bbox: Rect::new(70., y, 12., size),
                font_size: size,
                sequence: 2,
                ..Default::default()
            });
            assert_eq!(marked(&spans), 0, "{text}");
        }
        // White on a ground of its own. It stays on the line of the text.
        let mut white = line("3", 7., 3.6, 8.);
        white[0].color = Color::new(1., 1., 1.);
        assert_eq!(marked(&white), 0);
        // The number of an item, nearly as large as its text.
        assert_eq!(marked(&line("3)", 8.3, 3.6, 8.)), 0);
        assert_eq!(marked(&line("3)", 7., 3.6, 8.)), 1);
    }

    #[test]
    fn the_signs_before_a_run_and_the_parts_of_its_line() {
        let cells = page(&[
            ("North", 10., 0., 0.),
            ("12.3%)", 10., 0., 30.),
            ("a", 7., 3.6, 0.),
            ("7", 10., 0., 30.),
        ]);
        let found = find(&cells, &HashMap::new()).unwrap();
        let run = &found.runs[0];
        assert_eq!(found.text, "North123a7\n");
        assert_eq!(
            (run.after.as_str(), run.line.clone(), run.part.clone()),
            ("%)", 0..10, 5..9)
        );
        assert!(found.whole(5..9) && found.whole(0..5) && found.whole(9..10));
        assert!(!found.whole(5..10) && !found.whole(6..9));
    }

    #[test]
    fn the_mark_of_a_note_can_stand_a_space_behind_its_word() {
        let line = |mark, gap, next| {
            let mark: (&str, f32, f32, f32) = (mark, 7., 3.6, gap);
            shown(&page(&[
                ("the text", 10., 0., 0.),
                mark,
                ("goes on", 10., 0., next),
            ]))
        };
        assert_eq!(
            line("16", 2.5, 2.5),
            [(true, "16".into(), "thetext[16]goeson".into())]
        );
        // Nearer to the next word, it is the mark of that one: ¹³C.
        assert_eq!(
            line("13", 2.5, 0.),
            [(true, "13".into(), "thetext[13]goeson".into())]
        );
        assert!(
            find(
                &page(&[("a", 10., 0., 0.), ("13", 7., 3.6, 2.5), ("C", 10., 0., 0.)]),
                &HashMap::new()
            )
            .unwrap()
            .runs[0]
                .before
        );
        assert_eq!(line("net", 2.5, 2.5), []);
        // The upper line of δ/δt, and the exponent of a single letter.
        assert_eq!(line("δ", 2.5, 9.), []);
        assert_eq!(line("b", 2.5, 9.).len(), 1);
        let value = page(&[("V", 10., 0., 0.), ("π", 7., 3.6, 2.5)]);
        assert_eq!(shown(&value).len(), 1);
        // The stop that follows is no word.
        let stop = page(&[
            ("the text", 10., 0., 0.),
            ("16", 7., 3.6, 2.5),
            (".", 10., 0., 0.5),
        ]);
        assert_eq!(shown(&stop), [(true, "16".into(), "thetext[16]".into())]);
        // Letters behind a number.
        let mean = |mark| shown(&page(&[("28.81", 10., 0., 0.), (mark, 7., 3.6, 2.5)]));
        assert_eq!(mean("ab"), [(true, "ab".into(), "2881[ab]".into())]);
        assert_eq!(mean("net"), []);
        assert_eq!(line("16", 5., 5.), []);
    }

    #[test]
    fn the_number_of_a_note_stands_a_tab_before_it() {
        let note = |mark, rise, tab| {
            shown(&page(&[
                (mark, 6.5, rise, 0.),
                ("17 CFR 240.17", 10., 0., tab),
            ]))
        };
        let text = "[28]17CFR24017";
        assert_eq!(note("28", 3.3, 25.), [(true, "28".into(), text.into())]);
        assert_eq!(note("*", 3.3, 25.).len(), 1);
        assert_eq!(note("a", 3.3, 8.).len(), 1);
        assert_eq!(note("(1)", 3.3, 25.).len(), 1);
        assert_eq!(note("②", 3.3, 25.).len(), 1);
        // Another column, the number of a list, a letter of a formula, and a lowered
        // number.
        assert_eq!(note("28", 3.3, 35.), []);
        assert_eq!(note("28", 1.5, 25.), []);
        assert_eq!(note("a", 3.3, 25.), []);
        assert_eq!(note("j=1", 3.3, 8.), []);
        assert_eq!(note("0.1", 3.3, 8.), []);
        assert_eq!(note("L", 3.3, 8.), []);
        assert_eq!(note("2019", 3.3, 8.), []);
        assert_eq!(note("28", -1.5, 25.), []);
        // Behind other text the number does not open the line.
        let inside = page(&[
            ("the text", 10., 0., 0.),
            ("28", 6.5, 3.3, 8.),
            ("17 CFR 240.17", 10., 0., 8.),
        ]);
        assert_eq!(shown(&inside), []);
        // Another cell of the row stands between them, or is all that follows.
        let cells = page(&[
            ("48", 6.5, 3.3, 0.),
            ("37", 7., -0.5, 10.),
            ("BARBER JR", 10., 0., 2.),
        ]);
        assert_eq!(shown(&cells), []);
        for (size, next) in [(6.5, "40"), (9., "EN")] {
            let number = page(&[("45", size, 5., 0.), (next, 10., 0., 20.)]);
            assert_eq!(shown(&number), []);
        }
        // Two prices, or two columns of notes.
        let row = |space| {
            shown(&page(&[
                ("12", 6.5, 3.3, 0.),
                ("24", 6.5, 3.3, space),
                ("Ginger beer", 10., 0., 20.),
            ]))
        };
        assert_eq!((row(40.).len(), row(120.).len()), (0, 1));
        let quoted = page(&[("6", 6.5, 3.3, 0.), ("„Kreditwesengesetz“", 10., 0., 20.)]);
        assert_eq!(shown(&quoted).len(), 1);
    }

    #[test]
    fn a_number_in_brackets_of_its_own() {
        let note = page(&[
            ("the Commission (", 10., 0., 0.),
            ("2", 5.4, 3.4, 0.),
            (") and", 10., 0., 0.),
        ]);
        assert_eq!(
            shown(&note),
            [(true, "2".into(), "theCommission[2]and".into())]
        );
        let open = page(&[("the Commission (", 10., 0., 0.), ("2", 5.4, 3.4, 0.)]);
        assert_eq!(shown(&open), []);
    }

    #[test]
    fn a_number_beside_a_slash_is_not_always_part_of_a_fraction() {
        let speed = page(&[
            ("5 m", 10., 0., 0.),
            ("2", 7., 3.6, 0.),
            ("/s", 10., 0., 0.),
        ]);
        assert_eq!(shown(&speed), [(true, "2".into(), "5m[2]s".into())]);
        let share = page(&[
            ("T", 10., 0., 0.),
            ("12", 7., -1.5, 0.),
            ("/T", 10., 0., 0.),
            ("0", 7., -1.5, 0.),
        ]);
        let wanted = [
            (false, "12".into(), "T[12]T0".into()),
            (false, "0".into(), "T12T[0]".into()),
        ];
        assert_eq!(shown(&share), wanted);
        let half = page(&[
            ("add 2", 10., 0., 0.),
            ("1/", 6., 3.5, 0.),
            ("2", 6., -1.5, 0.),
        ]);
        assert!(mixed(&half));
        let notes = page(&[
            ("add 20", 10., 0., 0.),
            ("1", 6., 3.5, 0.),
            ("/", 6., 3.5, 0.2),
            ("2", 6., 3.5, 0.2),
        ]);
        assert!(!mixed(&notes));
    }

    #[test]
    fn a_fraction_behind_a_whole_number_is_told_from_it() {
        let own = |word: &str, bar: (&str, f32, f32), low: f32| {
            let line = [
                (word, 10., 0., 0.),
                ("1", 6., 3.5, 0.),
                (bar.0, bar.1, bar.2, 0.),
                ("3", 6., low, 0.),
            ];
            mixed(&page(&line))
        };
        // The slash is as large as the words, or as small as the numbers.
        assert!(own("up to 33", ("\u{2044}", 10., 0.), 0.));
        assert!(own("up to 33", ("/", 6., 0.), 0.));
        assert!(own("2", ("/", 10., 0.), -1.5));
        assert!(!own("up to x", ("/", 10., 0.), 0.));
        assert!(!own("up to 33", ("/", 10., 0.), 3.5));
    }

    #[test]
    fn a_fraction_can_be_one_run_with_the_text_behind_it() {
        let own = |rest: &[(&str, f32, f32, f32)]| {
            let whole = [("up to 19", 10., 0., 0.)];
            mixed(&page(&[&whole, rest].concat()))
        };
        assert!(own(&[
            ("1/", 6., 3.5, 0.),
            ("2", 8., 0., 0.),
            ("x39", 9., 0., 0.)
        ]));
        // The slash stands between the two heights, on a line of its own.
        let bar = |rise, low| {
            [
                ("1", 6., 4.5, 0.),
                ("/", 9., rise, 0.),
                ("2", 6., low, 0.),
                ("x39", 10., 0., 0.),
            ]
        };
        assert!(own(&bar(1.5, 0.)));
        assert!(own(&bar(0., 0.)));
        assert!(!own(&bar(4.5, 4.5)));
        // A word behind the slash is no number.
        assert!(!own(&[
            ("1/", 6., 3.5, 0.),
            ("x", 8., 0., 0.),
            ("39", 9., 0., 0.)
        ]));
    }

    #[test]
    fn the_digits_of_a_font_for_fractions_are_known_by_their_width() {
        // The page draws each digit 0.5 em wide elsewhere.
        let page = |text: &str, widths: &[f32], all: &str| {
            let span = |text: &str, widths: Vec<f32>, sequence| TextSpan {
                text: text.to_owned(),
                bbox: Rect::new(72., 700. - 40. * sequence as f32, 90., 10.),
                font_size: 10.,
                char_widths: widths.into_iter().map(|width| width * 10.).collect(),
                sequence,
                ..Default::default()
            };
            let spans = [
                span(text, widths.to_vec(), 0),
                span(all, vec![0.5; all.len()], 1),
            ];
            let found = find(&spans, &HashMap::new()).unwrap_or_default();
            assert!(found.runs.iter().all(|run| run.mixed && run.raised));
            let runs = found.runs.iter();
            runs.map(|run| format!("{}[{}]", &found.text[..run.at.start], run.shown))
                .collect::<Vec<_>>()
        };
        let own = |text: &str, widths: &[f32]| page(text, widths, "0123456789/");
        let (big, low, bar) = (0.5, 0.34, 0.16);
        assert_eq!(own("17/8", &[big, low, bar, low]), ["1[7]"]);
        assert_eq!(
            own(" 215/16", &[0.25, big, low, low, bar, low, low]),
            ["2[15]"]
        );
        // One glyph has all of the fraction: its signs share one width.
        assert_eq!(own("81/8", &[big, 0.25, 0.25, 0.25]), ["8[1]"]);
        // These are fractions of large digits, or without a whole number.
        assert!(own("17/8", &[big, big, 0.28, big]).is_empty());
        assert!(own("17/8", &[big, low, bar, big]).is_empty());
        assert!(own("17/8", &[low, low, bar, low]).is_empty());
        assert!(own("7/8", &[low, bar, low]).is_empty());
        // A 1 is narrow in many fonts.
        assert!(page("21/11", &[big, low, bar, low, low], "023").is_empty());
        assert!(own("21/11", &[big, low, bar, low, low]).is_empty());
        // One digit that the page has in both widths is enough, and a narrower one
        // than the 1 before it is no plain digit in any case.
        let sixteen = [big, big, low, low, bar, low, low];
        assert_eq!(page("1215/16", &sixteen, "0236"), ["12[15]"]);
        assert!(page("1215/16", &sixteen, "023").is_empty());
        assert_eq!(page("17/8", &[big, low, bar, low], "023"), ["1[7]"]);
        // The font has a slim 1 as well, as wide as the slash of a date.
        assert_eq!(own("117/8", &[0.41, 0.41, low, bar, low]), ["11[7]"]);
        assert!(own("21/1/2026", &[big, 0.4, 0.4, 0.4, 0.4, big, big, big, big]).is_empty());
        // All of a number in narrow letters.
        assert!(own("103/8", &[0.4, 0.42, low, bar, low]).is_empty());
        // Nothing tells the width of each sign.
        assert!(own("17/8", &[]).is_empty());
    }

    #[test]
    fn glyphs_of_two_fonts_and_without_ink() {
        let set = page(&[
            ("cm", 10., 0., 0.),
            ("\u{ad}", 10., 0., -3.),
            ("−", 7.9, 3.6, -2.),
            ("1", 7.3, 3.6, 0.),
        ]);
        assert_eq!(shown(&set), [(true, "−1".into(), "cm[1]".into())]);
        let cells = page(&[
            ("CD20", 10., 0., 0.),
            ("-", 7., 4.4, 0.),
            ("CD14", 10., 0., 0.),
        ]);
        assert_eq!(shown(&cells), [(true, "-".into(), "CD20[]CD14".into())]);
    }

    #[test]
    fn a_rise_of_the_file_counts_at_any_size() {
        let mut set = page(&[("about 10", 10., 0., 0.), ("3", 10., 0., 0.)]);
        assert_eq!(shown(&set), []);
        set[1].text_rise = 0.33;
        assert_eq!(shown(&set), [(true, "3".into(), "about10[3]".into())]);
    }

    #[test]
    fn what_is_no_script() {
        let none: [&[(&str, f32, f32, f32)]; 15] = [
            // sheet music
            &[("œ", 20., 0., 0.), ("j", 16., 6., 0.)],
            &[("J", 20., 0., 0.), ("œ", 16., 6., 0.)],
            // words below a heading, and a phrase
            &[("Heading", 12., 0., 0.), ("and a tail", 12., -6., 0.)],
            &[("Total", 10., 0., 0.), ("in all of", 7., 4., 0.)],
            // small capitals, and a run hardly off the line
            &[("J", 10., 0., 0.), ("OHN", 8., 0., 0.)],
            &[("J", 10., 0., 0.), ("OHN", 8., 0.5, 0.)],
            // the first line beside an initial
            &[("T", 30., 0., 0.), ("he first of", 10., 12., 0.)],
            // a label beside a word, and the line above
            &[("Total", 10., 0., 0.), ("net", 7., 4., 5.)],
            &[("Total", 10., 0., 0.), ("net", 7., 8., 0.)],
            &[
                ("Total", 10., 0., 0.),
                ("net", 7., 4., 5.),
                ("of", 10., 0., 3.),
            ],
            // small print that goes on
            &[
                ("Total", 10., 0., 0.),
                ("in dollars", 7., 4., 0.),
                ("and cents", 7., 4., 3.),
            ],
            // fractions
            &[
                ("x", 10., 0., 0.),
                ("1", 6., 3.5, 0.),
                ("/", 10., 0., 0.),
                ("2", 6., -1.5, 0.),
            ],
            &[
                ("(", 10., 0., 0.),
                ("1", 6., 3.5, 0.),
                ("/", 10., 0., -1.),
                ("16", 6., -1.5, -1.),
            ],
            &[("2", 10., 0., 0.), ("1", 6., 3.5, 0.), ("2", 6., -3.5, -3.)],
            &[
                ("x", 10., 0., 0.),
                ("a", 7., 4., 1.2),
                ("b", 7., -3.5, -3.5),
            ],
        ];
        for parts in none {
            assert_eq!(shown(&page(parts)), [], "{parts:?}");
        }
        let mut scan = page(&[("about 10", 10., 0., 0.), ("3", 7., 3.6, 0.)]);
        scan.iter_mut().for_each(|span| span.is_invisible = true);
        assert_eq!(shown(&scan), []);
    }

    #[test]
    fn many_runs_at_one_place_cost_no_more_than_a_few() {
        let many = |i: usize| {
            let mut span = page(&[("a", 10., 0., 0.)]).remove(0);
            span.bbox.y += (i % 5_000) as f32 * 0.001;
            span.font_size = if i.is_multiple_of(2) { 10.0 } else { 7.0 };
            span
        };
        // One page against four with a quarter of its runs: a look at all runs for each run would take
        // four times as long. The shortest of three says least about what else the machine does.
        let time = |runs: usize, pages: usize| {
            let spans: Vec<TextSpan> = (0..runs).map(many).collect();
            let once = |_| {
                let start = std::time::Instant::now();
                (0..pages).for_each(|_| drop(find(&spans, &HashMap::new())));
                start.elapsed()
            };
            (0..3).map(once).min().unwrap()
        };
        let (one, four) = (time(MAX_RUNS, 1), time(MAX_RUNS / 4, 4));
        assert!(one < 2 * four, "{one:?} for one page, {four:?} for four");
    }
}
