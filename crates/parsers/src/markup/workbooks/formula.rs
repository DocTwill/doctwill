//! Formulas whose addresses count from the cell that holds them (`R[-1]C`), written with the names
//! of the cells (`B4`), as a package of XLSX parts has them.
use crate::xls_book::{
    formulas::letters,
    sheets::{MAX_COLUMNS, MAX_ROWS},
};

/// A row or a column in an address: how far it is from the cell of the formula, or its number.
enum Line {
    Near(i64),
    Fixed(i64),
}

impl Line {
    /// Reads it behind its letter. A letter alone is the line of the cell itself.
    fn read(text: &[u8], at: &mut usize, letter: u8) -> Option<Self> {
        if !text.get(*at)?.eq_ignore_ascii_case(&letter) {
            return None;
        }
        *at += 1;
        let number = |from: usize| {
            let rest = &text[from..];
            let size = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            // No sheet has a line whose number is longer.
            let digits = std::str::from_utf8(&rest[..size.min(9)]).ok()?;
            Some((digits.parse::<i64>().ok()?, from + size))
        };
        if text.get(*at) == Some(&b'[') {
            let minus = text.get(*at + 1) == Some(&b'-');
            let (steps, end) = number(*at + 1 + usize::from(minus))?;
            if text.get(end) != Some(&b']') {
                return None;
            }
            *at = end + 1;
            return Some(Self::Near(if minus { -steps } else { steps }));
        }
        match number(*at) {
            Some((line, end)) => {
                *at = end;
                Some(Self::Fixed(line))
            }
            None => Some(Self::Near(0)),
        }
    }

    /// Its sign, `$` for a fixed one, and its number from 0. None outside of the sheet.
    fn place(&self, here: u32, count: u32) -> Option<(&'static str, u32)> {
        let (sign, line) = match self {
            Self::Near(steps) => ("", i64::from(here) + steps),
            Self::Fixed(line) => ("$", line - 1),
        };
        let line = u32::try_from(line).ok().filter(|&line| line < count)?;
        Some((sign, line))
    }

    fn row(&self, here: u32) -> Option<String> {
        let (sign, row) = self.place(here, MAX_ROWS)?;
        Some(format!("{sign}{}", row + 1))
    }

    fn column(&self, here: u32) -> Option<String> {
        let (sign, column) = self.place(here, MAX_COLUMNS)?;
        Some(format!("{sign}{}", letters(column)))
    }
}

/// Whether a byte can be part of a name.
fn word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'\\' | b'?') || !byte.is_ascii()
}

/// An address: of a cell, or of a whole row or column.
type Address = (Option<Line>, Option<Line>);

/// The address that stands at a place, and where it ends. A name can begin like one.
fn address(text: &[u8], at: usize) -> Option<(Address, usize)> {
    let mut end = at;
    let row = Line::read(text, &mut end, b'R');
    let column = Line::read(text, &mut end, b'C');
    let next = text.get(end).copied().unwrap_or(b' ');
    let whole = end > at && !word(next) && !matches!(next, b'(' | b'!' | b'[');
    whole.then_some(((row, column), end))
}

/// The formula of the cell in a row and a column, both from 0.
pub(super) fn named(formula: &str, row: u32, column: u32) -> String {
    let text = formula.as_bytes();
    let mut out = String::with_capacity(formula.len() + 8);
    let mut at = 0;
    while at < text.len() {
        // A text, the name of a sheet, and the name of a file or of the column of a table
        let close = match text[at] {
            sign @ (b'"' | b'\'') => Some(sign),
            b'[' => Some(b']'),
            _ => None,
        };
        if let Some(close) = close {
            let size = memchr::memchr(close, &text[at + 1..]);
            let end = size.map_or(text.len(), |size| at + size + 2);
            out.push_str(&formula[at..end]);
            at = end;
            continue;
        }
        if !word(text[at]) {
            let end = at + 1;
            out.push_str(&formula[at..end]);
            at = end;
            continue;
        }
        let Some((first, end)) = address(text, at) else {
            let size = text[at..].iter().take_while(|&&byte| word(byte)).count();
            out.push_str(&formula[at..at + size]);
            at += size;
            continue;
        };
        at = end;
        let name = match &first {
            (Some(line), Some(other)) => {
                let place = other.column(column).zip(line.row(row));
                place.map(|(column, row)| column + &row)
            }
            (line, other) => {
                let name = |(line, other): &Address| match (line, other) {
                    (Some(line), None) => line.row(row),
                    (None, Some(line)) => line.column(column),
                    _ => None,
                };
                // Whole rows and columns are named by the first and the last one.
                let start = name(&first);
                let kinds = |(a, b): &Address| (a.is_some(), b.is_some());
                let last = (text.get(at) == Some(&b':'))
                    .then(|| address(text, at + 1))
                    .flatten()
                    .filter(|(last, _)| kinds(last) == (line.is_some(), other.is_some()));
                let end = match last {
                    Some((last, end)) => {
                        at = end;
                        name(&last)
                    }
                    None => start.clone(),
                };
                start.zip(end).map(|(start, end)| format!("{start}:{end}"))
            }
        };
        out.push_str(name.as_deref().unwrap_or("#REF!"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::named;

    #[test]
    fn addresses_get_the_names_of_the_cells() {
        // In D5
        for (formula, wanted) in [
            ("SUM(R[-3]C:R[-1]C)", "SUM(D2:D4)"),
            ("RC[-1]*R1C2", "C5*$B$1"),
            ("R1C[-3]+rc4", "A$1+$D5"),
            (
                "SUM(R)+SUM(C)+SUM(R2)+SUM(C[1])",
                "SUM(5:5)+SUM(D:D)+SUM($2:$2)+SUM(E:E)",
            ),
            ("SUM(R1:R3,C1:C[-1])", "SUM($1:$3,$A:C)"),
            ("R1C1:R5C1", "$A$1:$A$5"),
            // Names, functions, texts, and the names of sheets and files
            (
                "ROUND(COUNT(RC[-1]),2)&\"R1C1\"",
                "ROUND(COUNT(C5),2)&\"R1C1\"",
            ),
            (
                "'R1C1 it''s'!R1C1+Rate*Cost+R1C1x",
                "'R1C1 it''s'!$A$1+Rate*Cost+R1C1x",
            ),
            (
                "[Book1.xls]Sheet1!R2C+Data!RC",
                "[Book1.xls]Sheet1!D$2+Data!D5",
            ),
            (
                "IF(RC[-1]=\"a \"\"b\"\"\",1,{1,2;3,4})",
                "IF(C5=\"a \"\"b\"\"\",1,{1,2;3,4})",
            ),
            ("Größe+C.x+r_1+1E5", "Größe+C.x+r_1+1E5"),
            // Outside of the sheet
            ("R[-5]C+RC[-4]+R0C1+R1048577C1", "#REF!+#REF!+#REF!+#REF!"),
            ("R1048576C16384+R99999999999C1", "$XFD$1048576+#REF!"),
            // Not closed
            ("\"R1C1", "\"R1C1"),
            ("[R1C1", "[R1C1"),
            ("R[1C", "R[1C"),
            ("", ""),
        ] {
            assert_eq!(named(formula, 4, 3), wanted, "{formula}");
        }
    }
}
