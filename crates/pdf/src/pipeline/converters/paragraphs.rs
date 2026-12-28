//! Where a paragraph begins, told from the lines of its own column.
//!
//! The size of the letters says little about it: a text can be set with double spacing. So the
//! step to a line is measured against the step of lines that surely go on, and a line that its
//! writer has set in, or has not put on the line above although there was room, begins a
//! paragraph also where all lines are equally far apart.
mod floats;

use super::contents::{leaders, values};
use super::marks::is_note;
use super::{is_cjk_char, register, sections};
use crate::layout::TextSpan;
use crate::pipeline::OrderedTextSpan;
use crate::text::ideographs;
use doctwill_core::letters::Letter;

pub(super) use floats::clear;

/// Lines above and below a line that are asked for the usual step.
const NEAR: usize = 12;
/// Lines above and below a line that show the edge of the column.
const EDGE: usize = 5;
/// The width of the shortest line that can fill a column, in sizes of its letters.
const SHORT: f32 = 8.;
/// The width of a long word. A line ends at most that far before the edge if the next word is too long.
const WORD: f32 = 6.;
/// The letters that a title can have.
pub(super) const TITLE: usize = 200;
/// The lines that an entry of a table of contents can have above the one with its number.
const ENTRY: usize = 4;
/// So many entries around a line show that none of them begins in small letters.
const ENTRIES: usize = 3;
/// How far the lines of an item can hang behind its sign, in sizes of their letters.
const HANG: f32 = 6.;
/// How far the first line of a paragraph can be set in, in sizes of its letters.
const INDENT: f32 = 3.;
/// The letters that a label before an item can have.
const LABEL: usize = 8;
/// The lines on each side of the edge of a column that are asked for the language of its text, the
/// small words that tell it, and those of a text that has most small words of its language.
const PAGE: usize = 40;
const WORDS: u32 = 12;
const MANY: u32 = 48;
/// The letters of a sign that leaders part from what it stands for.
const SIGN: usize = 4;
/// The number of a note is smaller than its text by this much.
const NOTE: f32 = 0.85;
/// The lines before and behind one in the order of reading that can be its neighbours in print.
const REACH: usize = 400;
/// The lines that go on in other letters where these say nothing about the end of a title.
const JUMPS: usize = 3;
/// The words of a justified line that stand as far apart as columns do. No page has room for more.
const APART: usize = 32;
/// The middle dots of Japanese and Korean. Inside a name none of them may stand at the beginning of
/// a line, so there it is the sign of an item.
pub(super) const DOTS: [char; 3] = ['・', '･', 'ㆍ'];

/// What the lines of a column say about a line and the one above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// It stands further below than the lines that go on: a paragraph begins.
    Far,
    /// It stands as near as those and begins a paragraph all the same, unless a tag or a list
    /// makes one of the two lines.
    Edge,
    /// The line above ends an entry of a table of contents with the number of its page, or this one
    /// begins such an entry or an item behind a middle dot.
    Entry,
    /// It begins the next entry of a list: its number counts on from the one before.
    Next,
    /// Nothing shows that a paragraph begins.
    On,
    /// It goes on by its words as well: the line above is full and ends in mid-sentence.
    Sure,
    /// They say nothing.
    Open,
}

impl Turn {
    /// Whether nothing shows that a paragraph begins.
    fn goes_on(self) -> bool {
        matches!(self, Self::On | Self::Sure | Self::Open)
    }
}

/// A line in its column.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    pub(super) turn: Turn,
    /// Its letters are as large as those of the line above.
    pub(super) alike: bool,
    /// It goes on with the line above in the same letters.
    pub(super) on: bool,
    /// The line above is the first one of its paragraph.
    pub(super) second: bool,
    /// It is part of a text that is longer than a title.
    pub(super) running: bool,
    /// Whether the line above had no room for the first letter of this one.
    pub(super) full: bool,
    /// It begins with a number that belongs to a sentence, as that of a day does: "on the | 14. May".
    pub(super) in_sentence: bool,
    /// The line above ends with a comma, so this one is part of its sentence. A title in larger
    /// letters can stand below the end of a column.
    pub(super) amid: bool,
}

/// A printed line. For a text that is read from the right its places are mirrored.
#[derive(Debug)]
struct Line {
    /// Its first run.
    first: usize,
    x0: f32,
    x1: f32,
    /// The base line and the size of its longest run, and the letters of that. Where a number in
    /// letters of that size is raised, the whole line stands lower: `top` is the base line of those.
    y: f32,
    top: f32,
    em: f32,
    most: usize,
    count: usize,
    /// The width of its first word, and whether the next run can go on with that word.
    word: f32,
    open: bool,
    /// The room that its first letter would have needed on the line above, in sizes of the letters.
    needs: f32,
    rtl: bool,
    /// Whether it begins in small letters, and not with the letter of an item.
    small: bool,
    ended: bool,
    /// A calculation between two lines of prose, or the continuation
    /// of a sentence whose line begins with a year.
    calculation: bool,
    year: bool,
    /// Whether it begins with a letter, and whether it ends with a hyphen behind one.
    letter: bool,
    hyphen: bool,
    /// Whether it begins in bold letters and has no others, whether its last letter is bold, and
    /// whether it has a letter at all: the sign or the number of an item can be in other type than
    /// its text.
    bold: (bool, bool),
    tail: bool,
    lettered: bool,
    comma: bool,
    /// Whether it begins and ends in a script that is written without blanks, and whether it has a
    /// comma or a full stop, in such a script one of its own.
    cjk: (bool, bool),
    stops: bool,
    /// Whether it begins with a letter of another script that has no small letters, and whether its
    /// last letter is of a script without them.
    bare: (bool, bool),
    /// Whether leaders stand behind its last word, and a number behind them.
    leaders: (bool, bool),
    /// How many rows of leaders stand between its words, and whether one stands behind a sign that it
    /// begins with, as in "kV ........ kilovolt".
    rows: usize,
    sign: bool,
    /// Whether it begins with a middle dot of Japanese or Korean, and whether with a number that has
    /// a ring or brackets of its own.
    dot: bool,
    ring: bool,
    /// Whether it begins with the sign, the number or a label of an item.
    signed: bool,
    /// What it says for an index.
    words: register::Words,
    /// The number that it begins with as the entries of a list do, or as a note does: that one stands
    /// raised in smaller letters and has the sign `^` here. One in a field of its own, as the number
    /// of a page before a title, has the sign of a tab. `lone` is a number that can be one of these,
    /// with its height on the page.
    number: Option<(char, u32)>,
    lone: Option<(u32, f32)>,
    /// The number of the clause that begins with it, and whether small letters follow it.
    clause: Vec<u16>,
    small_clause: Option<bool>,
    /// Whether it has nothing but a number and the signs around it.
    only: bool,
    /// Its first letters, if they can be the number of a part of a law: "第三条 ".
    law: String,
    /// Whether that number has a stop, as the one of a day has, and a word behind it.
    day: bool,
    /// Whether it begins as only the middle of a sentence does, and whether it ends so.
    inner: (bool, bool),
    /// Its small words, each as one bit.
    small_words: [u64; 4],
}

/// A sign of Chinese or Japanese. Between the words of Korean stand blanks.
fn han(c: char) -> bool {
    is_cjk_char(c) && !('\u{ac00}'..='\u{d7af}').contains(&c)
}

/// The text of an item in Chinese or Japanese behind its number: the comma in "三、" and "12、" is
/// none of the text.
fn unnumbered(text: &str) -> &str {
    let number = |c: char| c.is_numeric() || "一二三四五六七八九十百".contains(c);
    let rest = text.trim_start_matches(number);
    let rest = (rest.len() < text.len()).then(|| rest.strip_prefix('、'));
    rest.flatten().unwrap_or(text)
}

/// A letter of a script that has no small ones.
pub(super) fn caseless(c: char) -> bool {
    c.is_letter() && !c.is_lowercase() && !c.is_uppercase()
}

/// Whether most letters of a text are of a script without capitals, which tells less about its words.
pub fn mostly_caseless(text: &str) -> bool {
    let bare = text.chars().filter(|&c| caseless(c)).count();
    2 * bare > text.chars().filter(|c| c.is_alphabetic()).count()
}

/// A blank where a line can be broken.
fn blank(c: &char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{2007}' | '\u{202f}')
}

/// A run of letters as the lines of its column see it.
#[derive(Clone, Copy, Debug)]
pub struct Run<'a> {
    text: &'a str,
    x0: f32,
    x1: f32,
    y: f32,
    em: f32,
    /// How much higher than `y` it was printed.
    rise: f32,
    bold: bool,
    /// The width of its first word, and whether the next run can go on with that word.
    word: f32,
    open: bool,
    /// The blank behind that word.
    apart: f32,
}

impl<'a> Run<'a> {
    /// A run from `x.0` to `x.1` on the base line `y`, with its blanks. `width` tells how wide some
    /// of its letters are: from which one on, and how many.
    pub fn new(
        text: &'a str,
        x: (f32, f32),
        y: f32,
        em: f32,
        bold: bool,
        width: impl Fn(usize, usize) -> f32,
    ) -> Self {
        let count = text.chars().count();
        let lead = text.chars().take_while(blank).count();
        let tail = text.chars().rev().take_while(blank).count();
        let mut rest = text.chars().skip(lead);
        let word = match rest.next() {
            Some(c) if han(c) => 1,
            _ => 1 + rest.take_while(|c| !blank(c)).count(),
        };
        let blanks = text.chars().skip(lead + word).take_while(blank).count();
        Self {
            text: text.trim(),
            apart: width(lead + word, blanks),
            x0: x.0 + width(0, lead),
            x1: x.1 - width(count - tail, tail),
            y,
            em,
            rise: 0.,
            bold,
            word: width(lead, word),
            open: lead + word >= count,
        }
    }

    pub fn of(s: &'a TextSpan) -> Self {
        let count = s.text.chars().count();
        let known = s.char_widths.len() == count;
        let width = |from: usize, n: usize| -> f32 {
            if known {
                s.char_widths[from.min(count)..(from + n).min(count)]
                    .iter()
                    .sum()
            } else {
                s.bbox.width * n as f32 / count.max(1) as f32
            }
        };
        // The text layer of a scan places each word by itself, and its runs are given too wide.
        let end = if known && s.is_invisible {
            width(0, count)
        } else {
            s.bbox.width
        };
        let x = (s.bbox.x, s.bbox.x + end);
        let bold = s.font_weight.is_bold();
        let run = Self::new(&s.text, x, s.bbox.y, s.font_size, bold, width);
        // The places of the letters tell how wide a blank is that the file only leaves.
        let apart = || {
            let word = run.text.chars().take_while(|c| !blank(c)).count();
            let lead = s.text.chars().take_while(blank).count();
            let behind = lead + word;
            let blanks = s.text.chars().skip(behind).take_while(blank).count();
            let next = s.char_x_offsets.get(behind + blanks)?;
            let last = behind.checked_sub(1)?;
            Some(next - s.char_x_offsets.get(last)? - width(last, 1))
        };
        let known = s.char_x_offsets.len() == count;
        let apart = known.then(apart).flatten().unwrap_or(run.apart);
        Self {
            rise: s.text_rise * s.font_size,
            apart,
            ..run
        }
    }
}

/// The signs that can stand behind the last sign of a sentence or behind a comma.
fn close(c: char) -> bool {
    c.is_whitespace() || "\"'”’»)]」』）".contains(c)
}

/// Whether a text ends a sentence, also with a quotation mark, a bracket or the number of a note
/// behind its last sign.
pub(super) fn ends(text: &str) -> bool {
    let full = |c: char| ".!?。！？؟۔।".contains(c);
    let text = text.trim_end_matches(close);
    let noted = text.trim_end_matches(|c: char| close(c) || c.is_numeric());
    // The stop within "4.2" is none.
    let decimal = |text: &str| text.ends_with(|c: char| c.is_ascii_digit());
    text.ends_with(|c| full(c) || ":;…：；".contains(c))
        || (noted.strip_suffix(full)).is_some_and(|rest| !decimal(rest))
}

/// Whether a text begins as no paragraph does, with a comma, a closing sign or a sign between two
/// numbers, or as hardly one does, with a bracket. The label of an item can stand in one, and so can
/// the number of an entry in a list of books.
fn within(text: &str) -> bool {
    let sign = |c: char| ",;:!?)]}%=≤≥±×、，。；：）］」』】".contains(c);
    let word = text.split(char::is_whitespace).next().unwrap_or(text);
    let aside = word
        .strip_prefix(['(', '[', '（', '［'])
        .is_some_and(|rest| {
            let name = rest.trim_end_matches([')', ']', '）', '］']);
            let roman = |c: char| "ivxlcIVXLC".contains(c);
            let label = name.chars().count() <= 3 || name.chars().all(roman);
            let plain = name.chars().all(|c| c.is_alphanumeric() || c == '.');
            name.len() == rest.len() || !(label && plain)
        });
    text.starts_with(sign) || aside
}

/// Whether a text ends as no paragraph does, with a comma or with a word of up to three small
/// letters: such words are articles, prepositions and conjunctions. The last letters of a word can
/// be `torn` from it.
pub(super) fn unfinished(text: &str, torn: bool) -> bool {
    let word = text.rsplit(char::is_whitespace).next().unwrap_or(text);
    let whole = !torn || word.len() < text.len();
    word.ends_with([',', '，', '、', '،'])
        || whole && (1..=3).contains(&word.chars().count()) && word.chars().all(char::is_lowercase)
}

/// The words of up to three small letters in a text, each as one of 256 bits. The articles and the
/// prepositions of a language are among them.
fn small_words(text: &str) -> [u64; 4] {
    let mut words = [0; 4];
    let (mut hash, mut count) = (0_u32, 0);
    for c in text.chars().chain([' ']) {
        if c.is_lowercase() {
            hash = (hash ^ c as u32).wrapping_mul(0x9e37_79b1);
            count += 1;
        } else if c.is_letter() {
            count = 4;
        } else {
            if (1..4).contains(&count) {
                words[(hash >> 30) as usize] |= 1 << (hash >> 24 & 63);
            }
            (hash, count) = (0, 0);
        }
    }
    words
}

fn ring(c: char) -> bool {
    matches!(c, '①'..='⒛' | '⓪'..='⓿' | '❶'..='➓' | '㈠'..='㈩' | '㊀'..='㊉')
}

/// Whether a text begins with the letter or the small Roman number of an item, as "b)" and "(iv)"
/// are. The lists of Word have an "o" for a circle, which is a run of its own.
fn counted(text: &str) -> bool {
    let word = text.split(char::is_whitespace).next().unwrap_or(text);
    let Some(name) = word.strip_suffix(['.', ')']) else {
        return text == "o";
    };
    match name.strip_prefix('(').unwrap_or(name).as_bytes() {
        [letter] => letter.is_ascii_lowercase(),
        name => (2..=5).contains(&name.len()) && name.iter().all(|b| b"ivxlc".contains(b)),
    }
}

/// Whether a text begins with the sign, the number or a short label of an item, such as "M1:".
fn signed(text: &str) -> bool {
    let word = text.split(char::is_whitespace).next().unwrap_or(text);
    let label = word.strip_suffix(['.', ':', ')']).is_some_and(|name| {
        let name = name.strip_prefix('(').unwrap_or(name);
        (1..=LABEL).contains(&name.chars().count()) && name.chars().all(char::is_alphanumeric)
    });
    let digit = |c: char| c.is_ascii_digit();
    let section = word.contains('.') && word.starts_with(digit);
    label
        || section && word.chars().all(|c| c == '.' || digit(c))
        || text == "o"
        || super::marks::sign(text).is_some()
        || text.starts_with(ring)
        || unnumbered(text).len() < text.len()
}

/// The ordinal of a right-to-left item. Compare neighboring markers at the
/// mirrored right edge while keeping the original script in the output.
fn rtl_ordinal(text: &str, open: Option<char>) -> Option<(char, u32)> {
    let first = text.chars().next()?;
    let zero = match first {
        '٠'..='٩' => Some('٠'),
        '۰'..='۹' => Some('۰'),
        _ => None,
    };
    let (value, rest) = if let Some(zero) = zero {
        let mut value = 0;
        let mut rest = text;
        for c in text.chars().take(3) {
            let digit = (c as u32).wrapping_sub(zero as u32);
            if digit >= 10 {
                break;
            }
            value = value * 10 + digit;
            rest = &rest[c.len_utf8()..];
        }
        (value, rest)
    } else {
        // Skip final letter forms in Hebrew. In Arabic the traditional
        // numbering order differs from the alphabet printed in dictionaries.
        if !text[first.len_utf8()..].starts_with(['.', ')', ']']) {
            return None;
        }
        let alphabet = match first {
            'א'..='ת' => "אבגדהוזחטיכלמנסעפצקרשת",
            'ء'..='ي' => "ابجدهوزحطيكلمنسعفصقرشتثخذضظغ",
            _ => return None,
        };
        let letter = if first == 'أ' { 'ا' } else { first };
        let ordinal = alphabet.chars().position(|c| c == letter)?;
        let base = alphabet.chars().next()? as u32;
        (base + ordinal as u32, &text[first.len_utf8()..])
    };
    let mut rest = rest.chars();
    let sign = rest.next()?;
    let paired = matches!(
        (open, sign),
        (None, '.' | ')') | (Some('('), ')') | (Some('['), ']')
    );
    (paired && rest.next().is_none_or(char::is_whitespace)).then_some((open.unwrap_or(sign), value))
}

/// The number of an entry in a list and the sign behind it: "12.", "12)", "(12)" and "[12]". The number
/// before a decimal point is none.
fn numbered(text: &str) -> Option<(char, u32)> {
    let open = text.chars().next().filter(|c| matches!(c, '[' | '('));
    let rest = &text[open.map_or(0, char::len_utf8)..];
    if rest.as_bytes().first().is_some_and(|b| !b.is_ascii()) {
        return rtl_ordinal(rest, open);
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let mut behind = rest[digits..].chars();
    let close = behind.next()?;
    let whole = match (open, close) {
        (Some('['), ']') => digits <= 4,
        (Some('('), ')') | (None, ')') => digits <= 3,
        (None, '.') => digits <= 3 && behind.next().is_none_or(|c| !c.is_ascii_digit()),
        _ => false,
    };
    let sign = open.unwrap_or(close);
    (whole && digits > 0).then(|| Some((sign, rest[..digits].parse().ok()?)))?
}

/// The sign of a number that stands in a field of its own before a text: that of a tab before a title, and
/// another one before a text that goes on in small letters.
fn field(text: &str) -> char {
    let small = text.trim_start().starts_with(char::is_lowercase);
    if small {
        '\u{b}'
    } else {
        '\t'
    }
}

/// A number that is all of a text, as that of a note is.
fn lone(text: &str) -> Option<u32> {
    let digits = (1..=3).contains(&text.len()) && text.bytes().all(|c| c.is_ascii_digit());
    digits.then(|| text.parse().ok())?
}

/// The letters of the longest number of a part of a law, with what stands right behind it.
const LAW: usize = 16;

/// Whether the first letter of a text is a small one, if it has a letter.
fn small_letter(text: &str) -> Option<bool> {
    text.chars()
        .find(|c| c.is_alphabetic())
        .map(char::is_lowercase)
}

/// Whether a text begins with a number, a stop and a word: "14. May", "2. (second)".
fn day(text: &str) -> bool {
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let words = rest.strip_prefix('.').map(str::trim_start);
    rest.len() < text.len()
        && words.is_some_and(|words| words.starts_with(|c: char| c == '(' || c.is_alphabetic()))
}

/// How many rows of leaders stand between the words of a text, and the letters before the first one.
fn rows(text: &str) -> (usize, Option<usize>) {
    match text.find("....") {
        Some(at) => (
            values(text).count(),
            Some(text[..at].trim().chars().count()),
        ),
        None => (0, None),
    }
}

/// Whether a text has a comma or a stop behind a word. Those within a number are none.
fn marks(text: &str) -> bool {
    let mark = |c| matches!(c, '.' | ',' | ':' | ';' | '!' | '?' | '،' | '؛' | '؟' | '۔');
    let mut rest = text.chars().skip_while(|c| !c.is_alphabetic()).peekable();
    while let Some(c) = rest.next() {
        if mark(c) && rest.peek().is_none_or(|next| !next.is_alphanumeric()) {
            return true;
        }
    }
    false
}

/// What each run says about its line.
struct Said {
    count: usize,
    rtl: bool,
    ended: bool,
    hyphen: bool,
    lettered: bool,
    comma: bool,
    cjk: (bool, bool),
    stops: bool,
    /// Whether its last letter is of a script without small ones.
    bare: bool,
}

impl Said {
    fn of(text: &str) -> Self {
        let cjk = (
            text.starts_with(han) && unnumbered(text).len() == text.len(),
            text.ends_with(|c| han(c) || matches!(c, '、' | '，')),
        );
        let last = text.chars().rfind(|c| c.is_letter());
        Self {
            count: text.chars().count(),
            rtl: crate::text::bidi::looks_rtl(text),
            ended: ends(text),
            hyphen: (text.strip_suffix(['-', '\u{ad}', '\u{2010}']))
                .is_some_and(|text| text.ends_with(char::is_letter)),
            lettered: last.is_some(),
            comma: (text.trim_end_matches(close)).ends_with([',', '،', '，', '、']),
            cjk,
            stops: match cjk {
                (false, false) => marks(text),
                _ => unnumbered(text).contains(['、', '。', '，', '．']),
            },
            bare: last.is_some_and(caseless),
        }
    }
}

impl Line {
    fn of(first: usize, run: &Run) -> Self {
        let text = run.text;
        // The sign of an item or of a program before the first letter is none of a running text.
        let opens = |c: char| c.is_whitespace() || "\"'“”„‘’‚‹›«»([{¿¡…".contains(c);
        let letter = text.trim_start_matches(opens).chars().next();
        // An address begins in small letters wherever it stands.
        let address = || {
            let head = text.split(char::is_whitespace).next().unwrap_or(text);
            head.contains("://") || head.contains('@') || head.starts_with("www.")
        };
        let said = Said::of(text);
        let (rows, before) = rows(text);
        let head = text.split(char::is_whitespace).next().unwrap_or(text);
        let clause = sections::clause(head);
        Self {
            first,
            x0: run.x0,
            x1: run.x1,
            y: run.y,
            top: run.y,
            em: run.em,
            most: said.count,
            count: said.count,
            word: run.word,
            open: run.open,
            needs: ideographs::needed(text),
            rtl: said.rtl,
            small: letter.is_some_and(char::is_lowercase) && !address() && !counted(text),
            ended: said.ended,
            letter: text.starts_with(char::is_letter),
            hyphen: said.hyphen,
            bold: (run.bold, run.bold),
            tail: run.bold,
            lettered: said.lettered,
            comma: said.comma,
            cjk: said.cjk,
            stops: said.stops,
            bare: (text.starts_with(|c| caseless(c) && !han(c)), said.bare),
            leaders: leaders(text, false),
            rows,
            sign: before.is_some_and(|letters| letters <= SIGN),
            dot: text.starts_with(DOTS),
            ring: text.starts_with(ring),
            signed: signed(text),
            words: register::Words::of(text),
            calculation: text.contains('=')
                && text.contains(['+', '-', '/', '*', '×', '÷', '−'])
                && text.contains(char::is_numeric)
                && text.contains(char::is_alphabetic)
                && !text.contains([';', ':']),
            year: text
                .split_once(char::is_whitespace)
                .is_some_and(|(n, rest)| {
                    n.len() == 4
                        && n.bytes().all(|c| c.is_ascii_digit())
                        && rest.trim_start().starts_with(char::is_lowercase)
                        && rest.split_whitespace().nth(2).is_some()
                }),
            number: numbered(text).or_else(|| {
                let (number, title) = text.split_once(char::is_whitespace)?;
                let own = run.apart > run.em && title.contains(char::is_alphabetic);
                Some((field(title), lone(number).filter(|_| own)?))
            }),
            lone: lone(text).map(|number| (number, run.y + run.rise)),
            clause: clause.unwrap_or_default(),
            small_clause: small_letter(&text[head.len()..]),
            only: (text.trim_matches(|c: char| !c.is_alphanumeric()).bytes())
                .all(|c| c.is_ascii_digit()),
            law: match text.trim_start().starts_with(['第', '제']) {
                true => text.chars().take(LAW).collect(),
                false => String::new(),
            },
            day: day(text),
            inner: (within(text), unfinished(text, false)),
            small_words: small_words(text),
        }
    }

    /// The space between the line and a run to its right or left.
    fn gap(&self, run: &Run) -> f32 {
        (run.x0 - self.x1).max(self.x0 - run.x1)
    }

    /// Whether a run stands on this line.
    fn holds(&self, run: &Run) -> bool {
        let (em, less) = (self.em.max(run.em), self.em.min(run.em));
        let rise = (self.y - run.y).abs();
        // A raised or lowered sign in smaller letters stands on the line of its neighbour, and so
        // does the number of a note in the same letters right beside it, and a text on the line of
        // the large letter that begins it, or of the number before it. What stands right below a
        // title in very large letters has a line of its own.
        let note = || self.gap(run).abs() < 0.3 * em && is_note(run.text);
        let large = || match self.em > run.em {
            true => self.count,
            false => run.text.chars().count(),
        };
        let level = if less < 0.3 * em && large() > 2 {
            rise <= 0.35 * less
        } else {
            rise <= 0.35 * em || rise < 0.65 * em && (less < 0.85 * em || note())
        };
        level && self.gap(run) <= 3. * em
    }

    fn add(&mut self, run: &Run) {
        let next = Said::of(run.text);
        let (gap, em) = (self.gap(run), self.em.max(run.em));
        let (near, wide) = (gap < 0.15 * em, gap > em && !self.leaders.0);
        if self.open && near {
            self.word += run.word;
            self.open = run.open;
        } else {
            self.open = false;
        }
        if let Some((number, y)) = self.lone.take() {
            let raised = self.em < NOTE * run.em && y - run.y > 0.2 * run.em;
            let apart = gap > em && next.lettered && self.alike(run.em);
            let sign = raised.then_some('^').or(apart.then(|| field(run.text)));
            self.number = self.number.or(sign.map(|sign| (sign, number)));
        }
        let (longer, alike) = (next.count > self.most, self.alike(run.em));
        if alike {
            self.top = self.top.max(run.y);
        } else if longer {
            self.top = run.y;
        }
        if longer {
            (self.em, self.y, self.most) = (run.em, run.y, next.count);
        }
        if self.top - self.y <= 0.35 * self.em {
            self.top = self.y;
        }
        self.small_clause = self.small_clause.or_else(|| small_letter(run.text));
        if !self.law.is_empty() && self.law.len() < 3 * LAW {
            // The number can be bold, and the text behind it light.
            if gap > 0.4 * em || self.tail && !run.bold {
                self.law.push(' ');
            }
            self.law.extend(run.text.chars().take(LAW));
        }
        let (rows, before) = rows(run.text);
        self.sign |= before.is_some_and(|letters| self.count + letters <= SIGN);
        self.count += next.count;
        self.x0 = self.x0.min(run.x0);
        self.x1 = self.x1.max(run.x1);
        self.rtl |= next.rtl;
        self.only &= !run.text.contains(char::is_alphanumeric);
        let letters = next.lettered;
        // The number of a note or a bracket behind the last sign of a sentence.
        if letters || !self.ended {
            self.ended = next.ended;
        }
        if letters {
            self.bare.1 = next.bare;
            self.tail = run.bold;
        }
        self.hyphen = next.hyphen;
        self.comma = next.comma;
        self.inner.1 = unfinished(run.text, near);
        for (words, more) in self.small_words.iter_mut().zip(small_words(run.text)) {
            *words |= more;
        }
        self.bold.1 = run.bold && (self.bold.1 || !self.lettered);
        let value = self.leaders.0 && self.lettered && run.text.contains(char::is_alphanumeric);
        self.rows += usize::from(value) + rows;
        self.lettered |= letters;
        self.cjk.1 = next.cjk.1;
        self.stops |= next.stops;
        self.leaders = leaders(run.text, self.leaders.0);
        self.words = self.words.with(register::Words::of(run.text), wide);
    }

    /// Whether a line is the next one below in the same column.
    fn over(&self, b: &Line) -> bool {
        let em = self.em.max(b.em);
        let shared = self.x1.min(b.x1) - self.x0.max(b.x0);
        (0.6 * em..3.5 * em).contains(&(self.y - b.y))
            && self.rtl == b.rtl
            && shared > 0.5 * (self.x1 - self.x0).min(b.x1 - b.x0)
    }

    fn alike(&self, em: f32) -> bool {
        (self.em - em).abs() < 0.08 * em
    }

    /// Whether the letters stay the same up to the next line: they have one size, and a line with
    /// bold letters alone neither ends nor begins between the two.
    fn same(&self, b: &Line) -> bool {
        self.alike(b.em) && (self.bold.1 == b.bold.1 || self.tail == b.bold.0)
    }
}

/// The lines of one column, from the top.
struct Column<'a> {
    lines: &'a [Line],
    left: f32,
    /// The step to each line that surely goes on with the one above it.
    steps: Vec<Option<f32>>,
}

impl<'a> Column<'a> {
    fn new(lines: &'a [Line]) -> Self {
        let mut column = Self {
            lines,
            left: lines.iter().map(|l| l.x0).fold(f32::MAX, f32::min),
            steps: Vec::new(),
        };
        column.steps = (0..lines.len())
            .map(|i| (i > 0 && column.wraps(i)).then(|| column.step(i)))
            .collect();
        let far: Vec<usize> = (1..lines.len()).filter(|&i| column.far(i)).collect();
        for i in far {
            column.steps[i] = None;
        }
        column
    }

    /// Whether a line that seems to go on stands much further below the one above it than the line above
    /// or below does, as the texts beside the labels of a form can. Where no other line tells the usual
    /// step, this one does not either.
    fn far(&self, i: usize) -> bool {
        let Some(step) = self.steps[i] else {
            return false;
        };
        let beside = [i.checked_sub(1), Some(i + 1)].into_iter().flatten();
        let beside = beside.filter(|&k| k > 0 && k < self.lines.len());
        let mut steps = beside
            .filter(|&k| self.lines[k - 1].alike(self.lines[k].em))
            .map(|k| self.step(k))
            .filter(|other| *other > 0.9 * self.lines[i].em);
        let usual = || self.pitch(i, |l| l.alike(self.lines[i].em));
        steps.clone().any(|other| 1.5 * other < step)
            && !steps.any(|other| (other - step).abs() < 0.1 * step)
            && usual().is_none_or(|usual| usual > 0.9 * step)
    }

    /// How far a line stands below the one above it. The raised number of a note in letters as large
    /// as the text pushes its line down, but the line can also keep the step of the others.
    fn step(&self, i: usize) -> f32 {
        let step = |k: usize| self.lines[k - 1].y - self.lines[k].y;
        let line = &self.lines[i];
        if line.top <= line.y {
            // In a short paragraph the apparent gap just below a raised
            // reference can be the only sample of ordinary leading. Use
            // the upper baseline if it is centered on its two neighbors.
            let above = &self.lines[i - 1];
            if i >= 2 && above.top > above.y && above.alike(line.em) {
                let before = &self.lines[i - 2];
                let gap = above.top - line.y;
                if before.alike(line.em)
                    && before.top <= before.y
                    && (before.y - above.top - gap).abs() < 0.15 * line.em
                {
                    return gap;
                }
            }
            return step(i);
        }
        let near = i.saturating_sub(NEAR).max(1)..self.lines.len().min(i + NEAR + 1);
        let plain = |k: &usize| {
            let (a, b) = (&self.lines[k - 1], &self.lines[*k]);
            b.top <= b.y && a.alike(line.em) && b.alike(line.em)
        };
        let mut steps: Vec<f32> = near.filter(plain).map(step).collect();
        steps.sort_unstable_by(f32::total_cmp);
        let usual = steps.get(steps.len() / 4);
        match step(i) {
            kept if usual.is_some_and(|usual| (kept - usual).abs() < 0.1 * usual) => kept,
            _ => self.lines[i - 1].y - line.top,
        }
    }

    /// Where a few lines end. A line can run on into the next column: if half of them end before it, and
    /// none of these far from the others, as the lines of a text do, they show the edge. Where more than
    /// one in four run on, the others are short ones.
    fn end<'b>(&self, lines: impl Iterator<Item = &'b Line> + Clone) -> f32 {
        let all = lines.clone().count();
        let held = |l: &&Line| {
            let near = (WORD * l.em).min(0.25 * (l.x1 - self.left));
            let with = |o: &&Line| o.x1 <= l.x1 && l.x1 - o.x1 < near;
            let beyond = lines.clone().filter(|o| o.x1 > l.x1).count();
            lines.clone().filter(with).count() >= all.div_ceil(2).max(3) && 4 * beyond <= all
        };
        let ends = lines.clone().filter(held).map(|l| l.x1);
        ends.reduce(f32::max)
            .unwrap_or_else(|| lines.map(|l| l.x1).fold(f32::MIN, f32::max))
    }

    /// The edges of the column at a line, told from the lines above and below it. A caption or a
    /// note there can be wider than the column. Where the lines of a list get longer, each one is the
    /// widest so far: an edge is where half of them end.
    fn edges(&self, i: usize) -> (f32, f32) {
        let edge = |lines: &[Line]| lines.iter().map(|l| l.x1).fold(f32::MIN, f32::max);
        let shown = |lines: &[Line]| {
            let edge = edge(lines);
            let near = lines.iter().filter(|l| edge - l.x1 < 2. * l.em);
            lines.len() >= 3 && 2 * near.count() >= lines.len()
        };
        let above = &self.lines[i.saturating_sub(EDGE)..i];
        let below = &self.lines[i..self.lines.len().min(i + EDGE)];
        let wide = edge(above).max(edge(below));
        match (shown(above), shown(below)) {
            (true, false) => (edge(above), wide),
            (false, true) => (edge(below), wide),
            (true, true) => (edge(above).min(edge(below)), wide),
            (false, false) => (self.end(above.iter().chain(below)), wide),
        }
    }

    /// The edge that the lines in letters of its size show. The title above a column can be wider
    /// than the column.
    fn edge(&self, i: usize) -> f32 {
        let (a, b) = (self.lines[i.saturating_sub(1)].em, self.lines[i].em);
        let near = i.saturating_sub(EDGE)..self.lines.len().min(i + EDGE);
        self.end((self.lines[near].iter()).filter(|l| l.alike(a) || l.alike(b)))
    }

    /// The space up to an edge that is left behind the line above and the first word of this one.
    fn room(&self, i: usize, edge: f32) -> f32 {
        edge - self.lines[i - 1].x1 - self.lines[i].word
    }

    /// Whether half of the lines around a line reach the edge, as those of a text do. In a list of
    /// names the longest ones do.
    fn filled(&self, i: usize) -> bool {
        let (em, edge) = (self.lines[i - 1].em, self.edge(i));
        let near = i.saturating_sub(EDGE)..self.lines.len().min(i + EDGE);
        let alike = || self.lines[near.clone()].iter().filter(|l| l.alike(em));
        2 * alike().filter(|l| edge - l.x1 < 1.5 * em).count() >= alike().count()
    }

    /// Whether a line around another one has a comma or a full stop, as a text of Chinese or
    /// Japanese has. The names of a list can fill their lines as well, and so can the verses of a
    /// poem that is read from the right: their letters are drawn out to one width.
    fn stops(&self, i: usize) -> bool {
        let em = self.lines[i - 1].em;
        let near = i.saturating_sub(EDGE)..self.lines.len().min(i + EDGE);
        self.lines[near].iter().any(|l| l.stops && l.alike(em))
    }

    /// Whether the step to a line is smaller than this part of each step around it from the number of
    /// an entry to the next line.
    fn within(&self, i: usize, part: f32) -> bool {
        let near = i.saturating_sub(NEAR).max(1)..self.lines.len().min(i + NEAR + 1);
        let entries = near
            .filter(|&i| self.lines[i - 1].leaders.1)
            .map(|i| self.step(i));
        self.step(i) < part * entries.fold(0., |a: f32, b| if a > 0. { a.min(b) } else { b })
    }

    /// Whether no entry around a line begins in small letters, told from those behind a number.
    fn capitals(&self, i: usize) -> bool {
        let near = i.saturating_sub(NEAR).max(1)..self.lines.len().min(i + NEAR + 1);
        let entries = near.filter(|&i| self.lines[i - 1].leaders.1);
        let (small, all) = entries.fold((0, 0), |(small, all), i| {
            (small + usize::from(self.lines[i].small), all + 1)
        });
        small == 0 && all >= ENTRIES
    }

    /// Whether a line begins the next entry of a list: the last one that began with a number at the
    /// same place counts one less. Of notes the first one on a page is known by the next.
    fn counts(&self, i: usize) -> bool {
        let line = &self.lines[i];
        let Some((sign, number)) = line.number else {
            return false;
        };
        if matches!(sign, '\t' | '\u{b}') {
            return self.paged(i);
        }
        // A sentence can end with a number in brackets, as "seen in Relation (3):".
        let open = || i.checked_sub(1).is_some_and(|i| !self.lines[i].ended);
        if matches!(sign, '(' | '[') && line.only && open() {
            return false;
        }
        let other = |l: &Line| {
            let near = (l.x0 - line.x0).abs() < 1.2 * line.em;
            l.number.filter(|other| near && other.0 == sign)
        };
        let before = self.lines[i.saturating_sub(REACH)..i].iter().rev();
        let last = before.filter_map(other).next();
        let next = || {
            let below = self.lines[i + 1..].iter().take(REACH);
            below.filter_map(other).next()
        };
        last.is_some_and(|last| last.1 + 1 == number)
            || sign == '^' && next().is_some_and(|next| next.1 == number + 1)
    }

    /// Whether a line begins the next clause: its number counts on from the last one above it. A
    /// sentence can name a clause at the beginning of a line as well. It goes on in small letters then,
    /// and the number of an item far above it says nothing.
    fn next_clause(&self, i: usize) -> bool {
        let (above, line) = (&self.lines[i - 1], &self.lines[i]);
        if line.clause.is_empty() || line.small_clause == Some(true) && !above.ended {
            return false;
        }
        let mut before = self.lines[i.saturating_sub(REACH)..i].iter().rev();
        let Some(last) = before.find(|l| !l.clause.is_empty()) else {
            return false;
        };
        let (a, b) = (&last.clause, &line.clause);
        let known =
            above.ended || a.len() > 1 && b.len() > 1 || std::ptr::eq(above, last) && b.len() > 1;
        known && a.len() + b.len() > 2 && sections::counts_on(a, b)
    }

    /// Whether a line is an entry of a table of contents with the number of its page in front. Such
    /// numbers stand below each other and grow. The numbers of the lines of a text do so as well, but
    /// each of them by one, and some of these lines go on in small letters.
    fn paged(&self, i: usize) -> bool {
        let line = &self.lines[i];
        let own = |l: &Line| {
            let near = (l.x0 - line.x0).abs() < 1.2 * line.em && l.alike(line.em);
            l.number
                .filter(|number| near && matches!(number.0, '\t' | '\u{b}'))
        };
        let near = i.saturating_sub(NEAR)..self.lines.len().min(i + NEAR);
        let found = self.lines[near].iter().filter_map(own);
        if found.clone().any(|(sign, _)| sign != '\t') {
            return false;
        }
        let numbers: Vec<u32> = found.map(|(_, number)| number).collect();
        let mut steps = numbers.windows(2).map(|two| two[1].checked_sub(two[0]));
        numbers.len() >= ENTRIES
            && steps.clone().all(|step| step.is_some())
            && steps.any(|step| step != Some(1))
    }

    /// Whether a line begins the next part of a law. A sentence can name one at the beginning of a
    /// line as well. The line above is full then and goes on, and no part before counts one less.
    fn next_law(&self, i: usize) -> bool {
        let (above, line) = (&self.lines[i - 1], &self.lines[i]);
        let part = |line: &Line| sections::law(&line.law);
        let Some((unit, number)) = part(line) else {
            return false;
        };
        let counts = || {
            let before = self.lines[i.saturating_sub(REACH)..i].iter().rev();
            let last = before.filter_map(part).find(|last| last.0 == unit);
            last.is_some_and(|last| last.1.checked_add(1) == Some(number))
        };
        above.ended
            || line.bold.0 && !above.tail
            || part(above).is_some()
            || self.room(i, self.edges(i).0) > above.em
            || counts()
    }

    /// Whether the number of a line counts nothing: no other number stands at its place in the lines
    /// around it, and the next one below is not one more.
    fn alone(&self, i: usize) -> bool {
        let line = &self.lines[i];
        let own = |number: &(char, u32)| !matches!(number.0, '\t' | '\u{b}');
        let Some((sign, number)) = line.number.filter(own) else {
            return false;
        };
        let same = |l: &&Line| {
            l.number.is_some_and(|other| other.0 == sign) && (l.x0 - line.x0).abs() < 1.2 * line.em
        };
        let (above, below) = (&self.lines[i.saturating_sub(NEAR)..i], &self.lines[i + 1..]);
        let next = below.iter().take(REACH).position(|l| same(&l));
        let counts = |at: usize| at < NEAR || below[at].number == Some((sign, number + 1));
        !above.iter().any(|l| same(&l)) && !next.is_some_and(counts)
    }

    /// Whether a line is part of the same entry as the one above it: the number of its page stands at
    /// the end of the last line. `said` asks the words too: the first entry of a part can stand close
    /// below the title of the part and further in, and all lines can be equally far apart.
    fn entry(&self, i: usize, said: bool) -> bool {
        let goes_on = |i: usize| {
            let (a, b) = (&self.lines[i - 1], &self.lines[i]);
            let inset = b.x0 - a.x0;
            let hangs = || inset > 0. && b.x0 < a.x1 && (b.small || a.comma || a.hyphen);
            !a.leaders.1
                && (inset.abs() < 0.5 * a.em || said && hangs())
                && a.alike(b.em)
                && a.bold.1 == b.bold.0
                && (self.within(i, 0.9)
                    || said && b.small && self.within(i, 1.1) && self.capitals(i))
        };
        let lines = i..self.lines.len().min(i + ENTRY);
        let last = lines.clone().find(|&i| self.lines[i].leaders.1);
        last.is_some_and(|last| (i..=last).all(goes_on))
    }

    /// Whether the line above had no room for the first letter of this one. A line at the right edge
    /// or in the middle has its room before its beginning.
    fn full(&self, i: usize) -> bool {
        i == 0 || {
            let (a, b) = (&self.lines[i - 1], &self.lines[i]);
            let behind = self.edges(i).0.min(self.edge(i)) - a.x1;
            behind < b.needs * b.em && a.x0 - b.x0 < INDENT * b.em
        }
    }

    /// The line above is full or ends inside a word, has not ended its sentence, and this one goes
    /// on in small letters or in a script that has none. The items of a list and the signs before
    /// them can begin in small letters too, but they do not fill the column.
    fn wraps(&self, i: usize) -> bool {
        let (a, b) = (&self.lines[i - 1], &self.lines[i]);
        let width = a.x1 - a.x0;
        // A title is as wide as itself. That it fills its line is seen by another one.
        let shown = || {
            let near = i.saturating_sub(EDGE)..self.lines.len().min(i + EDGE);
            let other = |l: &Line| !std::ptr::eq(l, a) && l.x1 > a.x1 - a.em;
            !a.bold.1 || b.bold.0 || self.lines[near].iter().any(other)
        };
        let full = || width >= SHORT * a.em && self.room(i, self.edge(i)) < a.em && shown();
        let on = b.small
            || a.cjk.1 && b.cjk.0 && self.stops(i)
            || a.bare.1 && b.bare.0 && self.filled(i) && (!a.rtl || self.stops(i));
        // The lines of an item hang behind its sign.
        let hang = if a.signed { HANG } else { 1. };
        on && !a.ended
            && a.alike(b.em)
            && b.x0 - a.x0 < hang * a.em
            && (a.hyphen && width >= 0.5 * SHORT * a.em || full())
    }

    /// Whether the text of this column goes on in the next one: the last line is full and has not
    /// ended its sentence, and the next one goes on in small letters or in a script that has none,
    /// without being set in.
    fn leads(&self, next: &Self) -> bool {
        let (last, b) = (self.lines.len() - 1, &next.lines[0]);
        let a = &self.lines[last];
        let edge = self.edge(last);
        let width = a.x1 - a.x0;
        let full = width >= SHORT * a.em && edge - a.x1 - b.word < a.em;
        let inset = (next.lines.get(1)).is_some_and(|c| b.x0 - c.x0 > 0.5 * b.em);
        let bare = a.cjk.1 && b.cjk.0 || a.bare.1 && b.bare.0;
        let inner = (b.inner.0 || a.inner.1 && !b.signed) && a.same(b);
        // A line of bold letters above light ones is a title or a label, whatever it begins with.
        let title =
            b.bold == (true, true) && !a.bold.1 && next.lines.get(1).is_none_or(|c| !c.bold.0);
        // A running head, a caption or a field can stand alone above the text of a column. Nothing
        // but a small letter shows that a line by itself goes on.
        let more = || next.lines.len() > 1 && next.turn(1).goes_on();
        let on =
            b.small || !inset && (inner || bare && self.filled(last) && self.stops(last)) && more();
        on && !title && (full || a.hyphen && width >= 0.5 * SHORT * a.em)
    }

    /// Whether the text goes on in the next column to its right.
    fn runs_over(&self, next: &Self) -> bool {
        let last = self.lines.len() - 1;
        let edge = self.edge(last);
        // Further down, a note or a picture with its words can be wider than the column. No column
        // has room between the two.
        let left = |lines: &[Line]| lines.iter().map(|l| l.x0).fold(f32::MAX, f32::min);
        let begin = left(&next.lines[..next.lines.len().min(3)]);
        let wide =
            (edge - left(&self.lines[last.saturating_sub(EDGE)..])).max(next.edge(0) - begin);
        begin > edge && begin - edge < wide && self.leads(next)
    }

    /// The usual step around a line, of the lines that `like` takes. The lines that hang behind the
    /// signs of the items have a step of their own, and so can those have that begin at one place, as
    /// the verses do that a text cites. But paragraphs of one line are no text with wide steps: the
    /// lines of a text are full.
    fn pitch(&self, i: usize, like: impl Fn(&Line) -> bool) -> Option<f32> {
        let hangs = |i: usize| self.lines[i].x0 - self.lines[i - 1].x0 >= self.lines[i - 1].em;
        let line = &self.lines[i];
        let near = i.saturating_sub(NEAR).max(1)..self.lines.len().min(i + NEAR + 1);
        let level = |k: usize| (self.lines[k].x0 - line.x0).abs() < 0.5 * line.em;
        // For each step whether its line hangs as this one does, and whether it begins below or above it.
        let mut steps: Vec<(bool, bool, f32)> = (near.clone())
            .filter(|&k| like(&self.lines[k]))
            .filter_map(|k| Some((hangs(k) == hangs(i), level(k), self.steps[k]?)))
            .collect();
        if steps.iter().any(|step| step.0) {
            steps.retain(|step| step.0);
        }
        // An item can begin in small letters as well, and stands further below.
        steps.sort_unstable_by(|a, b| a.2.total_cmp(&b.2));
        let usual = |steps: &[(bool, bool, f32)]| steps.get(steps.len() / 4).map(|step| step.2);
        let own: Vec<_> = steps.iter().copied().filter(|step| step.1).collect();
        let lines = || near.clone().filter(|&k| level(k) && like(&self.lines[k]));
        let filled = |k: &usize| self.room(*k, self.edge(*k)) < line.em;
        let text = || 2 * lines().filter(filled).count() >= lines().count();
        match (usual(&own), usual(&steps)) {
            (Some(own), Some(step)) if own <= step || text() => Some(own),
            (_, step) => step,
        }
    }

    /// One equation can be set in or made larger, with a little white
    /// on both sides. The sentence must continue in the same column.
    fn calculation(&self, i: usize) -> bool {
        let (a, eq, b) = (&self.lines[i - 1], &self.lines[i], &self.lines[i + 1]);
        let em = a.em;
        let above = (a.y - eq.y) / em;
        let below = (eq.y - b.y) / em;
        !a.ended
            && !a.signed
            && a.count >= 20
            && b.small
            && b.count >= 12
            && a.same(b)
            && (a.x0 - b.x0).abs() < 0.5 * em
            && eq.count == eq.most
            && eq.x0 >= a.x0 - 0.5 * em
            && eq.x1 <= a.x1 + em
            && (0.8..1.5).contains(&(eq.em / em))
            && (0.8..2.1).contains(&above)
            && (0.8..2.1).contains(&below)
            && (above - below).abs() < 0.4
    }

    fn turn(&self, i: usize) -> Turn {
        let (a, b) = (&self.lines[i - 1], &self.lines[i]);
        let em = a.em.max(b.em);
        if a.calculation && i > 1 && self.calculation(i - 1)
            || b.calculation && i + 1 < self.lines.len() && self.calculation(i)
            || b.year
                && !a.ended
                && !a.signed
                && a.count >= 20
                && a.same(b)
                && (a.x0 - b.x0).abs() < 0.5 * em
                && a.y - b.y < 1.5 * em
        {
            return Turn::Sure;
        }
        if self.next_law(i) {
            return Turn::Next;
        }
        // An unfinished long line in display type can have a larger
        // leading than the prose below its second line.
        if a.bold.1
            && b.bold.0
            && a.alike(b.em)
            && a.inner.1
            && !a.ended
            && !b.ended
            && a.count >= 24
            && b.count < a.count
            && (a.x0 - b.x0).abs() < 0.5 * em
            && (1.5..2.2).contains(&((a.y - b.y) / em))
            && self
                .lines
                .get(i + 1)
                .is_some_and(|next| next.em < 0.85 * em && !next.bold.0)
        {
            return Turn::Sure;
        }
        if self.entry(i, false) {
            return Turn::On;
        }
        let back = b.leaders.1 && a.x0 - b.x0 > 0.5 * a.em;
        // In a column as narrow as a letter or two a dot stands wherever it comes.
        let dot = b.dot && b.count > 2;
        // Within a sentence such a number names an item.
        let ring = b.ring && a.ended;
        // Of two lines with one row of leaders between their words each is an entry, as in a list of
        // signs. In a text the blanks to fill in stand anywhere, and before the number of a page
        // the leaders can stand in the last line of an entry.
        let one = |i: usize| (self.lines.get(i)).is_some_and(|l| l.rows == 1 && !l.leaders.1);
        let led = one(i) && (!b.small || b.sign) && (one(i - 1) || one(i + 1));
        // A text that goes on in small letters behind a number does not end with the next one.
        if a.leaders.1 && (!b.small || b.leaders.1) || back || dot || ring || led {
            return Turn::Entry;
        }
        let (sure, pitch) = (self.steps[i].is_some(), self.pitch(i, |l| l.alike(em)));
        if !sure && self.entry(i, true) {
            return Turn::On;
        }
        // A raised number or a formula can push a line down that goes on by its words.
        let most = if sure { 1.5 } else { 1.2 };
        // Small letters below a text often stand on its lines, as the source of an article does.
        let text = || {
            self.pitch(i, |l| l.em > em)
                .map_or(0., |pitch| 1.05 * pitch)
        };
        let step = self.step(i);
        if step > pitch.map_or_else(|| text().max(1.5 * em), |pitch| most * pitch) {
            return Turn::Far;
        }
        // A single note cannot count on from its neighbors. Its raised
        // marker starts a short, isolated line at the margin, often in
        // smaller type, even when the gap above it is ordinary.
        let note = matches!(b.number, Some(('^', _)))
            && b.lettered
            && b.count >= 7
            && b.count <= a.count / 2
            && b.em <= a.em
            && (b.x0 - a.x0).abs() < 0.6 * em
            && !a.hyphen
            && self
                .lines
                .get(i + 1)
                .is_none_or(|next| b.y - next.y > 2. * em);
        if note || self.counts(i) || self.next_clause(i) {
            return Turn::Next;
        }
        if sure {
            return Turn::Sure;
        }
        // Where no line goes on they are the short ones of a list or a title, and the longest of
        // them says most about the width of the column.
        let (near, wide) = self.edges(i);
        let apart = b.small && step > 1.5 * em;
        let edge = match pitch {
            _ if apart => self.edge(i),
            Some(_) => near,
            None => wide,
        };
        let least = if apart {
            2. * em
        } else if b.small {
            0.5 * (edge - self.left)
        } else if a.bold.1 && !b.bold.0 {
            0.
        } else {
            em
        };
        // The first line of a paragraph is set in and full, and the next one goes back. Below the
        // first line of an entry with hanging lines, the last one is short or the next stays.
        let inset = b.x0 - a.x0;
        let first = || {
            (0.5 * em..6. * em).contains(&inset)
                && !b.small
                && a.ended
                && (self.lines.get(i + 1))
                    .is_some_and(|c| b.x0 - c.x0 >= 0.5 * inset && (!b.ended || c.small))
                && self.room(i + 1, self.edges(i + 1).0) < em
        };
        // Without a text around them, the lines of a title have one size, and what stands below it
        // has another one.
        let other = pitch.is_none() && !b.small && !a.alike(b.em);
        // A name that the line divides goes on with a capital: "Saxe-", "Coburg".
        let cut = a.hyphen && b.letter && !other;
        if !cut && (self.room(i, edge) > least || first()) || other {
            return Turn::Edge;
        }
        pitch.map_or(Turn::Open, |_| Turn::On)
    }

    /// Writes what is said of each line to the place of its first run. `over` are the letters of the
    /// paragraph that goes on from the column before, if one does. Returns those of the last one.
    fn places(&self, over: Option<usize>, out: &mut [Option<Place>]) -> usize {
        let mut from = 0;
        let mut letters = over.unwrap_or(0);
        for (i, line) in self.lines.iter().enumerate() {
            let turn = match i {
                0 => over.map_or(Turn::Open, |_| Turn::Sure),
                _ => self.turn(i),
            };
            let above = i.checked_sub(1).map(|i| &self.lines[i]);
            let alike = above.map_or(over.is_some(), |above| above.alike(line.em));
            // A title above a text can fill its line, and is told by its letters then. Bold words
            // in a text go on over the end of a line.
            let same = |above: &Line| {
                above.bold.1 == line.bold.0 || turn == Turn::On && above.tail && line.bold.0
            };
            let on = turn == Turn::Sure
                || alike && matches!(turn, Turn::On | Turn::Open) && above.is_some_and(same);
            let second = i > 0 && from + 1 == i;
            let in_sentence = on
                && turn == Turn::On
                && line.day
                && above.is_some_and(|above| !above.ended && above.count > SHORT as usize)
                && self.alone(i);
            if !on {
                (from, letters) = (i, 0);
            }
            letters += line.count;
            let running = letters > TITLE;
            out[line.first] = Some(Place {
                turn,
                alike,
                on,
                second,
                running,
                full: turn == Turn::Sure || self.full(i),
                in_sentence,
                amid: turn != Turn::Far && alike && above.is_some_and(|above| above.comma),
            });
            if running && letters - line.count <= TITLE {
                for l in &self.lines[from..i] {
                    if let Some(place) = &mut out[l.first] {
                        place.running = true;
                    }
                }
            }
        }
        letters
    }
}

/// What the lines say about each of them, at its first run, for all runs in the order of reading.
/// `role` tells of a run whether it takes part: None if it is left out, false if it parts what
/// stands before it from what follows, as the text of a table does.
pub(super) fn places(
    spans: &[&OrderedTextSpan],
    role: impl Fn(usize) -> Option<bool>,
) -> Vec<Option<Place>> {
    let mut places = vec![None; spans.len()];
    let mut lines: Vec<Line> = Vec::new();
    // The first lines behind something that parts them from the ones before.
    let mut parted = Vec::new();
    let mut apart = false;
    for (i, span) in spans.iter().enumerate() {
        let s = &span.span;
        let level = s.rotation_degrees == 0. && s.wmode == 0 && !s.mirrored && s.font_size > 0.;
        match role(i) {
            None => continue,
            _ if s.text.trim().is_empty() => continue,
            Some(part) if !part || !level => {
                places[i] = Some(Place {
                    turn: Turn::Open,
                    alike: false,
                    on: false,
                    second: false,
                    running: false,
                    full: true,
                    in_sentence: false,
                    amid: false,
                });
                apart = true;
                continue;
            }
            Some(_) => {}
        }
        let run = Run::of(s);
        if apart {
            parted.push(lines.len());
        } else if let Some(line) = lines.last_mut().filter(|line| line.holds(&run)) {
            line.add(&run);
            continue;
        }
        apart = false;
        lines.push(Line::of(i, &run));
    }
    mirror(&mut lines);
    columns(&lines, parted, &mut places);
    spread(&lines, &mut places);
    verses(spans, &lines, &mut places);
    agenda(spans, &lines, &mut places);
    places
}

/// A run of compact entries has an advancing clock and a topic on each line.
fn agenda(spans: &[&OrderedTextSpan], lines: &[Line], places: &mut [Option<Place>]) {
    let clock = |line: &Line| {
        let text = spans[line.first].span.text.trim();
        let (start, topic) = text.split_once(char::is_whitespace)?;
        let (hour, minute) = start.split_once([':', '.'])?;
        if !(1..=2).contains(&hour.len())
            || minute.len() != 2
            || !hour
                .bytes()
                .chain(minute.bytes())
                .all(|c| c.is_ascii_digit())
            || !topic.trim_start().starts_with(char::is_alphabetic)
        {
            return None;
        }
        let (h, m) = (hour.parse::<u32>().ok()?, minute.parse::<u32>().ok()?);
        (h < 24 && m < 60).then_some((start.as_bytes()[hour.len()], 60 * h + m))
    };
    let follows = |a: &Line, b: &Line| {
        (a.x0 - b.x0).abs() < 0.5 * a.em
            && a.alike(b.em)
            && (0.8..2.).contains(&((a.y - b.y) / a.em))
            && matches!((clock(a), clock(b)), (Some((x, s)), Some((y, t))) if x == y && s < t)
    };
    for run in lines.chunk_by(follows).filter(|run| run.len() >= 3) {
        for line in run {
            if let Some(place) = &mut places[line.first] {
                place.turn = Turn::Entry;
                place.on = false;
                place.in_sentence = false;
            }
        }
    }
}

/// Short verse lines can fill the width of their stanza. Check the
/// entire group of lines at one margin.
/// Two lines alone need the stronger signal of a repeated opening word.
fn verses(spans: &[&OrderedTextSpan], lines: &[Line], places: &mut [Option<Place>]) {
    let same = |a: &Line, b: &Line| {
        (a.x0 - b.x0).abs() < 0.35 * a.em
            && a.alike(b.em)
            && (0.85..1.65).contains(&((a.y - b.y) / a.em))
    };
    let text = |line: &Line| spans[line.first].span.text.trim();
    let verse = |line: &Line| {
        if line.count > 40
            || line.most != line.count
            || line.bold.0
            || line.rtl
            || line.signed
            || spans[line.first].struct_role.is_some()
        {
            return false;
        }
        let words = text(line);
        words.starts_with(char::is_uppercase)
            && words.contains(char::is_lowercase)
            && (2..=7).contains(&words.split_whitespace().count())
            && words
                .chars()
                .all(|c| c.is_alphabetic() || c.is_whitespace())
    };
    let begins = |line: &Line| text(line).split_whitespace().next();
    for stanza in lines.chunk_by(same) {
        if stanza.len() < 2
            || !stanza.iter().all(verse)
            || stanza.len() == 2 && begins(&stanza[0]) != begins(&stanza[1])
        {
            continue;
        }
        for line in &stanza[1..] {
            if let Some(place) = &mut places[line.first] {
                place.turn = Turn::Entry;
                place.on = false;
            }
        }
    }
}

/// Puts the words of a justified line together that stand as far apart as columns do. They fill the
/// width of the line above or below, the gaps between them are even, and most of them begin with a
/// small letter. Two words show no even gaps: they stand between two lines of their width. Between
/// two columns, the other lines have their gap at the same place.
fn spread(lines: &[Line], places: &mut [Option<Place>]) {
    let mut rows: Vec<&[Line]> = Vec::new();
    let mut rest = lines;
    while let Some(first) = rest.first() {
        let level = |l: &&Line| (l.y - first.y).abs() <= 0.35 * first.em && l.alike(first.em);
        let (row, next) = rest.split_at(rest.iter().take_while(level).count().max(1));
        rows.push(row);
        rest = next;
    }
    let few = |(_, words): &(usize, &&[Line])| (2..=APART).contains(&words.len());
    for (i, words) in rows.iter().enumerate().filter(few) {
        let ends = |row: &[Line]| (row[0].x0, row[row.len() - 1].x1);
        let ((left, right), em) = (ends(words), words[0].em);
        let gaps = words.windows(2).map(|w| w[1].x0 - w[0].x1);
        let (least, most) = gaps.fold((f32::MAX, 0_f32), |(least, most), gap| {
            (least.min(gap), most.max(gap))
        });
        let small = words[1..].iter().filter(|l| l.small || l.bare.0).count();
        let beside = [i.checked_sub(1), Some(i + 1)].into_iter().flatten();
        let filled = beside.filter_map(|i| rows.get(i)).filter(|row| {
            let (x0, x1) = ends(row);
            let across = |w: &&[Line]| row.iter().any(|l| l.x0 < w[0].x1 && l.x1 > w[1].x0);
            2 * words.windows(2).filter(across).count() >= words.len() - 1
                && (0.6 * em..3.5 * em).contains(&(row[0].y - words[0].y).abs())
                && (x0 - left).abs() < em
                && (x1 - right).abs() < 0.5 * em
        });
        let shown = filled.count() >= if words.len() == 2 { 2 } else { 1 };
        if shown && most < 1.3 * least && 2 * small >= words.len() {
            for word in &words[1..] {
                if let Some(place) = &mut places[word.first] {
                    (place.turn, place.on) = (Turn::On, true);
                }
            }
        }
    }
}

/// Whether the text of a column goes on at the head of another one. Only the lines at this edge are
/// asked: further up or down, a column can have the width of both.
fn goes_on(above: &[Line], below: &[Line]) -> bool {
    let above = &above[above.len().saturating_sub(2 * EDGE)..];
    let below = &below[..below.len().min(2 * EDGE)];
    let Some(b) = below.first() else {
        return false;
    };
    let wide = above.iter().rposition(|l| l.x1 > b.x0);
    let above = &above[wide.map_or(0, |i| i + 1)..];
    let [_, _, .., a] = above else {
        return false;
    };
    a.rtl == b.rtl
        && !a.ended
        && a.alike(b.em)
        && b.y > a.y + 3. * a.em
        && Column::new(above).runs_over(&Column::new(below))
}

/// Whether one line is the last of its column and another one the first of its own, and both columns
/// are in one language. Where the order of reading has torn a column, another line of it stands
/// right below the one or right above the other. Two columns can also say the same in two languages.
/// `level` tells whether a line is one of a text, and not turned to the side.
fn meet(lines: &[Line], last: usize, next: usize, level: impl Fn(usize) -> bool) -> bool {
    let step = |i: usize, k: Option<usize>| {
        let step = k.and_then(|k| Some((lines[i].y - lines.get(k)?.y).abs()));
        let em = lines[i].em;
        1.2 * step
            .filter(|step| (em..3. * em).contains(step))
            .unwrap_or(1.2 * em)
    };
    let near = |i: usize| i.saturating_sub(REACH)..lines.len().min(i + REACH);
    let over = |a: &Line, b: &Line, most: f32| a.over(b) && a.y - b.y < most && a.alike(b.em);
    let (down, up) = (step(last, last.checked_sub(1)), step(next, Some(next + 1)));
    let (a, b) = (&lines[last], &lines[next]);
    let around = (near(last).start..near(next).end)
        .filter(|&i| level(i))
        .map(|i| &lines[i]);
    !near(last).any(|i| over(a, &lines[i], down))
        && !near(next).any(|i| over(&lines[i], b, up))
        && !titled(around.clone(), a, b)
        && (running(&lines[..=last]) || !headed(around, a, b))
        && one_language(
            &lines[(last + 1).saturating_sub(PAGE)..=last],
            &lines[next..lines.len().min(next + PAGE)],
        )
}

/// Whether the title of another text stands between the foot of one column and the head of the next
/// one. It reaches over both, so the columns below it are none of those above it. The words that a
/// page shows in large letters in the middle of its text have lines of the text beside them, or they
/// end as a sentence does.
fn titled<'a>(lines: impl Iterator<Item = &'a Line> + Clone, a: &Line, b: &Line) -> bool {
    let title = |l: &&Line| {
        (a.y..b.y).contains(&l.y)
            && l.x0 < a.x1 - 2. * b.em
            && l.x1 > b.x0 + 2. * b.em
            && (l.em > 1.08 * b.em || l.bold.1 && !b.bold.1)
    };
    let wide = |l: &&Line| l.x1 - l.x0;
    let widest = lines.clone().filter(title);
    let widest = widest.max_by(|k, l| wide(k).total_cmp(&wide(l)));
    widest.is_some_and(|title| {
        let own = |l: &Line| l.alike(title.em) && l.bold.1 == title.bold.1;
        let beside = |l: &Line| {
            let level = (l.y - title.y).abs() < title.em && l.alike(b.em);
            level && !own(l) && l.x0 < b.x1 && l.x1 > a.x0
        };
        let ends = |l: &Line| {
            let near = (l.y - title.y).abs() < 6. * title.em && l.ended;
            near && own(l) && l.x0 < title.x1 && l.x1 > title.x0
        };
        !lines.clone().any(|l| beside(l) || ends(l))
    })
}

/// Whether the last of these lines is one of a running text: it ends inside a word, or it ends where
/// the two lines above it do, as lines are set to the width of a column. The entries of a list end
/// where their words do.
fn running(lines: &[Line]) -> bool {
    let set = |a: &Line, b: &Line| (a.x1 - b.x1).abs() < 0.2 * b.em;
    match lines {
        [.., last] if last.hyphen => true,
        [.., a, b, last] => set(a, last) && set(b, last),
        _ => false,
    }
}

/// Whether each of two columns stands below a title of its own, as two lists beside each other do. The
/// two titles are level and in the same letters, each begins where its column does, and there is no
/// other title between them and the text, as there is below two heads of a page.
fn headed<'a>(lines: impl Iterator<Item = &'a Line> + Clone, a: &Line, b: &Line) -> bool {
    let above = |text: &Line, l: &&Line| l.y > text.y && l.x0 < text.x1 && l.x1 > text.x0;
    let large = |text: &Line, l: &&Line| l.em > 1.08 * text.em || l.bold.1 && !text.bold.1;
    let begins = |text: &Line, title: &Line| (title.x0 - text.x0).abs() < text.em;
    let own = (lines.clone()).filter(|l| above(a, l) && large(a, l));
    let own = own.min_by(|k, l| k.y.total_cmp(&l.y));
    let next = lines.filter(|l| above(b, l));
    let next = next.min_by(|k, l| k.y.total_cmp(&l.y));
    own.zip(next).is_some_and(|(own, next)| {
        (large(b, &next) && begins(a, own) && begins(b, next) && own.x1 < next.x0)
            && ((own.y - next.y).abs() < 0.3 * next.em && own.alike(next.em))
            && own.bold.1 == next.bold.1
    })
}

/// Whether two texts can be in one language: they share half of its small words, or fewer where a
/// text has not `MANY`. Without enough of them it is not known.
fn one_language(a: &[Line], b: &[Line]) -> bool {
    let all = |lines: &[Line]| {
        let mut all = [0; 4];
        for line in lines {
            (all.iter_mut().zip(line.small_words)).for_each(|(all, words)| *all |= words);
        }
        all
    };
    let foreign = |lines: &[Line], known: [u64; 4]| {
        let count = |of: [u64; 4]| of.iter().map(|words| words.count_ones()).sum::<u32>();
        let shared = |line: &Line| std::array::from_fn(|i| line.small_words[i] & known[i]);
        let words: u32 = lines.iter().map(|line| count(line.small_words)).sum();
        let shared: u32 = lines.iter().map(|line| count(shared(line))).sum();
        words >= WORDS && 2 * MANY * shared < words * words.min(MANY)
    };
    !(foreign(a, all(b)) && foreign(b, all(a)))
}

/// The lines of a text, for a view that forms its lines itself.
#[derive(Debug)]
pub struct Text {
    lines: Vec<Line>,
    /// With the lines that have no run.
    count: usize,
}

impl Text {
    /// A line is given by its runs.
    pub fn of<'a, L: IntoIterator<Item = Run<'a>>>(lines: impl Iterator<Item = L>) -> Self {
        let mut count = 0;
        let lines = lines.enumerate().filter_map(|(i, runs)| {
            count = i + 1;
            let mut runs = runs.into_iter();
            let mut line = Line::of(i, &runs.next()?);
            runs.for_each(|run| line.add(&run));
            Some(line)
        });
        let mut lines: Vec<_> = lines.collect();
        mirror(&mut lines);
        Self { lines, count }
    }

    /// What the lines say about each of them. A title in other letters can fill its line, and then
    /// nothing but its letters shows that the text begins below it.
    pub fn turns(&self) -> Vec<Turn> {
        let mut places = vec![None; self.count];
        columns(&self.lines, Vec::new(), &mut places);
        let turn = |place: Option<Place>| place.map_or(Turn::Open, |place| place.turn);
        let mut turns: Vec<Turn> = places.into_iter().map(turn).collect();
        // On a scan the letters change within a sentence too, and say nothing.
        let on = |pair: &&[Line]| matches!(turns[pair[1].first], Turn::On | Turn::Sure);
        let pairs = || self.lines.windows(2).filter(on);
        let inside = || pairs().filter(|pair| pair[1].small || pair[1].bare.0);
        let jumps = inside().filter(|pair| !pair[0].same(&pair[1])).count();
        if jumps >= JUMPS && 4 * jumps >= inside().count() {
            return turns;
        }
        let ends = |pair: &&[Line]| !pair[1].small && !pair[0].same(&pair[1]);
        let ends: Vec<usize> = pairs().filter(ends).map(|pair| pair[1].first).collect();
        for i in ends {
            if turns[i] == Turn::On {
                turns[i] = Turn::Edge;
            }
        }
        turns
    }

    /// Whether the last paragraph of a text goes on at the head of the next one.
    pub fn runs_over(&self, next: &Self) -> bool {
        let ends = |pair: &[Line]| !pair[0].over(&pair[1]);
        let from = self.lines.windows(2).rposition(ends).map_or(0, |i| i + 1);
        let to = next.lines.windows(2).position(ends);
        let to = to.map_or(next.lines.len(), |i| i + 1);
        goes_on(&self.lines[from..], &next.lines[..to]) && one_language(&self.lines, &next.lines)
    }

    /// Whether its last line is one of a running text, and not the entry of a list.
    pub fn runs(&self) -> bool {
        running(&self.lines)
    }

    /// The size of the letters in most of its lines.
    pub fn size(&self) -> f32 {
        let mut sizes: Vec<f32> = self.lines.iter().map(|l| l.em).collect();
        sizes.sort_unstable_by(f32::total_cmp);
        sizes.get(sizes.len() / 2).copied().unwrap_or(0.)
    }

    /// Whether the last paragraph of a page goes on at the head of the next page. Both texts are lines
    /// of one column each.
    pub fn turns_over(&self, next: &Self) -> bool {
        let ([_, _, .., a], [b, ..]) = (&self.lines[..], &next.lines[..]) else {
            return false;
        };
        a.rtl == b.rtl
            && !a.ended
            && a.alike(b.em)
            && Column::new(&self.lines).leads(&Column::new(&next.lines))
            && one_language(&self.lines, &next.lines)
    }
}

/// Mirrors the places of the lines that are read from the right.
fn mirror(lines: &mut [Line]) {
    for line in lines.iter_mut().filter(|line| line.rtl) {
        (line.x0, line.x1) = (-line.x1, -line.x0);
    }
}

/// Parts the lines where a column ends, or where something else stands before the lines in `parted`.
fn columns(lines: &[Line], parted: Vec<usize>, places: &mut [Option<Place>]) {
    let mut parted = parted.into_iter().peekable();
    let mut from = 0;
    // The column before, if nothing parts it from this one, and the letters of its last paragraph.
    let mut before: Option<(&[Line], usize)> = None;
    for to in 1..=lines.len() {
        while parted.next_if(|&line| line < to).is_some() {}
        let cut = parted.peek() == Some(&to);
        if to < lines.len() && !cut && lines[to - 1].over(&lines[to]) {
            continue;
        }
        let column = &lines[from..to];
        let over = before
            .filter(|(before, _)| goes_on(before, column) && meet(lines, from - 1, from, |_| true));
        let letters = Column::new(column).places(over.map(|(_, letters)| letters), places);
        // Names right below a title, each at a place of its own, are other letters than the title.
        let (first, above) = (&column[0], before.and_then(|(before, _)| before.last()));
        let title = |a: &Line| {
            let below = (0.5 * a.em..3. * a.em).contains(&(a.y - first.y)) && first.x0 < a.x1;
            below && a.bold.1 && a.lettered && !first.bold.0 && !a.alike(first.em)
        };
        if let Some(place) = places[first.first]
            .as_mut()
            .filter(|_| above.is_some_and(title))
        {
            place.turn = Turn::Edge;
        }
        before = (!cut).then_some((column, letters));
        from = to;
    }
    // The entries of an index are the same in all of its columns.
    let row = |l: &Line| register::Row {
        x0: l.x0,
        x1: l.x1,
        y: l.y,
        em: l.em,
        word: l.word,
        led: l.leaders.1,
        words: l.words,
    };
    for (i, begins) in register::turns(lines.iter().map(row)) {
        if let Some(place) = &mut places[lines[i].first] {
            place.turn = if begins { Turn::Entry } else { Turn::On };
            place.second &= !begins;
            place.amid &= !begins;
            place.in_sentence &= !begins;
            (place.on, place.full) = (!begins, !begins);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_to_left_ordinals_keep_their_punctuation() {
        assert_eq!(numbered("١٢. نص"), Some(('.', 12)));
        assert_eq!(numbered("(۲۴)"), Some(('(', 24)));
        for (a, b) in [("י.", "כ."), ("أ.", "ب."), ("ب.", "ج.")] {
            let (sign, n) = numbered(a).unwrap();
            assert_eq!(numbered(b), Some((sign, n + 1)));
        }
        for value in ["١.٢", "۲.۵", "١٩٨٤.", "א.ב.", "ا.ب.", "۱۲]", "١٢.٤ متر"]
        {
            assert_eq!(numbered(value), None, "{value}");
        }
    }

    /// Whether the second word of the second of three rows goes on in its line.
    fn goes_on_beside(rows: [&[(&str, f32, f32)]; 3]) -> bool {
        let mut lines = Vec::new();
        for (row, words) in rows.into_iter().enumerate() {
            for &(text, x0, x1) in words {
                let y = 500. - 12. * row as f32;
                let run = Run::new(text, (x0, x1), y, 10., false, |_, _| 0.);
                lines.push(Line::of(lines.len(), &run));
            }
        }
        let mut places = vec![None; lines.len()];
        columns(&lines, Vec::new(), &mut places);
        spread(&lines, &mut places);
        places[rows[0].len() + 1].is_some_and(|place| place.on)
    }

    #[test]
    fn notes_that_count_up_begin_a_line_each() {
        // The runs of each line: their letters, where they begin and end, and their size.
        type Runs = &'static [(&'static str, f32, f32, f32)];
        let begins = |rows: [Runs; 3], rise: f32| {
            let mut lines: Vec<Line> = Vec::new();
            for (row, runs) in rows.into_iter().enumerate() {
                let y = 500. - 12. * row as f32;
                let run = |&(text, x0, x1, em)| Run {
                    rise: if em < 10. { rise } else { 0. },
                    ..Run::new(text, (x0, x1), y, em, false, |_, _| 0.)
                };
                let mut line = Line::of(row, &run(&runs[0]));
                runs[1..].iter().for_each(|next| line.add(&run(next)));
                lines.push(line);
            }
            let mut places = vec![None; lines.len()];
            columns(&lines, Vec::new(), &mut places);
            let next = |place: Option<Place>| place.is_some_and(|place| place.turn == Turn::Next);
            places.into_iter().map(next).collect::<Vec<_>>()
        };
        const TEXT: Runs = &[("The river rose in the night, and the mill", 60., 260., 10.)];
        const FIRST: Runs = &[
            ("9", 60., 63., 6.),
            ("See the letters of the miller.", 65., 200., 10.),
        ];
        const SECOND: Runs = &[("10", 60., 66., 6.), ("The same, page 4.", 68., 150., 10.)];
        assert_eq!(begins([TEXT, FIRST, SECOND], 3.5), [false, true, true]);
        // The numbers of lines in the margin stand on their lines.
        assert_eq!(begins([TEXT, FIRST, SECOND], 0.), [false; 3]);
        // One note alone, two that do not count up, and numbers as large as the text.
        assert_eq!(begins([TEXT, FIRST, TEXT], 3.5), [false; 3]);
        assert_eq!(begins([TEXT, SECOND, FIRST], 3.5), [false; 3]);
        const LARGE: Runs = &[
            ("9", 60., 65., 10.),
            ("miles up the river stood a tower", 68., 260., 10.),
        ];
        const NEXT: Runs = &[("10", 60., 70., 10.), ("men lived in it", 73., 150., 10.)];
        assert_eq!(begins([TEXT, LARGE, NEXT], 3.5), [false; 3]);
    }

    #[test]
    fn a_title_over_both_columns_parts_them_and_a_quotation_does_not() {
        type Row = (&'static str, f32, f32, f32, f32);
        let parted = |between: &[Row]| {
            let foot: Row = ("at the foot of the first column", 60., 290., 200., 10.);
            let head: Row = ("and at the head of the next one", 320., 550., 700., 10.);
            let rows = [foot].into_iter().chain(between.iter().copied());
            let lines: Vec<_> = rows
                .chain([head])
                .enumerate()
                .map(|(i, (text, x0, x1, y, em))| {
                    Line::of(i, &Run::new(text, (x0, x1), y, em, false, |_, _| 0.))
                })
                .collect();
            titled(lines.iter(), &lines[0], &lines[lines.len() - 1])
        };
        let title: Row = ("The council of the river", 60., 500., 450., 18.);
        assert!(parted(&[title]));
        // In one column alone, above both of them, or in the letters of the text.
        assert!(!parted(&[("The council", 60., 160., 450., 18.)]));
        assert!(!parted(&[(
            "The council of the river",
            60.,
            500.,
            760.,
            18.
        )]));
        assert!(!parted(&[(
            "The council of the river",
            60.,
            500.,
            450.,
            10.
        )]));
        // With a line of the text beside it, or with the end of a sentence below it.
        assert!(!parted(&[
            title,
            ("the miller asked", 505., 550., 445., 10.)
        ]));
        assert!(!parted(&[
            title,
            ("let nobody in at night.", 60., 300., 428., 18.)
        ]));
    }

    #[test]
    fn a_line_has_room_for_few_words_that_stand_far_apart() {
        for (count, on) in [(8, true), (APART, true), (APART + 1, false)] {
            let place = |i: usize| 60. + 65. * i as f32;
            let words: Vec<_> = (0..count)
                .map(|i| ("asked", place(i), place(i) + 30.))
                .collect();
            let text = [("the miller asked them all", 60., place(count - 1) + 30.)];
            assert_eq!(goes_on_beside([&text, &words, &text]), on, "{count}");
        }
    }

    #[test]
    fn the_words_of_a_justified_line_have_text_above_or_below_their_gap() {
        let words = [("neighbours", 60., 110.), ("asked", 510., 540.)];
        let above = [(
            "the miller had heard the ice break in the night and all of his",
            60.,
            540.,
        )];
        let below = [(
            "for the corn of nine villages until the flood of that spring",
            60.,
            540.,
        )];
        assert!(goes_on_beside([&above, &words, &below]));
        // The key words of a paper beside its summary.
        let row = |key, text| [(key, 60., 142.), (text, 176., 540.)];
        let above = row(
            "external fixators",
            "from the first method, which was made for the wrist. The",
        );
        let words = row(
            "finger phalanges",
            "procedure consists of a closed reduction followed by the",
        );
        let below = row(
            "fracture fixation",
            "insertion of two wires. The ends of these wires are bent",
        );
        assert!(!goes_on_beside([&above, &words, &below]));
    }

    #[test]
    fn only_what_stands_right_below_a_title_is_a_name_below_it() {
        let below = |text, x, y| {
            let run =
                |text, x, y, em, bold| [Run::new(text, x, y, em, bold, |_, n| 0.5 * em * n as f32)];
            let title = run("The Second Wheel", (60., 148.), 500., 11., true);
            let lines = [title, run(text, x, y, 8., false)];
            Text::of(lines.into_iter()).turns()[1]
        };
        assert_eq!(below("Anna Miller", (120., 164.), 484.), Turn::Edge);
        assert_eq!(below("Anna Miller", (10., 54.), 484.), Turn::Edge);
        // The number of the page, and the first words of the next column.
        assert_eq!(below("2", (51., 55.), 442.), Turn::Open);
        assert_eq!(below("the wheel was", (230., 282.), 502.), Turn::Open);
    }
}
