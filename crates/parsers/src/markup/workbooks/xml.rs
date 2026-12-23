//! Excel 2003 XML (`urn:schemas-microsoft-com:office:spreadsheet`), read from the first element to
//! the last one, without a tree of the whole file.
use super::formula;
use crate::{
    markup::spreadsheetml::{NAMESPACE, named_format, script},
    xls_book::{
        Book, Caps,
        sheets::{Cell, Kind, Look, MAX_COLUMNS, MAX_ROWS, Sheets},
    },
};
use chrono::{NaiveDate, NaiveTime, Timelike};
use doctwill_core::{
    Error, Result, invalid,
    scripts::{self, Script},
};
use quick_xml::{
    Reader,
    escape::unescape,
    events::{BytesStart, Event},
};
use std::{borrow::Cow, collections::HashMap};

/// The style of the cells for which nothing names another one.
const USUAL: &str = "Default";
/// A style takes from the one it goes on from what it does not say, over so many of them.
const PARENTS: usize = 16;

/// The attributes of an element by their names without the prefix. Programs forget the quotes of some.
fn attributes<'t>(
    tag: &'t BytesStart<'_>,
) -> impl Iterator<Item = Result<(&'t str, Cow<'t, str>)>> {
    let mut list = tag.html_attributes();
    list.with_checks(false);
    list.flatten().map(|attribute| {
        let name = attribute.key.0;
        let name = name.rsplit_once(':').map_or(name, |(_, name)| name);
        let value = match attribute.value {
            Cow::Borrowed(value) => unescape(value).map_err(invalid)?,
            Cow::Owned(value) => unescape(&value).map_err(invalid)?.into_owned().into(),
        };
        Ok((name, value))
    })
}

fn flagged(value: &str) -> bool {
    matches!(value.trim(), "1" | "true" | "TRUE")
}

fn count(value: &str) -> u32 {
    value.trim().parse().unwrap_or(0)
}

/// Whether the text begins with a workbook of this kind.
pub(super) fn is(text: &str) -> bool {
    let mut xml = Reader::from_str(text);
    loop {
        match xml.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) => {
                let name = tag.name().0;
                let (prefix, name) = name.split_once(':').unwrap_or(("", name));
                let own = |key: &str| match key.strip_prefix("xmlns") {
                    Some(rest) => rest.strip_prefix(':').unwrap_or(rest) == prefix,
                    None => false,
                };
                let mut list = tag.attributes();
                list.with_checks(false);
                return name == "Workbook"
                    && list
                        .flatten()
                        .any(|a| own(a.key.0) && a.value.trim() == NAMESPACE);
            }
            Ok(Event::Eof) | Err(_) => return false,
            _ => {}
        }
    }
}

#[derive(Clone, Default)]
struct Style {
    parent: Option<usize>,
    format: Option<String>,
    secret: Option<bool>,
    centered: Option<bool>,
    /// Whether its format shows dates or times. Known from the first date on.
    temporal: Option<bool>,
}

/// The styles by their names, numbered as they come. Cells can name them before they are told.
struct Styles {
    numbers: HashMap<String, usize>,
    list: Vec<Style>,
}

impl Styles {
    fn new() -> Self {
        Self {
            numbers: HashMap::from([(USUAL.to_owned(), 0)]),
            list: vec![Style::default()],
        }
    }

    fn number(&mut self, name: &str) -> usize {
        if let Some(&number) = self.numbers.get(name) {
            return number;
        }
        let number = self.list.len();
        self.numbers.insert(name.to_owned(), number);
        self.list.push(Style::default());
        number
    }

    /// What a style says about something, or the next one before it that does.
    fn find<T>(&self, number: usize, what: impl Fn(&Style) -> Option<T>) -> Option<T> {
        let next = |&number: &usize| self.list[number].parent;
        std::iter::successors(Some(number), next)
            .take(PARENTS)
            .find_map(|number| what(&self.list[number]))
    }

    /// The code of its number format, None for the usual one.
    fn format(&self, number: usize) -> Option<&str> {
        let own = std::iter::successors(Some(number), |&number| self.list[number].parent)
            .take(PARENTS)
            .find_map(|number| self.list[number].format.as_deref());
        own.map(named_format).filter(|code| !code.is_empty())
    }

    fn temporal(&mut self, number: usize) -> bool {
        if let Some(known) = self.list[number].temporal {
            return known;
        }
        let known = self.format(number).is_some_and(temporal);
        self.list[number].temporal = Some(known);
        known
    }

    fn looks(&self) -> Vec<Look> {
        let looks = (0..self.list.len()).map(|number| Look {
            format: self.format(number).map(str::to_owned),
            secret: self.find(number, |style| style.secret).unwrap_or(false),
            centered: self.find(number, |style| style.centered).unwrap_or(false),
        });
        looks.collect()
    }
}

/// Whether a number under this format reads as a date or a time, by the rule of the reader of typed
/// values (`temporal_kind`): one of the letters of a date is in the part for positive numbers,
/// outside of quotes, of signs that stand for themselves, and of colours and conditions.
fn temporal(code: &str) -> bool {
    let mut rest = code.split(';').next().unwrap_or_default();
    while let Some(sign) = rest.chars().next() {
        let after = &rest[sign.len_utf8()..];
        let size = match sign {
            '"' => after.find('"').map(|end| end + 2),
            '\\' | '_' | '*' => after.chars().next().map(|next| 1 + next.len_utf8()),
            '[' => after.find(']').filter(|&end| {
                let inside = after[..end].to_ascii_lowercase();
                let first = inside.bytes().next().unwrap_or_default();
                // Hours, minutes and seconds that go on counting
                !(matches!(first, b'h' | b'm' | b's') && inside.bytes().all(|b| b == first))
            }),
            _ => None,
        };
        let size = match (sign, size) {
            ('[', Some(end)) => Some(end + 2),
            (_, size) => size,
        };
        if size.is_none() && matches!(sign.to_ascii_lowercase(), 'y' | 'd' | 'h' | 'm' | 's') {
            return true;
        }
        rest = &rest[size.unwrap_or(sign.len_utf8())..];
    }
    false
}

/// The number of a point in time like `2003-06-01T08:30:00.000`, as a workbook counts the days. Of
/// the calendar from 1900 it has a 29th of February in that year, which never was.
fn serial(text: &str, date1904: bool) -> Option<f64> {
    let (date, time) = text.split_once('T')?;
    let plain = |text: &str| {
        text.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b':' | b'.'))
    };
    if !plain(date) || !plain(time) {
        return None;
    }
    let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let time = NaiveTime::parse_from_str(time, "%H:%M:%S%.f").ok()?;
    let start = match date1904 {
        true => (1904, 1, 1),
        false if date < NaiveDate::from_ymd_opt(1900, 3, 1)? => (1899, 12, 31),
        false => (1899, 12, 30),
    };
    let start = NaiveDate::from_ymd_opt(start.0, start.1, start.2)?;
    let days = date.signed_duration_since(start).num_days();
    let seconds = f64::from(time.num_seconds_from_midnight()) + f64::from(time.nanosecond()) / 1e9;
    (days >= 0).then_some(days as f64 + seconds / 86_400.)
}

/// What a cell holds: how it is written, and as what.
fn value(
    kind: &str,
    raw: String,
    temporal: impl FnOnce() -> bool,
    date1904: bool,
) -> (Kind, String) {
    let text = raw.trim();
    match kind {
        "Number" if text.parse::<f64>().is_ok_and(f64::is_finite) => {
            (Kind::Number, text.to_owned())
        }
        "Boolean" => (
            Kind::Bool,
            String::from(if flagged(text) { "1" } else { "0" }),
        ),
        "Error" if !text.is_empty() => (Kind::Error, text.to_owned()),
        "DateTime" if !text.is_empty() => match serial(text, date1904) {
            Some(number) if temporal() => (Kind::Number, number.to_string()),
            _ => {
                // A day without a time of day
                let day = text
                    .split_once('T')
                    .filter(|(_, time)| time.bytes().all(|b| matches!(b, b'0' | b':' | b'.')));
                (Kind::Date, day.map_or(text, |(day, _)| day).to_owned())
            }
        },
        _ => (Kind::Text, raw),
    }
}

struct Walk<'t> {
    xml: Reader<&'t [u8]>,
    book: Sheets,
    styles: Styles,
    date1904: bool,
    /// Whether the formulas are wanted, and not only those without a result.
    formulas: bool,
}

/// What the rows of a table take from it: the style of each of its columns, and its own one.
struct Table {
    columns: Vec<Option<usize>>,
    style: usize,
}

impl<'t> Walk<'t> {
    /// The next element inside of the one that is open. None at its end.
    fn child(&mut self) -> Result<Option<BytesStart<'t>>> {
        loop {
            match self.xml.read_event().map_err(invalid)? {
                Event::Start(tag) => return Ok(Some(tag)),
                Event::End(_) => return Ok(None),
                Event::Eof => return Err(invalid("the XML ends early")),
                _ => {}
            }
        }
    }

    /// Passes over the rest of the element that was opened last, and gives its text. What stands
    /// higher or lower than the rest has its plain form: `10³`.
    fn text(&mut self) -> Result<String> {
        let mut text = String::new();
        self.rest(Some(&mut text))?;
        Ok(match scripts::plain(&text) {
            Cow::Owned(plain) => plain,
            Cow::Borrowed(_) => text,
        })
    }

    fn skip(&mut self) -> Result<()> {
        self.rest(None)
    }

    fn rest(&mut self, mut text: Option<&mut String>) -> Result<()> {
        let mut depth = 1usize;
        // The open elements that raise or lower their text, and how deep they stand.
        let mut around: Vec<(usize, Script)> = Vec::new();
        while depth > 0 {
            let event = self.xml.read_event().map_err(invalid)?;
            let part = match (&event, &text) {
                (Event::Start(tag), _) => {
                    depth += 1;
                    let script = script(tag.local_name().as_ref());
                    around.extend(script.map(|script| (depth, script)));
                    continue;
                }
                (Event::End(_), _) => {
                    around.pop_if(|(at, _)| *at == depth);
                    depth -= 1;
                    continue;
                }
                (Event::Eof, _) => return Err(invalid("the XML ends early")),
                (Event::Text(part), Some(_)) => part.xml10_content(),
                (Event::CData(part), Some(_)) => part.xml10_content(),
                (Event::GeneralRef(name), Some(_)) => {
                    let sign = format!("&{};", name.xml10_content());
                    unescape(&sign).map_err(invalid)?.into_owned().into()
                }
                _ => continue,
            };
            if let Some(text) = &mut text {
                match around.last() {
                    Some((_, script)) => text.push_str(&script.mark(&part)),
                    None => text.push_str(&part),
                }
            }
        }
        Ok(())
    }

    fn workbook(&mut self) -> Result<()> {
        if self.child()?.is_none() {
            return Err(invalid("the XML holds no workbook"));
        }
        while let Some(tag) = self.child()? {
            match tag.local_name().as_ref() {
                "ExcelWorkbook" => {
                    while let Some(tag) = self.child()? {
                        self.date1904 |= tag.local_name().as_ref() == "Date1904";
                        self.skip()?;
                    }
                }
                "Styles" => self.styles()?,
                "Worksheet" => self.sheet(&tag)?,
                _ => self.skip()?,
            }
        }
        Ok(())
    }

    fn styles(&mut self) -> Result<()> {
        while let Some(tag) = self.child()? {
            if tag.local_name().as_ref() != "Style" {
                self.skip()?;
                continue;
            }
            let mut style = Style::default();
            let mut number = None;
            for attribute in attributes(&tag) {
                match attribute? {
                    ("ID", name) => number = Some(self.styles.number(&name)),
                    ("Parent", name) => style.parent = Some(self.styles.number(&name)),
                    _ => {}
                }
            }
            while let Some(tag) = self.child()? {
                let name = tag.local_name();
                if name.as_ref() == "NumberFormat" {
                    // Without a code it is the usual one, whatever the style before it says.
                    style.format = Some(String::new());
                }
                for attribute in attributes(&tag) {
                    match (name.as_ref(), attribute?) {
                        ("NumberFormat", ("Format", code)) => style.format = Some(code.into()),
                        ("Protection", ("HideFormula", hide)) => {
                            style.secret = Some(flagged(&hide))
                        }
                        ("Alignment", ("Horizontal", place)) => {
                            style.centered = Some(place.trim() == "CenterAcrossSelection");
                        }
                        _ => {}
                    }
                }
                self.skip()?;
            }
            if let Some(number) = number {
                self.styles.list[number] = style;
            }
        }
        Ok(())
    }

    fn sheet(&mut self, tag: &BytesStart<'_>) -> Result<()> {
        let (mut name, mut protected) = (String::new(), false);
        for attribute in attributes(tag) {
            match attribute? {
                ("Name", text) => name = text.into(),
                ("Protected", flag) => protected = flagged(&flag),
                _ => {}
            }
        }
        self.book.begin(name)?;
        if protected {
            self.book.protect();
        }
        let mut read = false;
        while let Some(tag) = self.child()? {
            match tag.local_name().as_ref() {
                "Table" if !std::mem::replace(&mut read, true) => self.table(&tag)?,
                "WorksheetOptions" => {
                    while let Some(tag) = self.child()? {
                        if tag.local_name().as_ref() != "Visible" {
                            self.skip()?;
                            continue;
                        }
                        match self.text()?.trim() {
                            "SheetHidden" => self.book.state("hidden"),
                            "SheetVeryHidden" => self.book.state("veryHidden"),
                            _ => {}
                        }
                    }
                }
                _ => self.skip()?,
            }
        }
        self.book.end()
    }

    fn table(&mut self, tag: &BytesStart<'_>) -> Result<()> {
        let mut table = Table {
            columns: Vec::new(),
            style: 0,
        };
        for attribute in attributes(tag) {
            if let ("StyleID", name) = attribute? {
                table.style = self.styles.number(&name);
            }
        }
        let mut row = 0;
        while let Some(tag) = self.child()? {
            match tag.local_name().as_ref() {
                "Column" => self.columns(&tag, &mut table.columns)?,
                "Row" => row = self.row(&tag, &table, row)?,
                _ => self.skip()?,
            }
        }
        Ok(())
    }

    /// Some columns that look the same. `known` are the ones before them.
    fn columns(&mut self, tag: &BytesStart<'_>, known: &mut Vec<Option<usize>>) -> Result<()> {
        let (mut first, mut more) = (known.len() as u32, 0);
        let (mut hidden, mut style) = (false, None);
        for attribute in attributes(tag) {
            match attribute? {
                // They have to come in order.
                ("Index", number) => first = first.max(count(&number).saturating_sub(1)),
                ("Span", number) => more = count(&number),
                ("Hidden", flag) => hidden = flagged(&flag),
                ("StyleID", name) => style = Some(self.styles.number(&name)),
                _ => {}
            }
        }
        if first < MAX_COLUMNS {
            let last = first.saturating_add(more).min(MAX_COLUMNS - 1);
            known.resize(first as usize, None);
            known.resize(last as usize + 1, style);
            if hidden {
                self.book.hide_columns(first, last);
            }
        }
        self.skip()
    }

    /// A row, which has the number `row` unless it names a later one. Gives the number of the next.
    fn row(&mut self, tag: &BytesStart<'_>, table: &Table, mut row: u32) -> Result<u32> {
        let (mut more, mut hidden, mut style) = (0, false, None);
        for attribute in attributes(tag) {
            match attribute? {
                ("Index", number) => row = row.max(count(&number).saturating_sub(1)),
                ("Span", number) => more = count(&number),
                ("Hidden", flag) => hidden = flagged(&flag),
                ("StyleID", name) => style = Some(self.styles.number(&name)),
                _ => {}
            }
        }
        self.book.row(row, hidden)?;
        let mut column = 0;
        while let Some(tag) = self.child()? {
            match tag.local_name().as_ref() {
                "Cell" => column = self.cell(&tag, table, style, (row, column))?,
                _ => self.skip()?,
            }
        }
        let last = row.saturating_add(more).min(MAX_ROWS - 1);
        if hidden {
            for row in row + 1..=last {
                self.book.row(row, true)?;
            }
        }
        Ok(last + 1)
    }

    /// A cell at a place, or in a later column of that row. Gives the column behind it.
    fn cell(
        &mut self,
        tag: &BytesStart<'_>,
        table: &Table,
        style: Option<usize>,
        (row, mut column): (u32, u32),
    ) -> Result<u32> {
        let (mut across, mut down) = (0, 0);
        let (mut own, mut formula, mut link) = (None, None, None);
        for attribute in attributes(tag) {
            match attribute? {
                ("Index", number) => column = column.max(count(&number).saturating_sub(1)),
                ("MergeAcross", number) => across = count(&number),
                ("MergeDown", number) => down = count(&number),
                ("StyleID", name) => own = Some(self.styles.number(&name)),
                ("Formula", text) => formula = Some(text.into_owned()),
                ("HRef", target) => link = Some(target.into_owned()),
                _ => {}
            }
        }
        let usual = || table.columns.get(column as usize).copied().flatten();
        let style = own.or(style).or_else(usual).unwrap_or(table.style);
        let area = [
            row,
            row.saturating_add(down),
            column,
            column.saturating_add(across),
        ];
        let mut data = None;
        while let Some(tag) = self.child()? {
            match tag.local_name().as_ref() {
                "Data" if data.is_none() => {
                    let mut kind = Cow::from("String");
                    for attribute in attributes(&tag) {
                        if let ("Type", name) = attribute? {
                            kind = name;
                        }
                    }
                    let raw = self.text()?;
                    let styles = &mut self.styles;
                    data = Some(value(&kind, raw, || styles.temporal(style), self.date1904));
                }
                "Comment" => {
                    let text = self.text()?;
                    self.book.note((row, column), text)?;
                }
                _ => self.skip()?,
            }
        }
        // The formula of a cell with a value is told only when somebody asks for it.
        let formula = formula.filter(|_| self.formulas || data.is_none());
        let formula =
            formula.map(|text| formula::named(text.trim().trim_start_matches('='), row, column));
        let blank = || self.styles.find(style, |style| style.centered) == Some(true);
        if formula.is_some() || data.as_ref().is_some_and(|(_, text)| !text.is_empty()) || blank() {
            let (kind, text) = data.unzip();
            self.book.cell(Cell {
                column,
                style,
                kind: kind.unwrap_or(Kind::Number),
                formula: formula.as_deref(),
                value: text.as_deref(),
            })?;
        } else if column >= MAX_COLUMNS {
            return Err(Error::Limit("max_columns", MAX_COLUMNS as usize));
        }
        self.book.merge(area)?;
        if let Some(target) = link {
            self.book.link(area, &target)?;
        }
        Ok(area[3].saturating_add(1))
    }
}

/// The workbook, and whether it ends where the text is no XML any more.
pub(super) fn read(text: &str, caps: Caps, formulas: bool) -> Result<(Book, bool)> {
    let mut xml = Reader::from_str(text);
    xml.config_mut().expand_empty_elements = true;
    let mut walk = Walk {
        xml,
        book: Sheets::new(caps),
        styles: Styles::new(),
        date1904: false,
        formulas,
    };
    let cut = match walk.workbook() {
        Err(Error::Invalid(_)) if walk.book.len() > 0 => true,
        result => result.map(|()| false)?,
    };
    let looks = walk.styles.looks();
    Ok((walk.book.finish(&looks, walk.date1904)?, cut))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_told_by_the_letters_of_their_format() {
        for code in [
            "yyyy-mm-dd",
            "[$-409]d-mmm;@",
            "h:mm AM/PM",
            "[h]:mm",
            "[SS]",
            "\"on \"d",
            "mmm",
            "\"d",
        ] {
            assert!(temporal(code), "{code}");
        }
        for code in [
            "0.00", "General", "\"day\"0", "0\\d", "0_d", "*d0", "[Red]0", "[$USD] 0", "0;yyyy",
            "@", "", "0\\",
        ] {
            assert!(!temporal(code), "{code}");
        }
    }

    #[test]
    fn days_are_counted_as_in_a_workbook() {
        let number = |text| serial(text, false);
        assert_eq!(number("2003-06-01T00:00:00.000"), Some(37773.));
        assert_eq!(number("1900-03-01T00:00:00.000"), Some(61.));
        assert_eq!(number("1900-02-28T12:00:00"), Some(59.5));
        assert_eq!(number("1899-12-31T06:00:00.000"), Some(0.25));
        assert_eq!(serial("1904-01-02T00:00:00.000", true), Some(1.));
        for text in [
            "1899-12-30T00:00:00",
            "2003-06-31T00:00:00",
            "2003-06-01",
            "2003-06-01T00:00:00Z",
            "+2003-06-01T00:00:00",
            "T",
            "",
        ] {
            assert_eq!(number(text), None, "{text}");
        }
    }

    #[test]
    fn only_a_workbook_of_this_kind_is_one() {
        for text in [
            "<?xml version=\"1.0\"?><?mso-application progid=\"Excel.Sheet\"?>\n<!-- a --><Workbook xmlns=\"urn:schemas-microsoft-com:office:spreadsheet\"/>",
            "<ss:Workbook xmlns:ss='urn:schemas-microsoft-com:office:spreadsheet' xmlns='a'>",
        ] {
            assert!(is(text), "{text}");
        }
        for text in [
            "<Workbook/>",
            "<Workbook xmlns:ss=\"urn:schemas-microsoft-com:office:spreadsheet\"/>",
            "<a xmlns=\"urn:schemas-microsoft-com:office:spreadsheet\"><Workbook/></a>",
            "Workbook",
            "",
        ] {
            assert!(!is(text), "{text}");
        }
    }
}
