//! The cells that the visible sheets show, kept while `spreadsheet::xlsx` reads them.
//!
//! The reader of `load()` decides what shows, where a table ends and how a value is written. This
//! keeps its answers, so that passages never say something else than the document does.
use super::formula::Marks;
use crate::{
    bands::{Band, Hiding},
    folders,
    sheet_shapes::Shape,
    visibility::Hidden,
};
use calamine::{DataRef, Dimensions, ExcelDateTimeType, HorizontalAlignment, Style};
use doctwill_core::{
    scripts,
    silent::{clear, cleared as cleared_of},
};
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
    /// A complete calendar date that is displayed as digits alone.
    pub compact_date: bool,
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
    /// The same for all copies of a formula, from the time when the sheets are read. Before that, the
    /// number of the template whose copies have the same one, or 0.
    pub(super) mark: [u32; 2],
}

/// What a style tells about the part a cell plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub bold: bool,
    pub fill: Option<u32>,
    /// Text centred over the empty cells to its right, which Excel treats like a merge.
    pub spread: bool,
    pub indent: u8,
    /// The size of the type in tenths of a point, or 0 where the file gives none.
    pub size: u16,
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
            size: (style.font.as_ref())
                .and_then(|font| font.size)
                .map_or(0, |size| (size * 10.0) as u16),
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
    /// Columns that a person sees side by side, although the sheet has others between.
    pub neighbours: Vec<(u32, u32)>,
    pub areas: Vec<Area>,
    /// In the order of their first cells.
    pub merges: Vec<Dimensions>,
}

#[derive(Default)]
pub(crate) struct Sheet {
    pub name: String,
    pub part: String,
    pub blocks: Vec<Block>,
    /// Table ranges that carry names from earlier visible rows.
    pub continuations: HashMap<[u32; 4], crate::bands::Continuation>,
    pub cells: Vec<Cell>,
    /// In reading order.
    pub formulas: Vec<Formula>,
    /// Where the formulas of each row begin, from the row of the first one on, and where they end.
    /// Nothing before the sheet is closed, or where they lie far apart.
    begins: Vec<u32>,
    /// Cells concealed by a merge or a format, even though their row and column show.
    pub concealed: HashSet<(u32, u32)>,
    /// Merged areas in the order of their first cells.
    merged: Vec<Dimensions>,
    text: String,
    code: String,
    /// Texts that a number format changes on the sheet, by position of the cell.
    stored: HashMap<usize, String>,
    /// What cells with raised or lowered text show, without the tags that `text` has around it.
    plain: HashMap<usize, String>,
    /// Text boxes, other shapes with text, and controls.
    pub shapes: Vec<Shape>,
    /// The blocks of the document that hold the charts of this sheet.
    pub drawn: Range<usize>,
    /// The first row that is missing because a limit is reached.
    pub end: Option<u32>,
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

    /// What the sheet shows for a cell, with tags around raised and lowered text.
    pub fn shown(&self, cell: &Cell) -> &str {
        &self.text[cell.at as usize..(cell.at + cell.len) as usize]
    }

    /// The same where no tag can stand, such as `10³`.
    pub fn plain(&self, cell: &Cell) -> &str {
        if self.plain.is_empty() {
            return self.shown(cell);
        }
        let text = self.plain.get(&self.position(cell));
        text.map_or_else(|| self.shown(cell), String::as_str)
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
        let mut formulas = self.formulas.as_slice();
        if !self.begins.is_empty() {
            let row = row.checked_sub(formulas[0].row)? as usize;
            let [begin, end, ..] = self.begins.get(row..)? else {
                return None;
            };
            formulas = &formulas[*begin as usize..*end as usize];
        }
        let at = formulas.binary_search_by_key(&(row, column), |f| (f.row, f.column));
        at.ok().map(|i| &formulas[i])
    }

    /// Notes where the formulas of each row begin, for they are asked for cell by cell.
    fn begin(&mut self) {
        let place = |f: &Formula| (f.row, f.column);
        let (Some(first), Some(last)) = (self.formulas.first(), self.formulas.last()) else {
            return;
        };
        let (first, rows) = (first.row, last.row.saturating_sub(first.row) as usize + 1);
        if rows / 8 > self.formulas.len() || !self.formulas.is_sorted_by(|a, b| place(a) < place(b))
        {
            return;
        }
        let mut begins = Vec::with_capacity(rows + 1);
        for (i, f) in self.formulas.iter().enumerate() {
            // Rows without any begin where the next one does.
            begins.resize((f.row - first) as usize + 1, i as u32);
        }
        begins.push(self.formulas.len() as u32);
        self.begins = begins;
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
                    .map_or_else(|| self.plain(cell).into(), |text| text.as_str().into())
            }
            _ => self.plain(cell).into(),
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

pub(super) fn number(n: f64) -> String {
    // Whole numbers are the usual ones, and quicker to write as such. Zero can have a minus.
    let whole = n as i64;
    if whole != 0 && whole as f64 == n && whole.unsigned_abs() < 1 << 53 {
        return whole.to_string();
    }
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
        if !crate::display::DAYS.contains(&serial) {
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
    /// The bytes of text so far, and those of formulas that this can still take.
    used: usize,
    code_left: usize,
    /// Per-workbook bound on the extra descriptions of formulas.
    pub(super) description_limit: usize,
    /// Formulas that did not fit.
    pub dropped: usize,
    /// Whether a cell has raised or lowered text, so that there are tags in the texts.
    pub tagged: bool,
    /// How many signs of the cells no viewer shows.
    pub silent: usize,
}

impl Book {
    /// After the packets are written only the cell views need the book. Release
    /// the layout and XML while the result waits for a consumer, before building
    /// its Python dictionaries. Formula positions still identify cached results.
    pub(super) fn keep_evidence(&mut self) {
        self.hidden = HashMap::new();
        self.looks = Vec::new();
        for sheet in &mut self.sheets {
            sheet.blocks = Vec::new();
            sheet.merged = Vec::new();
            sheet.concealed = HashSet::new();
            sheet.shapes = Vec::new();
        }
    }

    pub(super) fn buffered_bytes(&self) -> usize {
        let mut bytes =
            self.looks.capacity() * size_of::<Look>() + self.sheets.capacity() * size_of::<Sheet>();
        for sheet in &self.sheets {
            bytes += sheet.text.capacity()
                + sheet.code.capacity()
                + sheet.name.capacity()
                + sheet.cells.capacity() * size_of::<Cell>()
                + sheet.formulas.capacity() * size_of::<Formula>()
                + sheet.begins.capacity() * size_of::<u32>()
                + sheet.concealed.capacity() * size_of::<(u32, u32)>()
                + (sheet.stored.values().chain(sheet.plain.values()))
                    .map(String::capacity)
                    .sum::<usize>()
                + sheet.merged.capacity() * size_of::<Dimensions>();
            bytes += sheet.continuations.capacity()
                * size_of::<([u32; 4], crate::bands::Continuation)>();
            for entry in sheet.continuations.values() {
                bytes += entry.rows.capacity() * size_of::<u32>()
                    + entry.fields.capacity() * size_of::<(u32, String)>()
                    + entry
                        .fields
                        .iter()
                        .map(|(_, s)| s.capacity())
                        .sum::<usize>();
            }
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
                + hidden.rows.capacity() * size_of::<u32>()
                + hidden.columns.size();
        }
        bytes
    }

    pub fn new(limit: usize) -> Self {
        // Positions are kept in 32 bits.
        let limit = limit.min(u32::MAX as usize);
        Self {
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

    /// `array_end` is the last cell that an array formula fills. Where a merged area hides the first
    /// one, the result shows further on, and that can be outside of what the formula fills.
    pub fn formula(
        &mut self,
        (row, column): (u32, u32),
        text: &str,
        array_end: Option<(u32, u32)>,
        template: u32,
    ) {
        let array_end = array_end.map(|end| match row <= end.0 && column <= end.1 {
            true => end,
            false => (row, column),
        });
        let text = folders::formula(text.trim_start_matches('='));
        // The cell keeps its sign of a formula without the text.
        let (text, template) = match self.code_left.checked_sub(text.len()) {
            Some(left) => {
                self.code_left = left;
                let whole = matches!(text, Cow::Borrowed(_));
                (&*text, if whole { template } else { 0 })
            }
            None => {
                self.dropped += 1;
                ("", 0)
            }
        };
        let sheet = self.open();
        sheet.formulas.push(Formula {
            row,
            column,
            array_end,
            at: sheet.code.len() as u32,
            len: text.len() as u32,
            mark: [template, 0],
        });
        sheet.code.push_str(text);
    }

    pub fn continuations(&mut self, bands: &[Band]) {
        let sheet = self.open();
        sheet.continuations = crate::bands::continuations(bands, |r, c| {
            sheet.at(r, c).map_or("", |cell| sheet.plain(cell))
        });
    }

    pub fn block(&mut self, band: &Band, hidden: &impl Hiding) {
        let sheet = self.open();
        sheet.merged.extend_from_slice(band.merges());
        let mut merges = band.merges().to_vec();
        merges.sort_unstable_by_key(|m| m.start);
        sheet.blocks.push(Block {
            rows: band.rows.clone(),
            neighbours: band.neighbours(hidden),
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
            merges,
        });
    }

    /// The bytes that the texts of the cells take so far.
    pub fn used(&self) -> usize {
        self.used
    }

    /// Takes back the cells of the sheet that is being read, to read them again.
    pub fn again(&mut self) {
        let sheet = self.open();
        let used = std::mem::take(&mut sheet.text).len();
        (sheet.cells, sheet.blocks) = Default::default();
        (sheet.merged, sheet.stored, sheet.plain) = Default::default();
        self.used -= used;
    }

    /// Ends the sheet that is being read above this row.
    pub fn end(&mut self, row: u32) {
        let sheet = self.open();
        sheet.formulas.retain(|formula| formula.row < row);
        sheet.end = Some(row);
    }

    /// Where the formulas of the sheet that is being read stand.
    pub fn formulas(&self) -> impl Iterator<Item = (u32, u32)> {
        let sheet = self.sheets.last().expect("a sheet is being read");
        sheet.formulas.iter().map(|f| (f.row, f.column))
    }

    /// A cell in reading order, with the text that the sheet shows for it. Both can have
    /// [marks](scripts) around raised and lowered text. The caller sees to it that all texts together
    /// stay below 4 GiB.
    pub fn cell(
        &mut self,
        (row, column): (u32, u32),
        value: &DataRef<'_>,
        style: usize,
        shown: &str,
    ) -> &mut Cell {
        let raw = match value {
            DataRef::String(text) => Some(text.as_str()),
            DataRef::SharedString(text) => Some(*text),
            _ => None,
        };
        let cleared = clear(shown, |_| self.silent += 1);
        let shown = cleared.as_deref().unwrap_or(shown);
        let raw = raw.map(cleared_of);
        let text = match raw {
            Some(_) => scripts::tagged(shown),
            None => shown.into(),
        };
        let plain = matches!(text, Cow::Owned(_)).then(|| scripts::plain(shown).into_owned());
        self.used += text.len();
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
        self.tagged |= plain.is_some();
        let sheet = self.open();
        if let Some(raw) = raw.filter(|raw| *raw != shown) {
            let raw = scripts::plain(&raw).into_owned();
            sheet.stored.insert(sheet.cells.len(), raw);
        }
        if let Some(plain) = plain {
            sheet.plain.insert(sheet.cells.len(), plain);
        }
        sheet.cells.push(Cell {
            row,
            column,
            style: style as u32,
            kind,
            compact_date: false,
            array: u32::MAX,
            at: sheet.text.len() as u32,
            len: text.len() as u32,
            number,
        });
        sheet.text.push_str(&text);
        sheet.cells.last_mut().unwrap()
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
        let marks = Marks::default();
        for sheet in &mut self.sheets {
            let mut templates: Vec<Option<[u32; 2]>> = Vec::new();
            for formula in &mut sheet.formulas {
                let text = &sheet.code[formula.at as usize..][..formula.len as usize];
                let mark = || marks.of(text, (formula.row, formula.column));
                let template = formula.mark[0] as usize;
                if template >= templates.len() {
                    templates.resize(template + 1, None);
                }
                formula.mark = match template {
                    0 => mark(),
                    template => *templates[template].get_or_insert_with(mark),
                };
            }
            sheet.merged.sort_unstable_by_key(|m| (m.start, m.end));
            if hidden
                .get(&sheet.name)
                .is_some_and(|h| !h.arrays.is_empty())
            {
                sheet.arrays();
            }
            sheet.begin();
        }
        self.hidden = hidden;
        self.dates = Dates { from_1904 };
    }

    /// A text of the passages where no tag can stand, as in the name of a column. A name beside its
    /// value has this form too: many of them share a row, and the evidence says it in the same way.
    pub fn untagged(&self, text: String) -> String {
        match self.tagged {
            true => scripts::plain_of(&text).into_owned(),
            false => text,
        }
    }

    /// The same in the words to search for.
    pub fn typed(&self, text: String) -> String {
        match self.tagged {
            true => scripts::typed_of(&text).into_owned(),
            false => text,
        }
    }

    pub fn look(&self, cell: &Cell) -> Look {
        self.looks
            .get(cell.style as usize)
            .copied()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_formula_of_a_cell_is_found_by_its_row() {
        let mut random = 3_u64;
        let mut next = |below: u32| {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (random >> 33) as u32 % below
        };
        let mut found = [0; 3];
        for round in 0..300 {
            let mut book = Book::new(1 << 20);
            book.sheet("A", &Hidden::default());
            // Dense ones, ones with many empty rows, and one that is out of order.
            let (rows, share) = [(12, 2), (90, 40), (3000, 60)][round % 3];
            let top = next(5);
            let mut places: Vec<_> = (top..top + rows)
                .flat_map(|row| (0..6).map(move |column| (row, column)))
                .filter(|_| next(share) == 0)
                .collect();
            if round % 50 == 0 && places.len() > 1 {
                places.swap(0, 1);
            }
            for (i, &(row, column)) in places.iter().enumerate() {
                book.formula((row, column), &format!("={i}"), None, 0);
            }
            book.close(HashMap::new(), false);
            let sheet = &book.sheets[0];
            let sorted = places.is_sorted();
            found[0] += usize::from(!sheet.begins.is_empty());
            found[1] += usize::from(sheet.begins.is_empty() && sorted && !places.is_empty());
            found[2] += usize::from(!sorted);
            for row in (0..top + 14).chain((0..40).map(|_| next(3100))) {
                for column in 0..8 {
                    let at = places.binary_search(&(row, column)).ok();
                    let formula = sheet.formula(row, column);
                    let told = formula.map(|formula| sheet.expression(formula).to_owned());
                    assert_eq!(told, at.map(|at| at.to_string()), "{row} {column}");
                }
            }
        }
        assert!(found[0] > 100 && found[1] > 50 && found[2] > 0, "{found:?}");
    }

    #[test]
    fn whole_numbers_are_written_like_any_other() {
        let plain = |n: f64| match n.abs() >= 1e16 || (n != 0.0 && n.abs() < 1e-9) {
            true => format!("{n:e}"),
            false => n.to_string(),
        };
        let mut random = 1_u64;
        for _ in 0..20_000 {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let whole = ((random as i64) >> (random % 60)) as f64;
            for n in [whole, whole + 0.5, whole / 100.0, f64::from_bits(random)] {
                assert_eq!(number(n), plain(n), "{n:?}");
            }
        }
        let two_53 = 9_007_199_254_740_992.0;
        for n in [
            0.0,
            1.0,
            1e3,
            1e15,
            two_53 - 1.0,
            two_53,
            two_53 + 2.0,
            1e16,
            1e19,
            1e300,
        ] {
            assert_eq!([number(n), number(-n)], [plain(n), plain(-n)]);
        }
        assert_eq!([number(-0.0), number(-7.0)], ["-0", "-7"]);
        for n in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(number(n), plain(n));
        }
    }
}
