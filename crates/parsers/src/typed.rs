//! Kind codes consumed by the workbook grid (low four bits of each entry).
//! The scan does not retain cell values or guess a type from a sample.
use doctwill_core::{Error, Result, invalid};
use std::sync::LazyLock;

const BLANK: u32 = 0;
const TEXT: u32 = 1;
const TOTAL: u32 = 2;
const INTEGER: u32 = 3;
const YEAR: u32 = 4;
const FLOAT: u32 = 5;
pub(crate) const BOOLEAN: u32 = 6;
pub(crate) const DATE: u32 = 7;
pub(crate) const DATETIME: u32 = 8;
pub(crate) const ERROR: u32 = 11;

fn space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

fn label(text: &str) -> u32 {
    if text.chars().all(space) {
        return BLANK;
    }
    if text.len() > 72 || text.chars().take(25).count() > 24 {
        return TEXT;
    }
    // Avoid allocating for ordinary labels.
    if !text
        .trim_start_matches(|c| space(c) || matches!(c, ':' | '：'))
        .starts_with(['T', 't', 'S', 's', 'G', 'g', '合', '總', '总', '小', '共'])
    {
        return TEXT;
    }
    let key: String = text
        .chars()
        .filter(|&c| !space(c))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match key.trim_matches([':', '：']) {
        "total" | "totals" | "subtotal" | "sub-total" | "grandtotal" | "sum" | "合計" | "合计"
        | "總計" | "总计" | "小計" | "小计" | "總和" | "总和" | "共計" | "共计" | "總額"
        | "总额" => TOTAL,
        _ => TEXT,
    }
}

fn integer(text: &str) -> u32 {
    if text.len() == 4 && ("1900"..="2100").contains(&text) {
        YEAR
    } else {
        INTEGER
    }
}

static ISO: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^([0-9]{4})([-/])([0-9]{1,2})([-/])([0-9]{1,2})(?:[ T]([0-9]{1,2}):([0-9]{2})(?::([0-9]{2})(?:\.[0-9]{1,6})?)?)?$").unwrap()
});

pub fn field_kind(text: &str) -> u32 {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        if digits.len() <= 18
            && (digits == "0" || !digits.starts_with('0'))
            && digits.bytes().all(|b| b.is_ascii_digit())
        {
            return integer(text);
        }
        if text.len() <= 18
            && let Some((a, b)) = digits.split_once('.')
            && (a == "0" || !a.starts_with('0'))
            && !b.is_empty()
            && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())
        {
            return FLOAT;
        }
        if matches!(text.as_bytes().get(4), Some(b'-' | b'/'))
            && let Some(parts) = ISO.captures(text)
        {
            let part = |i| {
                parts
                    .get(i)
                    .and_then(|v| v.as_str().parse::<u32>().ok())
                    .unwrap_or(0)
            };
            if parts[2] == parts[4]
                && part(1) > 0
                && chrono::NaiveDate::from_ymd_opt(part(1) as i32, part(3), part(5)).is_some()
                && part(6) < 24
                && part(7) < 60
                && part(8) < 60
            {
                return if parts.get(6).is_some() {
                    DATETIME
                } else {
                    DATE
                };
            }
        }
    } else if text.eq_ignore_ascii_case("true") || text.eq_ignore_ascii_case("false") {
        return BOOLEAN;
    } else if matches!(
        text,
        "#N/A"
            | "#DIV/0!"
            | "#VALUE!"
            | "#REF!"
            | "#NAME?"
            | "#NUM!"
            | "#NULL!"
            | "#SPILL!"
            | "#CALC!"
            | "#GETTING_DATA"
    ) {
        return ERROR;
    }
    label(text)
}

/// The caller decodes into bounded UTF-8 chunks. Quotes can cross
/// chunk boundaries, including between the two bytes of an escaped quote.
/// Keep logical record numbers even across entirely empty rows.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Start,
    Plain,
    Quoted,
    Closing,
}
pub struct Delimited {
    delimiter: char,
    quoting: bool,
    skip: usize,
    max_columns: usize,
    max_bytes: usize,
    max_chars: usize,
    number: usize,
    col: usize,
    current: String,
    chars: usize,
    line: usize,
    state: State,
    cr: bool,
    row: Vec<(u32, String)>,
}
pub type Record = (usize, Vec<(u32, String)>);
impl Delimited {
    pub fn new(
        delimiter: char,
        quoting: bool,
        skip: usize,
        max_columns: usize,
        max_bytes: usize,
        max_chars: usize,
    ) -> Self {
        Self {
            delimiter,
            quoting,
            skip,
            max_columns,
            max_bytes,
            max_chars,
            number: 0,
            col: 1,
            current: String::new(),
            chars: 0,
            line: 0,
            state: State::Start,
            cr: false,
            row: vec![],
        }
    }
    fn field(&mut self) -> Result<()> {
        if self.number >= self.skip {
            if self.col > self.max_columns {
                return Err(Error::Limit("max_columns", self.max_columns));
            }
            if !self.current.chars().all(space) {
                self.row
                    .push((self.col as u32, std::mem::take(&mut self.current)));
            }
        }
        self.current.clear();
        self.chars = 0;
        self.col += 1;
        self.state = State::Start;
        Ok(())
    }
    fn finish(&mut self, rows: &mut Vec<Record>) -> Result<()> {
        self.field()?;
        self.col = 1;
        self.number += 1;
        if !self.row.is_empty() {
            rows.push((self.number - self.skip, std::mem::take(&mut self.row)));
        }
        Ok(())
    }
    pub fn push(&mut self, data: &str, eof: bool) -> Result<Vec<Record>> {
        let mut rows = vec![];
        for c in data.chars() {
            if self.cr {
                self.cr = false;
                if c == '\n' {
                    continue;
                }
            }
            let newline = matches!(c, '\r' | '\n');
            if newline {
                self.line = 0
            } else {
                self.line += 1;
                if self.line >= 4 << 20 {
                    return Err(invalid("a line is longer than 4,194,304 characters"));
                }
            }
            if c == '\0' {
                continue;
            }
            if self.state == State::Quoted {
                if c == '"' {
                    self.state = State::Closing;
                    continue;
                }
            } else if self.quoting
                && c == '"'
                && matches!(self.state, State::Start | State::Closing)
            {
                let escaped = self.state == State::Closing;
                self.state = State::Quoted;
                if !escaped {
                    continue;
                }
            } else if c == self.delimiter {
                self.field()?;
                continue;
            } else if newline {
                self.finish(&mut rows)?;
                self.cr = c == '\r';
                continue;
            } else {
                self.state = State::Plain;
            }
            self.chars += 1;
            if self.chars > self.max_chars {
                return Err(Error::Limit(
                    "max_value_bytes",
                    self.max_bytes.min(self.max_chars),
                ));
            }
            if self.current.len() + c.len_utf8() > self.max_bytes && self.number >= self.skip {
                return Err(Error::Limit("max_value_bytes", self.max_bytes));
            }
            self.current.push(c);
        }
        if eof && (self.col > 1 || self.state != State::Start) {
            self.finish(&mut rows)?;
        }
        Ok(rows)
    }
}

use crate::worksheet::{RawCell, RawRow};
use std::collections::HashSet;

/// Classify ordinary values during the native scan. A formula, special
/// date style or unresolved type needs the richer Python value adapter.
fn sheet_kind(cell: &RawCell, shared: &[u8], temporal: &HashSet<String>) -> Option<u32> {
    let (_, ty, style, value, formula) = cell;
    if formula.is_some() {
        return None;
    }
    let Some(text) = value.as_deref() else {
        return Some(BLANK);
    };
    if text.is_empty() {
        return Some(BLANK);
    }
    match ty.as_deref() {
        Some("s") => shared
            .get(text.parse::<usize>().ok()?)
            .copied()
            .map(u32::from),
        Some("inlineStr" | "str") => Some(label(text)),
        Some("n") | None if !style.as_ref().is_some_and(|k| temporal.contains(k)) => {
            if text.bytes().all(|c| c.is_ascii_digit()) {
                return Some(integer(text));
            }
            let n = text.trim();
            let unsigned = n.strip_prefix(['+', '-']).unwrap_or(n);
            if n.len() <= 20 && !unsigned.is_empty() && unsigned.bytes().all(|v| v.is_ascii_digit())
            {
                return Some(
                    if n.parse::<i32>().is_ok_and(|v| (1900..=2100).contains(&v)) {
                        YEAR
                    } else {
                        INTEGER
                    },
                );
            }
            if n.is_ascii() && n.parse::<f64>().is_ok_and(f64::is_finite) {
                return Some(FLOAT);
            }
            None
        }
        Some("b") if !text.trim().is_empty() => Some(BOOLEAN),
        Some("e") if !text.trim().is_empty() => Some(ERROR),
        _ => None,
    }
}

pub type ScanRow = (u32, bool, Vec<u32>, Vec<RawCell>);
pub fn classify(row: RawRow, shared: &[u8], temporal: &HashSet<String>) -> ScanRow {
    let mut codes = Vec::with_capacity(row.2.len());
    let mut special = Vec::new();
    for cell in row.2 {
        match sheet_kind(&cell, shared, temporal) {
            Some(BLANK) => (),
            Some(kind) => codes.push(cell.0 << 4 | kind),
            None => special.push(cell),
        }
    }
    (row.0, row.1, codes, special)
}

pub enum Scalar {
    Integer(i128),
    Float(f64),
    Text(String),
    Bool(bool),
    Deferred,
}

type ValueRow = (
    u32,
    bool,
    Vec<u32>,
    Vec<Scalar>,
    Vec<(usize, usize)>,
    Vec<(usize, RawCell)>,
);

fn numeric(s: &str) -> Option<Scalar> {
    let n = s.trim();
    if n.len() <= 20
        && let Ok(i) = n.parse::<i128>()
    {
        return Some(Scalar::Integer(i));
    }
    if let Ok(value) = n.parse::<f64>()
        && value.is_finite()
    {
        return Some(Scalar::Float(value));
    }
    None
}

/// Keep indices for the packed, possibly file-backed shared string pool.
/// Dates, escaped strings, errors and missing formula values retain their
/// full record so the workbook adapter can apply the workbook-specific rules.
pub fn values(row: RawRow, shared: &[u8], temporal: &HashSet<String>) -> ValueRow {
    let mut cols = Vec::with_capacity(row.2.len());
    let mut output = Vec::with_capacity(row.2.len());
    let mut refs = Vec::new();
    let mut special = Vec::new();
    for mut cell in row.2 {
        let offset = output.len();
        let value = match (&cell.1.as_deref(), cell.3.as_deref()) {
            (_, None) if cell.4.is_none() => continue,
            (Some("n") | None, Some(t))
                if !cell.2.as_ref().is_some_and(|x| temporal.contains(x)) =>
            {
                numeric(t)
            }
            (Some("s"), Some(t)) => match t.parse::<usize>().ok().filter(|i| *i < shared.len()) {
                Some(i) if shared[i] != 0 => {
                    refs.push((offset, i));
                    Some(Scalar::Deferred)
                }
                Some(_) if cell.4.is_none() => continue,
                _ => None,
            },
            (Some("b"), Some(t)) if !t.trim().is_empty() => {
                Some(Scalar::Bool(matches!(t.trim(), "true" | "1")))
            }
            (Some("str" | "inlineStr"), Some(t))
                if !t.contains("_x") && !t.contains('\r') && !t.chars().all(space) =>
            {
                cell.3.take().map(Scalar::Text)
            }
            _ => None,
        };
        cols.push(cell.0);
        output.push(value.unwrap_or_else(|| {
            special.push((offset, cell));
            Scalar::Deferred
        }));
    }
    (row.0, row.1, cols, output, refs, special)
}
