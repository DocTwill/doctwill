//! What the text of a cell of a web page stands for when the page does not say it: a number, a
//! truth value, an error or a date, as Excel takes it.
//!
//! A page writes numbers as its readers do, `1,234.5` or `1.234,5`, and does not say which. Its
//! other numbers tell it: one with both signs, or with two groups of three digits. So do smaller
//! numbers in the same column. A text that can mean two numbers stays text.
use crate::{typed, xls_book::sheets::Kind};

/// Most digits of a number. More of them are a code, such as that of an account.
const MAX_DIGITS: usize = 18;

/// Digits with one sign between groups of three and another one before decimals.
struct Digits<'t> {
    minus: &'static str,
    whole: &'t str,
    groups: usize,
    decimals: &'t str,
}

fn plain(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

impl<'t> Digits<'t> {
    fn read(text: &'t str, group: char, point: char) -> Option<Self> {
        let (minus, unsigned) = match text.strip_prefix('-') {
            Some(unsigned) => ("-", unsigned),
            None => ("", text),
        };
        let (whole, decimals) = match unsigned.split_once(point) {
            Some((whole, decimals)) if plain(decimals) => (whole, decimals),
            Some(_) => return None,
            None => (unsigned, ""),
        };
        let mut parts = whole.split(group);
        let first = parts.next().filter(|first| plain(first))?;
        let groups = parts.clone().count();
        let valid = match groups {
            0 => first == "0" || !first.starts_with('0'),
            _ => {
                let full = |part: &str| part.len() == 3 && plain(part);
                first.len() <= 3 && !first.starts_with('0') && parts.all(full)
            }
        };
        // Such as `10.120.130.140`, the address of a machine
        let small = |part: &str| part.parse::<u16>().is_ok_and(|part| part < 256);
        let address = group == '.' && groups == 3 && whole.split('.').all(small);
        let short = whole.len() - groups + decimals.len() <= MAX_DIGITS;
        (valid && short && !address).then_some(Self {
            minus,
            whole,
            groups,
            decimals,
        })
    }
}

/// How the numbers of a page are written.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Signs {
    /// Nothing tells it. As in a file of plain text, a point stands before decimals.
    #[default]
    Plain,
    /// `1,234.5`
    Point,
    /// `1.234,5`
    Comma,
    /// Numbers of both kinds stand on the page.
    Both,
}

/// What the numbers of a page show of it, for a point before decimals and for a comma.
#[derive(Default)]
pub(super) struct Seen {
    /// Both signs in one number
    whole: [bool; 2],
    /// Two groups or more
    groups: [bool; 2],
    /// Decimals that are no group of three digits, which no zero stands before
    decimals: [bool; 2],
}

impl Seen {
    pub fn look(&mut self, text: &str) {
        let text = text.trim();
        if text.len() > 2 * MAX_DIGITS || !text.ends_with(|sign: char| sign.is_ascii_digit()) {
            return;
        }
        for (at, (group, point)) in [(',', '.'), ('.', ',')].into_iter().enumerate() {
            if let Some(number) = Digits::read(text, group, point) {
                let decimals = number.decimals.len();
                self.whole[at] |= number.groups > 0 && decimals > 0;
                self.groups[at] |= number.groups > 1;
                self.decimals[at] |=
                    !matches!(decimals, 0 | 3) || decimals > 0 && number.whole == "0";
            }
        }
    }

    pub fn signs(&self) -> Signs {
        let either = |at: usize| self.groups[at] || self.decimals[at];
        match self.whole {
            [true, true] => Signs::Both,
            [true, false] => Signs::Point,
            [false, true] => Signs::Comma,
            _ if either(0) && either(1) => Signs::Both,
            _ if either(0) => Signs::Point,
            // `1,5` alone can be a list.
            _ if self.groups[1] => Signs::Comma,
            _ => Signs::Plain,
        }
    }
}

/// A number as a program writes it, also with commas between its groups of three digits.
pub(super) fn number(text: &str) -> Option<String> {
    let text = text.trim();
    if let Some(number) = Digits::read(text, ',', '.').filter(|number| number.groups > 0) {
        return Some(value(&number, ','));
    }
    let known = |b: u8| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E');
    let valid = text.bytes().all(known) && text.parse::<f64>().is_ok_and(f64::is_finite);
    valid.then(|| text.to_owned())
}

fn value(number: &Digits<'_>, group: char) -> String {
    let whole = number.whole.replace(group, "");
    let point = if number.decimals.is_empty() { "" } else { "." };
    format!("{}{whole}{point}{}", number.minus, number.decimals)
}

/// A text as a number of the page, the sign between its groups, and whether it can mean another
/// number too.
fn read(text: &str, signs: Signs) -> Option<(Digits<'_>, char, bool)> {
    let (group, point) = match signs {
        Signs::Comma => ('.', ','),
        _ => (',', '.'),
    };
    let number = Digits::read(text, group, point)?;
    let unsure = match signs {
        Signs::Plain => number.groups > 0,
        Signs::Both => number.groups > 0 || number.decimals.len() == 3,
        Signs::Point | Signs::Comma => false,
    };
    Some((number, group, unsure))
}

/// What the texts of a column show of its numbers.
#[derive(Clone, Copy, Default)]
pub(super) struct Column {
    /// A code of digits, which begins with a zero or has too many of them
    code: bool,
    /// A number that can mean two
    unsure: bool,
    /// One like `1,234`, which is among them
    grouped: bool,
    /// A whole number below 1,000
    small: bool,
    /// A larger one without a sign, or decimals
    other: bool,
}

impl Column {
    pub fn look(&mut self, text: &str, signs: Signs) {
        self.code |=
            plain(text) && (text.len() > MAX_DIGITS || text.len() > 1 && text.starts_with('0'));
        let Some((number, _, unsure)) = read(text, signs) else {
            // Such as `1,5` or `0,250`
            self.other |= Digits::read(text, '.', ',').is_some();
            return;
        };
        self.unsure |= unsure;
        if number.groups > 0 {
            self.grouped = true;
        } else if !number.decimals.is_empty() {
            self.other = true;
        } else if let Ok(number) = number.whole.parse::<u64>() {
            self.small |= (1..1000).contains(&number);
            // A year heads many columns.
            self.other |= number >= 1000 && !(1900..=2100).contains(&number);
        }
    }

    /// How the numbers of the column are written, None if it holds only text. With `95` beside it,
    /// `1,234` is no number with three decimals: these would be `95,000`.
    pub fn signs(self, page: Signs) -> Option<Signs> {
        if self.code {
            None
        } else if !self.unsure {
            Some(page)
        } else {
            (self.grouped && self.small && !self.other).then_some(Signs::Point)
        }
    }
}

/// A date of ISO 8601, for which `/` can stand too, with all its digits
fn date(text: &str) -> String {
    let (day, time) = text.split_once([' ', 'T']).unwrap_or((text, ""));
    let mut date = String::new();
    for (part, sign) in day.split(['-', '/']).zip(["", "-", "-"]) {
        date += &format!("{sign}{part:0>2}");
    }
    let (time, fraction) = time.split_once('.').unwrap_or((time, ""));
    if !time.is_empty() {
        let parts = time.split(':').chain(["00"]);
        for (part, sign) in parts.zip(["T", ":", ":"]) {
            date += &format!("{sign}{part:0>2}");
        }
    }
    if !fraction.is_empty() {
        date += &format!(".{fraction:0<6}");
    }
    date
}

/// What a text stands for: the kind of its value, the value, and the format that shows it as the
/// text does. None for a text that is only text.
pub(super) fn meant(text: &str, signs: Signs) -> Option<(Kind, String, String)> {
    if let Some((number, group, unsure)) = read(text, signs) {
        if unsure {
            return None;
        }
        let decimals = number.decimals.len();
        let mut format = match (number.groups, decimals) {
            (0, 0) => "",
            (0, _) => "0",
            _ => "#,##0",
        }
        .to_owned();
        if decimals > 0 {
            format.push('.');
            format.extend(std::iter::repeat_n('0', decimals));
        }
        return Some((Kind::Number, value(&number, group), format));
    }
    let (kind, value) = match typed::field_kind(text) {
        typed::BOOLEAN if text.eq_ignore_ascii_case("true") => (Kind::Bool, "1".to_owned()),
        typed::BOOLEAN => (Kind::Bool, "0".to_owned()),
        typed::ERROR => (Kind::Error, text.to_owned()),
        typed::DATE | typed::DATETIME => (Kind::Date, date(text)),
        _ => return None,
    };
    Some((kind, value, String::new()))
}

#[cfg(test)]
mod tests {
    use super::{Column, Kind, Seen, Signs, date, meant, number};

    fn signs(texts: &[&str]) -> Signs {
        let mut seen = Seen::default();
        texts.iter().for_each(|text| seen.look(text));
        seen.signs()
    }

    #[test]
    fn the_numbers_of_a_page_tell_how_it_writes_them() {
        assert_eq!(signs(&["1,234.5"]), Signs::Point);
        assert_eq!(signs(&["-1.234,50", "3.5"]), Signs::Comma);
        assert_eq!(signs(&["1,234,567", " 12 "]), Signs::Point);
        assert_eq!(signs(&["1.234.567", "920.871"]), Signs::Comma);
        assert_eq!(signs(&["9.27", "260,000"]), Signs::Point);
        assert_eq!(signs(&["0.125"]), Signs::Point);
        assert_eq!(signs(&["1,234.5", "1.234,5"]), Signs::Both);
        assert_eq!(signs(&["9.27", "1.234.567"]), Signs::Both);
        // One group, a list, the address of a machine, a date, more than a number
        for text in [
            "1,234",
            "1.234",
            "1,5",
            "10.120.130.140",
            "1.2.2021",
            "1,234 m",
            "",
            "-",
        ] {
            assert_eq!(signs(&[text]), Signs::Plain, "{text}");
        }
    }

    #[test]
    fn a_text_is_the_number_that_the_page_means() {
        let read = |text: &str, signs| {
            let found = meant(text, signs).map(|(kind, value, format)| {
                assert!(kind == Kind::Number);
                (value, format)
            });
            let found = found.as_ref();
            found.map(|(value, format)| format!("{value} {format}"))
        };
        for (text, signs, found) in [
            ("12", Signs::Plain, Some("12 ")),
            ("-0.50", Signs::Plain, Some("-0.50 0.00")),
            ("1,234", Signs::Plain, None),
            ("1.234", Signs::Plain, Some("1.234 0.000")),
            ("1,234", Signs::Point, Some("1234 #,##0")),
            ("-1,234.50", Signs::Point, Some("-1234.50 #,##0.00")),
            ("1.234", Signs::Comma, Some("1234 #,##0")),
            ("0,5", Signs::Comma, Some("0.5 0.0")),
            ("73.80", Signs::Comma, None),
            ("1.234", Signs::Both, None),
            ("1.5", Signs::Both, Some("1.5 0.0")),
            ("12,34", Signs::Point, None),
            ("007", Signs::Point, None),
            ("0,123", Signs::Point, None),
            ("1e5", Signs::Point, None),
            ("5.", Signs::Point, None),
            ("+5", Signs::Point, None),
            ("1234567890123456789", Signs::Point, None),
            ("10.120.130.140", Signs::Comma, None),
        ] {
            assert_eq!(read(text, signs).as_deref(), found, "{text} {signs:?}");
        }
    }

    #[test]
    fn dates_truth_values_and_errors_are_read() {
        let read = |text| meant(text, Signs::Plain).map(|(kind, value, _)| (kind as u8, value));
        for (text, kind, value) in [
            ("2021-03-04", Kind::Date, "2021-03-04"),
            ("2021/3/4 5:06", Kind::Date, "2021-03-04T05:06:00"),
            (
                "2021-03-04T15:06:07.5",
                Kind::Date,
                "2021-03-04T15:06:07.500000",
            ),
            ("TRUE", Kind::Bool, "1"),
            ("false", Kind::Bool, "0"),
            ("#N/A", Kind::Error, "#N/A"),
        ] {
            assert_eq!(read(text), Some((kind as u8, value.to_owned())), "{text}");
        }
        for text in ["2021-13-04", "3/4/2021", "yes", "#", "a"] {
            assert_eq!(read(text), None, "{text}");
        }
        assert_eq!(date("2021/3/4"), "2021-03-04");
    }

    #[test]
    fn a_column_shows_how_it_writes_its_numbers() {
        let column = |texts: &[&str], page| {
            let mut column = Column::default();
            texts.iter().for_each(|text| column.look(text, page));
            column.signs(page)
        };
        for texts in [
            // A code
            &["00123", "5"] as &[&str],
            &["1234567890123456789"],
            // Nothing beside it
            &["Sum", "1,234"],
            &["1,234", "0"],
            // Decimals with a comma, and large numbers without one
            &["1,234", "95", "1,5"],
            &["1,234", "95", "0,250"],
            &["1,234", "95", "5678"],
            &["1,234", "95", "1.125"],
        ] {
            assert_eq!(column(texts, Signs::Plain), None, "{texts:?}");
        }
        assert_eq!(
            column(&["2010", "1,234", "95"], Signs::Plain),
            Some(Signs::Point)
        );
        assert_eq!(column(&["1,234", "-95"], Signs::Both), Some(Signs::Point));
        assert_eq!(column(&["1.234", "95"], Signs::Both), None);
        assert_eq!(
            column(&["a", "0", "95", "5678", "1,5"], Signs::Plain),
            Some(Signs::Plain)
        );
        assert_eq!(column(&["1.234", "95"], Signs::Comma), Some(Signs::Comma));
        assert_eq!(column(&["1,234"], Signs::Point), Some(Signs::Point));
    }

    #[test]
    fn numbers_of_programs_are_told_from_other_texts() {
        for (text, plain) in [
            ("12", "12"),
            (" -1.50 ", "-1.50"),
            ("1,234,567.8", "1234567.8"),
            ("1E-3", "1E-3"),
            (".5", ".5"),
            ("0012", "0012"),
        ] {
            assert_eq!(number(text).as_deref(), Some(plain), "{text}");
        }
        for text in [
            "", "a", "1,23", "1234,567", "1.234,5", "1 234", "inf", "nan", "1e999", ",123",
        ] {
            assert_eq!(number(text), None, "{text}");
        }
    }
}
