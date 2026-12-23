//! A package that is written sheet by sheet and row by row, for workbooks that are text: the XML of
//! Excel 2003 and web pages. What such a file says ends where it is cut, and what was written up to
//! there is still a package.
use super::{
    Book, Caps, Frame, LINKS, Link, Relation, SHEETS, comments, formulas::letters, inside,
    parts::Parts, relations, spend, tail, tell_apart,
};
use doctwill_core::{Error, Result, invalid};

pub(crate) const MAX_ROWS: u32 = 1 << 20;
pub(crate) const MAX_COLUMNS: u32 = 1 << 14;
/// What a hidden row without cells takes from the room for what a file repeats.
const ROW_ROOM: usize = 64;

/// How the cells of one style look.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Look {
    /// The code of its number format. Without one it is the usual one.
    pub format: Option<String>,
    /// The sheet does not tell the formula once it is protected.
    pub secret: bool,
    /// The text goes on over the blank cells after it.
    pub centered: bool,
    pub bold: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Number,
    Text,
    Bool,
    Error,
    Date,
}

#[derive(Clone, Copy)]
pub(crate) struct Cell<'t> {
    /// From 0
    pub column: u32,
    pub style: usize,
    pub kind: Kind,
    pub formula: Option<&'t str>,
    pub value: Option<&'t str>,
}

/// What stands around the rows of the sheet that is being written.
#[derive(Default)]
struct Around {
    hidden: Vec<(u32, u32)>,
    merges: Vec<[u32; 4]>,
    links: Vec<Link>,
    notes: Vec<((u32, u32), String)>,
    protected: bool,
}

/// How far it is.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Closed,
    Head,
    Rows,
    Row,
}

pub(crate) struct Sheets {
    parts: Parts,
    caps: Caps,
    /// How many cells, merged areas, links and notes were written.
    cells: usize,
    merges: usize,
    links: usize,
    notes: usize,
    room: usize,
    /// The name and state of each sheet.
    list: Vec<(String, &'static str)>,
    around: Around,
    stage: Stage,
    /// The row that the next cells belong to, from 1, and whether it is hidden.
    row: (u32, bool),
    /// The letters of the columns met so far.
    columns: Vec<String>,
}

/// Counts one more of something that a workbook may hold only so many of.
fn count(so_far: &mut usize, name: &'static str, most: usize) -> Result<()> {
    if *so_far >= most {
        return Err(Error::Limit(name, most));
    }
    *so_far += 1;
    Ok(())
}

/// Areas that a file names in any order and more than once, each column in one of them.
fn joined(areas: &mut [(u32, u32)]) -> Vec<(u32, u32)> {
    areas.sort_unstable();
    let mut list: Vec<(u32, u32)> = Vec::new();
    for &(first, last) in areas.iter() {
        match list.last_mut() {
            Some(area) if first <= area.1 + 1 => area.1 = area.1.max(last),
            _ => list.push((first, last)),
        }
    }
    list
}

impl Sheets {
    pub fn new(caps: Caps) -> Self {
        Self {
            parts: Parts::new(caps.bytes),
            caps,
            cells: 0,
            merges: 0,
            links: 0,
            notes: 0,
            room: caps.bytes / 8,
            list: Vec::new(),
            around: Around::default(),
            stage: Stage::Closed,
            row: (0, false),
            columns: Vec::new(),
        }
    }

    /// How many sheets have been begun.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Begins a sheet that shows, and ends the one before it.
    pub fn begin(&mut self, name: String) -> Result<()> {
        self.end()?;
        if self.list.len() >= self.caps.sheets {
            return Err(Error::Limit("max_sheets", self.caps.sheets));
        }
        self.list.push((name, "visible"));
        self.around = Around::default();
        self.row = (0, false);
        self.stage = Stage::Head;
        let number = self.list.len();
        self.parts.begin(format!("xl/worksheets/sheet{number}.xml"));
        self.parts.write(format_args!(
            "<worksheet xmlns=\"{SHEETS}\" xmlns:r=\"{LINKS}\">"
        ));
        Ok(())
    }

    /// Whether the sheet shows: `visible`, `hidden` or `veryHidden`.
    pub fn state(&mut self, state: &'static str) {
        if let Some(sheet) = self.list.last_mut() {
            sheet.1 = state;
        }
    }

    pub fn protect(&mut self) {
        self.around.protected = true;
    }

    /// Hides columns, from 0. They have to be told before the first row.
    pub fn hide_columns(&mut self, first: u32, last: u32) {
        self.around.hidden.push((first, last));
    }

    fn open_rows(&mut self) {
        if self.stage == Stage::Head {
            if !self.around.hidden.is_empty() {
                self.parts.raw(b"<cols>");
                for (first, last) in joined(&mut self.around.hidden) {
                    let (first, last) = (first + 1, last + 1);
                    self.parts.write(format_args!(
                        "<col min=\"{first}\" max=\"{last}\" width=\"0\" hidden=\"1\"/>"
                    ));
                }
                self.parts.raw(b"</cols>");
            }
            self.parts.raw(b"<sheetData>");
            self.stage = Stage::Rows;
        }
    }

    fn end_row(&mut self) -> Result<()> {
        if self.stage == Stage::Row {
            self.parts.raw(b"</row>");
            self.stage = Stage::Rows;
        }
        self.parts.check()
    }

    /// Goes to a row, counted from 0, which must come after the last one.
    pub fn row(&mut self, row: u32, hidden: bool) -> Result<()> {
        if row >= MAX_ROWS {
            return Err(Error::Limit("max_rows", MAX_ROWS as usize));
        }
        self.end_row()?;
        self.open_rows();
        self.row = (row + 1, hidden);
        // A blank row is told only when it is hidden.
        if hidden && spend(&mut self.room, ROW_ROOM) {
            self.open_row();
        }
        Ok(())
    }

    fn open_row(&mut self) {
        if self.stage == Stage::Rows {
            let (number, hidden) = self.row;
            let flag = if hidden { "\" hidden=\"1" } else { "" };
            self.parts.write(format_args!("<row r=\"{number}{flag}\">"));
            self.stage = Stage::Row;
        }
    }

    /// A cell of that row, right of the ones before it.
    pub fn cell(&mut self, cell: Cell<'_>) -> Result<()> {
        if cell.column >= MAX_COLUMNS {
            return Err(Error::Limit("max_columns", MAX_COLUMNS as usize));
        }
        count(&mut self.cells, "max_cells", self.caps.cells)?;
        self.open_row();
        while self.columns.len() <= cell.column as usize {
            self.columns.push(letters(self.columns.len() as u32));
        }
        let (row, style) = (self.row.0, cell.style);
        let column = &self.columns[cell.column as usize];
        let kind = match cell.kind {
            Kind::Number => "",
            Kind::Text => "\" t=\"str",
            Kind::Bool => "\" t=\"b",
            Kind::Error => "\" t=\"e",
            Kind::Date => "\" t=\"d",
        };
        self.parts
            .write(format_args!("<c r=\"{column}{row}\" s=\"{style}{kind}\">"));
        if let Some(formula) = cell.formula {
            self.parts.raw(b"<f>");
            self.parts.text(formula);
            self.parts.raw(b"</f>");
        }
        if let Some(value) = cell.value {
            self.parts.raw(b"<v>");
            self.parts.text(value);
            self.parts.raw(b"</v>");
        }
        self.parts.raw(b"</c>");
        Ok(())
    }

    /// Merges an area: its first and last row and its first and last column, from 0. What lies
    /// outside of a sheet is left out.
    pub fn merge(&mut self, [top, bottom, left, right]: [u32; 4]) -> Result<()> {
        let area = [
            top,
            bottom.min(MAX_ROWS - 1),
            left,
            right.min(MAX_COLUMNS - 1),
        ];
        if area[0] < area[1] || area[2] < area[3] {
            count(&mut self.merges, "max_merges", self.caps.merges)?;
            self.around.merges.push(area);
        }
        Ok(())
    }

    /// A link on such an area. One to a place in this workbook begins with `#`.
    pub fn link(&mut self, area: [u32; 4], target: &str) -> Result<()> {
        let target = target.trim();
        let (address, place) = match target.strip_prefix('#') {
            Some(place) => (None, Some(place)),
            None => (Some(target), None),
        };
        let some = |text: Option<&str>| text.filter(|text| !text.is_empty()).map(str::to_owned);
        let (address, place) = (some(address), some(place));
        if address.is_some() || place.is_some() {
            count(&mut self.links, "max_annotations", self.caps.annotations)?;
            self.around.links.push(Link {
                area,
                address,
                place,
            });
        }
        Ok(())
    }

    /// A note on a cell, by its row and column from 0.
    pub fn note(&mut self, place: (u32, u32), text: String) -> Result<()> {
        if !text.trim().is_empty() {
            count(&mut self.notes, "max_annotations", self.caps.annotations)?;
            self.around.notes.push((place, text));
        }
        Ok(())
    }

    /// Ends the sheet that is open.
    pub fn end(&mut self) -> Result<()> {
        if self.stage == Stage::Closed {
            return Ok(());
        }
        self.end_row()?;
        self.open_rows();
        self.stage = Stage::Closed;
        let around = std::mem::take(&mut self.around);
        let number = self.list.len();
        self.parts.raw(b"</sheetData>");
        let mut list: Vec<Relation<'_>> = tail(
            &mut self.parts,
            around.protected,
            &around.merges,
            &around.links,
        );
        self.parts.raw(b"</worksheet>");
        self.parts.end()?;
        if !around.notes.is_empty() {
            let notes = around.notes.iter();
            let notes = notes.map(|(place, text)| (*place, text.as_str()));
            comments(&mut self.parts, number, notes)?;
            list.push(inside("comments", format!("../comments{number}.xml")));
        }
        let name = format!("xl/worksheets/_rels/sheet{number}.xml.rels");
        relations(&mut self.parts, name, &list)
    }

    /// The table of styles, in the order of their numbers.
    fn styles(&mut self, looks: &[Look]) -> Result<()> {
        let parts = &mut self.parts;
        parts.begin("xl/styles.xml".into());
        parts.write(format_args!("<styleSheet xmlns=\"{SHEETS}\"><numFmts>"));
        let first = usize::from(super::OWN);
        for (look, number) in looks.iter().zip(first..) {
            if let Some(code) = &look.format {
                parts.write(format_args!("<numFmt numFmtId=\"{number}\" formatCode=\""));
                parts.value(code);
                parts.raw(b"\"/>");
            }
        }
        parts.raw(b"</numFmts><fonts><font/><font><b/></font></fonts><cellXfs>");
        for (look, number) in looks.iter().zip(first..) {
            let number = if look.format.is_some() { number } else { 0 };
            let font = u8::from(look.bold);
            parts.write(format_args!(
                "<xf numFmtId=\"{number}\" fontId=\"{font}\" applyNumberFormat=\"1\" applyFont=\"1\" applyAlignment=\"1\" applyProtection=\"1\">"
            ));
            if look.centered {
                parts.raw(b"<alignment horizontal=\"centerContinuous\"/>");
            }
            if look.secret {
                parts.raw(b"<protection hidden=\"1\"/>");
            }
            parts.raw(b"</xf>");
        }
        parts.raw(b"</cellXfs></styleSheet>");
        parts.end()
    }

    /// The whole package. A workbook without a sheet is an error.
    pub fn finish(mut self, looks: &[Look], date1904: bool) -> Result<Book> {
        self.end()?;
        if self.list.is_empty() {
            return Err(invalid("the workbook holds no sheet that can be read"));
        }
        self.styles(looks)?;
        let names = self.list.iter_mut();
        tell_apart(
            names
                .map(|(name, state)| (name, *state == "visible"))
                .collect(),
        );
        let sheets = self.list.iter();
        let frame = Frame {
            date1904,
            undrawn: false,
            texts: false,
            sheets: sheets
                .map(|(name, state)| (name.as_str(), *state, "worksheet"))
                .collect(),
        };
        frame.write(&mut self.parts)?;
        Ok(Book {
            package: self.parts.finish()?,
            warnings: Vec::new(),
        })
    }
}
