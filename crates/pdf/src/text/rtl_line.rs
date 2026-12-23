//! The order in which a painted line with right-to-left text is read.
//!
//! A page shows where every run of a line stands, not where the reader begins.
//! UAX #9 says how a text becomes a painted line. The functions here go the
//! other way, and once for a whole line instead of once for each of its runs:
//! a number, a bracket, a comma and a Latin word take their place from what
//! stands beside them, whatever font they are set in.

#![forbid(unsafe_code)]

use super::bidi::{logical_run, mark, rtl_letter, turn_blanks};
use super::rtl_detector::is_rtl_diacritic;
use crate::layout::TextSpan;
use std::collections::HashMap;
use std::ops::Range;
use unicode_bidi::{bidi_class, BidiClass, BidiInfo, Level};

/// What a run says before its line is put in order: its text from left to
/// right as it is painted, and the parts of it that are in reading order.
#[derive(Debug, Clone, Default)]
pub struct Painted {
    pub(crate) text: String,
    pub(crate) words: Vec<Range<usize>>,
}

impl Painted {
    /// The painted text of a run that is put in order by itself for now, if
    /// what stands beside it can change that order.
    pub(crate) fn of(text: &str, words: &[Range<usize>]) -> Option<Box<Self>> {
        let settled = |c: char| rtl_letter(c) || mark(c) || c.is_whitespace();
        (!text.chars().all(settled)).then(|| {
            Box::new(Self {
                text: text.to_owned(),
                words: words.to_vec(),
            })
        })
    }

    /// Whether these are still the letters of a run that was changed since. Its
    /// brackets can have been turned.
    fn fits(&self, text: &str) -> bool {
        let sum = |t: &str| {
            t.chars().fold((0usize, 0u64), |n, c| {
                let c = mirrored(c).map_or(c, |other| other.min(c));
                (n.0 + 1, n.1 + u64::from(u32::from(c)))
            })
        };
        sum(&self.text) == sum(text)
    }
}

/// A run of a page with its painted text.
pub(crate) struct Run {
    pub span: TextSpan,
    pub shows: Shows,
}

/// What is known of the painted text of a run, which can be put together from
/// several that were painted one by one.
#[derive(Default)]
pub(crate) struct Shows {
    /// The parts of the text that are words in reading order already.
    words: Vec<Range<usize>>,
    /// Where each of the characters begins and how wide it is.
    glyphs: Vec<(f32, f32)>,
    /// The characters with which a text that was painted at once begins.
    starts: Vec<usize>,
}

impl Shows {
    pub(crate) fn of(span: &TextSpan, words: Vec<Range<usize>>) -> Self {
        Self {
            words,
            glyphs: places(span).collect(),
            starts: vec![0],
        }
    }

    /// Adds the text that goes on from byte `at` of the whole, with `blanks`
    /// put in before it. What is there already ends at `end`.
    pub(crate) fn join(&mut self, next: Self, at: usize, blanks: usize, end: f32) {
        let gap = next.glyphs.first().map_or(0., |g| (g.0 - end).max(0.));
        let blank = (end, gap / blanks.max(1) as f32);
        self.glyphs.extend(std::iter::repeat_n(blank, blanks));
        let from = self.glyphs.len();
        self.starts
            .extend(next.starts.iter().map(|start| start + from));
        self.glyphs.extend(next.glyphs);
        let words = next.words.into_iter();
        self.words.extend(words.map(|r| r.start + at..r.end + at));
    }
}

/// Gives a run the text that it shows from left to right. Returns the parts of
/// it whose letters are in reading order already.
pub(crate) fn paint(span: &mut TextSpan) -> Vec<Range<usize>> {
    let painted = span.rtl_painted.take();
    if span.rtl_keep_order {
        return Vec::new();
    }
    if let Some(painted) = painted.filter(|p| p.fits(&span.text)) {
        span.text = painted.text;
        return painted.words;
    }
    if !span.rtl_draw_logical {
        return Vec::new();
    }
    // The blank that is read last stands at the left end.
    turn_blanks(&mut span.text);
    let start = span.text.len() - span.text.trim_start().len();
    let end = span.text.trim_end().len();
    let word = start..end.max(start);
    let mut words = vec![word];
    words.retain(|r| !r.is_empty());
    words
}

/// A run on a line whose order is not known, put in order by itself.
fn alone(run: Run) -> TextSpan {
    let Run { mut span, shows } = run;
    if !span.rtl_keep_order && span.text.chars().any(rtl_letter) {
        span.text = logical_run(&span.text, &shows.words);
        span.rtl_draw_logical = true;
    }
    span
}

// One character stands for each class of UAX #9 in the text that the
// algorithm sees, so that the rules below can set the class of a sign.
const RIGHT: char = 'א';
const LEFT: char = 'a';
const DIGIT: char = '1';
const ARABIC_DIGIT: char = '١';
const BLANK: char = ' ';

/// A letter with its marks, a sign, or a word that is in reading order.
struct Unit {
    /// Its bytes in the line.
    at: Range<usize>,
    /// The place of its first character, counted in characters.
    nth: usize,
    first: char,
    class: char,
}

fn class(c: char) -> char {
    if rtl_letter(c) {
        return RIGHT;
    }
    match bidi_class(c) {
        BidiClass::R | BidiClass::AL => RIGHT,
        BidiClass::L => LEFT,
        BidiClass::EN => DIGIT,
        BidiClass::AN => ARABIC_DIGIT,
        BidiClass::ES => '+',
        BidiClass::CS => ',',
        BidiClass::ET => '$',
        BidiClass::WS | BidiClass::B | BidiClass::S => BLANK,
        _ if mirrored(c).is_some() => c,
        _ => '!',
    }
}

/// The sign that faces the other way.
pub(crate) fn mirrored(c: char) -> Option<char> {
    const PAIRS: [(char, char); 7] = [
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('«', '»'),
        ('‹', '›'),
        ('<', '>'),
        ('⟨', '⟩'),
    ];
    PAIRS.iter().find_map(|&(open, close)| match c {
        c if c == open => Some(close),
        c if c == close => Some(open),
        _ => None,
    })
}

fn opens(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '«' | '‹' | '⟨')
}

fn closes(c: char) -> bool {
    matches!(c, ')' | ']' | '}' | '»' | '›' | '⟩')
}

/// A sign that ends a clause: no word begins with it.
fn ends_clause(c: char) -> bool {
    matches!(
        c,
        '.' | ',' | ';' | ':' | '!' | '?' | '\u{61f}' | '\u{60c}' | '\u{61b}'
    )
}

fn units(text: &str, words: &[Range<usize>]) -> Vec<Unit> {
    let mut words = words.iter().peekable();
    let mut out: Vec<Unit> = Vec::with_capacity(text.len());
    for (nth, (i, c)) in text.char_indices().enumerate() {
        while words.peek().is_some_and(|r| r.end <= i) {
            words.next();
        }
        let inside = words.peek().is_some_and(|r| r.start < i);
        match out.last_mut() {
            Some(unit) if inside || mark(c) => {
                unit.at.end = i + c.len_utf8();
                // A word counts as its letters do, not as the sign before them.
                if rtl_letter(c) {
                    unit.class = RIGHT;
                    unit.first = c;
                }
            }
            _ => out.push(Unit {
                at: i..i + c.len_utf8(),
                nth,
                first: c,
                class: class(c),
            }),
        }
    }
    out
}

/// The pairs of brackets of a painted line, each with whether it faces away
/// from what it holds, `)text(`. Such a pair was written from right to left, and
/// the file gives the signs that were written, not the ones that are seen. The
/// end of one pair and the begin of the next, `(a) text (b)`, are none.
fn pairs(units: &[Unit]) -> Vec<(usize, usize, bool)> {
    let blank = |at: Option<usize>| {
        let unit = at.and_then(|at| units.get(at));
        unit.is_none_or(|unit| unit.class == BLANK)
    };
    let mut open: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    for (i, unit) in units.iter().enumerate() {
        if !(opens(unit.first) || closes(unit.first)) {
            continue;
        }
        match open.last() {
            Some(&j) if Some(units[j].first) == mirrored(unit.first) => {
                open.pop();
                let away = closes(units[j].first);
                // A bracket belongs to the side on which it touches the text.
                let apart = (blank(Some(j + 1)) && !blank(j.checked_sub(1)))
                    || (blank(i.checked_sub(1)) && !blank(Some(i + 1)));
                match away && apart {
                    true => open.push(i),
                    false => out.push((j, i, away)),
                }
            }
            _ => open.push(i),
        }
    }
    out
}

/// How many units up to each one are of the classes asked for.
fn counts(units: &[Unit], of: impl Fn(char) -> bool) -> Vec<usize> {
    let mut n = 0;
    let sums = units.iter().map(|unit| {
        n += usize::from(of(unit.class));
        n
    });
    sums.collect()
}

/// How often the pairs of a right-to-left line show the brackets that were
/// written, and how often those that are seen.
fn signs_given(units: &[Unit]) -> (usize, usize) {
    let latin = counts(units, |c| c == LEFT);
    let (mut written, mut seen) = (0, 0);
    for (from, to, away) in pairs(units) {
        // One around Latin text alone can have been written from left to right.
        written += usize::from(away);
        seen += usize::from(!away && to > from + 1 && latin[from] == latin[to]);
    }
    (written, seen)
}

/// Rule N0 for the brackets of a line that is read from the right: what is
/// read before a pair stands on its right side.
fn settle_brackets(units: &mut [Unit], written: bool) {
    let strong = |c: char| matches!(c, LEFT | RIGHT | DIGIT | ARABIC_DIGIT);
    let latin = counts(units, |c| c == LEFT);
    let other = counts(units, |c| matches!(c, RIGHT | DIGIT | ARABIC_DIGIT));
    let mut last = RIGHT;
    let mut before = vec![RIGHT; units.len()];
    for (i, unit) in units.iter().enumerate().rev() {
        before[i] = last;
        if strong(unit.class) {
            last = unit.class;
        }
    }
    for (from, to, away) in pairs(units) {
        let class = if away || other[to] > other[from] {
            RIGHT
        } else if latin[to] == latin[from] {
            continue;
        } else if written || before[to] == LEFT {
            // The file would show a pair that was written from right to left
            // facing away.
            LEFT
        } else {
            RIGHT
        };
        units[from].class = class;
        units[to].class = class;
    }
}

/// A number that is set with wide spaces, `2 0 2 4`, is still one number: three
/// or more single digits in a row, with nothing but blanks between them.
fn join_spaced_digits(units: &mut [Unit]) {
    let mut from = 0;
    while from < units.len() {
        let class = units[from].class;
        if class != DIGIT && class != ARABIC_DIGIT {
            from += 1;
            continue;
        }
        let (mut digits, mut last, mut at) = (1, from, from + 1);
        let mut single = true;
        while at < units.len() && (units[at].class == class || units[at].class == BLANK) {
            if units[at].class == class {
                single &= units[at - 1].class == BLANK;
                digits += 1;
                last = at;
            }
            at += 1;
        }
        if single && digits > 2 {
            for unit in &mut units[from..last] {
                unit.class = class;
            }
        }
        from = at;
    }
}

/// Which units belong to the address of a page or of a mailbox. That is one word,
/// read from the left in every script.
fn addresses(units: &[Unit]) -> Vec<bool> {
    let mut out = Vec::with_capacity(units.len() + 1);
    for word in units.split(|u| matches!(u.class, RIGHT | BLANK)) {
        let holds = |sign: &[char]| {
            let mut parts = word.windows(sign.len());
            parts.any(|part| part.iter().map(|u| u.first).eq(sign.iter().copied()))
        };
        let address = holds(&['@']) || holds(&[':', '/', '/']) || holds(&['w', 'w', 'w', '.']);
        out.extend(word.iter().map(|_| address));
        out.push(false);
    }
    out
}

/// Latin words of several runs that were painted one after the other to the left
/// are read in that order, and so is a number to the left of such a word: what
/// stands between them belongs to the right-to-left text. A list of names, or a
/// name before the year in brackets, look like one phrase otherwise. A number
/// on the right side of a word, or beside another number, stays with it as it
/// is seen, unless the file marks each of the numbers as an item of its own.
fn part_by_painting(units: &mut [Unit], line: &Text, runs: &[Run]) {
    let run = |unit: &Unit| line.glyphs[unit.nth].0.map(|run| &runs[run].span);
    let address = addresses(units);
    let mut last: Option<usize> = None;
    for i in 0..units.len() {
        match units[i].class {
            RIGHT => last = None,
            LEFT | DIGIT | ARABIC_DIGIT => {
                if let Some(from) = last.replace(i).filter(|&from| from + 1 < i) {
                    let latin = [from, i].map(|i| units[i].class == LEFT);
                    let falls = |(a, b): (&TextSpan, &TextSpan)| {
                        let items = !latin[0] && a.mcid.is_some() && a.mcid != b.mcid;
                        a.sequence > b.sequence && (latin[1] || items)
                    };
                    let pair = run(&units[from]).zip(run(&units[i]));
                    let one = address[from..=i].iter().all(|&a| a);
                    if !one && pair.is_some_and(falls) {
                        for unit in &mut units[from + 1..i] {
                            unit.class = RIGHT;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// On a line that is read from the left, a number on the right side of the
/// right-to-left words does not belong to them: it would be painted on their
/// left side. One between two of those words does.
fn settle_from_left(units: &mut [Unit]) {
    let mut inside = false;
    for unit in units.iter_mut().rev() {
        match unit.class {
            RIGHT => inside = true,
            LEFT => inside = false,
            DIGIT | ARABIC_DIGIT if !inside => unit.class = LEFT,
            _ => {}
        }
    }
}

/// Settles the classes that the algorithm would take from what is read before
/// a sign, which in a painted line stands on its other side.
fn settle(units: &mut [Unit], arabic: bool, written: bool) {
    // W7 makes a European number part of the Latin words that it follows.
    // One painted to the left of a Latin word was written as part of it too:
    // two runs of their own would stand the other way round.
    let mut latin = false;
    for unit in units.iter_mut().rev() {
        match unit.class {
            LEFT => latin = true,
            RIGHT | ARABIC_DIGIT => latin = false,
            DIGIT if latin => unit.class = LEFT,
            _ => {}
        }
    }
    // W2. Behind Arabic letters the digits 0 to 9 count as Arabic ones, so
    // that the two years of a span change their places in the painted line.
    if arabic {
        let mut latin = false;
        for unit in units.iter_mut() {
            match unit.class {
                LEFT => latin = true,
                RIGHT => latin = false,
                DIGIT if !latin => unit.class = ARABIC_DIGIT,
                _ => {}
            }
        }
    }
    join_spaced_digits(units);
    for i in 0..units.len() {
        let before = i.checked_sub(1).map(|i| units[i].class);
        let after = units.get(i + 1).map(|u| u.class);
        let digit = |c: Option<char>| c.is_some_and(|c| c == DIGIT || c == ARABIC_DIGIT);
        let blank = |c: Option<char>| c.is_none_or(|c| c == BLANK);
        let class = match units[i].first {
            // The end of a clause that was typed along with its Latin word.
            c if ends_clause(c) && blank(after) => before.filter(|&c| c == LEFT),
            '-' | '+' | '\u{2212}' if blank(before) && digit(after) && of_number(units, i) => after,
            '%' | '\u{66a}' if digit(before) => before,
            // No number of these scripts begins with it.
            '%' | '\u{66a}' if digit(after) => Some(RIGHT),
            _ => None,
        };
        if let Some(class) = class {
            units[i].class = class;
        }
    }
    settle_brackets(units, written);
}

/// Whether the sign on the left side of a number is its minus or plus sign: the
/// number has a fraction, it stands in a row of three or more, or it is that of a
/// telephone, `+972-4-829`. Whoever reads from the right meets another whole
/// number before that sign: `1-` begins an item, `31- 40` is a span, `18+` an age.
fn of_number(units: &[Unit], sign: usize) -> bool {
    let digit = |u: &Unit| u.class == DIGIT || u.class == ARABIC_DIGIT;
    let part = |u: &Unit| digit(u) || matches!(u.first, '.' | ',' | '/' | '\u{66b}' | '\u{66c}');
    let end = units[sign + 1..].iter().take_while(|&u| part(u)).count();
    let number = &units[sign + 1..sign + 1 + end];
    let slashes = number.iter().filter(|u| u.first == '/').count();
    let parted = number.windows(2).any(|u| !digit(&u[0]) && digit(&u[1]));
    let word = units[sign + 1..].iter().take_while(|u| u.class != BLANK);
    let telephone = units[sign].first == '+' && word.filter(|u| digit(u)).nth(3).is_some();
    if units[sign].first == '\u{2212}' || telephone || parted && slashes < 2 {
        return true;
    }
    // Enough of the line to hold three numbers.
    let near = &units[sign.saturating_sub(64)..units.len().min(sign + 64)];
    let row = |u: &&Unit| part(u) || matches!(u.class, BLANK | '+' | '$');
    let at = sign.min(64);
    let from = at - near[..at].iter().rev().take_while(row).count();
    let to = at + near[at..].iter().take_while(row).count();
    let words = near[from..to].split(|u| u.class == BLANK);
    words.filter(|word| word.iter().any(digit)).nth(2).is_some()
}

/// The levels of UAX #9 for the units of a painted line.
fn levels(units: &[Unit], rtl: bool) -> Vec<Level> {
    let classes: String = units.iter().map(|u| u.class).collect();
    let base = if rtl { Level::rtl() } else { Level::ltr() };
    let info = BidiInfo::new(&classes, Some(base));
    classes
        .char_indices()
        .map(|(i, _)| info.levels[i])
        .collect()
}

/// A minus sign that is painted behind a number stands before it in the text.
/// The number then does not belong to the Latin word on its left side: a blank
/// of the right-to-left text parts them.
fn part_signed_numbers(units: &[Unit], levels: &mut [Level], base: Level) {
    for sign in 1..units.len() {
        if !levels[sign].is_rtl()
            || !levels[sign - 1].is_ltr()
            || !matches!(units[sign].first, '-' | '+' | '\u{2212}')
        {
            continue;
        }
        let part = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '%');
        let mut start = sign;
        while start > 0 && levels[start - 1].is_ltr() && part(units[start - 1].first) {
            start -= 1;
        }
        let number = &units[start..sign];
        if !number.iter().any(|u| u.first.is_ascii_digit())
            || !matches!(units[sign - 1].first, '0'..='9' | '%')
        {
            continue;
        }
        let mut blank = start;
        while blank > 0 && levels[blank - 1].is_ltr() && units[blank - 1].first.is_whitespace() {
            blank -= 1;
        }
        if blank < start && blank > 0 && levels[blank - 1].is_ltr() {
            levels[blank..start].fill(base);
        }
    }
}

/// Whether the brackets of a line that was turned face the wrong way, told by
/// what stands beside them: an opening one follows a blank, and a closing one is
/// followed by a blank or by the sign that ends a clause.
fn brackets_turned(units: &[Unit], levels: &[Level], order: &[usize]) -> bool {
    let (mut right, mut wrong) = (0, 0);
    for (at, &i) in order.iter().enumerate() {
        let c = units[i].first;
        if levels[i].is_ltr() || !(opens(c) || closes(c)) {
            continue;
        }
        let outside = |i: Option<&usize>| {
            i.is_none_or(|&i| units[i].class == BLANK || ends_clause(units[i].first))
        };
        let before = outside(at.checked_sub(1).and_then(|at| order.get(at)));
        let after = outside(order.get(at + 1));
        if before != after {
            if before == opens(c) {
                right += 1;
            } else {
                wrong += 1;
            }
        }
    }
    wrong > right
}

/// The painted units in the order in which they are read, each with the sign
/// that takes its place if a bracket faces the wrong way. A file that maps its
/// glyphs to the text gives the bracket that was `written`, one that maps them
/// to their shapes gives the one that is seen.
fn read(units: &[Unit], rtl: bool, written: Option<bool>) -> Vec<(usize, Option<char>)> {
    let mut levels = levels(units, rtl);
    if rtl {
        part_signed_numbers(units, &mut levels, Level::rtl());
    }
    let order = BidiInfo::reorder_visual(&levels);
    let turned = match written {
        Some(written) => !written,
        None => brackets_turned(units, &levels, &order),
    };
    let single = |u: &Unit| u.at.len() == u.first.len_utf8();
    order
        .into_iter()
        .map(|i| {
            let other = mirrored(units[i].first).filter(|_| single(&units[i]));
            (i, other.filter(|_| turned && levels[i].is_rtl()))
        })
        .collect()
}

/// Whether the end of a line says in which direction it is read: it neither
/// begins with the sign that ends a clause, nor with a name whose value then
/// stands before it.
fn own_direction(units: &[Unit]) -> Option<bool> {
    let first = units.iter().position(|u| u.class != BLANK)?;
    let units = &units[first..];
    // Brackets around Latin text that were written from right to left.
    let latin = counts(units, |c| c == LEFT);
    let other = counts(units, |c| c == RIGHT);
    let around_latin = |&(from, to, away): &(usize, usize, bool)| {
        away && latin[to] > latin[from] && other[to] == other[from]
    };
    if pairs(units).iter().any(around_latin) {
        return Some(true);
    }
    // The page of an address, `https://a.b/page`, stands at the right of its
    // host only in a line that is read from the left.
    let mut words = units.split(|u| u.class == BLANK);
    if words.any(|word| {
        let host = word
            .windows(3)
            .position(|s| s.iter().map(|u| u.first).eq("://".chars()));
        let mut path = word[host.unwrap_or(word.len())..].windows(2);
        path.any(|s| matches!(s[0].first, '/' | '=') && s[1].class == RIGHT)
    }) {
        return Some(false);
    }
    let next = units.get(1)?;
    if ends_clause(units[0].first) && (next.class == RIGHT || next.first != units[0].first) {
        return (next.class != BLANK).then_some(true);
    }
    // `Name: ` or `12. ` at the left end, before right-to-left text.
    let end = units.iter().position(|u| u.class == RIGHT)?;
    let label = units[..end].iter().rposition(|u| u.class != BLANK)?;
    let number = units[..label].iter().all(|u| u.first.is_numeric());
    let label = label > 0
        && label + 1 < end
        && units[..label]
            .iter()
            .any(|u| matches!(u.class, LEFT | DIGIT))
        && (units[label].first == ':' || number && matches!(units[label].first, '.' | ')'));
    label.then_some(false)
}

/// A part of a line without a gap as wide as one between columns.
struct Part {
    runs: Vec<usize>,
    y: f32,
    size: f32,
    left: f32,
    right: f32,
    rtl: usize,
    ltr: usize,
    arabic: bool,
    brackets: bool,
    line: usize,
}

impl Part {
    /// The direction of a part whose letters are all of one kind.
    fn pure(&self) -> Option<bool> {
        match (self.rtl, self.ltr) {
            (1.., 0) => Some(true),
            (0, 2..) => Some(false),
            _ => None,
        }
    }
}

fn upright(s: &TextSpan) -> bool {
    s.wmode == 0
        && s.rotation_degrees == 0.
        && !s.mirrored
        && s.bbox.x.is_finite()
        && s.bbox.y.is_finite()
        && s.bbox.width.is_finite()
        && !s.text.is_empty()
}

/// From this width on, in the size of its font, a blank is stretched over an indent or the gap
/// between two columns, and no space between two words.
const STRETCHED: f32 = 2.0;

/// Whether a run is nothing but such a blank. The gap parts the words without it.
fn stretched(s: &TextSpan) -> bool {
    let blanks = s.text.chars().take_while(|c| c.is_whitespace()).count();
    let wide = s.bbox.width > STRETCHED * s.font_size * blanks as f32;
    wide && upright(s) && s.text.trim().is_empty()
}

/// Takes the room of such blanks off both ends of a run.
fn end_at_words(run: &mut Run) {
    let Run { span, shows } = run;
    let blank = |c: &char| c.is_whitespace();
    let count = shows.glyphs.len();
    let front = span.text.chars().take_while(blank).count();
    let back = span.text.chars().rev().take_while(blank).count();
    if front + back == 0
        || front >= count
        || span.rtl_keep_order
        || span.text.chars().count() != count
    {
        return;
    }
    let far = |g: &(f32, f32)| g.1 > STRETCHED * span.font_size;
    let from = shows.glyphs[..front].iter().rposition(far);
    let to = shows.glyphs[count - back..].iter().position(far);
    if from.is_none() && to.is_none() {
        return;
    }
    let (mut left, mut right) = (span.bbox.x, span.bbox.x + span.bbox.width);
    let from = from.map_or(0, |n| n + 1);
    if from > 0 {
        left = shows.glyphs[from - 1].0 + shows.glyphs[from - 1].1;
        shows.glyphs[..from].fill((left, 0.));
    }
    if let Some(n) = to.map(|n| count - back + n) {
        right = shows.glyphs[n].0;
        shows.glyphs[n..].fill((right, 0.));
    }
    span.bbox.x = left;
    span.bbox.width = (right - left).max(0.);
    span.char_widths = shows.glyphs.iter().map(|g| g.1).collect();
    span.char_x_offsets.clear();
}

/// The parts of all lines from top to bottom, those of a line from the left.
fn parts(runs: &[Run], wide: impl Fn(f32) -> f32) -> Vec<Part> {
    let upright = (0..runs.len()).filter(|&i| upright(&runs[i].span));
    let (marks, mut order): (Vec<usize>, Vec<usize>) =
        upright.partition(|&i| only_marks(&runs[i].span.text));
    let at = |i: usize| &runs[i].span.bbox;
    order.sort_by(|&a, &b| {
        let down = at(b).y.total_cmp(&at(a).y);
        down.then(at(a).x.total_cmp(&at(b).x))
    });
    let mut out: Vec<Part> = Vec::new();
    let (mut from, mut line) = (0, 0);
    while from < order.len() {
        let top = &runs[order[from]].span;
        let to = from
            + order[from..]
                .iter()
                .take_while(|&&i| {
                    let s = &runs[i].span;
                    top.bbox.y - s.bbox.y <= 0.5 * top.font_size.max(s.font_size).max(1.)
                })
                .count();
        let row = &mut order[from..to];
        row.sort_by(|&a, &b| at(a).x.total_cmp(&at(b).x));
        let mut begins = true;
        for &i in row.iter() {
            let s = &runs[i].span;
            let end = s.bbox.x + s.bbox.width.max(0.);
            let part = out.last_mut().filter(|part| {
                !begins && s.bbox.x - part.right <= wide(part.size.max(s.font_size))
            });
            let part = match part {
                Some(part) => part,
                None => {
                    out.push(Part {
                        runs: Vec::new(),
                        y: s.bbox.y,
                        size: s.font_size,
                        left: s.bbox.x,
                        right: end,
                        rtl: 0,
                        ltr: 0,
                        arabic: false,
                        brackets: false,
                        line,
                    });
                    out.last_mut().unwrap()
                }
            };
            begins = false;
            part.runs.push(i);
            part.right = part.right.max(end);
            part.size = part.size.max(s.font_size);
            for c in s.text.chars() {
                if rtl_letter(c) {
                    part.rtl += 1;
                    part.arabic |= bidi_class(c) == BidiClass::AL;
                } else if bidi_class(c) == BidiClass::L {
                    part.ltr += 1;
                }
                part.brackets |= opens(c) || closes(c);
            }
        }
        from = to;
        line += 1;
    }
    give_marks(runs, &marks, &mut out);
    out
}

/// Gives each vowel sign that was drawn by itself to the line that it stands
/// on. It can be drawn almost a font size above the feet of its letters.
fn give_marks(runs: &[Run], marks: &[usize], parts: &mut [Part]) {
    const NEAR: usize = 48;
    let mut taken = Vec::new();
    for &i in marks {
        let s = &runs[i].span;
        let far = |p: &Part| (s.bbox.y - p.y - 0.2 * p.size).abs();
        let holds = |p: &Part| {
            let room = 0.5 * p.size;
            far(p) <= 1.1 * p.size
                && (p.left - room..=p.right + room).contains(&s.bbox.x)
                && p.rtl > 0
        };
        let at = parts.partition_point(|p| p.y > s.bbox.y);
        let near = at.saturating_sub(NEAR)..parts.len().min(at + NEAR);
        let near = near.filter(|&n| holds(&parts[n]));
        if let Some(n) = near.min_by(|&a, &b| far(&parts[a]).total_cmp(&far(&parts[b]))) {
            parts[n].runs.push(i);
            taken.push(n);
        }
    }
    taken.sort_unstable();
    taken.dedup();
    for n in taken {
        let x = |i: &usize| runs[*i].span.bbox.x;
        parts[n].runs.sort_by(|a, b| x(a).total_cmp(&x(b)));
    }
}

/// The nearest lines above and below that have letters of one direction only,
/// in the column of this one. On a page that is `clear` they must agree: a Latin
/// title that goes on in the next line does not turn the line it begins in.
fn neighbours(parts: &[Part], i: usize, clear: bool) -> Option<bool> {
    const NEAR: usize = 48;
    let part = &parts[i];
    let beside = |other: &&Part| {
        let shared = part.right.min(other.right) - part.left.max(other.left);
        let narrow = (part.right - part.left).min(other.right - other.left);
        other.line != part.line
            && shared * 2. >= narrow
            && (part.y - other.y).abs() <= 4. * part.size.max(other.size)
    };
    let above = parts[..i].iter().rev().take(NEAR);
    let above = above.filter(beside).find_map(Part::pure);
    let below = parts[i + 1..].iter().take(NEAR);
    let below = below.filter(beside).find_map(Part::pure);
    match (above, below) {
        (Some(a), Some(b)) => (a == b).then_some(a),
        (one, other) => one.or(other).filter(|_| !clear),
    }
}

/// The painted text of a part of a line, with a blank where two runs stand
/// apart and neither of them has one.
#[derive(Default)]
struct Text {
    text: String,
    words: Vec<Range<usize>>,
    /// For each character its run, the place where it begins and its width.
    /// A blank that is added has no run.
    glyphs: Vec<(Option<usize>, f32, f32)>,
}

/// Whether a run is nothing but vowel signs, drawn apart from their letters.
pub(crate) fn only_marks(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| is_rtl_diacritic(u32::from(c)))
}

/// A character of a painted line, from left to right.
struct Cell {
    c: char,
    /// None for a blank that is put in between two runs.
    run: Option<usize>,
    x: f32,
    width: f32,
    /// The number of the word in reading order that holds it, or 0.
    word: u32,
    /// A text that was painted at once begins here.
    starts: bool,
}

impl Cell {
    fn middle(&self) -> f32 {
        self.x + self.width / 2.
    }
}

/// The characters of a run. The letters of a word stand in the order in which
/// they are read, their places in the order in which they are painted.
fn cells(runs: &[Run], run: usize, words: &mut u32, out: &mut Vec<Cell>) {
    let Run { span, shows } = &runs[run];
    let turn = |cells: &mut [Cell]| {
        let last = cells.len() - 1;
        for i in 0..cells.len() / 2 {
            let (a, b) = (cells[i].c, cells[last - i].c);
            (cells[i].c, cells[last - i].c) = (b, a);
        }
    };
    let mut own = shows.words.iter().filter(|r| !r.is_empty()).peekable();
    let mut starts = shows.starts.iter().peekable();
    // The first cell of a word and the byte at which it ends.
    let mut open: Option<(usize, usize)> = None;
    let mut places = shows.glyphs.iter().copied();
    let end = span.bbox.x + span.bbox.width.max(0.);
    for (nth, (at, c)) in span.text.char_indices().enumerate() {
        if let Some((from, _)) = open.take_if(|word| word.1 <= at) {
            turn(&mut out[from..]);
        }
        if let Some(word) = own.next_if(|word| word.start <= at && open.is_none()) {
            *words += 1;
            open = Some((out.len(), word.end));
        }
        let (x, width) = places.next().unwrap_or((end, 0.));
        let mut begins = nth == 0;
        while starts.next_if(|&&start| start <= nth).is_some() {
            begins = true;
        }
        out.push(Cell {
            c,
            run: Some(run),
            x,
            width,
            word: open.map_or(0, |_| *words),
            starts: begins,
        });
    }
    if let Some((from, _)) = open {
        turn(&mut out[from..]);
    }
}

impl Text {
    /// Adds characters of a painted line, each word as it is read.
    fn add(&mut self, cells: &[Cell]) {
        for word in cells.chunk_by(|a, b| a.word != 0 && a.word == b.word) {
            let start = self.text.len();
            let mut put = |cell: &Cell| {
                self.text.push(cell.c);
                self.glyphs.push((cell.run, cell.x, cell.width));
            };
            if word[0].word == 0 {
                word.iter().for_each(put);
            } else {
                word.iter().rev().for_each(&mut put);
                self.words.push(start..self.text.len());
            }
        }
    }
}

/// The text of a part of a line from left to right.
fn painted(runs: &[Run], part: &Part) -> Text {
    let mut line: Vec<Cell> = Vec::new();
    let mut words = 0;
    let mut end = f32::NEG_INFINITY;
    // How far the line goes with its vowel signs, and the widest part of the
    // gap up to there that none of them fills.
    let (mut filled, mut open) = (end, 0f32);
    let (mut inside, mut marks) = (Vec::new(), Vec::new());
    for &i in &part.runs {
        let span = &runs[i].span;
        let width = span.bbox.width.max(0.);
        if only_marks(&span.text) {
            marks.push(i);
            open = open.max(span.bbox.x - filled);
            filled = filled.max(span.bbox.x + width);
            continue;
        }
        let small = width <= span.font_size || !span.text.chars().any(char::is_alphabetic);
        if small && span.bbox.x + width / 2. < end - 0.1 * span.font_size {
            inside.push(i);
            continue;
        }
        let gap = open.max(span.bbox.x - filled);
        let parted = line.last().is_none_or(|cell| cell.c.is_whitespace())
            || span.text.starts_with(char::is_whitespace);
        if gap > span.font_size * 0.15 && !parted {
            line.push(Cell {
                c: ' ',
                run: None,
                x: end,
                width: gap,
                word: 0,
                starts: true,
            });
        }
        cells(runs, i, &mut words, &mut line);
        end = end.max(span.bbox.x + width);
        (filled, open) = (filled.max(end), 0.);
    }
    let mut out = Text::default();
    let mut from = 0;
    for (at, i) in gaps(runs, &line, &inside) {
        out.add(&line[from..at]);
        let mut sign = Vec::new();
        cells(runs, i, &mut words, &mut sign);
        out.add(&sign);
        from = at;
    }
    out.add(&line[from..]);
    match marks.is_empty() {
        true => out,
        false => place_marks(out, runs, &marks),
    }
}

/// Before which character of a line each of the small runs stands that begin
/// before the text on their left ends: a sign that was painted into a gap, on a
/// foot of its own or in another font.
fn gaps(runs: &[Run], line: &[Cell], inside: &[usize]) -> Vec<(usize, usize)> {
    const NEAR: usize = 64;
    if inside.is_empty() {
        return Vec::new();
    }
    let mut starts: Vec<usize> = (0..line.len()).filter(|&k| line[k].starts).collect();
    starts.sort_by(|&a, &b| line[a].x.total_cmp(&line[b].x));
    let blank = |k: usize| line.get(k).is_some_and(|cell| cell.c.is_whitespace());
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(inside.len());
    for &i in inside {
        let span = &runs[i].span;
        let (left, right) = (span.bbox.x, span.bbox.x + span.bbox.width.max(0.));
        // It ends where the next text begins, or it was painted first and the
        // text over it: a blank is often no more than the sign of a gap.
        let far = |&k: &usize| (line[k].x - left).abs().min((line[k].x - right).abs());
        let reach = 0.5 * span.font_size;
        let first = starts.partition_point(|&k| line[k].x < left - reach);
        let near = starts[first..].iter().take(NEAR);
        let near = near.take_while(|&&k| line[k].x <= right + reach);
        let near = near.min_by(|a, b| far(a).total_cmp(&far(b))).copied();
        if !span.text.trim().is_empty() {
            let middle = (left + right) / 2.;
            let over = || line.partition_point(|cell| cell.middle() < middle);
            out.push((near.unwrap_or_else(over), i));
        } else if let Some(k) = near.filter(|&k| !blank(k) && (k == 0 || !blank(k - 1))) {
            out.push((k, i));
        }
    }
    out.sort_by_key(|gap| gap.0);
    out
}

/// Puts each sign that was drawn by itself behind the letter that it stands on:
/// the one whose place on the line is the nearest.
fn place_marks(line: Text, runs: &[Run], marks: &[usize]) -> Text {
    // A grammar shows the signs on a dotted circle.
    let base = |c: char| rtl_letter(c) || c == '\u{25cc}';
    let letters = line.glyphs.iter().zip(line.text.chars()).enumerate();
    let mut letters: Vec<(f32, f32, usize)> = letters
        .filter(|(_, (_, c))| base(*c))
        .map(|(nth, (g, _))| (g.1, g.1 + g.2, nth))
        .collect();
    letters.sort_by(|a, b| a.0.total_cmp(&b.0));
    let last = line.glyphs.len().saturating_sub(1);
    let mut behind: Vec<(usize, usize)> = marks
        .iter()
        .map(|&run| {
            let span = &runs[run].span;
            let x = span.bbox.x + span.bbox.width.max(0.) / 2.;
            let far = |l: &&(f32, f32, usize)| (l.0 - x).max(x - l.1).max(0.);
            // One that begins where the sign does is its letter, not the one
            // that ends there.
            let next = letters.partition_point(|l| l.0 <= x + span.font_size * 0.01);
            let near = letters[next.saturating_sub(1)..letters.len().min(next + 1)].iter();
            let near = near.min_by(|a, b| far(a).total_cmp(&far(b)));
            (near.map_or(last, |l| l.2), run)
        })
        .collect();
    behind.sort_by_key(|b| b.0);
    let mut behind = behind.into_iter().peekable();
    let mut words = line.words.into_iter().peekable();
    let mut word: Option<(usize, usize)> = None;
    let mut out = Text::default();
    let mut put = |out: &mut Text, nth: usize| {
        while let Some((_, run)) = behind.next_if(|b| b.0 == nth) {
            let span = &runs[run].span;
            out.text.push_str(&span.text);
            let place = (Some(run), span.bbox.x, 0.);
            out.glyphs.extend(span.text.chars().map(|_| place));
        }
    };
    for (nth, (at, c)) in line.text.char_indices().enumerate() {
        if let Some(range) = words.next_if(|r| r.start == at) {
            word = Some((out.text.len(), range.end));
        }
        out.text.push(c);
        out.glyphs.push(line.glyphs[nth]);
        put(&mut out, nth);
        if let Some((from, _)) = word.take_if(|w| w.1 == at + c.len_utf8()) {
            out.words.push(from..out.text.len());
        }
    }
    if line.text.is_empty() {
        put(&mut out, 0);
    }
    out
}

/// Whether two runs of a line can be one, whatever their fonts.
fn alike(a: &TextSpan, b: &TextSpan) -> bool {
    a.font_weight == b.font_weight
        && a.is_italic == b.is_italic
        && a.is_monospace == b.is_monospace
        && (a.font_size - b.font_size).abs() <= 0.02 * a.font_size.max(b.font_size)
        && (a.bbox.y - b.bbox.y).abs() < 1.
        && a.color == b.color
        && a.mcid == b.mcid
        && a.mcid_scope == b.mcid_scope
        && a.artifact_type == b.artifact_type
        && a.is_invisible == b.is_invisible
        && a.text_rise == b.text_rise
        && a.heading_level == b.heading_level
}

/// Where each character of a run begins and how wide it is.
fn places(span: &TextSpan) -> impl Iterator<Item = (f32, f32)> + '_ {
    let n = span.text.chars().count();
    let width = span.bbox.width.max(0.);
    let sum: f32 = span.char_widths.iter().sum();
    let mut x = span.bbox.x;
    let known = span.char_widths.len() == n && sum > 0. && sum.is_finite();
    (0..n).map(move |i| {
        let w = match known {
            true => span.char_widths[i] * width / sum,
            false => width / n as f32,
        };
        x += w;
        (x - w, w.max(0.))
    })
}

/// A run of the line in reading order, while it is put together.
struct Piece {
    run: usize,
    text: String,
    glyphs: Vec<(f32, f32)>,
}

/// Puts a part of a line in reading order: one run for each stretch of the
/// text that is set in one style, in the order in which they are read.
fn arrange(
    runs: &[Run],
    line: &Text,
    read: &[(usize, Option<char>)],
    units: &[Unit],
) -> Vec<TextSpan> {
    let letters: HashMap<usize, usize> = {
        let owners = line.glyphs.iter().filter_map(|g| g.0);
        let mut of = HashMap::new();
        for (run, c) in owners.zip(line.text.chars()) {
            *of.entry(run).or_default() += usize::from(c.is_alphabetic());
        }
        of
    };
    let mut out: Vec<Piece> = Vec::new();
    for &(unit, other) in read {
        let unit = &units[unit];
        let text = &line.text[unit.at.clone()];
        let glyphs = &line.glyphs[unit.nth..unit.nth + text.chars().count()];
        // A blank belongs to the word that is read before it.
        if let Some(piece) = out.last_mut().filter(|_| unit.class == BLANK) {
            piece.text.push_str(text);
            let end = piece.glyphs[piece.glyphs.len() - 1].0;
            let place = |g: &(Option<usize>, f32, f32)| match g.0 {
                Some(run) if alike(&runs[piece.run].span, &runs[run].span) => (g.1, g.2),
                _ => (end, 0.),
            };
            piece.glyphs.extend(glyphs.iter().map(place));
            continue;
        }
        let Some(run) = glyphs[0].0 else {
            continue;
        };
        let piece = match out
            .last_mut()
            .filter(|piece| alike(&runs[piece.run].span, &runs[run].span))
        {
            Some(piece) => piece,
            None => {
                out.push(Piece {
                    run,
                    text: String::new(),
                    glyphs: Vec::new(),
                });
                out.last_mut().unwrap()
            }
        };
        // The font of most letters is the font of the run.
        if letters.get(&run) > letters.get(&piece.run) {
            piece.run = run;
        }
        match other {
            Some(c) => piece.text.push(c),
            None => piece.text.push_str(text),
        }
        piece.glyphs.extend(glyphs.iter().map(|g| (g.1, g.2)));
    }
    out.into_iter()
        .map(|piece| {
            let left = piece
                .glyphs
                .iter()
                .map(|g| g.0)
                .fold(f32::INFINITY, f32::min);
            let right = piece.glyphs.iter().map(|g| g.0 + g.1).fold(left, f32::max);
            let mut span = runs[piece.run].span.clone();
            span.text = piece.text;
            span.bbox.x = left;
            span.bbox.width = right - left;
            span.char_widths = piece.glyphs.iter().map(|g| g.1).collect();
            span.char_x_offsets.clear();
            span.rtl_glyphs = Some(piece.glyphs.into());
            span.rtl_draw_logical = true;
            span.rtl_painted = None;
            span
        })
        .collect()
}

/// Whether a part without letters is better read from the right: a minus sign
/// stands before its number, a percent sign and the end of a clause behind it.
fn better_turned(units: &[Unit]) -> bool {
    let faults = |order: &[usize]| {
        let c = |at: Option<usize>| at.and_then(|at| order.get(at)).map(|&i| units[i].first);
        let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let digit = |c: Option<char>| c.is_some_and(char::is_numeric);
        (0..order.len())
            .filter(|&at| {
                let (before, after) = (c(at.checked_sub(1)), c(Some(at + 1)));
                match units[order[at]].first {
                    '-' | '+' | '\u{2212}' => digit(before) && blank(after),
                    c if c == '%' || c == '\u{66a}' || ends_clause(c) || closes(c) => {
                        blank(before) && digit(after)
                    }
                    c if opens(c) => digit(before) && blank(after),
                    _ => false,
                }
            })
            .count()
    };
    let painted: Vec<usize> = (0..units.len()).collect();
    let turned: Vec<usize> = read(units, true, None)
        .into_iter()
        .map(|(i, _)| i)
        .collect();
    faults(&turned) < faults(&painted)
}

/// What the lines of a page have in common and one of them alone may not show.
struct Page {
    /// Most letters are read from the right.
    rtl: bool,
    /// The letters of one kind are at least twice as many as the others.
    clear: bool,
    /// Most of those are Arabic ones.
    arabic: bool,
    /// Brackets come as they were written, not as they are seen, if any tells.
    written: Option<bool>,
    /// Lines of right-to-left words are painted in the order in which they are
    /// read, from the right.
    in_order: bool,
    /// At least no such line speaks against that order.
    ordered: bool,
}

impl Page {
    fn of(runs: &[Run], parts: &[Part]) -> Self {
        let sum = |f: fn(&Part) -> usize| parts.iter().map(f).sum::<usize>();
        let rtl = sum(|p| p.rtl);
        let (mut written, mut seen) = (0, 0);
        let (mut falls, mut rises) = (0, 0);
        for part in parts.iter().filter(|p| p.rtl > 0) {
            if part.brackets {
                let line = painted(runs, part);
                let (a, b) = signs_given(&units(&line.text, &line.words));
                written += a;
                seen += b;
            }
            if part.ltr == 0 {
                match painted_from_right(runs, part) {
                    Some(true) => falls += 1,
                    Some(false) => rises += 1,
                    None => {}
                }
            }
        }
        let ltr = sum(|p| p.ltr);
        Self {
            rtl: rtl >= ltr,
            clear: rtl.max(ltr) >= 2 * rtl.min(ltr),
            arabic: sum(|p| if p.arabic { p.rtl } else { 0 }) * 2 > rtl,
            written: (written != seen).then_some(written > seen),
            in_order: falls > 8 * rises,
            ordered: rises == 0 || falls > 8 * rises,
        }
    }
}

/// Whether the run at the right end of a part was painted before the one at the
/// left end.
fn painted_from_right(runs: &[Run], part: &Part) -> Option<bool> {
    let seen = |i: &&usize| !runs[**i].span.text.trim().is_empty();
    let left = part.runs.iter().find(seen)?;
    let right = part.runs.iter().rev().find(seen)?;
    let nth = |i: &usize| runs[*i].span.sequence;
    (left != right).then(|| nth(right) < nth(left))
}

/// Puts the lines of a page that have right-to-left letters in reading order.
/// `wide` is the gap from which two runs of a size stand in two columns. The
/// runs keep their order from left to right; each of them tells its line and
/// its place in it in `rtl_place`.
pub(crate) fn order_lines(mut runs: Vec<Run>, wide: impl Fn(f32) -> f32) -> Vec<TextSpan> {
    runs.retain(|run| !stretched(&run.span));
    (runs.iter_mut().filter(|run| upright(&run.span))).for_each(end_at_words);
    let parts = parts(&runs, wide);
    let page = Page::of(&runs, &parts);
    let mut new: Vec<Option<Vec<TextSpan>>> = Vec::new();
    new.resize_with(runs.len(), || None);
    let mut from = 0;
    let mut stretch = 0;
    while from < parts.len() {
        let line = parts[from].line;
        let to = from + parts[from..].iter().take_while(|p| p.line == line).count();
        let row = &parts[from..to];
        let kept = |p: &Part| p.runs.iter().any(|&i| runs[i].span.rtl_keep_order);
        // A line of Latin words or numbers alone keeps its order, if no sign
        // of it stands at the wrong end.
        let turns = |n: usize| {
            let part = &row[n];
            let line = painted(&runs, part);
            let units = units(&line.text, &line.words);
            direction(&runs, &parts, from + n, &units, &page, true)
        };
        if row.iter().any(kept)
            || row.iter().all(|p| p.rtl == 0) && !(page.rtl && (0..row.len()).any(turns))
        {
            from = to;
            continue;
        }
        let (rtl, ltr) = row.iter().fold((0, 0), |n, p| (n.0 + p.rtl, n.1 + p.ltr));
        let from_right = if rtl.max(ltr) < 2 * rtl.min(ltr) {
            page.rtl
        } else {
            rtl > ltr
        };
        let mut place = 0;
        for n in 0..row.len() {
            let i = if from_right { to - 1 - n } else { from + n };
            // Blanks far from any word end what is read before them.
            let ink = |&run: &usize| !runs[run].span.text.trim().is_empty();
            if n > 0 && parts[i].runs.iter().any(ink) {
                (stretch, place) = (stretch + 1, 0);
            }
            for span in part_in_order(&runs, &parts, i, &page, from_right) {
                // The page keeps its runs from left to right, in the old places.
                let slots = &parts[i].runs;
                let slot = slots.partition_point(|&s| runs[s].span.bbox.x < span.bbox.x);
                let slot = slots[slot.min(slots.len() - 1)];
                let rtl_place = Some((stretch, place));
                let letters = span.text.chars().count() as u32;
                let list = new[slot].get_or_insert_default();
                list.push(TextSpan { rtl_place, ..span });
                place += letters;
            }
            for &slot in &parts[i].runs {
                new[slot].get_or_insert_default();
            }
        }
        stretch += 1;
        from = to;
    }
    let mut out = Vec::with_capacity(runs.len());
    for (run, new) in runs.into_iter().zip(new) {
        match new {
            Some(mut spans) => {
                spans.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
                out.extend(spans);
            }
            None => out.push(alone(run)),
        }
    }
    out
}

/// The runs of a part of a line in the order in which they are read.
fn part_in_order(
    runs: &[Run],
    parts: &[Part],
    i: usize,
    page: &Page,
    from_right: bool,
) -> Vec<TextSpan> {
    let part = &parts[i];
    let line = painted(runs, part);
    let mut units = units(&line.text, &line.words);
    let rtl = direction(runs, parts, i, &units, page, from_right);
    if !rtl && part.rtl == 0 {
        return part.runs.iter().map(|&i| runs[i].span.clone()).collect();
    }
    // A line can hold a font of its own, so its own pairs decide first.
    let (written, seen) = signs_given(&units);
    let written = match written == seen {
        true => page.written,
        false => Some(written > seen),
    };
    if rtl {
        if page.ordered {
            part_by_painting(&mut units, &line, runs);
        }
        settle(
            &mut units,
            part.arabic || page.arabic,
            written == Some(true),
        );
    } else {
        settle_from_left(&mut units);
    }
    arrange(runs, &line, &read(&units, rtl, written), &units)
}

/// Whether a part of a line is read from the right.
fn direction(
    runs: &[Run],
    parts: &[Part],
    i: usize,
    units: &[Unit],
    page: &Page,
    from_right: bool,
) -> bool {
    let part = &parts[i];
    match (part.rtl, part.ltr) {
        (0, 0) => from_right && better_turned(units),
        (0, _) => page.rtl && own_direction(units) == Some(true),
        // On a page of Latin text the comma stands behind the last word.
        (_, 0) => {
            let last = units.iter().rposition(|u| u.class != BLANK).unwrap_or(0);
            let ends = last > 0 && ends_clause(units[last].first) && units[last - 1].class == RIGHT;
            page.rtl || !ends || own_direction(units) == Some(true)
        }
        _ => {
            let painted = painted_from_right(runs, part);
            painted
                .filter(|_| page.in_order)
                .or_else(|| own_direction(units))
                // Nobody paints from the right but in the order of the text.
                .or_else(|| painted.filter(|&right| right && page.ordered))
                .or_else(|| neighbours(parts, i, page.clear))
                .or_else(|| page.clear.then_some(page.rtl))
                .or(painted)
                // As for a text of its own: its first letter tells.
                .unwrap_or_else(|| {
                    let mut strong = units.iter().map(|u| u.class);
                    strong.find(|&c| c == LEFT || c == RIGHT) == Some(RIGHT)
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    /// A run in reading order and whether it is written from right to left.
    type Set<'a> = (&'a str, bool);

    fn r(text: &str) -> Set<'_> {
        (text, true)
    }

    fn l(text: &str) -> Set<'_> {
        (text, false)
    }

    /// The runs of lines, painted from left to right with letters of 5 pt side
    /// by side, each run in a font of its own. If the brackets are `seen`, the
    /// file gives the shapes that are painted.
    fn paint_lines(lines: &[&[Set]], seen: bool) -> Vec<Run> {
        let mut out = Vec::new();
        for (n, line) in lines.iter().enumerate() {
            let mut x = 100.;
            for (text, rtl) in *line {
                let shape = |c: char| mirrored(c).filter(|_| seen).unwrap_or(c);
                let painted: String = match rtl {
                    true => text.chars().rev().map(shape).collect(),
                    false => text.to_string(),
                };
                let letters = painted.chars().count();
                let width = 5. * letters as f32;
                let span = TextSpan {
                    text: painted,
                    bbox: Rect::new(x, 700. - 14. * n as f32, width, 10.),
                    font_size: 10.,
                    font_name: format!("F{}", out.len()),
                    char_widths: vec![5.; letters],
                    // Drawn from the left, which says nothing.
                    sequence: out.len(),
                    ..TextSpan::default()
                };
                x += width;
                let shows = Shows::of(&span, Vec::new());
                out.push(Run { span, shows });
            }
        }
        out
    }

    fn read_lines(runs: Vec<Run>) -> Vec<String> {
        let mut spans = order_lines(runs, |size| size * 0.5);
        spans.sort_by_key(|s| s.rtl_place);
        let mut out: Vec<(Option<u32>, String)> = Vec::new();
        for span in spans {
            let line = span.rtl_place.map(|(line, _)| line);
            match out.last_mut().filter(|(n, _)| line.is_some() && *n == line) {
                Some((_, text)) => text.push_str(&span.text),
                None => out.push((line, span.text)),
            }
        }
        out.into_iter().map(|(_, text)| text).collect()
    }

    #[test]
    fn numbers_signs_and_latin_words_take_their_place_in_the_line() {
        for (line, read) in [
            (&[r(":"), r("תשובות")][..], "תשובות:"),
            (&[r("."), l("1"), r("סעיף ")], "סעיף 1."),
            (
                &[r(" פרטיות"), l("2109/20"), r("בג\"ץ: ")],
                "בג\"ץ: 2109/20 פרטיות",
            ),
            (
                &[r(" הפעלה"), l("Android Studio"), r("תוכנת ")],
                "תוכנת Android Studio הפעלה",
            ),
            (&[l("SSL"), r("-"), r("חולשות ב")], "חולשות ב-SSL"),
            (&[r("."), l("ISO 32000-1"), r("תקן ")], "תקן ISO 32000-1."),
            (&[r(" לא"), r("(ב)"), l("8")], "8(ב) לא"),
            (&[r("(הקובע עבירה)"), r(" "), l("23")], "23 (הקובע עבירה)"),
            (&[r(")"), l("ISO"), r("תקן (")], "תקן (ISO)"),
            (&[l("2109/20"), r(":"), r("בג\"ץ ")], "בג\"ץ :2109/20"),
            // The opening one stands on the line above.
            (&[r("). יחידה"), l("2009"), r("שנת ")], "שנת 2009). יחידה"),
            (&[l("2 0 2  4"), r("מ א י ")], "מ א י 2 0 2  4"),
            (&[r(" שמעו"), l("SSL,"), r("המושג ")], "המושג SSL, שמעו"),
            (&[r("نهاية "), l("50"), r("نسبة ")], "نسبة 50نهاية "),
        ] {
            for seen in [false, true] {
                let above = [r("שורה ראשונה של הדף הזה")];
                let read_as = read_lines(paint_lines(&[&above, line], seen));
                assert_eq!(read_as[1], read, "{seen}");
            }
        }
    }

    /// A line whose runs overlap: the text and the place of each of them.
    fn overlapping(runs: &[(&str, f32)]) -> Vec<Run> {
        let run = |(sequence, &(text, x)): (usize, &(&str, f32))| {
            let letters = text.chars().count();
            let span = TextSpan {
                text: text.to_string(),
                bbox: Rect::new(x, 600., 5. * letters as f32, 10.),
                font_size: 10.,
                char_widths: vec![5.; letters],
                sequence,
                ..TextSpan::default()
            };
            let shows = Shows::of(&span, Vec::new());
            Run { span, shows }
        };
        runs.iter().enumerate().map(run).collect()
    }

    #[test]
    fn a_sign_that_was_painted_into_a_gap_is_read_there() {
        for sign in [":", " "] {
            // `שלום`, the gap and `חברה` are one run by now, the sign is not.
            let mut runs = overlapping(&[("הרבח", 100.), ("םולש", 126.), (sign, 120.5)]);
            let end = runs[0].span.bbox.right();
            let next = runs.remove(1);
            let at = runs[0].span.text.len();
            runs[0].span.text.push_str(&next.span.text);
            runs[0].span.bbox.width = next.span.bbox.right() - 100.;
            runs[0].shows.join(next.shows, at, 0, end);
            let read = read_lines(runs);
            assert_eq!(read, [format!("שלום{sign}חברה")]);
        }
    }

    #[test]
    fn a_pair_that_faces_away_was_written_from_right_to_left() {
        // Seen as `(AppSec Labs) Sro`, which could be one English phrase.
        let line = [r(")"), l("AppSec Labs"), r(" ("), l("Sro"), r("נכתב / ")];
        let read = read_lines(paint_lines(&[&line], false));
        assert_eq!(read, ["נכתב / Sro (AppSec Labs)"]);
    }

    #[test]
    fn a_line_of_a_latin_page_is_read_from_the_left() {
        let latin = [l(
            "The words of the first line are English ones, all of them.",
        )];
        for (line, read) in [
            (&[l("Name: "), r("דוד כהן")][..], "Name: דוד כהן"),
            (
                &[l("It means "), r("שלום"), l(", hello.")],
                "It means שלום, hello.",
            ),
            (&[r("שלום עולם"), l(", hello.")], "שלום עולם, hello."),
            (
                &[l("See "), r("שלום"), l(" (2019) or")],
                "See שלום (2019) or",
            ),
            (
                &[l("See "), r(" בית"), l("12"), r("רחוב ")],
                "See רחוב 12 בית",
            ),
        ] {
            let read_as = read_lines(paint_lines(&[&latin, line, &latin], false));
            assert!(read_as.iter().any(|line| line == read), "{read_as:?}");
        }
    }

    #[test]
    fn a_latin_line_of_a_right_to_left_page_keeps_its_stop_at_the_end() {
        let hebrew = [r("שורה ראשונה של הדף הזה")];
        for (line, read) in [
            (&[r("."), l("Android Studio")][..], "Android Studio."),
            (&[l("Android Studio.")], "Android Studio."),
        ] {
            let read_as = read_lines(paint_lines(&[&hebrew, line, &hebrew], false));
            assert!(read_as.iter().any(|line| line == read), "{read_as:?}");
        }
    }

    #[test]
    fn each_character_keeps_its_place_on_the_page() {
        let runs = paint_lines(&[&[l("SSL"), r("-"), r("חולשות ב")]], false);
        let spans = order_lines(runs, |size| size * 0.5);
        let all: Vec<f32> = spans.iter().flat_map(|s| s.char_widths.clone()).collect();
        assert_eq!(all.len(), 12);
        let right = spans.iter().map(|s| s.bbox.x + s.bbox.width);
        assert_eq!(right.fold(0., f32::max), 160.);
    }
}
