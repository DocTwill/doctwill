//! Formulas whose result is not stored in the file. Excel and LibreOffice calculate a workbook before
//! they save it. Libraries that write one do not, and then no cell with a formula has a value.
use crate::folders;
use doctwill_core::{Builder, Limits};

const PLACEHOLDER: &str = "[no cached result]";
/// A longer formula is cut. A table is no place to read it, and its beginning says what it does.
const FORMULA: usize = 200;

/// The formulas of a workbook that have no result.
pub(crate) struct Uncached {
    count: usize,
    first: Option<String>,
    /// What the formulas may add to the text. It is an eighth of all the room, so that no workbook
    /// is too long because of them.
    room: usize,
}

impl Uncached {
    pub fn new(limits: &Limits) -> Self {
        Self {
            count: 0,
            first: None,
            room: limits.max_output_bytes / 8,
        }
    }

    /// The formula as it stands behind the placeholder, or nothing when there is no room for it.
    pub fn beside(&mut self, formula: &str) -> String {
        let mut text = " =".to_owned();
        // A line break would end the row of the table.
        let plain = |c: char| if c.is_control() { ' ' } else { c };
        let formula = folders::formula(formula.trim_start_matches('='));
        let mut letters = formula.chars();
        text.extend(letters.by_ref().take(FORMULA).map(plain));
        if letters.next().is_some() {
            text.push('…');
        }
        match self.room.checked_sub(text.len()) {
            None => String::new(),
            Some(rest) => {
                self.room = rest;
                text
            }
        }
    }

    /// Counts formulas that a sheet shows. `first` is the address of the first of them.
    pub fn add(&mut self, sheet: &str, first: impl FnOnce() -> String, count: usize) {
        if count > 0 {
            self.count = self.count.saturating_add(count);
            self.first
                .get_or_insert_with(|| format!("{sheet}!{}", first()));
        }
    }

    pub fn report(&self, out: &mut Builder) {
        if let Some(first) = &self.first {
            out.warn(notice(self.count, first));
        }
    }
}

/// What a cell shows in the place of its value.
pub(crate) fn placeholder() -> String {
    PLACEHOLDER.to_owned()
}

/// Says how many formulas have no result, and how to get them.
pub(crate) fn notice(count: usize, first: &str) -> String {
    let formulas = match count {
        1 => "1 formula has".to_owned(),
        _ => format!("{count} formulas have"),
    };
    format!(
        "{formulas} no stored result, the first in {first}. To get the results, open the file in Excel or LibreOffice, save it and read that copy."
    )
}

/// A formula of an OpenDocument file as its program shows it: `of:=SUM([.B4:.E4])` is
/// `SUM(B4:E4)`.
pub(crate) fn spoken(formula: &str) -> String {
    let body = match formula.split_once('=') {
        Some((before, body)) if before.is_empty() || before.ends_with(':') => body,
        _ => formula,
    };
    let mut text = String::with_capacity(body.len());
    // Inside brackets stands a reference, and a point before a cell of the same sheet.
    let (mut quoted, mut reference, mut start) = (false, false, false);
    for c in body.chars() {
        match c {
            '"' if !reference => quoted = !quoted,
            '[' if !quoted && !reference => {
                (reference, start) = (true, true);
                continue;
            }
            ']' if reference => {
                reference = false;
                continue;
            }
            '.' if reference && start => {
                start = false;
                continue;
            }
            _ => {}
        }
        start = c == ':';
        text.push(c);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_stands_in_one_line_and_has_its_bounds() {
        let limits = Limits {
            max_output_bytes: 8 * 420,
            ..Limits::default()
        };
        let mut uncached = Uncached::new(&limits);
        assert_eq!(uncached.beside("=IF(A1,\n  1)"), " =IF(A1,   1)");
        let long = uncached.beside(&"é".repeat(201));
        assert_eq!(long, format!(" ={}…", "é".repeat(200)));
        // The room of 420 bytes is used up now.
        assert_eq!(uncached.beside("A1"), "");
    }

    #[test]
    fn formulas_of_open_documents_read_as_their_program_shows_them() {
        for (stored, shown) in [
            ("of:=SUM([.B4:.E4])", "SUM(B4:E4)"),
            ("of:=[.F4]*(1+[$Rates.$B$2])", "F4*(1+$Rates.$B$2)"),
            ("oooc:=[.A1]&\"[.x]\"", "A1&\"[.x]\""),
            ("=1.5+[.A1]", "1.5+A1"),
            ("msoxl:=A1=B1", "A1=B1"),
            ("A1=B1", "A1=B1"),
        ] {
            assert_eq!(spoken(stored), shown);
        }
    }
}
