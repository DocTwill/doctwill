//! Raised and lowered text, in one form for every format.
//!
//! `10³` without its mark reads `103`, and nobody can see that the value is wrong. Markdown and HTML
//! have tags for it. A reader cannot put tags into the cell of a table, as the writer of the table
//! escapes the text, so it puts [marks](Script::mark) around such text. The writer makes tags of
//! them. Text that is plain by contract, such as the value of a cell, gets the form of [`plain`],
//! and the text for a search that of [`typed`].
use crate::silent::without_forms;
use std::borrow::Cow;
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Raised,
    Lowered,
}

/// The marks around raised and around lowered text. Unicode sets these code points aside for the
/// inside of programs, so no text is meant to hold one.
const MARKS: [char; 4] = ['\u{fdd2}', '\u{fdd3}', '\u{fdd4}', '\u{fdd5}'];
const RAISED: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
const LOWERED: [char; 10] = ['₀', '₁', '₂', '₃', '₄', '₅', '₆', '₇', '₈', '₉'];
/// The signs that Unicode also has raised and lowered.
const SIGNS: [[char; 3]; 5] = [
    ['+', '⁺', '₊'],
    ['-', '⁻', '₋'],
    ['=', '⁼', '₌'],
    ['(', '⁽', '₍'],
    [')', '⁾', '₎'],
];
/// The length of a tag that opens.
const TAG: usize = Script::Raised.tags()[0].len();
/// Units that people write with a digit behind them, as in `km2` and `s-1`. Any single letter is
/// taken for one, as in `m2`, `x2` and `R2`.
const UNITS: [&str; 43] = [
    "Hz", "MJ", "MPa", "Pa", "cm", "dm", "fm", "ft", "gal", "ha", "hm", "hr", "in", "kJ", "kPa",
    "kg", "km", "lb", "mL", "mg", "mi", "min", "ml", "mm", "mol", "ms", "nm", "pm", "sec", "sr",
    "um", "yd", "µm", "μm", "CM", "FT", "KM", "Km", "MM", "дм", "км", "мм", "см",
];

impl Script {
    /// What stands around the text in Markdown and HTML.
    pub const fn tags(self) -> [&'static str; 2] {
        match self {
            Self::Raised => ["<sup>", "</sup>"],
            Self::Lowered => ["<sub>", "</sub>"],
        }
    }

    /// What stands around it in a text that goes to the writer of a table, or to [`tagged`].
    pub const fn marks(self) -> [&'static str; 2] {
        match self {
            Self::Raised => ["\u{fdd2}", "\u{fdd3}"],
            Self::Lowered => ["\u{fdd4}", "\u{fdd5}"],
        }
    }

    /// What the `vertAlign` of a run says in the parts of an Office package.
    pub fn named(value: &str) -> Option<Self> {
        match value {
            "superscript" => Some(Self::Raised),
            "subscript" => Some(Self::Lowered),
            _ => None,
        }
    }

    /// A text with the marks around it.
    pub fn mark(self, text: &str) -> String {
        let [open, close] = self.marks();
        format!("{open}{text}{close}")
    }

    /// Adds the text as it stands where no tag can: `³`, `⁻¹` or `₂` where Unicode has each of its
    /// signs, else `^(a)` or `_(max)`, and `^[1]` with the brackets of the text. A sign such as `*` or
    /// `®` says by itself what it is.
    pub fn push_plain(self, text: &str, out: &mut String) {
        let start = out.len();
        // The raised digits of `10¹⁰⁰` in a raised text are a level of their own.
        let levels = text.contains(digit) && text.contains(|c| unscripted(c).is_some());
        for c in text.chars() {
            let Some(c) = self.sign(c).filter(|_| !levels) else {
                out.truncate(start);
                return match text.contains(char::is_alphanumeric) {
                    true if inside(text, ['[', ']']).is_some() => {
                        out.extend([["^", "_"][self as usize], text]);
                    }
                    true => out.extend([["^(", "_("][self as usize], unbracketed(text), ")"]),
                    false => out.push_str(text),
                };
            };
            out.push(c);
        }
    }

    fn sign(self, c: char) -> Option<char> {
        let digits = [RAISED, LOWERED][self as usize];
        let c = match c {
            '0'..='9' => digits[c as usize - '0' as usize],
            '−' | '–' | '\u{2010}' | '\u{2011}' => SIGNS[1][1 + self as usize],
            _ => match SIGNS.iter().find(|signs| signs[0] == c) {
                Some(signs) => signs[1 + self as usize],
                None if digits.contains(&c) => c,
                None => SIGNS
                    .iter()
                    .map(|signs| signs[1 + self as usize])
                    .find(|sign| *sign == c)?,
            },
        };
        Some(c)
    }

    /// Adds the text behind `out` as people type it: `m2`, `H2O` and `Ca2+`. Where that would make
    /// another number or word, as in `10^3` or `Revenue^2`, a sign stays between the two.
    fn push_typed(self, text: &str, out: &mut String) {
        let own = |c| unscripted(c).is_some();
        if text.contains(own) && !text.chars().all(own) {
            // A level of its own, as in `10^10^100`
            return self.push_typed(&typed(&lifted(text, true)), out);
        }
        let keys = |c| match unscripted(c) {
            Some((_, c)) => c,
            None if minus(c) => '-',
            None => c,
        };
        let number: String = text.chars().map(keys).collect();
        let text = match () {
            _ if number.contains(char::is_alphabetic) => unbracketed(text),
            _ if number.contains(|c: char| !digit(c) && !"+-".contains(c)) => text,
            _ => &number,
        };
        if !self.joins(out, text) {
            out.push(['^', '_'][self as usize]);
        }
        out.push_str(text);
    }

    /// Whether the text follows what stands in front of it without a sign between them.
    fn joins(self, before: &str, text: &str) -> bool {
        match self {
            Self::Raised => beside(before, text),
            Self::Lowered => !(before.ends_with(digit) && text.starts_with(digit)),
        }
    }
}

/// `a` for `(a)`.
fn unbracketed(text: &str) -> &str {
    inside(text, ['(', ')']).unwrap_or(text)
}

/// What stands inside of one pair of brackets, if nothing else is in the text.
fn inside(text: &str, [open, close]: [char; 2]) -> Option<&str> {
    let inner = text.strip_prefix(open)?.strip_suffix(close)?;
    (!inner.contains([open, close])).then_some(inner)
}

/// The digit or sign that a raised or lowered character of Unicode stands for.
fn unscripted(c: char) -> Option<(Script, char)> {
    if !matches!(c, '²' | '³' | '¹' | '\u{2070}'..='\u{208e}') {
        return None;
    }
    [Script::Raised, Script::Lowered]
        .into_iter()
        .find_map(|script| {
            let digits = [RAISED, LOWERED][script as usize];
            let digit = (digits.iter().zip('0'..='9')).find(|(sign, _)| **sign == c);
            let sign = SIGNS.iter().find(|signs| signs[1 + script as usize] == c);
            let ascii = digit
                .map(|(_, digit)| digit)
                .or(sign.map(|signs| signs[0]))?;
            Some((script, ascii))
        })
}

/// The letters of a character that stands for several of them: the fonts of East Asia have units and
/// words in the square of one sign, such as `㎡`, `㎏` and `㌔`, and one for `℃`.
fn spelled(c: char) -> Option<String> {
    match c {
        // Its letters are `PH` in Unicode, but nobody writes it so.
        '㏗' => Some("pH".into()),
        '\u{3300}'..='\u{33ff}' | '℃' | '℉' => {
            let letters = std::iter::once(c).nfkc();
            Some(letters.map(|c| if c == '∕' { '/' } else { c }).collect())
        }
        _ => None,
    }
}

/// Whether a text holds a raised or lowered digit or sign of Unicode, or a character that is
/// [spelled]. Their first bytes in UTF-8 are C2 for the raised 1, 2 and 3, E3 for the squares, and E2
/// for all others.
pub fn signed(text: &str) -> bool {
    let bytes = text.as_bytes();
    let known = |at: usize| {
        matches!(
            bytes[at..],
            [0xc2, 0xb2 | 0xb3 | 0xb9, ..]
                | [0xe2, 0x81, 0xb0 | 0xb4..=0xbe, ..]
                | [0xe2, 0x82, 0x80..=0x8e, ..]
                | [0xe2, 0x84, 0x83 | 0x89, ..]
                | [0xe3, 0x8c..=0x8f, ..]
        )
    };
    // The first two bytes of these, for all pairs of a block at once. Kana begin with E3 too, and
    // quotation marks with E2, so that a look at each such byte takes long.
    let pair = |found: u8, (a, b): (&u8, &u8)| {
        let c2 = u8::from(*a == 0xc2) & u8::from(b & 0xf0 == 0xb0);
        let e2 = u8::from(*a == 0xe2) & u8::from(b.wrapping_sub(0x81) < 4);
        let e3 = u8::from(*a == 0xe3) & u8::from(b & 0xfc == 0x8c);
        found | c2 | e2 | e3
    };
    let last = bytes.len().saturating_sub(1);
    // Most texts are short and ASCII.
    !text.is_ascii()
        && (0..last).step_by(64).any(|start| {
            let end = last.min(start + 64);
            let pairs = bytes[start..end].iter().zip(&bytes[start + 1..=end]);
            pairs.fold(0, pair) > 0 && (start..end).any(known)
        })
}

fn digit(c: char) -> bool {
    c.is_ascii_digit()
}

fn minus(c: char) -> bool {
    matches!(c, '-' | '−' | '–' | '\u{2010}' | '\u{2011}')
}

/// Letters of East Asia and of Thai, which touch the unit behind them, as in `面積m²`.
fn eastern(c: char) -> bool {
    matches!(
        c,
        '\u{0e00}'..='\u{0eff}'
            | '\u{1100}'..='\u{11ff}'
            | '\u{3040}'..='\u{318f}'
            | '\u{3400}'..='\u{9fff}'
            | '\u{ac00}'..='\u{d7ff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{3ffff}'
    )
}

/// Whether a raised text follows what stands in front of it without a sign between them.
fn beside(before: &str, raised: &str) -> bool {
    if before.is_empty() || before.ends_with(char::is_whitespace) {
        return true;
    }
    if !raised.contains(char::is_alphanumeric) {
        return true;
    }
    // The charge of an ion, as in `SO42-`
    let charge = raised.trim_end_matches(['+', '-']);
    if charge.len() < raised.len() && charge.chars().all(digit) {
        return true;
    }
    // `面積m²` ends with the word `m`, and `（注²）` with one letter as well.
    let east = before.ends_with(eastern);
    let letters = |c: &char| c.is_alphabetic() && eastern(*c) == east;
    let word: usize = (before.chars().rev().take_while(letters))
        .map(char::len_utf8)
        .sum();
    let word = &before[before.len() - word..];
    let single = word.chars().count() == 1;
    match raised.strip_prefix('-').unwrap_or(raised) {
        number if number.chars().all(digit) => single || UNITS.contains(&word),
        // `Mme` and `Mlle`, but `x^n`
        letters => {
            single && letters.chars().nth(1).is_some() && letters.chars().all(char::is_alphabetic)
        }
    }
}

/// What a text is that a file moves off its line by a length, in the unit of its size. One that is
/// moved by less than a sixth of its size stands on its line; Word raises its own by a third.
pub fn moved(by: i32, size: i32) -> Option<Script> {
    match by.saturating_abs().saturating_mul(6) >= size {
        _ if by == 0 => None,
        true if by > 0 => Some(Script::Raised),
        true => Some(Script::Lowered),
        false => None,
    }
}

/// Whether a text that a file only moves off its line is an exponent or a mark: a few signs without a
/// gap that touch other text, `before` or `after` it. A longer one was moved to its place, as on a
/// form, and letters between letters are an ornament.
pub fn attached(text: &str, before: Option<char>, after: Option<char>) -> bool {
    let sign = |c: &char| !c.is_whitespace() && !c.is_control();
    let letter = |c: Option<char>| c.is_some_and(char::is_alphabetic);
    let shown = text.trim();
    let (mut signs, mut letters) = (0, letter(before) && letter(after));
    for c in shown.chars() {
        signs += 1;
        letters &= c.is_alphabetic();
        if signs > 8 || !sign(&c) {
            return false;
        }
    }
    let (first, last) = (text.chars().next(), text.chars().next_back());
    let touches = |one: Option<char>, two: Option<char>| {
        one.as_ref().is_some_and(sign) && two.as_ref().is_some_and(sign)
    };
    signs > 0 && !letters && (touches(before, first) || touches(last, after))
}

/// Whether a text holds one of the marks.
pub fn marked(text: &str) -> bool {
    // In UTF-8 they are EF B7 92 to EF B7 95. Few texts have the first of these bytes.
    let mark = |bytes: &[u8]| matches!(bytes, [0xef, 0xb7, 0x92..=0x95]);
    text.as_bytes().contains(&0xef) && text.as_bytes().windows(3).any(mark)
}

/// The words of a text with marks. A blank inside of raised or lowered text parts none, so that the
/// two marks around it stay together.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut inside = false;
    let parts = text.split(move |c: char| {
        inside = mark(c).map_or(inside, |(_, opens)| opens);
        !inside && c.is_whitespace()
    });
    parts.filter(|word| !word.is_empty())
}

/// The start of a text with marks that was cut off at its end. Raised or lowered text that was cut in
/// two is left out, for `10¹…` is not `10¹²`. Where nothing stands before it, what is there of it stays.
pub fn uncut(start: &str) -> Cow<'_, str> {
    let last = start.rfind(MARKS).unwrap_or(start.len());
    match start[last..].chars().next().and_then(mark) {
        Some((script, true)) if last == 0 => format!("{start}{}", script.marks()[1]).into(),
        Some((_, true)) => start[..last].into(),
        _ => start.into(),
    }
}

/// Where a text with tags can end early: at `end`, or in front of the raised or lowered text that
/// `end` is in, for `10<sup>1` is not `10<sup>12</sup>`. Zero where the text begins with it.
pub fn border(text: &str, end: usize) -> usize {
    let head = &text[..end];
    let inside = [Script::Raised, Script::Lowered].into_iter();
    let inside = inside.filter_map(|script| {
        let [open, close] = script.tags();
        let at = head.rfind(open)?;
        (!head[at..].contains(close)).then_some(at)
    });
    // A tag can be cut in two as well.
    let torn = head.rfind('<').filter(|at| {
        let tag = &text.as_bytes()[*at..];
        let tag = &tag[..tag.len().min(TAG)];
        at + TAG > end
            && [b"<sup>", b"<sub>"]
                .iter()
                .any(|open| open.starts_with(tag))
    });
    inside.chain(torn).min().unwrap_or(end)
}

/// The start of a text with tags, up to `end` or the [border] before it. Where the text begins with
/// raised or lowered text that goes on behind `end`, the words of that stay, without their tag.
pub fn start(text: &str, end: usize) -> &str {
    let at = border(text, end);
    if at > 0 || end <= TAG {
        return &text[..at];
    }
    let own = &text[TAG..end];
    let torn = own
        .rfind('<')
        .filter(|&at| "</su".starts_with(&own[at..]) || own[at..].starts_with("</su"));
    &own[..torn.unwrap_or(own.len())]
}

/// Whether each tag in a part of a text has its partner there.
pub fn whole(text: &str) -> bool {
    [Script::Raised, Script::Lowered].iter().all(|script| {
        let [open, close] = script.tags();
        let mut parts = text.rsplit(close);
        let last = parts.next().unwrap_or_default();
        !last.contains(open) && parts.all(|part| part.contains(open))
    })
}

/// The pieces of a text with marks. A mark without its partner is left out: a file that holds one
/// itself then opens no tag that nothing closes.
pub fn parts(text: &str) -> impl Iterator<Item = (Option<Script>, &str)> {
    let mut rest = text;
    std::iter::from_fn(move || {
        loop {
            let at = rest.find(MARKS).unwrap_or(rest.len());
            if at > 0 {
                let (before, after) = rest.split_at(at);
                rest = after;
                return Some((None, before));
            }
            let mark = rest.chars().next()?;
            let from = rest;
            rest = &rest[mark.len_utf8()..];
            for script in [Script::Raised, Script::Lowered] {
                let [open, close] = script.marks();
                if from.starts_with(open)
                    && let Some(end) = rest.find(MARKS)
                    && let Some(after) = rest[end..].strip_prefix(close)
                {
                    let inner = &rest[..end];
                    rest = after;
                    if end > 0 {
                        return Some((Some(script), inner));
                    }
                }
            }
        }
    })
}

/// The text without its marks, to compare it with one that has none.
pub fn bare(text: &str) -> Cow<'_, str> {
    if !marked(text) {
        return text.into();
    }
    parts(text).map(|(_, text)| text).collect()
}

/// The mark that opens (`true`) or closes a raised or lowered text.
fn mark(c: char) -> Option<(Script, bool)> {
    let at = MARKS.iter().position(|mark| *mark == c)?;
    Some(([Script::Raised, Script::Lowered][at / 2], at % 2 == 0))
}

/// How many levels of raised text in raised text are read. Each is written again for the one around it.
const LEVELS: usize = 4;

/// The text with one level of marks. A power in a power gets the form of [`plain`], as in
/// `10<sup>10¹⁰⁰</sup>`, so that its number does not run into the one below it.
fn level(text: &str) -> Cow<'_, str> {
    struct Level {
        closes: Script,
        says: Script,
        start: usize,
    }
    let mut last = false;
    let mut signs = text.chars().filter_map(mark);
    if !signs.any(|(_, opens)| std::mem::replace(&mut last, opens) && opens) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut levels: Vec<Level> = Vec::new();
    let mut deeper = 0_usize;
    let mut rest = text;
    while let Some(at) = rest.find(MARKS) {
        out.push_str(&rest[..at]);
        let sign = rest[at..].chars().next().and_then(mark);
        rest = &rest[at + MARKS[0].len_utf8()..];
        let Some((script, opens)) = sign else {
            continue;
        };
        if opens && levels.len() == LEVELS {
            deeper += 1;
        } else if opens {
            levels.push(Level {
                closes: script,
                says: script,
                start: out.len(),
            });
        } else if deeper > 0 {
            deeper -= 1;
        } else if let Some(n) = levels.iter().rposition(|level| level.closes == script) {
            levels.truncate(n + 1);
            let Some(level) = levels.pop() else {
                continue;
            };
            let inner = out.split_off(level.start);
            match levels.last_mut() {
                None => out.push_str(&level.says.mark(&inner)),
                // A pair right around another one says nothing more.
                Some(around)
                    if around.start == level.start
                        && rest.starts_with(around.closes.marks()[1]) =>
                {
                    around.says = level.says;
                    out.push_str(&inner);
                }
                Some(_) => level.says.push_plain(&inner, &mut out),
            }
        }
    }
    out.push_str(rest);
    out.into()
}

/// A power, the index of a formula and the mark of a note have no more letters than this. A longer
/// text is small print: nobody takes it for a part of the number before it.
const LONG: usize = 128;

/// The same text with marks only where they say something. Files split one raised text into several
/// runs and raise the blanks beside it, and some text is raised by [custom](customary) or as
/// [small print](small_print).
pub fn settled(text: &str) -> Cow<'_, str> {
    if !marked(text) {
        return text.into();
    }
    let text = &*level(text);
    // Each line for itself, with its break as a piece of its own
    let mut pieces: Vec<(Option<Script>, Cow<str>)> = Vec::new();
    for (script, part) in parts(text) {
        for (n, line) in part.split('\n').enumerate() {
            if n > 0 {
                pieces.push((None, "\n".into()));
            }
            match pieces.last_mut() {
                _ if line.is_empty() => {}
                Some((last, text)) if *last == script && text != "\n" => {
                    text.to_mut().push_str(line);
                }
                _ => pieces.push((script, line.into())),
            }
        }
    }
    let mut out = String::with_capacity(text.len());
    for line in pieces.split_inclusive(|(_, text)| text == "\n") {
        let small = small_print(line.iter().map(|(script, text)| (*script, &**text)));
        for (i, (script, part)) in line.iter().enumerate() {
            let inner = part.trim();
            let Some(script) = script.filter(|_| !small && !inner.is_empty()) else {
                out.push_str(part);
                continue;
            };
            let start = part.len() - part.trim_start().len();
            let end = start + inner.len();
            out.push_str(&part[..start]);
            let below = line.get(i + 1).map_or("", |(_, text)| text);
            let after = part[end..].chars().chain(below.chars()).next();
            let long = inner.chars().nth(LONG).is_some();
            match long || customary(script, &out, inner, after) {
                true => out.push_str(inner),
                false => out.push_str(&script.mark(inner)),
            }
            out.push_str(&part[end..]);
        }
    }
    out.into()
}

/// Whether a text is raised or lowered by custom alone: the end of a number or of an abbreviation,
/// as in `7th`, `1er`, `3ης` and `No`, the sign of a trade mark, a comma between the marks of two
/// notes, or the cents of a price. Anything that could be the mark of a note or an exponent is not.
pub fn customary(script: Script, before: &str, text: &str, after: Option<char>) -> bool {
    // The Greek ones stand last, without α, which can be the mark of a note.
    const AFTER_DIGIT: [&str; 25] = [
        "st", "nd", "rd", "th", "er", "re", "ere", "ère", "eme", "ème", "ieme", "ième", "nde",
        "os", "ος", "ου", "ης", "ων", "ους", "ες", "ον", "ην", "οι", "ο", "η",
    ];
    let text = text.trim();
    if text.chars().all(|c| ".,;:()[]/|'\"’”®™©℠".contains(c)) {
        return true;
    }
    let mut last = before.chars().rev();
    let previous = last.next();
    if script == Script::Lowered || after.is_some_and(char::is_alphanumeric) {
        return false;
    }
    let end = text.trim_end_matches('.').to_lowercase();
    let abbreviates = matches!(previous, Some('n' | 'N'))
        && !last.next().is_some_and(char::is_alphanumeric)
        && matches!(end.as_str(), "o" | "os");
    abbreviates
        || previous.is_some_and(digit) && AFTER_DIGIT.contains(&end.as_str())
        || completes(before, text, after)
}

/// Whether two raised digits end the number before them, behind its point: the cents of a price, `$14.`
/// and a small 95, or the minutes of a time, `07.` and a small 00. No note has a number that begins
/// with 0.
fn completes(before: &str, text: &str, after: Option<char>) -> bool {
    /// Characters to look back for the sign of the money: `$99,999`. A larger amount is no price of a
    /// list, but one at the end of a sentence with a note.
    const LONGEST: usize = 7;
    let point = ['.', ','];
    let (whole, part) = match text.strip_prefix(point) {
        Some(part) => (before, part),
        None => (before.strip_suffix(point).unwrap_or_default(), text),
    };
    let money = |c: char| "$€£¥₹₽₩₺₴".contains(c);
    let mut back = whole.chars().rev().take(LONGEST);
    part.len() == 2
        && part.chars().all(digit)
        && whole.ends_with(digit)
        && (part.starts_with('0')
            || after.is_some_and(money)
            || back
                .find(|c| !digit(*c) && !"., *\u{a0}".contains(*c))
                .is_some_and(money))
}

/// Whether the raised and lowered text of a line has nothing beside it that it is raised or lowered
/// against, and holds a word. Files set small print that way. A figure, a letter or a sign alone can
/// be the mark of a note.
pub fn small_print<'a>(line: impl IntoIterator<Item = (Option<Script>, &'a str)>) -> bool {
    let mut word = false;
    for (n, (script, text)) in line.into_iter().enumerate() {
        if script.is_some() {
            let mut words = text.split(|c: char| !c.is_alphabetic());
            word |= words.any(|word| word.chars().nth(2).is_some());
        } else if text.contains(char::is_alphanumeric) {
            // The number of an entry of a list is no text of its line.
            let number = text.trim().trim_end_matches(['.', ')']);
            let entry = n == 0 && number.len() < text.trim().len() && text.ends_with(' ');
            if !(entry && number.chars().all(digit)) {
                return false;
            }
        }
    }
    word
}

/// The [settled] text with tags in place of the marks.
pub fn tagged(text: &str) -> Cow<'_, str> {
    written(text, |script, part, out| {
        let [open, close] = script.tags();
        out.extend([open, part, close]);
    })
}

/// The [settled] text where no tag can stand, as [`Script::push_plain`] describes it.
pub fn plain(text: &str) -> Cow<'_, str> {
    written(text, Script::push_plain)
}

fn written(text: &str, write: impl Fn(Script, &str, &mut String)) -> Cow<'_, str> {
    if !marked(text) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    for (script, part) in parts(&settled(text)) {
        match script {
            Some(script) => write(script, part, &mut out),
            None => out.push_str(part),
        }
    }
    out.into()
}

/// The [settled] text as people type it: `m2`, `H2O`, `10^3`. A word or number behind such text
/// stays apart from it where both would become one, as in `log2 8`.
pub fn typed(text: &str) -> Cow<'_, str> {
    if !marked(text) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    // Whether the piece before is raised or lowered, and if it has a sign.
    let mut last = None;
    for (script, part) in parts(&settled(text)) {
        let Some(script) = script else {
            let apart = match last.take() {
                Some(true) => part.starts_with(char::is_alphanumeric),
                Some(false) => part.starts_with(digit) && out.ends_with(digit),
                None => false,
            };
            if apart {
                out.push(' ');
            }
            out.push_str(part);
            continue;
        };
        let start = out.len();
        script.push_typed(part, &mut out);
        // `m2` goes on in `W/m2K`, but a mark of a note does not.
        let alone = out[..start]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        last = Some(script == Script::Raised && (alone || out[start..].starts_with('^')));
    }
    out.into()
}

/// The text of [`plain`] with marks again, also for the raised and lowered digits and signs of
/// Unicode that the file itself holds, and with units [spelled]. What stands in brackets, as in
/// `x_(max)`, only where the text is known to be ours: a file can name a sheet `Table_(old)`.
fn lifted(text: &str, brackets: bool) -> Cow<'_, str> {
    if !signed(text) && !(brackets && text.contains(['^', '_'])) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut open: Option<Script> = None;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let sign = unscripted(c);
        let script = sign.map(|(script, _)| script);
        if script != open {
            out.push_str(open.map_or("", |script| script.marks()[1]));
            out.push_str(script.map_or("", |script| script.marks()[0]));
            open = script;
        }
        if let Some((script, inner, after)) = bracketed(rest).filter(|_| {
            let base = out.chars().next_back();
            brackets && base.is_some_and(|c| c.is_alphanumeric() || matches!(c, ')' | '%'))
        }) {
            out.push_str(&script.mark(inner));
            rest = after;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        match spelled(c) {
            Some(letters) => {
                out.push_str(&letters);
                // The 2 of `㎡` does not run into the number behind it.
                if letters.ends_with(digit) && rest.starts_with(digit) {
                    out.push(' ');
                }
            }
            None => out.push(sign.map_or(c, |(_, c)| c)),
        }
    }
    out.push_str(open.map_or("", |script| script.marks()[1]));
    out.into()
}

/// The text of `^(…)`, `^[…]` or the same with `_`, and what follows it.
fn bracketed(text: &str) -> Option<(Script, &str, &str)> {
    let script = match text.as_bytes().first()? {
        b'^' => Script::Raised,
        b'_' => Script::Lowered,
        _ => return None,
    };
    let (open, close) = match text.as_bytes().get(1)? {
        b'(' => ('(', ')'),
        b'[' => ('[', ']'),
        _ => return None,
    };
    let inner = &text[2..2 + text[2..].find(close)?];
    let after = &text[3 + inner.len()..];
    let whole = !inner.is_empty() && !inner.contains([open, '\n']);
    // Round brackets are ours, and square ones those of the text.
    let inner = if open == '[' {
        &text[1..text.len() - after.len()]
    } else {
        inner
    };
    whole.then_some((script, inner, after))
}

/// The [`plain`] form of a text with tags.
pub fn plain_of(text: &str) -> Cow<'_, str> {
    match untagged(text) {
        Cow::Borrowed(text) => text.into(),
        Cow::Owned(marks) => plain(&marks).into_owned().into(),
    }
}

/// The text with marks in place of the tags that DocTwill writes, and around the raised and lowered
/// digits and signs of Unicode: one file has `m²` or `㎡` where the next one raises the 2 of `m2`.
pub fn raised(text: &str) -> Cow<'_, str> {
    match untagged(text) {
        Cow::Borrowed(text) => lifted(text, false),
        Cow::Owned(marks) => lifted(&marks, false).into_owned().into(),
    }
}

/// The [`typed`] form of a text with tags, or with the digits and signs of Unicode, without the signs
/// that choose the form of an ideograph.
pub fn typed_of(text: &str) -> Cow<'_, str> {
    let text = match without_forms(text) {
        Cow::Borrowed(text) => text,
        Cow::Owned(text) => return typed_of(&text).into_owned().into(),
    };
    match raised(text) {
        Cow::Borrowed(text) => text.into(),
        Cow::Owned(marks) => typed(&marks).into_owned().into(),
    }
}

/// The same where a tag is what the file says, as in the cell of a worksheet.
pub fn typed_signs(text: &str) -> Cow<'_, str> {
    let text = match without_forms(text) {
        Cow::Borrowed(text) => text,
        Cow::Owned(text) => return typed_signs(&text).into_owned().into(),
    };
    match lifted(text, false) {
        Cow::Borrowed(text) => text.into(),
        Cow::Owned(marks) => typed(&marks).into_owned().into(),
    }
}

/// Where characters take more room typed than as they stand: `10²` as `10^2`, and `㎡` as `m2`.
fn costly(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    // A text of private characters keeps them.
    if !signed(text) || text.contains(|c| hidden(c).is_some()) {
        return found;
    }
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let mut end = start + c.len_utf8();
        let joins = match unscripted(c) {
            None if spelled(c).is_none() => continue,
            None => false,
            Some((script, sign)) => {
                let mut number = String::from(sign);
                let same = |c| unscripted(c).filter(|(other, _)| *other == script);
                while let Some((at, c)) = chars.next_if(|(_, c)| same(*c).is_some()) {
                    end = at + c.len_utf8();
                    number.extend(same(c).map(|(_, sign)| sign));
                }
                let before = &text[..start];
                let behind = before.ends_with(|c| unscripted(c).is_some());
                !behind && !text[end..].starts_with(digit) && script.joins(before, &number)
            }
        };
        if !joins {
            found.push(start..end);
        }
    }
    found
}

/// How many characters of a text take more room typed than as they stand.
pub fn costs(text: &str) -> usize {
    costly(text).len()
}

/// Where characters stand that nobody shall type: at the end of Unicode, in an area for private use.
/// The last three digits of their numbers stay.
const HELD: u32 = 0x10_f000;

/// The character that has a number of this area in its place.
fn hidden(c: char) -> Option<char> {
    let last = (c as u32).checked_sub(HELD)?;
    let block = match last {
        0xb2 | 0xb3 | 0xb9 => 0,
        0x300..=0x3ff => 0x3000,
        0..=0x2ff => 0x2000,
        _ => return None,
    };
    char::from_u32(block | last)
}

/// The text with all [costly] characters but the first ones out of the sight of [`typed_of`] and of
/// any other reader. [`released`] gives them back.
pub fn held(text: &str, first: usize) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let mut done = 0;
    for place in costly(text).into_iter().skip(first) {
        out.push_str(&text[done..place.start]);
        done = place.end;
        let hide = |c| char::from_u32(HELD | c as u32 & 0xfff).unwrap_or(c);
        out.extend(text[place].chars().map(hide));
    }
    out.push_str(&text[done..]);
    out
}

/// The text with the characters that [`held`] took out of sight.
pub fn released(text: &str) -> String {
    text.chars().map(|c| hidden(c).unwrap_or(c)).collect()
}

/// What `read` makes of a text for a search when only the first [costly] characters are typed, as in
/// `10^2` and `m2`, and the others stay `10²` and `㎡`.
pub fn partly(text: &str, first: usize, read: impl Fn(&str) -> String) -> String {
    match costs(text) {
        0 => read(text),
        _ => released(&read(&held(text, first))),
    }
}

/// The view with as many typed characters as fit, for a text where all of its `costs` do not. None
/// where not even the view without any fits.
pub fn fitted(
    costs: usize,
    view: impl Fn(usize) -> String,
    fits: impl Fn(&str) -> bool,
) -> Option<String> {
    let mut found = None;
    let (mut low, mut high) = (0, costs);
    while low < high {
        let first = (low + high) / 2;
        let view = view(first);
        if fits(&view) {
            (found, low) = (Some(view), first + 1);
        } else {
            high = first;
        }
    }
    found
}

/// The [`typed`] form of a title, also of `x^(a)` in it: to compare it with a text that may show it,
/// where the same is done to both.
pub fn typed_title(text: &str) -> Cow<'_, str> {
    let text = match without_forms(text) {
        Cow::Borrowed(text) => text,
        Cow::Owned(text) => return typed_title(&text).into_owned().into(),
    };
    let marks = untagged(text);
    match (&marks, lifted(&marks, true)) {
        (Cow::Borrowed(_), Cow::Borrowed(_)) => text.into(),
        (_, marks) => typed(&marks).into_owned().into(),
    }
}

/// The text with marks in place of the tags that DocTwill writes. Any other tag stays, and so does one
/// without its partner on the same line.
pub fn untagged(text: &str) -> Cow<'_, str> {
    untag(text, false)
}

/// The same for Markdown, where a tag behind a backslash is a text of the file. The backslashes stay.
pub fn untagged_markdown(text: &str) -> Cow<'_, str> {
    untag(text, true)
}

/// The same without the backslashes.
pub fn unescaped(text: &str) -> Cow<'_, str> {
    let marked = untag(text, true);
    match crate::plain::unescape(&marked) {
        Some(text) => text.into(),
        None => marked,
    }
}

fn untag(text: &str, escapes: bool) -> Cow<'_, str> {
    if !text.contains("<su") {
        return text.into();
    }
    // An even number of backslashes stands for signs of their own.
    let escaped = |line: &str, at: usize| {
        let before = line.as_bytes()[..at].iter().rev();
        escapes && before.take_while(|b| **b == b'\\').count() % 2 == 1
    };
    let mut out = String::with_capacity(text.len());
    let mut tags: Vec<(usize, &str, Option<&str>)> = Vec::new();
    let mut open: Vec<(usize, Script)> = Vec::new();
    for line in text.split_inclusive('\n') {
        tags.clear();
        open.clear();
        for (at, _) in line
            .match_indices('<')
            .filter(|(at, _)| !escaped(line, *at))
        {
            for script in [Script::Raised, Script::Lowered] {
                let ([start, end], [first, last]) = (script.tags(), script.marks());
                if line[at..].starts_with(start) {
                    open.push((tags.len(), script));
                    tags.push((at, start, None));
                } else if line[at..].starts_with(end)
                    && let Some((n, _)) = open.pop_if(|(_, last)| *last == script)
                {
                    tags[n].2 = Some(first);
                    tags.push((at, end, Some(last)));
                }
            }
        }
        let mut done = 0;
        for (at, tag, mark) in &tags {
            if let Some(mark) = mark {
                out.extend([&line[done..*at], mark]);
                done = at + tag.len();
            }
        }
        out.push_str(&line[done..]);
    }
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `10^3^` for raised and `H~2~O` for lowered text, as a short way to write the marks.
    fn m(text: &str) -> String {
        let mut open = [false; 2];
        let mut out = String::new();
        for c in text.chars() {
            let Some(at) = ['^', '~'].iter().position(|sign| *sign == c) else {
                out.push(c);
                continue;
            };
            open[at] = !open[at];
            out.push_str([Script::Raised, Script::Lowered][at].marks()[usize::from(!open[at])]);
        }
        out
    }

    #[test]
    fn a_text_has_tags_a_plain_form_and_one_for_a_search() {
        for (text, tags, plain_text, search) in [
            ("10^3^ kg", "10<sup>3</sup> kg", "10³ kg", "10^3 kg"),
            ("10^-6^ m", "10<sup>-6</sup> m", "10⁻⁶ m", "10^-6 m"),
            ("50 m^2^", "50 m<sup>2</sup>", "50 m²", "50 m2"),
            ("W/m^2^K", "W/m<sup>2</sup>K", "W/m²K", "W/m2K"),
            (
                "mol min^−1^",
                "mol min<sup>−1</sup>",
                "mol min⁻¹",
                "mol min-1",
            ),
            ("H~2~O", "H<sub>2</sub>O", "H₂O", "H2O"),
            ("SO~4~^2-^", "SO<sub>4</sub><sup>2-</sup>", "SO₄²⁻", "SO42-"),
            ("Na^+^ in", "Na<sup>+</sup> in", "Na⁺ in", "Na+ in"),
            ("C~max~", "C<sub>max</sub>", "C_(max)", "Cmax"),
            ("log~2~8", "log<sub>2</sub>8", "log₂8", "log2 8"),
            ("90m^2^3", "90m<sup>2</sup>3", "90m²3", "90m2 3"),
            (
                "面積m^2^以上",
                "面積m<sup>2</sup>以上",
                "面積m²以上",
                "面積m2以上",
            ),
            (
                "文章^2^（注^2^）",
                "文章<sup>2</sup>（注<sup>2</sup>）",
                "文章²（注²）",
                "文章^2（注2）",
            ),
            (
                "5 см^3^, 2 Km^2^",
                "5 см<sup>3</sup>, 2 Km<sup>2</sup>",
                "5 см³, 2 Km²",
                "5 см3, 2 Km2",
            ),
            ("101~2~", "101<sub>2</sub>", "101₂", "101_2"),
            ("1,234^2^", "1,234<sup>2</sup>", "1,234²", "1,234^2"),
            ("56^a^", "56<sup>a</sup>", "56^(a)", "56^a"),
            ("56^1,2^", "56<sup>1,2</sup>", "56^(1,2)", "56^1,2"),
            ("Revenue^2^", "Revenue<sup>2</sup>", "Revenue²", "Revenue^2"),
            ("GDP^(1)^", "GDP<sup>(1)</sup>", "GDP⁽¹⁾", "GDP^(1)"),
            ("56^(a)^", "56<sup>(a)</sup>", "56^(a)", "56^a"),
            ("56^[1]^", "56<sup>[1]</sup>", "56^[1]", "56^[1]"),
            ("x~[a]~, y", "x<sub>[a]</sub>, y", "x_[a], y", "x[a], y"),
            (
                "56^[1][2]^",
                "56<sup>[1][2]</sup>",
                "56^([1][2])",
                "56^[1][2]",
            ),
            ("^1^ Source", "<sup>1</sup> Source", "¹ Source", "1 Source"),
            ("^1^Source", "<sup>1</sup>Source", "¹Source", "1 Source"),
            (
                "a ^1^Source",
                "a <sup>1</sup>Source",
                "a ¹Source",
                "a 1 Source",
            ),
            ("5^*^", "5<sup>*</sup>", "5*", "5*"),
            ("p^§^", "p<sup>§</sup>", "p§", "p§"),
            ("x^n^", "x<sup>n</sup>", "x^(n)", "x^n"),
            ("M^me^ X", "M<sup>me</sup> X", "M^(me) X", "Mme X"),
            ("x^²^", "x<sup>²</sup>", "x²", "x2"),
            ("x^٢^", "x<sup>٢</sup>", "x^(٢)", "x^٢"),
            ("10^10¹⁰⁰^", "10<sup>10¹⁰⁰</sup>", "10^(10¹⁰⁰)", "10^10^100"),
            ("e^-x²^", "e<sup>-x²</sup>", "e^(-x²)", "e^-x2"),
        ] {
            let text = m(text);
            assert_eq!(tagged(&text), tags);
            assert_eq!(plain(&text), plain_text);
            assert_eq!(typed(&text), search);
            assert_eq!(untagged(tags), text);
            assert_eq!(plain_of(tags), plain_text);
            assert_eq!([typed_of(tags), typed_title(plain_text)], [search; 2]);
            // Of the plain form only the characters of Unicode are known to be raised or lowered.
            if !["^(", "_(", "^[", "_["]
                .iter()
                .any(|s| plain_text.contains(s))
            {
                assert_eq!([typed_of(plain_text), typed_signs(plain_text)], [search; 2]);
            }
        }
    }

    #[test]
    fn marks_stay_only_where_they_say_something() {
        for (text, settled_text) in [
            // One raised text in two runs, and a raised blank
            ("10^1^^2^^ ^kg", "10^12^ kg"),
            ("m^ 2 ^x", "m ^2^ x"),
            ("a^ ^b^^c", "a bc"),
            ("on the 7^th^ day", "on the 7th day"),
            ("7^t^^h^", "7th"),
            ("N^o^ 5, n^os^ 6", "No 5, nos 6"),
            ("7^th^a", "7^th^a"),
            ("ΤΗΣ 3^ΗΣ^ και 2^ος^, 1^ο^", "ΤΗΣ 3ΗΣ και 2ος, 1ο"),
            ("Σταθμός 4^α^ και x^η^", "Σταθμός 4^α^ και x^η^"),
            ("A7^b^", "A7^b^"),
            ("Neon^o^", "Neon^o^"),
            ("H~2~^th^", "H~2~^th^"),
            ("Mill^®^ of 1902", "Mill® of 1902"),
            ("5^1^^,^^2^", "5^1,2^"),
            ("see [1]^)^ or [2]~,~", "see [1]) or [2],"),
            // Cents and minutes, and notes behind a number
            ("only $14.^95^ each", "only $14.95 each"),
            ("€ 1.299^,00^", "€ 1.299,00"),
            ("9,^95^€", "9,95€"),
            ("07.^00^–15.^05^", "07.00–15.05"),
            ("only $14^95^ each", "only $14^95^ each"),
            ("in 2020.^56^ They", "in 2020.^56^ They"),
            ("paid $850,000.^30^ They", "paid $850,000.^30^ They"),
            ("for $14.^2^ They", "for $14.^2^ They"),
            // Text without a base on its line
            ("~Company Name~", "Company Name"),
            ("**~Phone~** ^2^", "**Phone** 2"),
            ("a\n~Company~\nm^2^", "a\nCompany\nm^2^"),
            ("- ^that parents^", "- that parents"),
            ("2. ^that parents^", "2. that parents"),
            ("2 ^that parents^", "2 ^that parents^"),
            ("^3)^", "^3)^"),
            ("^a, b^", "^a, b^"),
            ("^1^/~2~", "^1^/~2~"),
            ("a^b\nc^", "a^b^\n^c^"),
        ] {
            assert_eq!(settled(&m(text)), m(settled_text), "{text}");
        }
        // Small print behind a word
        let text = |letters: usize| m(&format!("a^{}^", "é ".repeat(letters / 2)));
        assert_eq!(settled(&text(128)).matches(MARKS).count(), 2);
        assert_eq!(settled(&text(132)).matches(MARKS).count(), 0);
    }

    #[test]
    fn a_mark_without_its_partner_opens_no_tag() {
        let [up, end, down, last] = MARKS;
        for (text, shown) in [
            (format!("a{up}b"), "ab"),
            (format!("a{end}b"), "ab"),
            (format!("{up}a{down}b{end}c{last}"), "<sup>ab</sup>c"),
            (format!("{up}{up}2{end}{end}"), "<sup>2</sup>"),
            (format!("{up}{down}2{last}{end}"), "<sub>2</sub>"),
            // Raised text in raised text
            (format!("10{up}10{up}100{end}{end}"), "10<sup>10¹⁰⁰</sup>"),
            (
                format!("x{down}i{down}max{last}{last}"),
                "x<sub>i_(max)</sub>",
            ),
            (format!("x{up}{up}2{end}n{end}"), "x<sup>²n</sup>"),
            (format!("x{up}{up}2"), "x2"),
        ] {
            assert_eq!(tagged(&text), shown);
            assert!(!marked(&plain(&text)) && !marked(&typed(&text)));
        }
        // Many marks take no more than the time to read them.
        for sign in MARKS {
            assert_eq!(settled(&sign.to_string().repeat(200_000)), "");
        }
        let deep = [up, end].map(|sign| sign.to_string().repeat(100_000));
        assert_eq!(
            tagged(&format!("a{}2{}", deep[0], deep[1])),
            "a<sup>2</sup>"
        );
        assert_eq!(lifted(&"a^(".repeat(20_000), true).len(), 60_000);
        assert_eq!(untagged(&"<sup>".repeat(200_000)).len(), 1_000_000);
    }

    #[test]
    fn the_characters_of_unicode_say_the_same_as_the_marks() {
        for (text, marks) in [
            ("m² and H₂O", "m^2^ and H~2~O"),
            ("10⁻¹² SO₄²⁻", "10^-12^ SO~4~^2-^"),
            ("⁽¹⁾", "^(1)^"),
            ("ⁿ 漢 ½", "ⁿ 漢 ½"),
        ] {
            assert_eq!(
                [lifted(text, true), lifted(text, false)],
                [m(marks), m(marks)]
            );
            assert_eq!(plain(&m(marks)), text);
        }
        assert_eq!(typed_of("Halls_(old), m²"), "Halls_(old), m2");
        assert_eq!(typed_of("m² or m<sup>2</sup>"), "m2 or m2");
        assert_eq!(typed_signs("m² or m<sup>2</sup>"), "m2 or m<sup>2</sup>");
        // The quick question knows the same characters.
        for c in '\0'..='\u{ffff}' {
            let known = unscripted(c).is_some() || spelled(c).is_some();
            assert_eq!(signed(&c.to_string()), known, "{c:?}");
        }
        assert!(!signed("’20 °C\u{a0}½ – naïve ⁿ") && signed("’20 °C\u{a0}½ – naïve ⁿ ₂"));
    }

    #[test]
    fn units_in_one_character_are_spelled() {
        for (text, search) in [
            ("建坪100㎡以上、5㎏/㎝", "建坪100m2以上、5kg/cm"),
            ("㎏f/㎠, kg㎡, 10³㎡, ㎡3", "kgf/cm2, kgm2, 10^3 m2, m2 3"),
            ("15℃, 59℉, 3㎧, 8㎯", "15°C, 59°F, 3m/s, 8rad/s2"),
            (
                "5㌔, 10㍍, ㌫, ㍻30年, ㏗7",
                "5キロ, 10メートル, パーセント, 平成30年, pH7",
            ),
            ("５ｋｇ ① № ㈱", "５ｋｇ ① № ㈱"),
        ] {
            assert_eq!(typed_of(text), search);
            assert_eq!(typed_signs(text), search);
            assert_eq!(plain_of(text), text);
        }
        for c in '\u{3300}'..='\u{33ff}' {
            let letters = spelled(c).unwrap();
            assert!(letters.chars().count() > 1 && !signed(&letters), "{c}");
        }
    }

    #[test]
    fn a_full_text_types_as_many_characters_as_fit() {
        let text = "10² m² of CO₂, 5㎡, Revenue¹ and 3㎏ at 10⁻⁶";
        let read = |text: &str| typed_of(text).into_owned();
        let view = |first| partly(text, first, read);
        assert_eq!(costs(text), 5);
        let longest = read(text).chars().count();
        for (room, shown) in [
            (4, "10^2 m2 of CO2, 5m2, Revenue^1 and 3kg at 10⁻⁶"),
            (3, "10^2 m2 of CO2, 5m2, Revenue^1 and 3㎏ at 10⁻⁶"),
            (1, "10^2 m2 of CO2, 5㎡, Revenue¹ and 3㎏ at 10⁻⁶"),
            (0, "10² m2 of CO2, 5㎡, Revenue¹ and 3㎏ at 10⁻⁶"),
        ] {
            let fits = |view: &str| view.chars().count() <= longest - 5 + room;
            assert_eq!(fitted(5, view, fits).as_deref(), Some(shown));
        }
        assert_eq!(fitted(5, view, |view| view.len() < 9), None);
        assert_eq!(partly("10² \u{10f0b2}", 0, read), "10^2 \u{10f0b2}");
        assert_eq!(costs("m² of H₂O, m<sup>2</sup>, x₁ and 100"), 0);
        assert_eq!(
            [costs("m²3"), costs("10₂"), costs("¹²³⁴ and 5¹²₃")],
            [1, 1, 2]
        );
        for c in ('\0'..='\u{ffff}').filter(|c| signed(&c.to_string())) {
            let text = format!("10{c}");
            let hidden = held(&text, 0);
            // `10⁺` takes no more room as `10+`.
            assert_eq!(signed(&hidden), costs(&text) == 0, "{c}");
            assert_eq!(released(&hidden), text);
        }
    }

    #[test]
    fn a_text_that_is_cut_off_keeps_no_part_of_an_exponent() {
        for (start, kept) in [
            ("Tons, 10", "Tons, 10"),
            ("Tons, 10^1", "Tons, 10"),
            ("Tons, 10^", "Tons, 10"),
            ("Tons, 10^12^", "Tons, 10^12^"),
            ("H~2~O^a", "H~2~O"),
            ("^all of it is rai", "^all of it is rai^"),
            ("", ""),
        ] {
            assert_eq!(uncut(&m(start)), m(kept));
        }
        let text = m("a^b c^  d~e~ ^f\ng^");
        let words: Vec<_> = words(&text).map(str::to_owned).collect();
        assert_eq!(words, ["a^b c^", "d~e~", "^f\ng^"].map(m));
    }

    #[test]
    fn a_text_with_tags_ends_early_only_outside_of_them() {
        let text = "Output of 10<sup>12</sup> t<sub>1</sub>";
        for end in 0..=text.len() {
            let expected = match end {
                13..25 => "Output of 10",
                28..39 => "Output of 10<sup>12</sup> t",
                _ => &text[..end],
            };
            assert_eq!(start(text, end), expected, "{end}");
        }
        // The words of a raised text that begins the whole stay, without a part of its tags.
        let text = "<sup>As of May</sup> 1,234";
        for (end, expected) in [
            (3, ""),
            (5, ""),
            (10, "As of"),
            (15, "As of May"),
            (18, "As of May"),
            (20, "<sup>As of May</sup>"),
        ] {
            assert_eq!(start(text, end).trim_end(), expected, "{end}");
        }
        for (text, expected) in [
            ("m<sup>2</sup> and CO<sub>2</sub>", true),
            ("no tag, 2 < 3", true),
            ("m<sup>2</sup", false),
            ("m<sup>2", false),
            ("p>2</sup> and", false),
            ("2</sup> and m<sup>3", false),
        ] {
            assert_eq!(whole(text), expected, "{text}");
        }
        // The rest of a text that was read only so far
        assert_eq!(start("10<su", 5), "10");
        assert_eq!(start("a < b", 3), "a <");
    }

    #[test]
    fn tags_that_are_not_whole_stay_as_they_are() {
        for text in [
            "<sup>2",
            "2</sup>",
            "<sup>2</sub>",
            "<sub>a\nb</sub>",
            "<sum>",
            "<sup",
        ] {
            assert_eq!(untagged(text), text);
        }
        assert_eq!(untagged("<sup>a<br>b</sup>"), Script::Raised.mark("a<br>b"));
        assert_eq!(
            untagged("<sup><sub>2</sub>"),
            format!("<sup>{}", Script::Lowered.mark("2"))
        );
        let power = Script::Raised.mark(&format!("10{}", Script::Raised.mark("100")));
        assert_eq!(untagged("<sup>10<sup>100</sup></sup>"), power);
    }
}
