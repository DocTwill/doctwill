//! The text a worksheet cell shows: its stored value under its number format.
//!
//! `ooxml-numfmt` renders the digits and dates of one section. Choosing the section, the sign,
//! Excel's 15-digit precision and everything a format hides is decided here, so a value is never
//! shown with a wrong digit, a second minus or no minus at all.
use calamine::{CellErrorType, DataRef};
use doctwill_core::quietly;
use ooxml_numfmt::{
    DateSystem, FormatOptions, NumberFormat,
    ast::{AmPmStyle, Condition, DatePart, DigitPlaceholder, ElapsedPart, FormatPart},
    date_serial::{serial_to_date, serial_to_time, serial_to_weekday},
};
use std::{borrow::Cow, sync::LazyLock};

/// Excel's last day, 9999-12-31, is 2,958,465.
pub(crate) const DAYS: std::ops::Range<f64> = 0.0..2_958_466.0;
const LAST_DAY: f64 = 2_958_465.0;
/// Below it a number holds every whole number.
const TWO_53: f64 = 9_007_199_254_740_992.0;

pub(super) enum Style {
    General,
    /// A date or time whose layout depends on the reader's language.
    Iso,
    Sections {
        numbers: Vec<Section>,
        text: Label,
    },
}

/// What a format does with a text value.
pub(super) enum Label {
    Plain,
    /// Other text in its place, usually none.
    Instead(String),
    Around(String, String),
}

pub(super) struct Section {
    condition: Option<Condition>,
    /// The section writes the minus or the parentheses of a negative number itself.
    signed: bool,
    /// The text the section shows besides its number, without spaces.
    marks: String,
    /// The section shows a year, a month, a day or a weekday.
    calendar: bool,
    rule: Rule,
    plain: Option<Plain>,
    format: NumberFormat,
}

/// The usual section of digits: `#` and `0` in one piece, between texts that are always the same.
/// The renderer makes a text of each digit and joins them, which took most of the time of a sheet
/// of amounts. This writes the digits that the renderer would, in one go.
struct Plain {
    before: String,
    after: String,
    /// Digits in front of the point at least, and decimals.
    least: usize,
    places: usize,
    grouped: bool,
    percent: usize,
}

impl Plain {
    fn new(parts: &[FormatPart]) -> Option<Self> {
        use FormatPart::{DecimalPoint, Digit, ThousandsSeparator};
        let digit = |p: &FormatPart| matches!(p, Digit(_) | DecimalPoint | ThousandsSeparator);
        let from = parts.iter().position(digit)?;
        let to = parts.iter().rposition(digit)? + 1;
        let mut halves = parts[from..to].split(|p| matches!(p, DecimalPoint));
        let (whole, decimals) = (halves.next()?, halves.next());
        // A comma groups between two digits. Elsewhere it divides.
        if !matches!(whole, [Digit(_)] | [Digit(_), .., Digit(_)])
            || halves.next().is_some()
            || decimals.is_some_and(<[_]>::is_empty)
        {
            return None;
        }
        let (mut least, mut grouped) = (0, false);
        for part in whole {
            match part {
                Digit(DigitPlaceholder::Zero) => least += 1,
                Digit(DigitPlaceholder::Hash) if least == 0 => (),
                ThousandsSeparator => grouped = true,
                _ => return None,
            }
        }
        let decimals = decimals.unwrap_or_default();
        let zero = |p: &FormatPart| matches!(p, Digit(DigitPlaceholder::Zero));
        if decimals.len() > 10 || !decimals.iter().all(zero) {
            return None;
        }
        let text = |part: &FormatPart| match part {
            FormatPart::Literal(s) | FormatPart::EscapedLiteral(s) => Some(s.clone()),
            FormatPart::Locale(locale) => Some(locale.currency.clone().unwrap_or_default()),
            FormatPart::Percent => Some("%".into()),
            FormatPart::Skip(_) => Some(" ".into()),
            FormatPart::Fill(_) => Some(String::new()),
            _ => None,
        };
        let percent = |p: &&FormatPart| matches!(p, FormatPart::Percent);
        Some(Self {
            before: parts[..from].iter().map(text).collect::<Option<_>>()?,
            after: parts[to..].iter().map(text).collect::<Option<_>>()?,
            least,
            places: decimals.len(),
            grouped,
            percent: parts.iter().filter(percent).count(),
        })
    }

    /// The text of a number that is not negative, or nothing where only the renderer knows it.
    fn write(&self, n: f64, options: &FormatOptions) -> Option<String> {
        if options.fill_count > 0 {
            return None;
        }
        // In the steps of the renderer, for others could round to another digit.
        let unit = 10f64.powi(self.places as i32);
        let (whole, mut decimals) = if self.places == 0 && n.fract() == 0.0 && n < TWO_53 {
            let hundredfold = |n: u64, _| n.saturating_mul(100);
            ((0..self.percent).fold(n as u64, hundredfold), 0)
        } else {
            let scaled = (0..self.percent).fold(n, |n, _| n * 100.0);
            let rounded = (scaled * unit).round() / unit;
            let decimals = (rounded.fract() * unit).round();
            (rounded.trunc() as u64, decimals as u64)
        };
        if decimals >= unit as u64 && decimals > 0 {
            return None;
        }
        // The digits from the last one on. A leading zero is no digit unless the format asks for it.
        let (mut digits, mut count, mut rest) = ([b'0'; 20], 0, whole);
        while rest > 0 {
            digits[count] = b'0' + (rest % 10) as u8;
            rest /= 10;
            count += 1;
        }
        let length = count.max(self.least);
        let room = length + length / 3 + self.places + 1;
        let mut text = String::with_capacity(self.before.len() + room + self.after.len());
        text.push_str(&self.before);
        for place in (0..length).rev() {
            text.push(char::from(*digits.get(place).unwrap_or(&b'0')));
            if self.grouped && place > 0 && place % 3 == 0 {
                text.push(options.locale.thousands_separator);
            }
        }
        if self.places > 0 {
            text.push(options.locale.decimal_separator);
            let mut digits = [b'0'; 10];
            for digit in digits[..self.places].iter_mut().rev() {
                *digit += (decimals % 10) as u8;
                decimals /= 10;
            }
            text.extend(digits[..self.places].iter().map(|&digit| char::from(digit)));
        }
        text.push_str(&self.after);
        Some(text)
    }
}

enum Rule {
    /// General, between literal text.
    General(String, String),
    /// Decimal places shown, the power of ten from `%` and scaling commas, and whether a scaling
    /// comma stands in front of the point.
    Fixed(i32, i32, bool),
    /// A date. `true` when it shows the time of day to the second or coarser.
    Date(bool),
    /// Japanese eras and other calendars this reader cannot spell.
    Iso,
    /// Scientific notation.
    Scientific,
    Fraction,
    /// Literal text in place of the number, or nothing.
    Literal,
    /// The number itself, under a format that no sheet can show.
    Stored,
}

/// The sections of a format code with, for each, its characters outside quotes, brackets and padding.
fn split(code: &str) -> Vec<(String, String)> {
    let mut sections = vec![(String::new(), String::new())];
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        if c == ';' {
            sections.push(Default::default());
            continue;
        }
        let (section, bare) = sections.last_mut().unwrap();
        section.push(c);
        match c {
            '"' | '[' => {
                let end = if c == '"' { '"' } else { ']' };
                for inner in chars.by_ref() {
                    section.push(inner);
                    if inner == end {
                        break;
                    }
                }
            }
            '\\' | '_' | '*' => {
                if let Some(next) = chars.next() {
                    section.push(next);
                    if c == '\\' {
                        bare.push(next);
                    }
                }
            }
            _ => bare.push(c),
        }
    }
    sections
}

/// The literal text before and after the first part that `is` the value.
fn around(parts: &[FormatPart], is: impl Fn(&FormatPart) -> bool) -> (String, String) {
    let mut text = (String::new(), String::new());
    let mut seen = false;
    for part in parts {
        let side = if seen { &mut text.1 } else { &mut text.0 };
        match part {
            FormatPart::Literal(s) | FormatPart::EscapedLiteral(s) => side.push_str(s),
            FormatPart::Locale(locale) => side.push_str(locale.currency.as_deref().unwrap_or("")),
            FormatPart::Percent => side.push('%'),
            FormatPart::Skip(_) | FormatPart::Fill(_) => side.push(' '),
            other => seen |= is(other),
        }
    }
    text
}

/// The words, symbols and brackets of a section, without spaces. Two sections with the same marks
/// differ at most in colour and in the layout of their digits.
fn marks(parts: &[FormatPart]) -> String {
    let text = |part: &FormatPart| match part {
        FormatPart::Literal(s) | FormatPart::EscapedLiteral(s) => s.clone(),
        FormatPart::Locale(locale) => locale.currency.clone().unwrap_or_default(),
        _ => String::new(),
    };
    let mut marks: String = parts.iter().map(text).collect();
    marks.retain(|c| !c.is_whitespace());
    marks
}

/// The same format code with an empty text in front of each slash that is text, in quotes or behind a
/// backslash, and follows a digit. In `0000\/00\/00` it writes 2026/03/14, but the library takes every
/// slash between digits for the bar of a fraction.
fn slashes(code: &str) -> Cow<'_, str> {
    if !code.contains("\\/") && !code.contains("\"/\"") {
        return Cow::Borrowed(code);
    }
    let (mut text, mut digits) = (String::new(), false);
    for piece in pieces(code) {
        if digits && matches!(piece, "\\/" | "\"/\"") {
            text.push_str("\"\"");
        }
        digits |= matches!(piece, "0" | "#" | "?");
        text.push_str(piece);
    }
    Cow::Owned(text)
}

/// A format code as its texts in quotes, its brackets, its escaped signs and its other signs.
fn pieces(code: &str) -> impl Iterator<Item = &str> {
    let mut rest = code;
    std::iter::from_fn(move || {
        let c = rest.chars().next()?;
        let inner = &rest[c.len_utf8()..];
        let end = match c {
            '"' | '[' => inner
                .find(if c == '"' { '"' } else { ']' })
                .map(|end| end + 1),
            '\\' | '_' | '*' => inner.chars().next().map(char::len_utf8),
            _ => Some(0),
        };
        let (piece, after) = rest.split_at(end.map_or(rest.len(), |end| c.len_utf8() + end));
        rest = after;
        Some(piece)
    })
}

/// The same format code with `ddd` and `dddd` for `aaa` and `aaaa`, the weekday in the formats of
/// Chinese, Japanese and Korean sheets, which the library takes for text.
fn weekdays(code: &str) -> Cow<'_, str> {
    let a = |piece: &str| piece.eq_ignore_ascii_case("a");
    let signs: Vec<_> = match code.contains("aaa") || code.contains("AAA") {
        true => pieces(code).collect(),
        false => return Cow::Borrowed(code),
    };
    let runs = signs.chunk_by(|one, next| a(one) && a(next));
    let text = runs.map(|run| match run.len() {
        3 => "ddd".into(),
        4.. => "dddd".into(),
        _ => run.concat(),
    });
    Cow::Owned(text.collect())
}

/// What a format says with letters that the library takes for those of a date.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Letters {
    /// They are the codes of a date or a time.
    Codes,
    /// A date, but some are no codes, as in `TT.MM.JJJJ`, or `AAAA` stands for the year, where the
    /// sheet shows a weekday. People write formats so in scripts, in the letters of their language.
    Foreign,
    /// A unit, as in `0 Std` and `#,##0 USD`, or a name such as `Standard`. No sheet can show such a
    /// format.
    Unit,
}

fn letters(code: &str) -> Letters {
    let bare = pieces(code).map(|piece| {
        let inner = piece.trim_matches(['"', '\\', '[', ']']);
        match piece.as_bytes()[0] {
            b'"' | b'\\' if matches!(inner, "/" | "-" | ".") => inner,
            // `[h]` counts the hours.
            b'[' if inner.bytes().all(|c| b"hmsHMS".contains(&c)) => inner,
            b'"' | b'\\' | b'[' | b'_' | b'*' => " ",
            _ => piece,
        }
    });
    let bare = bare.collect::<String>().to_ascii_lowercase();
    // `yyyy-mm-ddThh:mm:ssZ` is a format of its own.
    let bare = bare.replace("am/pm", " h ").replace("a/p", " h ");
    let bare = bare.replace("dth", "d h");
    let bare = bare.trim_end_matches('z');
    fn words(text: &str) -> impl Iterator<Item = &str> {
        text.split(|c: char| !c.is_ascii_alphabetic())
            .filter(|word| !word.is_empty())
    }
    let coded = |word: &str| {
        let mut runs = word.as_bytes().chunk_by(|one, next| one == next);
        runs.all(|run| b"ymdhsebg".contains(&run[0]) || run[0] == b'a' && run.len() > 2)
    };
    let front = bare.split(['0', '#', '?']).next().unwrap_or_default();
    if !words(front).any(coded) {
        return Letters::Unit;
    }
    // A weekday follows the day or stands alone, and it does not take the place of a year.
    let year = || {
        let signs = ["a/", "a-", "a.", "/a", "-a", ".a"];
        let named = |at| bare[..at].trim_end().ends_with('m');
        !bare.contains(['y', 'e', 'b'])
            && bare.contains('m')
            && (signs.iter().any(|sign| bare.contains(sign))
                || bare.find("aaaa").is_some_and(named))
    };
    // Neither eras can be told nor the halves of a day in words.
    let others = ["g", "上午/下午", "午前/午後", "오전/오후"];
    match words(bare).all(coded) && !year() && !others.iter().any(|other| bare.contains(other)) {
        true => Letters::Codes,
        false => Letters::Foreign,
    }
}

/// The same format with the minutes and the months that a sheet shows. One or two `m` count minutes if
/// the nearest code in front of them is an hour or the nearest one behind them a second, whatever text
/// or half of the day stands between. The library looks past no text to find a second, and takes every
/// `m` behind an hour for minutes, also the month of `hh:mm dd.mm.yyyy`.
fn minutes(code: &str, format: NumberFormat) -> NumberFormat {
    use DatePart::{
        Hour, Hour2, Minute, Minute2, Month, Month2, MonthAbbr, MonthFull, MonthLetter, Second,
        Second2, SubSecond,
    };
    let ambiguous = |part: &FormatPart| {
        matches!(
            part,
            FormatPart::DatePart(
                Month | Month2 | MonthAbbr | MonthFull | MonthLetter | Minute | Minute2
            )
        )
    };
    let parts = format.sections().iter().flat_map(|section| section.parts());
    let count = parts.filter(|part| ambiguous(part)).count();
    if count == 0 {
        return format;
    }
    // The format does not tell how many `m` stood behind an hour.
    let bare = pieces(code).map(|piece| if piece.len() == 1 { piece } else { " " });
    let bare = bare.collect::<String>().to_ascii_lowercase();
    let bare = bare.replace("am/pm", " ");
    let mut runs = (bare.split(|c| c != 'm').map(str::len)).filter(|&length| length > 0);
    if runs.clone().count() != count {
        return format;
    }
    // The codes nearest to it, and whether they are the hour or the second.
    let hour = |part: &FormatPart| match part {
        FormatPart::DatePart(SubSecond(_)) => None,
        FormatPart::DatePart(part) => Some(matches!(part, Hour | Hour2)),
        FormatPart::Elapsed(part) => Some(matches!(part, ElapsedPart::Hours | ElapsedPart::Hours2)),
        _ => None,
    };
    let second = |part: &FormatPart| match part {
        FormatPart::DatePart(part) => Some(matches!(part, Second | Second2)),
        FormatPart::Elapsed(part) => {
            Some(matches!(part, ElapsedPart::Seconds | ElapsedPart::Seconds2))
        }
        _ => None,
    };
    let sections = format.sections().iter().map(|section| {
        let mut parts = section.parts().to_vec();
        for at in 0..parts.len() {
            if !ambiguous(&parts[at]) {
                continue;
            }
            let time = parts[..at].iter().rev().find_map(hour) == Some(true)
                || parts[at + 1..].iter().find_map(second) == Some(true);
            parts[at] = FormatPart::DatePart(match (runs.next(), time) {
                (Some(1), true) => Minute,
                (Some(2), true) => Minute2,
                (Some(1), false) => Month,
                (Some(2), false) => Month2,
                (Some(3), _) => MonthAbbr,
                (Some(4), _) => MonthFull,
                _ => MonthLetter,
            });
        }
        ooxml_numfmt::ast::Section::new(section.condition(), section.color(), parts)
    });
    NumberFormat::from_sections(sections.collect()).unwrap_or(format)
}

/// A format code with the signs that the markup of a workbook writes as `_xD83D_`. A sign from outside
/// the first plane comes in two halves, each with a backslash of its own: `\_xD83D_\_xDD12_`.
pub(crate) fn decoded(code: &str) -> Cow<'_, str> {
    let unit = |text: &str| {
        let digits = text.strip_prefix("_x")?.get(..5)?.strip_suffix('_')?;
        let digits = Some(digits).filter(|text| text.bytes().all(|c| c.is_ascii_hexdigit()));
        u16::from_str_radix(digits?, 16).ok()
    };
    if !code
        .match_indices("_x")
        .any(|(at, _)| unit(&code[at..]).is_some())
    {
        return Cow::Borrowed(code);
    }
    const BACKSLASH: u16 = b'\\' as u16;
    let (mut units, mut rest) = (Vec::with_capacity(code.len()), code);
    while let Some(c) = rest.chars().next() {
        let coded = unit(rest);
        match coded {
            Some(unit) => {
                if matches!(unit, 0xDC00..=0xDFFF)
                    && let [.., 0xD800..=0xDBFF, BACKSLASH] = units[..]
                {
                    units.pop();
                }
                units.push(unit);
            }
            None => units.extend_from_slice(c.encode_utf16(&mut [0; 2])),
        }
        rest = &rest[if coded.is_some() { 7 } else { c.len_utf8() }..];
    }
    Cow::Owned(String::from_utf16_lossy(&units))
}

/// A number format, or nothing when it cannot be read. The library cuts some codes after their first
/// byte and panics where a longer letter stands there. Such a code is one more that it cannot read.
pub(crate) fn read(code: &str) -> Option<NumberFormat> {
    let code = slashes(code);
    let code = weekdays(&code);
    let format = quietly(|| NumberFormat::parse(&code)).ok()?.ok()?;
    Some(minutes(&code, format))
}

impl Section {
    fn new(code: &str) -> Option<Self> {
        // An empty section displays nothing. The parser would call it General.
        let format = read(if code.is_empty() { "\"\"" } else { code })?;
        let section = &format.sections()[0];
        let parts = section.parts();
        let has = |f: fn(&FormatPart) -> bool| parts.iter().any(f);
        let rule = if section.has_date_parts() {
            let letters = letters(code);
            if letters == Letters::Unit {
                Rule::Stored
            } else if letters == Letters::Foreign || has(|p| matches!(p, FormatPart::Digit(_))) {
                Rule::Iso
            } else {
                use DatePart::{Hour, Hour2, Minute, Minute2, Second, Second2, SubSecond};
                let clock = has(|p| match p {
                    FormatPart::AmPm(_) | FormatPart::Elapsed(_) => true,
                    FormatPart::DatePart(d) => {
                        matches!(d, Hour | Hour2 | Minute | Minute2 | Second | Second2)
                    }
                    _ => false,
                });
                Rule::Date(clock && !has(|p| matches!(p, FormatPart::DatePart(SubSecond(_)))))
            }
        } else if (parts.is_empty() && !code.is_empty())
            || has(|p| matches!(p, FormatPart::GeneralNumber | FormatPart::TextPlaceholder))
        {
            let (before, after) = around(parts, |p| {
                matches!(p, FormatPart::GeneralNumber | FormatPart::TextPlaceholder)
            });
            Rule::General(before, after)
        } else if has(|p| matches!(p, FormatPart::Scientific { .. })) {
            Rule::Scientific
        } else if has(|p| matches!(p, FormatPart::Fraction(_))) {
            Rule::Fraction
        } else if has(|p| matches!(p, FormatPart::Digit(_))) {
            let (mut places, mut power, mut commas, mut point) = (0, 0, 0, false);
            let mut scaled_point = false;
            for part in parts {
                match part {
                    FormatPart::Digit(_) => {
                        commas = 0;
                        places += i32::from(point);
                    }
                    // Commas between the last digit and the point divide by a thousand each.
                    FormatPart::DecimalPoint if !point => {
                        scaled_point = commas > 0;
                        power -= 3 * commas;
                        commas = 0;
                        point = true;
                    }
                    FormatPart::ThousandsSeparator => commas += 1,
                    FormatPart::Percent => power += 2,
                    _ => (),
                }
            }
            Rule::Fixed(places, power - 3 * commas, scaled_point)
        } else {
            Rule::Literal
        };
        let calendar = has(|p| {
            use DatePart::{Hour, Hour2, Minute, Minute2, Second, Second2, SubSecond};
            matches!(p, FormatPart::DatePart(d)
                if !matches!(d, Hour | Hour2 | Minute | Minute2 | Second | Second2 | SubSecond(_)))
        });
        let plain = match rule {
            Rule::Fixed(..) if section.condition().is_none() => Plain::new(parts),
            _ => None,
        };
        Some(Self {
            condition: section.condition(),
            // Also in quotes: `"($"#,##0.00\)` writes the parenthesis itself.
            signed: has(|p| {
                matches!(p, FormatPart::Literal(s) | FormatPart::EscapedLiteral(s)
                    if s.contains(['-', '(']))
            }),
            marks: marks(parts),
            calendar,
            rule,
            plain,
            format,
        })
    }
}

impl Style {
    /// `id` is the built-in number of a format the workbook does not spell out.
    pub fn new(code: &str, id: Option<u32>) -> Self {
        let code = match (id, code) {
            // Excel shows these two in the order of the reader's region, so the file does not prove
            // one. The specification's `mm-dd-yy` would also lose the century.
            (Some(14), "mm-dd-yy") => "yyyy-mm-dd",
            (Some(22), "m/d/yy h:mm") => "yyyy-mm-dd hh:mm",
            (Some(47), "mmss.0") => "mm:ss.0",
            // Chinese, Japanese and Korean dates and times. Which one depends on the language.
            (Some(27..=36 | 50..=58), "General") => return Self::Iso,
            (_, "") => return Self::General,
            _ => code,
        };
        // Chinese, Japanese and Korean editions call General by these names, and some programs
        // write them to the file. Taken as text they would replace the value.
        for name in ["G/通用格式", "G/標準", "G/표준"] {
            if code.contains(name) {
                return Self::new(&code.replace(name, "General"), None);
            }
        }
        // European editions call it by one word, such as `Standard`. The letters of a word for a date,
        // such as `yyyymmdd`, all mean something.
        let letter = |c: char| c.is_alphabetic() && c < '\u{530}';
        let dated = |c: char| "dmyhsegab".contains(c.to_ascii_lowercase());
        let named = code.chars().all(letter) && !code.chars().all(dated);
        if named && !code.eq_ignore_ascii_case("general") {
            return Self::General;
        }
        Self::parse(code).unwrap_or(Self::General)
    }

    /// Whether a positive number shows as a date or a time.
    pub fn date(&self) -> bool {
        match self {
            Self::General => false,
            Self::Iso => true,
            Self::Sections { numbers, .. } => numbers
                .first()
                .is_some_and(|s| matches!(s.rule, Rule::Date(_) | Rule::Iso)),
        }
    }

    /// A numeric year, month and day with no separators, in the section used for this value.
    pub fn compact_date(&self, serial: f64, options: &FormatOptions) -> bool {
        use DatePart::{Day, Day2, Month, Month2, Year2, Year4};
        let Self::Sections { numbers, .. } = self else {
            return false;
        };
        let Some(section) = choose(serial, numbers) else {
            return false;
        };
        let epoch = match options.date_system {
            DateSystem::Date1904 => 1462.0,
            DateSystem::Date1900 => 0.0,
        };
        if !matches!(section.rule, Rule::Date(_))
            || serial < 0.0
            || !(1.0..DAYS.end).contains(&(serial + epoch))
        {
            return false;
        }
        let parts = section.format.sections()[0].parts();
        let has = |f: fn(&FormatPart) -> bool| parts.iter().any(f);
        parts.len() == 3
            && has(|p| matches!(p, FormatPart::DatePart(Year2 | Year4)))
            && has(|p| matches!(p, FormatPart::DatePart(Month | Month2)))
            && has(|p| matches!(p, FormatPart::DatePart(Day | Day2)))
    }

    /// Which values the format keeps to itself, as [`masks`] tells it of one value: those above
    /// zero, those below it, zero, and text.
    pub fn hides(&self) -> [bool; 4] {
        let Self::Sections { numbers, text } = self else {
            return [false; 4];
        };
        let mut hides = [false, false, false, matches!(text, Label::Instead(_))];
        let conditions = numbers.iter().any(|section| section.condition.is_some());
        for (i, section) in numbers.iter().enumerate() {
            let words = !section.marks.is_empty();
            let of_one = matches!(section.condition, Some(Condition::Equal(_)));
            if !matches!(section.rule, Rule::Literal) || words && of_one {
                continue;
            }
            let kinds = match (&section.condition, i, numbers.len()) {
                (Some(_), ..) | (None, _, 1) => [true, true, true],
                (None, i, n) if conditions && i + 1 == n => [true, true, true],
                (None, 0, 2) => [true, false, true],
                (None, 0, _) => [true, false, false],
                (None, 1, _) => [false, true, false],
                (None, ..) => [false, false, true],
            };
            hides[0] |= kinds[0];
            hides[1] |= kinds[1];
            // Other words in the place of a zero tell it.
            hides[2] |= kinds[2] && !words;
        }
        hides
    }

    fn parse(code: &str) -> Option<Self> {
        let mut sections = split(code);
        sections.truncate(4);
        // The fourth section is for text, and so is an earlier last one that has an `@`.
        let label = match sections.len() {
            4 => sections.pop(),
            1 if sections[0].1.contains('@') => Some(sections[0].clone()),
            n if n > 1 && sections[n - 1].1.contains('@') => sections.pop(),
            _ => None,
        };
        let text = match label {
            None => Label::Plain,
            Some((code, _)) if code.is_empty() => Label::Instead(String::new()),
            Some((code, bare)) => {
                let format = read(&code)?;
                let parts = format.sections()[0].parts();
                // `General` shows a text as `@` does. Alone it comes without parts.
                let own = |part: &FormatPart| {
                    matches!(
                        part,
                        FormatPart::TextPlaceholder | FormatPart::GeneralNumber
                    )
                };
                let alone = parts.is_empty() && bare.eq_ignore_ascii_case("general");
                let (before, after) = around(parts, own);
                if !alone && !parts.iter().any(own) {
                    Label::Instead(before)
                } else if before.trim().is_empty() && after.trim().is_empty() {
                    Label::Plain
                } else {
                    Label::Around(before, after)
                }
            }
        };
        let numbers = sections
            .iter()
            .map(|(code, _)| Section::new(code))
            .collect::<Option<Vec<_>>>()?;
        Some(Self::Sections { numbers, text })
    }
}

fn fifteen(n: f64) -> f64 {
    format!("{n:.14e}").parse().unwrap_or(n)
}

/// Excel's own conversion of a number to text: at most 15 significant digits, plain decimal
/// notation up to 20 characters, and an exponent with a sign and two digits beyond that.
pub(super) fn general(n: f64) -> String {
    if n == 0.0 || !n.is_finite() {
        return if n == 0.0 { "0".into() } else { n.to_string() };
    }
    if n.fract() == 0.0 && n.abs() < 1e15 {
        return (n as i64).to_string();
    }
    let digits = |s: &str| s.bytes().filter(u8::is_ascii_digit).count();
    let mut text = n.to_string();
    if digits(&text) > 15 {
        text = fifteen(n).to_string();
    }
    if text.trim_start_matches('-').len() <= 20 {
        return text;
    }
    let text = format!("{:E}", fifteen(n));
    let (mantissa, exponent) = text.split_once('E').unwrap_or((&text, "0"));
    match exponent.strip_prefix('-') {
        Some(e) => format!("{mantissa}E-{e:0>2}"),
        None => format!("{mantissa}E+{exponent:0>2}"),
    }
}

/// A date and time in ISO 8601 order, without a part the serial number does not have.
fn iso(serial: f64, options: &FormatOptions) -> String {
    static FORMATS: LazyLock<[NumberFormat; 3]> = LazyLock::new(|| {
        ["hh:mm:ss", "yyyy-mm-dd", "yyyy-mm-dd hh:mm:ss"]
            .map(|code| NumberFormat::parse(code).expect("constant format"))
    });
    if !DAYS.contains(&serial) {
        return general(serial);
    }
    let shown = whole_seconds(serial);
    match shown {
        _ if shown.fract() == 0.0 => date(&FORMATS[1], shown, options),
        _ if shown < 1.0 => Some(FORMATS[0].format(shown, options)),
        _ => date(&FORMATS[2], shown, options),
    }
    .filter(|text| !text.is_empty())
    .unwrap_or_else(|| general(serial))
}

/// A serial number under a format that shows its day. The renderer shows any value below 1 as day 0
/// of 1900, also in a workbook that counts its days from 1904. So a 1904 serial goes to it as the
/// same day counted from 1900, 1,462 days later. None past Excel's last day.
fn date(format: &NumberFormat, serial: f64, options: &FormatOptions) -> Option<String> {
    if !matches!(options.date_system, DateSystem::Date1904) {
        return Some(moment(format, serial, options));
    }
    let serial = serial + 1462.0;
    DAYS.contains(&serial).then(|| {
        let options = FormatOptions {
            date_system: DateSystem::Date1900,
            ..options.clone()
        };
        moment(format, serial, &options)
    })
}

/// A serial number under a date or time format. The renderer refuses the hours of Excel's last
/// day, 9999-12-31, counted from 1900, so they go to it as the same moment counted from 1904: the
/// same date, time and weekday. Elapsed hours would change with the count and stay refused.
fn moment(format: &NumberFormat, serial: f64, options: &FormatOptions) -> String {
    let elapsed = || {
        let parts = format.sections()[0].parts();
        parts.iter().any(|p| matches!(p, FormatPart::Elapsed(_)))
    };
    let last_day = serial > LAST_DAY && DAYS.contains(&serial);
    if last_day && matches!(options.date_system, DateSystem::Date1900) && !elapsed() {
        let options = FormatOptions {
            date_system: DateSystem::Date1904,
            ..options.clone()
        };
        return written(format, serial - 1462.0, &options);
    }
    written(format, serial, options)
}

fn written(format: &NumberFormat, serial: f64, options: &FormatOptions) -> String {
    let parts = format.sections()[0].parts();
    fields(parts, serial, options).unwrap_or_else(|| format.format(serial, options))
}

/// A day and a time in the usual fields, or nothing where a format has another one. The renderer
/// makes a text of each field and joins them. This writes what it would, in one go. Only where
/// fractions of a second show, it does better: the renderer rounds up the seconds, minutes or hours
/// that it counts in brackets, and drops the minute that a rounded second fills.
fn fields(parts: &[FormatPart], serial: f64, options: &FormatOptions) -> Option<String> {
    use DatePart::{
        Day, Day2, DayAbbr, DayFull, Hour, Hour2, Minute, Minute2, Month, Month2, MonthAbbr,
        MonthFull, Second, Second2, SubSecond, Year2, Year4,
    };
    if !(0.0..=LAST_DAY).contains(&serial) || options.fill_count > 0 {
        return None;
    }
    // All fields count in the smallest fraction that shows.
    let places = parts.iter().filter_map(|part| match part {
        FormatPart::DatePart(SubSecond(places)) => Some(u32::from(*places)),
        _ => None,
    });
    let places = places.max();
    if places.is_some_and(|places| places > 3) {
        return None;
    }
    let scale = 10_u64.pow(places.unwrap_or(0));
    // The binary value of a decimal tie can lie just below it, but not by so much.
    let fine = (serial * 86_400e5).round() as u64;
    let step = 100_000 / scale;
    let ticks = (fine + step / 2) / step;
    let serial = match places {
        Some(_) => ticks as f64 / (86_400 * scale) as f64,
        None => serial,
    };
    // Below one there is a time but no day.
    let (year, month, day) = match serial >= 1.0 {
        true => serial_to_date(serial, options.date_system)?,
        false => (1900, 1, 0),
    };
    let whole = serial.round();
    let near = (serial - whole).abs() < 1e-10;
    let seconds = ticks / scale;
    let (hour, minute, second) = match places {
        Some(_) => {
            let of_day = (seconds % 86_400) as u32;
            (of_day / 3600, of_day / 60 % 60, of_day % 60)
        }
        None => serial_to_time(if near { whole } else { serial }),
    };
    let halves = parts.iter().any(|p| matches!(p, FormatPart::AmPm(_)));
    let shown = if halves { (hour + 11) % 12 + 1 } else { hour };
    let weekday = || serial_to_weekday(serial, options.date_system) as usize - 1;
    let (locale, month_name) = (&options.locale, month as usize - 1);
    let mut text = String::with_capacity(24);
    for part in parts {
        let (n, width) = match part {
            FormatPart::DatePart(Year4) => (year as u32, 4),
            FormatPart::DatePart(Year2) => (year as u32 % 100, 2),
            FormatPart::DatePart(Month) => (month, 1),
            FormatPart::DatePart(Month2) => (month, 2),
            FormatPart::DatePart(Day) => (day, 1),
            FormatPart::DatePart(Day2) => (day, 2),
            FormatPart::DatePart(Hour) => (shown, 1),
            FormatPart::DatePart(Hour2) => (shown, 2),
            FormatPart::DatePart(Minute) => (minute, 1),
            FormatPart::DatePart(Minute2) => (minute, 2),
            FormatPart::DatePart(Second) => (second, 1),
            FormatPart::DatePart(Second2) => (second, 2),
            FormatPart::DatePart(SubSecond(shown)) => {
                let shown = u32::from(*shown);
                let dropped = places.unwrap_or(shown).saturating_sub(shown);
                ((ticks % scale / 10_u64.pow(dropped)) as u32, shown)
            }
            FormatPart::Elapsed(part) if places.is_some() => {
                let (unit, width) = match part {
                    ElapsedPart::Hours => (3600, 1),
                    ElapsedPart::Hours2 => (3600, 2),
                    ElapsedPart::Minutes => (60, 1),
                    ElapsedPart::Minutes2 => (60, 2),
                    ElapsedPart::Seconds => (1, 1),
                    ElapsedPart::Seconds2 => (1, 2),
                };
                (u32::try_from(seconds / unit).ok()?, width)
            }
            // Between two fields they are signs like any other.
            FormatPart::DecimalPoint => {
                text.push(locale.decimal_separator);
                continue;
            }
            FormatPart::ThousandsSeparator => {
                text.push(locale.thousands_separator);
                continue;
            }
            other => {
                text.push_str(match other {
                    FormatPart::Literal(s) | FormatPart::EscapedLiteral(s) => s,
                    FormatPart::DatePart(MonthAbbr) => locale.month_names_short[month_name],
                    FormatPart::DatePart(MonthFull) => locale.month_names_full[month_name],
                    FormatPart::DatePart(DayAbbr) => locale.day_names_short[weekday()],
                    FormatPart::DatePart(DayFull) => locale.day_names_full[weekday()],
                    FormatPart::AmPm(AmPmStyle::Upper | AmPmStyle::Lower) => match hour {
                        ..12 => locale.am_string,
                        _ => locale.pm_string,
                    },
                    FormatPart::Skip(_) => " ",
                    FormatPart::Fill(_) | FormatPart::Locale(_) => "",
                    _ => return None,
                });
                continue;
            }
        };
        let digits = n.checked_ilog10().unwrap_or(0) + 1;
        for place in (0..digits.max(width)).rev() {
            text.push(char::from(b'0' + (n / 10_u32.pow(place) % 10) as u8));
        }
    }
    Some(text)
}

/// Half a second before midnight already shows as the next day's 00:00.
fn whole_seconds(serial: f64) -> f64 {
    if serial.fract() * 86_400.0 >= 86_399.5 {
        serial.ceil()
    } else {
        serial
    }
}

/// Round to a power of ten where the renderer would not. A decimal tie goes up, as a reader of the
/// 15 visible digits expects: the binary value of 1.005 lies just below the tie, and `1.00` would
/// be wrong. A scaling comma needs the same, because the renderer cuts integers off there.
fn half_up(n: f64, power: i32) -> f64 {
    let unit = 10f64.powi(power.abs());
    let scaled = if power < 0 { n / unit } else { n * unit };
    if scaled >= 1e15 {
        return fifteen(n);
    }
    let tie = scaled.floor() + 0.5;
    let rounded = if (scaled - tie).abs() < scaled * 1e-14 && fifteen(scaled) == tie {
        tie + 0.5
    } else if power < 0 {
        scaled.round()
    } else {
        return n;
    };
    if power < 0 {
        rounded * unit
    } else {
        rounded / unit
    }
}

/// The digits of `size` times 10 to the `power`, with `places` decimals: Excel's fifteen significant
/// digits, zeros after them, and a decimal tie rounded up. The integer digits have no leading zero
/// but one for a value below 1.
fn digits(size: f64, power: i32, places: usize) -> (String, String) {
    let text = format!("{size:.14e}");
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let mut digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();
    let exponent = exponent.parse::<i64>().unwrap_or(0) + i64::from(power);
    // Digit `i` weighs 10^(exponent - i). Those down to 10^-places are kept.
    let kept = exponent + places as i64 + 1;
    let mut scaled = match usize::try_from(kept) {
        Ok(kept) if size > 0.0 => {
            let up = digits.get(kept).is_some_and(|d| *d >= b'5');
            digits.resize(kept, b'0');
            if up {
                let carry = digits.iter().rposition(|d| *d != b'9');
                digits[carry.map_or(0, |i| i + 1)..].fill(b'0');
                match carry {
                    Some(i) => digits[i] += 1,
                    None => digits.insert(0, b'1'),
                }
            }
            digits
        }
        _ => Vec::new(),
    };
    if scaled.len() <= places {
        scaled.splice(0..0, std::iter::repeat_n(b'0', places + 1 - scaled.len()));
    }
    let decimals = scaled.split_off(scaled.len() - places);
    let first = scaled
        .iter()
        .position(|d| *d != b'0')
        .unwrap_or(scaled.len() - 1);
    let text = |digits: &[u8]| digits.iter().map(|d| char::from(*d)).collect();
    (text(&scaled[first..]), text(&decimals))
}

/// A number under a section of digit placeholders, laid out as the renderer lays it out, from the
/// exact digits of [`digits`].
fn fixed(
    size: f64,
    parts: &[FormatPart],
    places: i32,
    power: i32,
    options: &FormatOptions,
) -> String {
    let places = usize::try_from(places).unwrap_or(0);
    let (whole, decimals) = digits(size, power, places);
    let point = parts
        .iter()
        .position(|p| matches!(p, FormatPart::DecimalPoint));
    let placeholders = |after: bool| -> Vec<(usize, DigitPlaceholder)> {
        let parts = parts.iter().enumerate();
        parts
            .filter_map(|(i, part)| match part {
                FormatPart::Digit(d) if point.is_some_and(|point| i > point) == after => {
                    Some((i, *d))
                }
                _ => None,
            })
            .collect()
    };
    let mut integer = placeholders(false);
    let decimal = placeholders(true);
    // A comma groups when an integer digit follows it.
    let last = integer.last().map_or(0, |(i, _)| *i);
    let grouping: Vec<usize> = (0..last)
        .filter(|i| matches!(parts[*i], FormatPart::ThousandsSeparator))
        .collect();
    if integer.is_empty() {
        integer.push((point.unwrap_or(0), DigitPlaceholder::Hash));
    }
    let mut fields = vec![String::new(); parts.len().max(1)];
    let separators = (
        options.locale.thousands_separator,
        options.locale.decimal_separator,
    );

    // Integer digits right-aligned, the ones beyond the placeholders at the first.
    let required = integer.iter().filter(|(_, d)| d.is_required()).count();
    if whole != "0" || required > 0 {
        let whole: Vec<char> = whole.chars().collect();
        let positions = if grouping.is_empty() {
            whole.len().max(integer.len())
        } else {
            whole.len().max(required)
        };
        let active = positions.min(integer.len());
        let padding = positions - whole.len();
        let assigned = std::iter::repeat_n(integer[0], positions - active)
            .chain(integer[integer.len() - active..].iter().copied());
        let mut assigned = assigned.enumerate().peekable();
        while let Some((n, (at, placeholder))) = assigned.next() {
            let digit = if n < padding {
                placeholder.empty_char()
            } else {
                Some(whole[n - padding])
            };
            fields[at].extend(digit);
            let Some((_, (next, _))) = assigned.peek() else {
                continue;
            };
            if !grouping.is_empty() && (positions - n - 1) % 3 == 0 {
                match grouping.iter().find(|g| at < **g && **g < *next) {
                    Some(comma) => fields[*comma] = separators.0.to_string(),
                    None => fields[at].push(separators.0),
                }
            }
        }
    }

    // Decimals left-aligned, without the trailing zeros of optional placeholders, or without any
    // zero of theirs when every decimal is zero.
    let decimals: Vec<char> = decimals.chars().collect();
    let trailing = decimals
        .iter()
        .zip(&decimal)
        .rposition(|(digit, (_, placeholder))| *digit != '0' || placeholder.is_required())
        .filter(|_| decimals.iter().any(|d| *d != '0'))
        .map_or(0, |i| i + 1);
    for (n, (at, placeholder)) in decimal.iter().enumerate() {
        let digit = decimals.get(n).copied().unwrap_or('0');
        match placeholder {
            _ if n < trailing || digit != '0' => fields[*at].push(digit),
            DigitPlaceholder::Zero => fields[*at].push('0'),
            DigitPlaceholder::Question => fields[*at].push(' '),
            DigitPlaceholder::Hash => (),
        }
    }
    if let Some(point) = point {
        fields[point].push(separators.1);
    }

    let mut text = String::new();
    for (part, field) in parts.iter().zip(&fields) {
        match part {
            FormatPart::Literal(s) | FormatPart::EscapedLiteral(s) => text.push_str(s),
            FormatPart::Locale(locale) => text.push_str(locale.currency.as_deref().unwrap_or("")),
            FormatPart::Percent => text.push('%'),
            FormatPart::Skip(_) => text.push(' '),
            FormatPart::Fill(c) => text.extend(std::iter::repeat_n(*c, options.fill_count)),
            _ => text.push_str(field),
        }
    }
    text
}

/// The section that shows `n`, or nothing where all sections have a condition and none holds. Beside
/// one with a condition, a section without one keeps its usual numbers, the first those above zero and
/// the second those below it, but the last one has all that are left.
fn choose(n: f64, sections: &[Section]) -> Option<&Section> {
    if sections.iter().any(|s| s.condition.is_some()) {
        let last = sections.len() - 1;
        let shows = |&(i, section): &(usize, &Section)| match section.condition {
            Some(condition) => condition.evaluate(n),
            None if i == last => true,
            None if i == 1 => n < 0.0,
            // The first of two is for zero too.
            None => n > 0.0 || n == 0.0 && last == 1,
        };
        let mut sections = sections.iter().enumerate();
        sections.find(shows).map(|(_, section)| section)
    } else {
        let index = match n {
            n if n < 0.0 => 1,
            0.0 => 2,
            _ => 0,
        };
        sections.get(index).or(sections.first())
    }
}

fn number(n: f64, sections: &[Section], options: &FormatOptions) -> String {
    let Some(section) = choose(n, sections).filter(|_| n.is_finite()) else {
        return general(n);
    };
    let size = n.abs();
    let text = match &section.rule {
        Rule::Iso => return iso(n, options),
        Rule::Stored => return general(n),
        Rule::Date(_) if !DAYS.contains(&n) => return general(n),
        // Where the renderer gives nothing, the stored number shows: no date format hides a value.
        Rule::Date(clock) => {
            let serial = if *clock { whole_seconds(n) } else { n };
            let text = if section.calendar {
                date(&section.format, serial, options)
            } else {
                Some(moment(&section.format, serial, options))
            };
            let text = text.map(|text| text.trim().to_owned());
            return text
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| general(n));
        }
        Rule::Literal => return section.format.format(size, options).trim().to_owned(),
        Rule::General(before, after) => format!("{before}{}{after}", general(size)),
        // The renderer computes ten decimals at most, keeps integers in 64 bits and takes a
        // scaling comma in front of the point for grouping.
        Rule::Fixed(places, power, scaled_point)
            if *places > 10 || *scaled_point || size * 10f64.powi(power + places) >= 1e15 =>
        {
            let parts = section.format.sections()[0].parts();
            fixed(size, parts, *places, *power, options)
        }
        Rule::Fixed(places, power, _) => {
            let shown = half_up(size, places + power);
            let plain = section.plain.as_ref();
            plain
                .and_then(|plain| plain.write(shown, options))
                .unwrap_or_else(|| section.format.format(shown, options))
        }
        // The renderer rounds the binary value, and the one of 9.995 lies just below the tie. Less
        // than half a unit of the fifteenth digit moves it to the tie that a reader sees.
        Rule::Scientific => {
            let nudged = size * (1.0 + 2.0 * f64::EPSILON);
            let size = if nudged.is_finite() { nudged } else { size };
            section.format.format(size, options)
        }
        Rule::Fraction => section.format.format(size, options),
    };
    let text = text.trim();
    // Colour can mark a negative number on a sheet. It does not reach the text, so the minus does,
    // unless the section marks the sign itself: with a minus or brackets, or as one for negative
    // numbers only with other words or symbols than the positive ones have, such as "Cr", "▼" or
    // U+2212. A section for others too tells no sign by the lack of a "K".
    // Asked only of negative numbers: most cells hold positive ones.
    let marked = || {
        (section.signed && sections.len() > 1)
            || below_zero(section, sections)
                && choose(size, sections).is_some_and(|positive| positive.marks != section.marks)
    };
    if n < 0.0 && !text.is_empty() && !marked() {
        format!("-{text}")
    } else {
        text.to_owned()
    }
}

/// Whether a section shows no other numbers than those below zero.
fn below_zero(section: &Section, sections: &[Section]) -> bool {
    match section.condition {
        Some(Condition::LessThan(limit)) => limit <= 0.0,
        Some(Condition::LessOrEqual(limit) | Condition::Equal(limit)) => limit < 0.0,
        Some(_) => false,
        // The second one, but not where it has all numbers that the condition of the first leaves.
        None => {
            sections.get(1).is_some_and(|it| std::ptr::eq(it, section))
                && (sections.len() > 2 || sections[0].condition.is_none())
        }
    }
}

/// Whether a format shows other words in the place of a value, such as `"***"`, so that a reader does
/// not learn the value. The dash that many formats show for zero tells it, and so do words for one
/// number, such as `[=1]"Yes"`.
pub(super) fn masks(cell: &DataRef<'_>, style: Option<&Style>) -> bool {
    let Some(Style::Sections { numbers, text }) = style else {
        return false;
    };
    let n = match cell {
        DataRef::Float(n) => *n,
        DataRef::Int(n) => *n as f64,
        DataRef::DateTime(t) => t.as_f64(),
        DataRef::String(_) | DataRef::SharedString(_) | DataRef::Bool(_) => {
            return matches!(text, Label::Instead(_));
        }
        _ => return false,
    };
    n != 0.0
        && n.is_finite()
        && choose(n, numbers).is_some_and(|section| {
            matches!(section.rule, Rule::Literal)
                && !matches!(section.condition, Some(Condition::Equal(_)))
        })
}

pub(super) fn text(cell: &DataRef<'_>, style: Option<&Style>, options: &FormatOptions) -> String {
    let style = style.unwrap_or(&Style::General);
    let value = match cell {
        DataRef::DateTime(t) => {
            return match style {
                Style::Sections { numbers, .. } => number(t.as_f64(), numbers, options),
                _ => iso(t.as_f64(), options),
            };
        }
        DataRef::Float(n) => *n,
        DataRef::Int(n) => *n as f64,
        // Excel formats them as it does text.
        DataRef::Bool(b) => return label(if *b { "TRUE" } else { "FALSE" }, style),
        DataRef::String(s) => return label(s, style),
        DataRef::SharedString(s) => return label(s, style),
        DataRef::DateTimeIso(s) => {
            let midnight = s.split_once('T').filter(|(_, clock)| {
                clock
                    .trim_end_matches('Z')
                    .bytes()
                    .all(|b| matches!(b, b'0' | b':' | b'.'))
            });
            return match midnight {
                Some((day, _)) => day.to_owned(),
                None => s.replacen('T', " ", 1),
            };
        }
        DataRef::DurationIso(s) => return s.clone(),
        DataRef::Error(CellErrorType::GettingData) => return "#GETTING_DATA".into(),
        DataRef::Error(e) => return e.to_string(),
        DataRef::Empty => return String::new(),
    };
    match style {
        Style::General => general(value),
        Style::Iso => iso(value, options),
        Style::Sections { numbers, .. } => number(value, numbers, options),
    }
}

/// The number, date or time that a sheet stores behind the text of a cell: `0.125` for `12.5%`,
/// `2024-01-31` for `31 Jan`, `0` for the dash of an accounting format. Numbers have the fifteen
/// digits of Excel's formula bar. None where the text already is that number, and none for a value
/// that the format hides or replaces by words.
pub(super) fn stored(
    cell: &DataRef<'_>,
    style: Option<&Style>,
    options: &FormatOptions,
    text: &str,
) -> Option<String> {
    let n = match cell {
        DataRef::DateTime(t) => t.as_f64(),
        DataRef::Float(n) => *n,
        DataRef::Int(n) => *n as f64,
        _ => return None,
    };
    // Without sections a number shows as it is, and a date in ISO 8601 order.
    let Some(Style::Sections { numbers, .. }) = style else {
        return None;
    };
    let section = choose(n, numbers)?;
    let value = match section.rule {
        Rule::Iso => return None,
        Rule::Literal if n != 0.0 || text.contains(char::is_alphanumeric) => return None,
        Rule::Date(_) if DAYS.contains(&n) => {
            let parts = section.format.sections()[0].parts();
            if parts.iter().any(|p| matches!(p, FormatPart::Elapsed(_))) {
                let seconds = (n * 86_400.0).round() as u64;
                let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
                format!("{hours:02}:{minutes:02}:{:02}", seconds % 60)
            } else {
                iso(n, options)
            }
        }
        _ => general(n),
    };
    unless_shown(value, text)
}

/// A stored value, unless the text of the cell is empty or already the same number.
pub(super) fn unless_shown(value: String, text: &str) -> Option<String> {
    let text = text.trim();
    let number = |text: &str| text.parse::<f64>().ok();
    let same = value == text || number(&value).is_some_and(|n| number(text) == Some(n));
    (!same && !text.is_empty()).then_some(value)
}

fn label(value: &str, style: &Style) -> String {
    match style {
        Style::Sections {
            text: Label::Instead(other),
            ..
        } => other.trim().to_owned(),
        Style::Sections {
            text: Label::Around(before, after),
            ..
        } => format!("{before}{value}{after}").trim().to_owned(),
        _ => value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(code: &str, n: f64) -> String {
        text(
            &DataRef::Float(n),
            Some(&Style::new(code, None)),
            &FormatOptions::default(),
        )
    }

    #[test]
    fn general_keeps_fifteen_digits_like_excel() {
        for (n, expected) in [
            (1.4300000000000002, "1.43"),
            (0.1 + 0.2, "0.3"),
            (-1.0 / 3.0, "-0.333333333333333"),
            (123.45678901234568, "123.456789012346"),
            (123499.9999999999, "123500"),
            (1.2345678901234568E-5, "1.23456789012346E-05"),
            (1.23456789E-5, "0.0000123456789"),
            (1.2345678901234568E15, "1234567890123460"),
            (1.2345678901234567E19, "12345678901234600000"),
            (-1.2345678901234568E20, "-1.23456789012346E+20"),
            (1.2E200, "1.2E+200"),
            (123456789012.0, "123456789012"),
            (-0.0, "0"),
        ] {
            assert_eq!(general(n), expected);
        }
    }

    #[test]
    fn numbers_follow_their_sections() {
        for (code, n, expected) in [
            // decimal ties, also below a percent sign
            ("0.00", 1.005, "1.01"),
            ("0.000", 8.421_499_999_999_998, "8.422"),
            ("0%", 0.145, "15%"),
            ("0.00", 1.00499, "1.00"),
            ("0.0", 0.25, "0.3"),
            // one sign, and never none
            ("General;-General", -5.0, "-5"),
            ("General;[Red]\\-General", -5.5, "-5.5"),
            ("0.00E+00;-0.00E+00", -5.0, "-5.00E+00"),
            ("#,##0.00;[Red]#,##0.00", -1234.5, "-1,234.50"),
            ("#,##0_);\\(#,##0\\)", -1234.0, "(1,234)"),
            ("[<100]0.00", -5.0, "-5.00"),
            ("0.00;@", -5.0, "-5.00"),
            ("$#,##0.00", -5.0, "-$5.00"),
            // values a format hides
            ("0;-0;;@", 0.0, ""),
            (";;;", 42.0, ""),
            ("[<0]\"\";0%", -0.5, ""),
            ("#,###", 0.0, ""),
            ("[=0]?;0%", 0.0, ""),
            // literal text instead of the number
            ("\"Yes\";\"No\";\"None\"", -1.0, "No"),
            // limits of the renderer
            ("0.000000000000", 0.123456789012, "0.123456789012"),
            ("0.00", 123456789012345.67, "123456789012346.00"),
            // unchanged formats
            ("_(* #,##0_);_(* (#,##0);_(* \"-\"_);_(@_)", 0.0, "-"),
            ("#,##0,\"k\"", 1234567.0, "1,235k"),
            ("#,##0,", 1234500.0, "1,235"),
            ("0.0,,\"M\"", 1250000.0, "1.3M"),
            ("# ?/?", 1.25, "1 1/4"),
            // a slash that is text between digits
            ("0000\\/00\\/00", 20260314.0, "2026/03/14"),
            ("0000\"/\"00\"/\"00", 20260314.0, "2026/03/14"),
            ("\\(000\\)\\/000\\-0000", 2125550123.0, "(212)/555-0123"),
            ("000\\/00;-000\\/00", -12345.0, "-123/45"),
            ("0.00\\/0", 1.234, "1.23/4"),
            ("0\\/\"%\"", 7.0, "7/%"),
            ("0\" km/h\"", 120.0, "120 km/h"),
            ("yyyy\\/mm\\/dd", 46095.0, "2026/03/14"),
            ("0.0E+00", 0.00012345, "1.2E-04"),
            ("00000", 501.0, "00501"),
            ("General\" kg\"", 1.4300000000000002, "1.43 kg"),
            ("@", 0.1 + 0.2, "0.3"),
            ("", 5.5, "5.5"),
            // localized names of General
            ("G/通用格式", 1234.5, "1234.5"),
            ("G/標準\"円\";-G/標準\"円\"", -100.0, "-100円"),
        ] {
            assert_eq!(shown(code, n), expected, "{code} {n}");
        }
    }

    #[test]
    fn every_place_of_a_format_shows_with_its_symbols() {
        for (code, n, expected) in [
            ("0.00000000000%", 0.5, "50.00000000000%"),
            ("\"$\"0.00000000000", 2.5, "$2.50000000000"),
            ("0.000000000000\" mol/L\"", 1.5e-6, "0.000001500000 mol/L"),
            ("#,##0.000000000000 \"kg\"", 1234.5, "1,234.500000000000 kg"),
            (
                "0.0000000000000000000000000000##",
                2.5e-29,
                "0.000000000000000000000000000025",
            ),
            // Fifteen significant digits, then zeros.
            (
                "0.000000000000000",
                0.123_456_789_012_345_68,
                "0.123456789012346",
            ),
            (
                "0.00000000000000000000",
                1.0 / 3.0,
                "0.33333333333333300000",
            ),
            ("0.000000000000", 1_234.567_890_123_456, "1234.567890123460"),
            (
                "0.0000000000",
                1_234_567.890_123_456_7,
                "1234567.8901234600",
            ),
            ("0%", 1e17, "10000000000000000000%"),
            ("#,##0", 1e20, "100,000,000,000,000,000,000"),
            ("0", 1.234_567_890_123_456_7e19, "12345678901234600000"),
            (
                "#,##0.00",
                9.999_999_999_999_995e14,
                "1,000,000,000,000,000.00",
            ),
            ("0.00000000000", 0.129_999_999_999_996, "0.13000000000"),
            ("0.00000000000", 0.999_999_999_999_6, "1.00000000000"),
            ("0.0000000000##", 0.000_000_000_012, "0.000000000012"),
            ("#.############", 0.5, ".5"),
            ("0.???????????", 0.5, "0.5"),
            // A comma in front of the point divides by a thousand.
            ("0,.00", 1234.0, "1.23"),
            ("#,##0,.0\" k\"", 1234567.0, "1,234.6 k"),
            ("0,,.0,", 5e12, "5000.0"),
            ("0.00", f64::INFINITY, "inf"),
        ] {
            assert_eq!(shown(code, n), expected, "{code} {n}");
        }
    }

    #[test]
    fn exact_digits_are_laid_out_like_the_renderer() {
        let options = FormatOptions::default();
        for code in [
            "0",
            "0.00",
            "#,##0",
            "#,##0.00",
            "0%",
            "0.0%",
            "#,##0,",
            "#,##0,,\"M\"",
            "000-00-0000",
            "#.##",
            "?.??",
            "# ??",
            "0.0#",
            "0.#0",
            "#",
            ".00",
            "\\$#,##0.00_)",
            "[$€-x-euro2] #,##0.00",
            "##0.0",
            "#,###",
            "0.00\" kg\"",
            "_(* #,##0.00_)",
            "0.0000000000",
            "#,##0.0000",
            "00.00",
            "?,??0.0?",
            "0*-0",
        ] {
            let section = Section::new(&split(code)[0].0).unwrap();
            let Rule::Fixed(places, power, false) = section.rule else {
                panic!("{code}");
            };
            let parts = section.format.sections()[0].parts();
            for n in [
                0.0,
                0.004,
                0.05,
                0.5,
                1.0,
                5.0,
                7.0,
                10.0,
                12.345,
                100.0,
                999.995,
                1000.0,
                1234.5678,
                0.001234,
                99999.9999,
                1234567.891,
                123456789.123,
            ] {
                if n * 10f64.powi(power + places) >= 1e15 {
                    continue;
                }
                let renderer = section.format.format(half_up(n, places + power), &options);
                assert_eq!(
                    fixed(n, parts, places, power, &options),
                    renderer,
                    "{code} {n}"
                );
            }
        }
    }

    #[test]
    fn plain_digits_are_those_of_the_renderer() {
        let plain = [
            "0",
            "#",
            "00000",
            "##00",
            "#,##0",
            "#,###",
            "#,000",
            "0,000",
            "#,#",
            "0.0",
            "0.00",
            "#.00",
            "#,##0.00",
            "#,##0.0000000000",
            "0%",
            "0.00%",
            "#,##0.0%",
            "%0",
            "0%%",
            "$#,##0.00",
            "#,##0.00 €",
            "[Red]0.00",
            "[$€-407] #,##0.00",
            "\"CHF \"#,##0.00",
            "0\\-",
            "#,##0_)",
            "_(* #,##0.00_)",
            "_-* #,##0\\ _€_-",
            "\\(#,##0.00\\)",
            "(0.0%)",
            "0.000\"é\"",
        ];
        let other = [
            "0.0#",
            "#,##0.##",
            "0.",
            "?0",
            "0#",
            "0,",
            "0.0,",
            "#,##0,,\"M\"",
            "00-00",
            ".00",
            "0 0",
            "0.00 0",
            "0.?",
            "0,.0",
            ",0",
            "[<5]0.0",
            "0.00000000000",
        ];
        // The renderer takes its time without optimization.
        let rounds = if cfg!(debug_assertions) { 200 } else { 50_000 };
        let options = FormatOptions::default();
        let mut random = 1_u64;
        let mut next = || {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random
        };
        let codes = plain.map(|code| (code, true)).into_iter();
        for (code, is_plain) in codes.chain(other.map(|code| (code, false))) {
            let code = split(code).remove(0).0;
            let section = Section::new(&code).unwrap();
            assert_eq!(section.plain.is_some(), is_plain, "{code}");
            let Rule::Fixed(places, power, _) = section.rule else {
                panic!("{code}");
            };
            let Some(plain) = &section.plain else {
                continue;
            };
            let same = |n: f64| {
                if !n.is_finite() || n * 10f64.powi(places + power) >= 1e15 {
                    return;
                }
                for n in [n, half_up(n, places + power)] {
                    let expected = section.format.format(n, &options);
                    assert_eq!(plain.write(n, &options), Some(expected), "{code} {n:?}");
                }
            };
            for n in [
                0.0,
                0.05,
                0.5,
                0.95,
                0.995,
                0.999_999_999_99,
                1.0,
                9.5,
                99.995,
                999.5,
            ] {
                same(n);
                same(n * 1e6);
            }
            for n in [
                1e9,
                1e12,
                1e14,
                1e15 - 1.0,
                f64::MIN_POSITIVE,
                f64::from_bits(1),
            ] {
                same(n);
            }
            for _ in 0..rounds {
                let n = next();
                // Whole numbers, amounts, ties, and any others of each size.
                let unit = 10f64.powi((n % 13) as i32);
                let digits = (next() >> (11 + n % 50)) as f64;
                same(digits);
                same(digits / unit);
                same((digits + 0.5) / unit);
                same(f64::from_bits(next() >> 1));
                same((next() >> 11) as f64 / TWO_53 * unit);
            }
        }
        // Whoever asks for a fill gets it from the renderer.
        let filled = FormatOptions {
            fill_count: 2,
            ..Default::default()
        };
        let section = Section::new("*-0").unwrap();
        assert_eq!(section.plain.unwrap().write(5.0, &filled), None);
    }

    #[test]
    fn usual_dates_are_those_of_the_renderer() {
        let usual = [
            "mm-dd-yy",
            "d-mmm-yy",
            "d-mmm",
            "mmm-yy",
            "h:mm AM/PM",
            "h:mm:ss am/pm",
            "h:mm",
            "h:mm:ss",
            "m/d/yy h:mm",
            "mm:ss",
            "yyyy\\-mm\\-dd",
            "yyyy-mm-dd hh:mm:ss",
            "dd.mm.yyyy",
            "[$-409]dddd, mmmm d, yyyy",
            "[$-F800]dddd\\,\\ mmmm\\ dd\\,\\ yyyy",
            "ddd d/m",
            "yyyy\"年\"m\"月\"d\"日\"",
            "_(* d/m/yy_)",
            "[Red]hh\"h\"",
            "mmmm",
            "s",
            "hh AM/PM s",
        ];
        let other = [
            "[h]:mm:ss",
            "h:mm A/P",
            "mmmmm-yy",
            "yyy",
            "bbbb",
            "[mm]:ss",
            "B2yyyy",
            "d 0",
        ];
        let rounds = if cfg!(debug_assertions) { 300 } else { 100_000 };
        let systems = [DateSystem::Date1900, DateSystem::Date1904].map(|date_system| {
            let options = FormatOptions::default();
            FormatOptions {
                date_system,
                ..options
            }
        });
        let mut random = 5_u64;
        let mut next = |below: u64| {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (random >> 20) % below
        };
        let codes = usual.map(|code| (code, true)).into_iter();
        for (code, is_usual) in codes.chain(other.map(|code| (code, false))) {
            let format = read(code).unwrap();
            let parts = format.sections()[0].parts();
            assert!(format.sections()[0].has_date_parts(), "{code}");
            let edges = [
                0.0, 0.5, 0.999_994, 0.999_995, 1.0, 31.0, 32.0, 59.0, 60.0, 60.75, 61.0,
            ];
            let ends = [
                366.0,
                367.0,
                1462.0,
                LAST_DAY - 0.25,
                LAST_DAY,
                2.0 - 1e-11,
                3.0 - 1e-9,
            ];
            let days = (0..rounds).map(|i| {
                let seconds = next(86_400) as f64 / 86_400.0;
                let day = next([400, 60_000, 2_958_465][i % 3]) as f64;
                // Whole days, whole seconds, and any moment between them.
                [
                    day,
                    day + seconds,
                    day + seconds + next(1000) as f64 / 86_400_000.0,
                ][i / 3 % 3]
            });
            for serial in edges.into_iter().chain(ends).chain(days) {
                for options in &systems {
                    let text = fields(parts, serial, options);
                    let expected = is_usual.then(|| format.format(serial, options));
                    assert_eq!(text, expected, "{code} {serial:?}");
                }
            }
            for serial in [-1.0, LAST_DAY + 0.5, f64::NAN, f64::INFINITY] {
                assert_eq!(fields(parts, serial, &systems[0]), None);
            }
        }
    }

    #[test]
    fn a_sign_the_section_writes_is_not_repeated() {
        for (code, n, expected) in [
            // The negative section marks the sign with text of its own.
            ("#,##0.00 \"Dr\";#,##0.00 \"Cr\"", -100.0, "100.00 Cr"),
            ("\"▲\"0.0%;\"▼\"0.0%", -0.05, "▼5.0%"),
            ("0\" units\";\"minus \"0", -5.0, "minus 5"),
            ("0.0;\"−\"0.0", -5.0, "−5.0"),
            ("[<0]\"neg \"0;\"pos \"0", -7.0, "neg 7"),
            ("0.00;(0.00)", -2.5, "(2.50)"),
            ("\"+\"0;0", -5.0, "5"),
            // Nothing but colour tells the sections apart, and colour does not reach the text.
            ("0.00;[Red]0.00", -2.5, "-2.50"),
            ("[Red][<0]0.00;[Blue]0.00", -2.5, "-2.50"),
            ("#,##0_);[Red]#,##0_)", -5.0, "-5"),
            ("0;0", -5.0, "-5"),
            ("0.00;0.0", -5.0, "-5.0"),
            ("\"Total: \"0", -5.0, "-Total: 5"),
            ("[<100]\"n=\"0", -5.0, "-n=5"),
        ] {
            assert_eq!(shown(code, n), expected, "{code} {n}");
        }
    }

    #[test]
    fn dates_are_unambiguous_or_as_declared() {
        let date = |code, id, n| {
            text(
                &DataRef::Float(n),
                Some(&Style::new(code, Some(id))),
                &FormatOptions::default(),
            )
        };
        assert_eq!(date("mm-dd-yy", 14, 16628.0), "1945-07-10");
        assert_eq!(date("m/d/yy h:mm", 22, 45000.4375), "2023-03-15 10:30");
        assert_eq!(date("General", 27, 45000.0), "2023-03-15");
        assert_eq!(date("General", 32, 0.4375), "10:30:00");
        // A layout the workbook spells out is kept.
        assert_eq!(date("mm\\-dd\\-yy", 170, 45000.0), "03-15-23");
        assert_eq!(date("[$-409]mm/dd/yyyy;@", 171, 45000.0), "03/15/2023");
        assert_eq!(date("[h]:mm:ss", 46, 1.5), "36:00:00");
        assert_eq!(date("[$-411]ge.m.d", 172, 45000.0), "2023-03-15");
        // Rounding the clock up carries into the day, and impossible dates stay numbers.
        assert_eq!(
            date("yyyy-mm-dd hh:mm", 173, 45000.999999),
            "2023-03-16 00:00"
        );
        assert_eq!(date("yyyy-mm-dd", 174, -5.0), "-5");
        assert_eq!(date("yyyy-mm-dd", 174, 99999999.0), "99999999");
    }

    #[test]
    fn letters_that_are_no_codes_do_not_reach_the_text() {
        for (code, n, expected) in [
            ("0 Std", 5.0, "5"),
            ("0 h", 5.0, "5"),
            ("#,##0 USD", 1234.5, "1234.5"),
            ("#,##0.00 USD;[Red]-#,##0.00 USD", -7.25, "-7.25"),
            ("Standard", 1234.5, "1234.5"),
            ("0\" h\"", 5.0, "5 h"),
            ("[h]", 1.5, "36"),
        ] {
            assert_eq!(shown(code, n), expected, "{code} {n}");
        }
        let date = |code| shown(code, 45_306.604_166_666_664);
        for (code, expected) in [
            ("yyyy/m/d(aaa)", "2024/1/15(Mon)"),
            ("yyyy/m/d\\ \\(aaa\\)", "2024/1/15 (Mon)"),
            ("m/d aaaa", "1/15 Monday"),
            ("[$-404]aaaa;@", "Monday"),
            ("[$-411]m\"月\"d\"日\"(AAA)", "1月15日(Mon)"),
            ("h:mm AM/PM", "2:30 PM"),
            ("yyyy\" aaa \"aaa", "2024 aaa Mon"),
            // The year in the letters of other languages
            ("DD/MM/AAAA", "2024-01-15 14:30:00"),
            ("dd\\-mm\\-aa", "2024-01-15 14:30:00"),
            ("aaaa.mm.dd hh:mm", "2024-01-15 14:30:00"),
            ("mmm-aa", "2024-01-15 14:30:00"),
            ("TT.MM.JJJJ", "2024-01-15 14:30:00"),
            ("dd.mm.rrrr", "2024-01-15 14:30:00"),
            ("yyyy-mm-ddThh:mm:ssZ", "2024-01-15T14:30:00Z"),
            ("m/d/yy h:mm a/p", "1/15/24 2:30 P"),
            ("d\\ \\o\\f mmmm", "15 of January"),
            ("dd-MM-yyyy h:mm a", "2024-01-15 14:30:00"),
            ("dd \"de\" mmmm \"de\" aaaa", "2024-01-15 14:30:00"),
            ("hh:mm:ss,000", "2024-01-15 14:30:00"),
            ("AM/PM", "PM"),
            ("[$-411]ggge", "2024-01-15 14:30:00"),
            ("上午/下午 h\"時\"", "2024-01-15 14:30:00"),
        ] {
            assert_eq!(date(code), expected, "{code}");
        }
    }

    #[test]
    fn fractions_of_a_second_carry_into_all_fields() {
        let at = |clock: [f64; 3]| (clock[0] * 3600.0 + clock[1] * 60.0 + clock[2]) / 86_400.0;
        for (code, n, expected) in [
            ("[ss].00", at([0.0, 0.0, 8.64]), "08.64"),
            ("[s].0", at([12.0, 15.0, 40.9]), "44140.9"),
            ("[mm]:ss.0", at([2.0, 15.0, 59.7]), "135:59.7"),
            ("[m]:ss.00", at([0.0, 0.0, 59.7]), "0:59.70"),
            ("[h]:mm:ss.0", at([35.0, 59.0, 59.7]), "35:59:59.7"),
            // The tenth of a second that this rounds to belongs to the next hour.
            ("[h]:mm:ss.0", at([59.0, 59.0, 59.996]), "60:00:00.0"),
            ("hh:mm:ss.0", at([59.0, 59.0, 59.996]), "12:00:00.0"),
            ("[h]:mm:ss.000", at([59.0, 59.0, 59.996]), "59:59:59.996"),
            ("mm:ss.0", at([0.0, 59.0, 59.996]), "00:00.0"),
            ("mm:ss.0", at([0.0, 0.0, 8.64]), "00:08.6"),
            ("mm:ss.0", 0.02350983796296296, "33:51.3"),
            ("h:mm:ss.0 AM/PM", at([13.0, 5.0, 7.25]), "1:05:07.3 PM"),
            (
                "yyyy-mm-dd hh:mm:ss.000",
                45_306.604_166_666_664,
                "2024-01-15 14:30:00.000",
            ),
            (
                "yyyy-mm-dd hh:mm:ss.0",
                45_306.999_999_9,
                "2024-01-16 00:00:00.0",
            ),
            (
                "yyyy-mm-dd hh:mm:ss.000",
                2_958_465.5,
                "9999-12-31 12:00:00.000",
            ),
        ] {
            assert_eq!(shown(code, n), expected, "{code} {n}");
        }
    }

    #[test]
    fn a_value_stands_behind_a_text_that_writes_it_another_way() {
        let behind = |code: &str, id, n| {
            let (cell, style) = (DataRef::Float(n), Style::new(code, id));
            let options = FormatOptions::default();
            let text = text(&cell, Some(&style), &options);
            stored(&cell, Some(&style), &options, &text)
        };
        for (code, n, value) in [
            ("0.0%", 0.12345, "0.12345"),
            ("#,##0.00", 1234.5678, "1234.5678"),
            ("#,##0", 1234.0, "1234"),
            ("\"$\"#,##0.00", 1234.5, "1234.5"),
            ("#,##0,\"k\"", 1_234_567.0, "1234567"),
            ("#,##0.00_);(#,##0.00)", -1234.5, "-1234.5"),
            ("#,##0.00 \"Dr\";#,##0.00 \"Cr\"", -100.0, "-100"),
            ("0.00", 1.0 / 3.0, "0.333333333333333"),
            ("# ?/?", 1.25, "1.25"),
            // The dash of an accounting format
            ("_(* #,##0_);_(* (#,##0);_(* \"-\"_);_(@_)", 0.0, "0"),
            ("d mmm", 45_322.0, "2024-01-31"),
            ("mmmm", 45_322.0, "2024-01-31"),
            ("h:mm AM/PM", 45_322.25, "2024-01-31 06:00:00"),
            ("h:mm", 0.4375, "10:30:00"),
            ("[h]:mm", 1.5, "36:00:00"),
        ] {
            assert_eq!(behind(code, None, n).as_deref(), Some(value), "{code} {n}");
        }
        for (code, id, n) in [
            // The text is the number or the date itself.
            ("General", None, 5.5),
            ("0.00", None, 2.5),
            ("00000", None, 501.0),
            ("0.00E+00", None, 120_000.0),
            ("yyyy-mm-dd", None, 45_322.0),
            ("yyyy-mm-dd", None, -5.0),
            ("mm-dd-yy", Some(14), 45_322.0),
            ("General", Some(27), 45_322.5),
            // The format hides the number or puts words in its place.
            (";;;", None, 42.0),
            ("0;-0;;@", None, 0.0),
            ("\"***\"", None, 42.0),
            ("\"Yes\";\"No\";\"None\"", None, -1.0),
            ("\"Yes\";\"No\";\"None\"", None, 0.0),
        ] {
            assert_eq!(behind(code, id, n), None, "{code} {n}");
        }
    }

    #[test]
    fn the_last_day_shows_its_hours() {
        let shown = |code, n, date_system| {
            let options = FormatOptions {
                date_system,
                ..Default::default()
            };
            text(
                &DataRef::Float(n),
                Some(&Style::new(code, Some(170))),
                &options,
            )
        };
        for (code, n, expected) in [
            (
                "yyyy-mm-dd hh:mm:ss",
                2_958_465.999_988_426,
                "9999-12-31 23:59:59",
            ),
            ("yyyy-mm-dd hh:mm:ss", 2_958_465.5, "9999-12-31 12:00:00"),
            ("yyyy-mm-dd", 2_958_465.999_988_426, "9999-12-31"),
            ("d/m/yyyy h:mm", 2_958_465.25, "31/12/9999 6:00"),
            ("hh:mm:ss", 2_958_465.75, "18:00:00"),
            ("dddd h AM/PM", 2_958_465.75, "Friday 6 PM"),
            ("General", 2_958_465.5, "2958465.5"),
            // The renderer refuses the elapsed hours, and the stored number shows instead.
            ("[h]:mm", 2_958_465.5, "2958465.5"),
            // Rounded to the next day, the clock leaves Excel's calendar.
            ("yyyy-mm-dd hh:mm", 2_958_465.999_999_9, "2958465.9999999"),
        ] {
            assert_eq!(shown(code, n, DateSystem::Date1900), expected, "{code} {n}");
        }
        let day = 2_958_465.5 - 1462.0;
        assert_eq!(
            shown("yyyy-mm-dd hh:mm", day, DateSystem::Date1904),
            "9999-12-31 12:00"
        );
        let iso = |n| {
            text(
                &DataRef::Float(n),
                Some(&Style::new("General", Some(27))),
                &FormatOptions::default(),
            )
        };
        assert_eq!(iso(2_958_465.5), "9999-12-31 12:00:00");
        assert_eq!(iso(2_958_465.999_999_9), "2958465.9999999");
    }

    #[test]
    fn labels_keep_their_text_unless_the_format_changes_it() {
        let label = |code| {
            text(
                &DataRef::SharedString(" Total "),
                Some(&Style::new(code, None)),
                &FormatOptions::default(),
            )
        };
        for code in [
            "General",
            "0.00",
            "@",
            "0;-0;0",
            "_(* #,##0_);_(* (#,##0);_(* \"-\"_);_(@_)",
            "m/d/yyyy;@",
            "0;-0;0;General",
            "0;-0;0;[Red]General",
        ] {
            assert_eq!(label(code), " Total ", "{code}");
        }
        assert_eq!(label(";;;"), "");
        assert_eq!(label("General;-General;0;"), "");
        assert_eq!(label("0;-0;0;\"n/a\""), "n/a");
        assert_eq!(label("\"No. \"@"), "No.  Total");
        assert_eq!(label("0;-0;0;\"No. \"General"), "No.  Total");
    }

    #[test]
    fn minutes_and_months_follow_the_nearest_codes() {
        let moment = 45306.604167;
        for (code, n, text) in [
            // Any text can stand between a minute and its second, and the month is one again
            // behind another code.
            (r#"m"m "ss"s""#, 0.0056319775, "8m 07s"),
            (r"mm\.ss", moment, "30.00"),
            (r"hh\.mm\.ss\ dd\.mm\.yyyy", moment, "14.30.00 15.01.2024"),
            (r"hh:mm\ AM/PM\ yyyy/mm/dd", moment, "02:30 PM 2024/01/15"),
            (
                r"hh:mm\ AM/PM\ mmm\-dd\-yyyy",
                moment,
                "02:30 PM Jan-15-2024",
            ),
            (r"h\ mmm", moment, "14 Jan"),
            (r"[h]:mm\ mm", 1.5, "36:00 01"),
            // As before.
            ("h:mm", moment, "14:30"),
            ("[h]:mm", 1.5, "36:00"),
            ("hh AM/PM mm", moment, "02 PM 30"),
            ("mm:ss.0", 0.0056319775, "08:06.6"),
            ("mmss", moment, "3000"),
            ("mm/dd/yyyy hh:mm", moment, "01/15/2024 14:30"),
            ("d. mmmm yyyy h:mm", moment, "15. January 2024 14:30"),
            (r#"h"时"mm"分""#, moment, "14时30分"),
            (r#"yyyy"年"m"月"d"日""#, moment, "2024年1月15日"),
        ] {
            assert_eq!(shown(code, n), text, "{code}");
        }
    }

    #[test]
    fn a_format_has_signs_of_all_planes() {
        let code = r"\_xd83d_\_xdd12_#,##0";
        assert_eq!(decoded(code), r"\🔒#,##0");
        assert_eq!(shown(&decoded(code), 1651.5), "🔒1,652");
        for (code, text) in [
            ("_xD83D__xDD12_0", "🔒0"),
            ("0_x005F_0", "0_0"),
            // A half alone is no sign, and these are no codes.
            (r"\_xD83D_0", "\\\u{fffd}0"),
            ("_x0_", "_x0_"),
            ("_x00g0_0", "_x00g0_0"),
            ("0_x+0ff_", "0_x+0ff_"),
            ("0_x", "0_x"),
            ("_x12€_", "_x12€_"),
        ] {
            assert_eq!(decoded(code), text, "{code}");
        }
    }

    #[test]
    fn a_section_without_a_condition_keeps_its_numbers_beside_one_with_it() {
        let small = r"[>=5]##,###,##0;;\<\5";
        for (code, n, text) in [
            (small, 1234.0, "1,234"),
            (small, 5.0, "5"),
            // An office hides the numbers that are too small.
            (small, 1.0, "<5"),
            (small, 0.0, "<5"),
            (small, -1.0, ""),
            ("[>=100]0.00;0.000;0.0000", 100.0, "100.00"),
            ("[>=100]0.00;0.000;0.0000", 10.0, "10.0000"),
            ("[>=100]0.00;0.000;0.0000", -10.0, "-10.000"),
            ("[>=100]0.00;0.0", -10.0, "-10.0"),
            ("0.0;[=-1]\"minus\";0", -1.0, "minus"),
            ("0.0;[=-1]\"minus\";0", -2.0, "-2"),
            ("0.0;[=-1]\"minus\"", 0.0, "0.0"),
            // No section shows these. The number itself stays.
            ("[>=100]0.00", 10.0, "10"),
            ("[=1]\"Yes\";[=0]\"No\"", 5.0, "5"),
        ] {
            assert_eq!(shown(code, n), text, "{code}");
        }
        let masked = |n| masks(&DataRef::Float(n), Some(&Style::new(small, None)));
        assert!(masked(1.0) && masked(-1.0) && !masked(5.0));
    }

    #[test]
    fn a_negative_number_shows_its_minus_beside_sections_for_thousands() {
        for (code, n, text) in [
            // These conditions hold for no negative number, and the last section is for all others.
            (
                "[>=1000000]0.0,,\"M\";[>=1000]0.0,\"K\";0",
                -5000.0,
                "-5000",
            ),
            (
                "[>=1000000]0.0,,\"M\";[>=1000]0.0,\"K\";0",
                -2e6,
                "-2000000",
            ),
            ("[<1000]0;[<1000000]0.0,\"K\";0.0,,\"M\"", -5000.0, "-5000"),
            ("[>=1000]0.0,\"K\";0", -5000.0, "-5000"),
            ("[<1000]0\" €\";0.0,\" K€\"", -5000.0, "-5000 €"),
            ("[<100]0.0;(0.00)", -100.0, "-100.0"),
            // The section is for negative numbers only and has a mark of its own.
            ("[>=1000]0,\"K\";[<=-1000]-0,\"K\";0", -5000.0, "-5K"),
            ("[>0]0\" up\";[<0]0\" down\";0", -5.0, "5 down"),
            ("[<-5]\"low \"0;0", -10.0, "low 10"),
            ("\"Dr \"0;\"Cr \"0", -5.0, "Cr 5"),
            ("0\" up\";0\" down\";0", -5.0, "5 down"),
        ] {
            assert_eq!(shown(code, n), text, "{code}");
        }
    }

    #[test]
    fn a_format_says_which_values_it_hides() {
        // Positive and negative numbers, zero and text
        for (code, hidden) in [
            ("General", ""),
            ("0.00", ""),
            ("yyyy-mm-dd", ""),
            ("@", ""),
            (";;;", "pnzt"),
            (";;", "pnz"),
            ("0;-0;;@", "z"),
            ("0;;", "nz"),
            ("#,##0;(#,##0);\"-\";@", ""),
            ("\"***\";\"***\";0;@", "pn"),
            ("0;-0;0;\"text\"", "t"),
            ("[=1]\"Yes\";[=0]\"No\";0", ""),
            ("[>100]\"\";0", "pnz"),
            ("[>=5]0;;\\<\\5", "pn"),
            ("[=1]\"Yes\";\"No\"", "pn"),
            ("General;-General;;@", "z"),
            ("General;-General;General;", "t"),
            ("General;-General;General;General", ""),
        ] {
            let kinds = "pnzt".chars().zip(Style::new(code, None).hides());
            let told: String = kinds.filter(|kind| kind.1).map(|kind| kind.0).collect();
            assert_eq!(told, hidden, "{code}");
        }
    }

    #[test]
    fn malformed_codes_never_hide_a_value() {
        for code in [
            "[",
            "\\",
            "0;0;0;0;0;0",
            "[$",
            "[$-",
            "_",
            "*",
            "0;[",
            "[>]0",
            // The library panics on these two.
            "é-409]General",
            "\u{fff0}-1010409]General",
        ] {
            assert_eq!(shown(code, 5.0), "5", "{code}");
        }
    }

    #[test]
    fn other_words_keep_a_value_to_themselves() {
        let masked = |code: &str, cell: DataRef<'_>| masks(&cell, Some(&Style::new(code, None)));
        for (code, n) in [
            ("\"***\"", 4711.0),
            ("\"***\"", -4711.0),
            ("\"Yes\";\"Yes\";\"No\"", 3.0),
            ("[>5]\"much\";[=2]\"two\";\"little\"", 9.0),
        ] {
            assert!(masked(code, DataRef::Float(n)), "{code} {n}");
        }
        for (code, n) in [
            ("#,##0;-#,##0;\"-\"", 0.0),
            ("\"Yes\";\"Yes\";\"No\"", 0.0),
            ("[>5]\"much\";[=2]\"two\";\"little\"", 2.0),
            ("0 \"kg\"", 4711.0),
            ("General", 4711.0),
            ("yyyy", 4711.0),
        ] {
            assert!(!masked(code, DataRef::Float(n)), "{code} {n}");
        }
        assert!(masked("0;0;0;\"text\"", DataRef::SharedString("secret")));
        assert!(masked("0;0;0;\"text\"", DataRef::Bool(true)));
        assert!(!masked("0;0;0;\"Dear \"@", DataRef::SharedString("reader")));
        assert!(!masked(
            "0;0;0;General",
            DataRef::SharedString("shown as it is")
        ));
        assert!(!masked("\"***\"", DataRef::SharedString("shown as it is")));
        assert!(!masks(&DataRef::Float(1.0), None));
    }

    #[test]
    fn booleans_follow_the_format_of_texts() {
        let shown = |code: &str| {
            let style = Style::new(code, None);
            text(
                &DataRef::Bool(true),
                Some(&style),
                &FormatOptions::default(),
            )
        };
        assert_eq!(shown("0.00"), "TRUE");
        assert_eq!(shown(";;;"), "");
        assert_eq!(shown("0;0;0;\"is \"@"), "is TRUE");
    }
}
