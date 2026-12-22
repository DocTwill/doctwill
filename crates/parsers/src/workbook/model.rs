//! The cells that the visible sheets show, kept while `spreadsheet::xlsx` reads them.
//!
//! The reader of `load()` decides what shows, where a table ends and how a value is written. This
//! keeps its answers, so that passages never say something else than the document does.
use crate::{
    bands::{Band, Hiding},
    sheet_shapes::Shape,
    visibility::Hidden,
};
use calamine::{DataRef, Dimensions, ExcelDateTimeType, HorizontalAlignment, Style};
use doctwill_core::{Error, Result};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Number,
    Date,
    Flag,
    Error,
    /// A formula whose result is not stored in the file.
    Missing,
}

/// One filled cell that shows, or a formula without a stored result.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cell {
    pub row: u32,
    pub column: u32,
    pub style: u32,
    pub kind: Kind,
    /// Index of the single formula behind an array result, or u32::MAX.
    array: u32,
    at: u32,
    len: u32,
    /// The stored number, or the serial number of a date.
    pub number: f64,
}

/// A formula of a visible cell, as Excel writes it but without the sign of equality.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Formula {
    pub row: u32,
    pub column: u32,
    pub array_end: Option<(u32, u32)>,
    at: u32,
    len: u32,
}

/// What a style tells about the part a cell plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub bold: bool,
    pub fill: Option<u32>,
    /// Text centred over the empty cells to its right, which Excel treats like a merge.
    pub spread: bool,
    pub indent: u8,
}

impl Look {
    fn new(style: &Style) -> Self {
        let fill = style.fill.as_ref().filter(|fill| fill.is_visible());
        let layout = style.alignment.as_ref();
        Self {
            bold: style.font.as_ref().is_some_and(|font| font.is_bold()),
            // White paper is no fill to a reader.
            fill: fill
                .and_then(|fill| fill.get_color())
                .filter(|color| !color.is_white())
                .map(|color| color.to_argb() & 0xff_ffff),
            spread: layout.is_some_and(|a| a.horizontal == HorizontalAlignment::CenterContinuous),
            indent: layout.and_then(|a| a.indent).unwrap_or(0),
        }
    }
}

/// Columns that belong together, and their rows as positions in the rows of the block.
#[derive(Clone, Debug)]
pub(crate) struct Area {
    pub columns: Vec<u32>,
    pub rows: Range<usize>,
}

/// Rows without a separating blank row, as `bands` found them.
#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub rows: Vec<u32>,
    pub areas: Vec<Area>,
    pub merges: Vec<Dimensions>,
}

#[derive(Default)]
pub(crate) struct Sheet {
    pub name: String,
    pub part: String,
    pub blocks: Vec<Block>,
    pub cells: Vec<Cell>,
    /// In reading order.
    pub formulas: Vec<Formula>,
    /// Cells concealed by a merge or a format, even though their row and column show.
    pub concealed: HashSet<(u32, u32)>,
    /// Merged areas in the order of their first cells.
    merged: Vec<Dimensions>,
    text: String,
    code: String,
    /// Texts that a number format changes on the sheet, by position of the cell.
    stored: HashMap<usize, String>,
    /// Text boxes, other shapes with text, and controls.
    pub shapes: Vec<Shape>,
    /// The blocks of the document that hold the charts of this sheet.
    pub drawn: Range<usize>,
}

impl Sheet {
    /// Only visit cells actually present. Even a sparse sheet can declare
    /// an array covering the entire Excel grid.
    fn arrays(&mut self) {
        let mut anchors = self
            .formulas
            .iter()
            .enumerate()
            .filter_map(|(i, f)| Some(((f.row, f.column), f.array_end?, i as u32)))
            .peekable();
        if anchors.peek().is_none() {
            return;
        }
        let mut active = BTreeMap::new();
        for cell in &mut self.cells {
            let at = (cell.row, cell.column);
            while let Some((start, end, i)) = anchors.next_if(|&(start, _, _)| start <= at) {
                active.insert(start.1, (end, i));
            }
            while let Some((&left, &(end, i))) = active.range(..=cell.column).next_back() {
                if end.0 >= cell.row {
                    if cell.column <= end.1 {
                        cell.array = i;
                    }
                    break;
                }
                active.remove(&left);
            }
        }
    }

    pub fn anchor(&self, cell: &Cell) -> Option<&Formula> {
        self.formulas.get(cell.array as usize)
    }

    pub fn shown(&self, cell: &Cell) -> &str {
        &self.text[cell.at as usize..(cell.at + cell.len) as usize]
    }

    /// The cells of one row between two columns, from left to right.
    pub fn row(&self, row: u32, left: u32, right: u32) -> &[Cell] {
        let from = self
            .cells
            .partition_point(|c| (c.row, c.column) < (row, left));
        let rest = &self.cells[from..];
        &rest[..rest.partition_point(|c| (c.row, c.column) <= (row, right))]
    }

    pub fn at(&self, row: u32, column: u32) -> Option<&Cell> {
        self.row(row, column, column).first()
    }

    pub fn formula(&self, row: u32, column: u32) -> Option<&Formula> {
        let at = self
            .formulas
            .binary_search_by_key(&(row, column), |f| (f.row, f.column));
        at.ok().map(|i| &self.formulas[i])
    }

    /// The area that a cell was merged over, when it is the first cell of one.
    pub fn merge(&self, cell: &Cell) -> Option<&Dimensions> {
        let place = (cell.row, cell.column);
        let at = self.merged.binary_search_by_key(&place, |m| m.start);
        at.ok().map(|i| &self.merged[i])
    }

    pub fn expression(&self, formula: &Formula) -> &str {
        &self.code[formula.at as usize..(formula.at + formula.len) as usize]
    }

    /// The value behind the text of the cell, as plain digits or an ISO date.
    pub fn value<'a>(&'a self, cell: &Cell, dates: Dates) -> Cow<'a, str> {
        match cell.kind {
            Kind::Number => Cow::Owned(number(cell.number)),
            Kind::Date => dates
                .write(cell.number)
                .map_or_else(|| self.shown(cell).into(), Cow::Owned),
            Kind::Text if !self.stored.is_empty() => {
                let position = self.position(cell);
                self.stored
                    .get(&position)
                    .map_or_else(|| self.shown(cell).into(), |text| text.as_str().into())
            }
            _ => self.shown(cell).into(),
        }
    }

    pub(super) fn position(&self, cell: &Cell) -> usize {
        // Rows and headers borrow cells from the sheet. Check the identity
        // before using the offset, so a copy still works by coordinates.
        let offset = std::ptr::from_ref(cell)
            .addr()
            .wrapping_sub(self.cells.as_ptr().addr())
            / size_of::<Cell>();
        if self
            .cells
            .get(offset)
            .is_some_and(|c| std::ptr::eq(c, cell))
        {
            offset
        } else {
            self.cells
                .partition_point(|c| (c.row, c.column) < (cell.row, cell.column))
        }
    }
}

fn number(n: f64) -> String {
    if n.abs() >= 1e16 || (n != 0.0 && n.abs() < 1e-9) {
        format!("{n:e}")
    } else {
        n.to_string()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Dates {
    pub from_1904: bool,
}

impl Dates {
    /// A date, a time or both, as the serial number tells. Durations have no such form.
    pub fn write(self, serial: f64) -> Option<String> {
        if !(0.0..2_958_466.0).contains(&serial) {
            return None;
        }
        let date =
            calamine::ExcelDateTime::new(serial, ExcelDateTimeType::DateTime, self.from_1904);
        let (year, month, day, hour, minute, second, _) = date.to_ymd_hms_milli();
        let clock = format!("{hour:02}:{minute:02}:{second:02}");
        Some(if serial < 1.0 {
            clock
        } else if serial.fract() == 0.0 {
            format!("{year:04}-{month:02}-{day:02}")
        } else {
            format!("{year:04}-{month:02}-{day:02} {clock}")
        })
    }
}

/// The visible part of a workbook.
#[derive(Default)]
pub(crate) struct Book {
    pub sheets: Vec<Sheet>,
    pub looks: Vec<Look>,
    pub dates: Dates,
    pub hidden: HashMap<String, Hidden>,
    /// Bytes of text and of formulas that this can still take.
    text_left: usize,
    code_left: usize,
    /// Per-workbook bound on the extra descriptions of formulas.
    pub(super) description_limit: usize,
    /// Formulas that did not fit.
    pub dropped: usize,
}

impl Book {
    pub(super) fn buffered_bytes(&self) -> usize {
        let mut bytes =
            self.looks.capacity() * size_of::<Look>() + self.sheets.capacity() * size_of::<Sheet>();
        for sheet in &self.sheets {
            bytes += sheet.text.capacity()
                + sheet.code.capacity()
                + sheet.name.capacity()
                + sheet.cells.capacity() * size_of::<Cell>()
                + sheet.formulas.capacity() * size_of::<Formula>()
                + sheet.concealed.capacity() * size_of::<(u32, u32)>()
                + sheet.stored.values().map(String::capacity).sum::<usize>()
                + sheet.merged.capacity() * size_of::<Dimensions>();
            for shape in &sheet.shapes {
                bytes += shape.lines.iter().map(String::capacity).sum::<usize>()
                    + shape.link.as_ref().map_or(0, String::capacity)
                    + shape.range.as_ref().map_or(0, String::capacity);
            }
            for block in &sheet.blocks {
                bytes += block.rows.capacity() * size_of::<u32>();
            }
        }
        for hidden in self.hidden.values() {
            bytes += hidden.rest.capacity()
                + hidden.arrays.capacity() * size_of::<[(u32, u32); 2]>()
                + (hidden.rows.capacity() + hidden.columns.capacity()) * size_of::<u32>();
        }
        bytes
    }

    pub fn new(limit: usize) -> Self {
        // Positions are kept in 32 bits.
        let limit = limit.min(u32::MAX as usize);
        Self {
            text_left: limit,
            code_left: limit,
            description_limit: limit,
            ..Default::default()
        }
    }

    pub fn sheet(&mut self, name: &str, hidden: &Hidden) {
        self.sheets.push(Sheet {
            name: name.into(),
            part: hidden.part.clone(),
            ..Default::default()
        });
    }

    pub fn looks(&mut self, styles: &[Style]) {
        if self.looks.is_empty() {
            self.looks = styles.iter().map(Look::new).collect();
        }
    }

    fn open(&mut self) -> &mut Sheet {
        self.sheets.last_mut().expect("a sheet is being read")
    }

    pub fn formula(&mut self, row: u32, column: u32, text: &str, array_end: Option<(u32, u32)>) {
        let text = text.trim_start_matches('=');
        // The cell keeps its sign of a formula without the text.
        let text = match self.code_left.checked_sub(text.len()) {
            Some(left) => {
                self.code_left = left;
                text
            }
            None => {
                self.dropped += 1;
                ""
            }
        };
        let sheet = self.open();
        sheet.formulas.push(Formula {
            row,
            column,
            array_end,
            at: sheet.code.len() as u32,
            len: text.len() as u32,
        });
        sheet.code.push_str(text);
    }

    pub fn block(&mut self, band: &Band, hidden: &impl Hiding) {
        let sheet = self.open();
        sheet.merged.extend_from_slice(band.merges());
        sheet.blocks.push(Block {
            rows: band.rows.clone(),
            areas: band
                .regions()
                .into_iter()
                .map(|region| Area {
                    columns: (region.left..=region.right)
                        .filter(|&column| !hidden.column(column))
                        .collect(),
                    rows: region.rows(),
                })
                .collect(),
            merges: band.merges().to_vec(),
        });
    }

    /// A cell in reading order, with the text that the sheet shows for it.
    pub fn cell(
        &mut self,
        (row, column): (u32, u32),
        value: &DataRef<'_>,
        style: usize,
        shown: &str,
    ) -> Result<()> {
        self.text_left = self
            .text_left
            .checked_sub(shown.len())
            .ok_or(Error::Limit("max_output_bytes", u32::MAX as usize))?;
        let (kind, number) = match value {
            DataRef::Int(n) => (Kind::Number, *n as f64),
            DataRef::Float(n) => (Kind::Number, *n),
            DataRef::DateTime(date) if !date.is_duration() => (Kind::Date, date.as_f64()),
            DataRef::DateTime(_) | DataRef::DateTimeIso(_) | DataRef::DurationIso(_) => {
                (Kind::Date, f64::NAN)
            }
            DataRef::Bool(_) => (Kind::Flag, 0.0),
            DataRef::Error(_) => (Kind::Error, 0.0),
            DataRef::Empty => (Kind::Missing, 0.0),
            _ => (Kind::Text, 0.0),
        };
        let sheet = self.open();
        let raw = match value {
            DataRef::String(text) => Some(text.as_str()),
            DataRef::SharedString(text) => Some(*text),
            _ => None,
        };
        if let Some(raw) = raw.filter(|raw| *raw != shown) {
            sheet.stored.insert(sheet.cells.len(), raw.into());
        }
        sheet.cells.push(Cell {
            row,
            column,
            style: style as u32,
            kind,
            array: u32::MAX,
            at: sheet.text.len() as u32,
            len: shown.len() as u32,
            number,
        });
        sheet.text.push_str(shown);
        Ok(())
    }

    /// Leaves out the formulas of the sheet that was read last whose cells do not tell them.
    pub fn keep(&mut self, unseen: crate::unseen::Unseen) {
        let sheet = self.open();
        sheet.formulas.retain(|f| unseen.tells((f.row, f.column)));
        sheet.concealed = unseen.cells;
    }

    /// What stands above the cells of the sheet that was read last.
    pub fn shapes(&mut self, shapes: Vec<Shape>) {
        self.open().shapes = shapes;
    }

    /// Which blocks of the document hold the charts of the sheet that was read last.
    pub fn drawn(&mut self, blocks: Range<usize>) {
        self.open().drawn = blocks;
    }

    pub fn close(&mut self, hidden: HashMap<String, Hidden>, from_1904: bool) {
        for sheet in &mut self.sheets {
            sheet.merged.sort_unstable_by_key(|m| (m.start, m.end));
            if hidden
                .get(&sheet.name)
                .is_some_and(|h| !h.arrays.is_empty())
            {
                sheet.arrays();
            }
        }
        self.hidden = hidden;
        self.dates = Dates { from_1904 };
    }

    pub fn look(&self, cell: &Cell) -> Look {
        self.looks
            .get(cell.style as usize)
            .copied()
            .unwrap_or_default()
    }
}
