//! DIF (`.dif`), the form in which old spreadsheet programs gave a table to each other: a head, and then
//! two lines for each cell, `1,0` and `"Bolt"` or `0,42` and `V`.
use crate::xls_book::{
    Book, Caps,
    sheets::{Cell, Kind, Look, MAX_COLUMNS, MAX_ROWS, Sheets},
};
use doctwill_core::Result;
use std::borrow::Cow;

/// Excel names each table like itself.
const EXCEL: &str = "EXCEL";

/// Whether a text begins with such a table.
pub(super) fn begins(text: &str) -> bool {
    let mut lines = Lines::new(text);
    lines.next() == Some("TABLE")
        && lines.next() == Some("0,1")
        && lines.next().is_some_and(|title| title.starts_with('"'))
}

struct Lines<'t> {
    rest: &'t str,
    /// A quote that nothing closes was met, so no text goes on behind the end of its line.
    open: bool,
}

impl<'t> Lines<'t> {
    fn new(text: &'t str) -> Self {
        Self {
            rest: text,
            open: false,
        }
    }

    /// Whether the next line can be the first one of a cell.
    fn cell(&self) -> bool {
        self.rest.is_empty()
            || ["-1,", "0,", "1,0"]
                .iter()
                .any(|kind| self.rest.starts_with(kind))
    }

    /// A text as a line holds it, in quotes or without them. One in quotes can have several lines.
    fn text(&mut self) -> Option<Cow<'t, str>> {
        let start = self.rest;
        let line = self.next()?;
        let Some(inside) = line.strip_prefix('"') else {
            return Some(line.trim_end().into());
        };
        let plain = |text: &'t str| match text.contains("\"\"") {
            true => text.replace("\"\"", "\"").into(),
            false => Cow::Borrowed(text),
        };
        let whole = inside.trim_end();
        let quotes = whole.len() - whole.trim_end_matches('"').len();
        // A quote is doubled in a text, but some programs forget it.
        if quotes % 2 == 1 || quotes > 0 && self.cell() {
            return Some(plain(&whole[..whole.len() - 1]));
        }
        if !self.open {
            // Only the last one of a row of quotes looks back at all of them.
            let ends = |at: usize| {
                let mut before = start[1..at].bytes().rev();
                matches!(start.as_bytes().get(at + 1), None | Some(b'\n' | b'\r'))
                    && before.position(|b| b != b'"').unwrap_or(at - 1) % 2 == 0
            };
            let mut quotes = memchr::memchr_iter(b'"', &start.as_bytes()[1..]).map(|at| at + 1);
            if let Some(end) = quotes.find(|&at| ends(at)) {
                self.rest = &start[end + 1..];
                self.next();
                return Some(plain(&start[1..end]));
            }
            self.open = true;
        }
        Some(plain(inside))
    }
}

impl<'t> Iterator for Lines<'t> {
    type Item = &'t str;

    fn next(&mut self) -> Option<&'t str> {
        if self.rest.is_empty() {
            return None;
        }
        let end = memchr::memchr2(b'\n', b'\r', self.rest.as_bytes());
        let (line, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
        let rest = rest
            .strip_prefix("\r\n")
            .or(rest.strip_prefix(['\n', '\r']));
        self.rest = rest.unwrap_or_default();
        Some(line)
    }
}

/// The number of a cell. In some countries a comma stands in front of its fraction.
fn number(text: &str) -> Option<Cow<'_, str>> {
    let finite = |text: &str| text.parse::<f64>().is_ok_and(f64::is_finite);
    if finite(text) {
        return Some(text.into());
    }
    let text = text.replacen(',', ".", 1);
    finite(&text).then_some(text.into())
}

pub(super) fn read(text: &str, name: &str, caps: Caps) -> Result<Book> {
    let mut lines = Lines::new(text);
    let mut title = Cow::Borrowed(name);
    // The head: a word, two numbers and a text for each item.
    while let Some(word) = lines.next() {
        lines.next();
        let text = lines.text().unwrap_or_default();
        if word.trim_end() == "TABLE" && !text.trim().is_empty() && text != EXCEL {
            title = text;
        }
        if word.trim_end() == "DATA" {
            break;
        }
    }
    let mut book = Sheets::new(caps);
    book.begin(title.into_owned())?;
    // The place of the next cell. The first row begins with a word.
    let (mut next, mut column) = (0, 0);
    let mut outside = 0;
    while let Some(line) = lines.next() {
        let (kind, number_text) = line.split_once(',').unwrap_or((line, ""));
        let (kind, number_text) = (kind.trim(), number_text.trim());
        let (kind, value, formula) = match kind {
            "-1" => {
                match lines.next().map(str::trim) {
                    Some("BOT") => {
                        if next < MAX_ROWS {
                            book.row(next, false)?;
                        }
                        (next, column) = (next + 1, 0);
                    }
                    Some("EOD") => break,
                    _ => {}
                }
                continue;
            }
            "0" => {
                let says = lines.next().unwrap_or_default().trim();
                let formula = number_text.strip_prefix('=');
                match (says, number(number_text)) {
                    ("TRUE", _) => (Kind::Bool, Some(Cow::from("1")), None),
                    ("FALSE", _) => (Kind::Bool, Some("0".into()), None),
                    ("NA", _) => (Kind::Error, Some("#N/A".into()), None),
                    ("ERROR", _) => (Kind::Error, Some("#VALUE!".into()), None),
                    (_, Some(number)) => (Kind::Number, Some(number), None),
                    (_, None) if formula.is_some() => (Kind::Number, None, formula),
                    _ => (Kind::Text, Some(number_text.into()), None),
                }
            }
            "1" => (Kind::Text, lines.text(), None),
            _ => continue,
        };
        if next == 0 {
            // A table that forgets to begin its first row
            book.row(0, false)?;
            next = 1;
        }
        let shows = formula.is_some() || value.as_ref().is_some_and(|text| !text.is_empty());
        if shows && (next > MAX_ROWS || column >= MAX_COLUMNS) {
            outside += 1;
        } else if shows {
            book.cell(Cell {
                column,
                style: 0,
                kind,
                formula,
                value: value.as_deref(),
            })?;
        }
        column += 1;
    }
    let mut book = book.finish(&[Look::default()], false)?;
    book.warnings.extend(super::beyond(outside));
    Ok(book)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_can_have_several_lines() {
        let texts = |text: &'static str| {
            let mut lines = Lines::new(text);
            std::iter::from_fn(move || lines.text()).collect::<Vec<_>>()
        };
        assert_eq!(texts("\"a\"\r\n\"b\"\rc\nd"), ["a", "b", "c", "d"]);
        assert_eq!(texts("\"a\nb\"\nc"), ["a\nb", "c"]);
        assert_eq!(texts("\"a \"\"b\"\"\"\nc"), ["a \"b\"", "c"]);
        assert_eq!(texts("\"5\"\"\n6\"\nc"), ["5\"\n6", "c"]);
        assert_eq!(texts("\"\"\n\"\n"), ["", ""]);
        // Nothing closes this one.
        assert_eq!(texts("\"a\nb\nc\n"), ["a", "b", "c"]);
    }

    #[test]
    fn a_row_of_quotes_takes_no_longer_than_its_length() {
        let start = std::time::Instant::now();
        let text = format!("\"{}x\ny", "\"".repeat(2_000_000));
        let mut lines = Lines::new(&text);
        assert_eq!(lines.text().map(|text| text.len()), Some(1_000_001));
        assert_eq!(lines.text().as_deref(), Some("y"));
        assert!(start.elapsed().as_secs() < 20);
    }

    #[test]
    fn a_comma_can_stand_in_front_of_a_fraction() {
        assert_eq!(number("3.5").as_deref(), Some("3.5"));
        assert_eq!(number("3,5").as_deref(), Some("3.5"));
        assert_eq!(number("-1E-05").as_deref(), Some("-1E-05"));
        for text in ["", "=A1", "1,2,3", "inf", "nan"] {
            assert_eq!(number(text), None, "{text}");
        }
    }
}
