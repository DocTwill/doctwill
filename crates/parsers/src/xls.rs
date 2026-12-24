//! Legacy Excel worksheets, laid out like XLSX ones. office_oxide reads the cells and the XF of
//! each, and `xls_records` what the file says about the look of them. Without that a time shows as a
//! fraction, a number with seventeen digits, and hidden rows and columns show at all. Cells that show
//! nothing of what they hold follow the rule of XLSX worksheets.
//!
//! Only what the records prove to show is told. What damaged records leave open stays out, and a
//! warning says so.
#[path = "xls_charts.rs"]
mod charts;
#[path = "xls_notes.rs"]
mod notes;
use super::{
    bands::{self, Band, Bands, Bold, Hiding, Names, Writer},
    display::{self, Style},
    merged_start::{Moved, put_back, uncover},
    room::{self, Budget, End, Gauge},
    sheet_links::Links,
    unseen::Unseen,
    visibility::left_out,
    xls_book::{inventory::Inventory, plots::Plots},
    xls_pages::Page,
    xls_records::{Codes, Records, Shown, style},
};
use calamine::{DataRef, Dimensions};
use doctwill_core::{Builder, Result, scripts};
use office_oxide::{
    ir::{Element, Image, InlineContent, Paragraph, Section},
    xls::{CellValue, Sheet, XlsDocument},
};
use ooxml_numfmt::{DateSystem, FormatOptions};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, HashMap},
};

/// Whether a cell shows something.
fn filled(value: &CellValue) -> bool {
    match value {
        CellValue::Empty => false,
        CellValue::String(s) => !s.trim().is_empty(),
        _ => true,
    }
}

/// How the cells of a workbook show.
struct Looks {
    options: FormatOptions,
    page: Page,
    codes: Codes,
    /// The number formats in use. Each is read when the first cell asks for it, for most
    /// workbooks have formats for cells that they do not hold.
    styles: Vec<(u16, OnceCell<Option<Style>>)>,
    /// For each XF the place of its style, and whether its font is bold. Without such a table every
    /// number shows as it is.
    xf: Option<Vec<Option<(usize, bool)>>>,
}

impl Looks {
    fn new(records: &mut Records) -> Self {
        let mut slots = HashMap::new();
        let mut styles = Vec::new();
        let mut slot = |format: u16| {
            *slots.entry(format).or_insert_with(|| {
                styles.push((format, OnceCell::new()));
                styles.len() - 1
            })
        };
        let looks = records.looks.as_ref().map(|looks| {
            let looks = looks.iter();
            let looks = looks.map(|look| look.map(|(format, bold)| (slot(format), bold)));
            looks.collect()
        });
        Self {
            options: FormatOptions {
                date_system: match records.date1904 {
                    true => DateSystem::Date1904,
                    false => DateSystem::Date1900,
                },
                ..Default::default()
            },
            page: records.page,
            codes: std::mem::take(&mut records.codes),
            styles,
            xf: looks,
        }
    }

    /// The style of a cell and whether its text is bold, or nothing when the file does not say it.
    fn of(&self, sheet: &Sheet, row: usize, column: usize) -> Option<(&Style, bool)> {
        if self.xf.is_none() {
            return Some((&Style::General, false));
        }
        let id = *sheet.xf.get(row)?.get(column)?;
        self.by_id(id)
    }

    fn by_id(&self, id: u16) -> Option<(&Style, bool)> {
        let Some(xf) = &self.xf else {
            return Some((&Style::General, false));
        };
        let (slot, bold) = (*xf.get(usize::from(id))?)?;
        let (format, look) = &self.styles[slot];
        let look = look.get_or_init(|| style(*format, &self.codes));
        Some((look.as_ref()?, bold))
    }

    /// What a cell shows, and the value behind it if `stored` asks for that. Nothing for a cell
    /// that keeps its value to itself.
    fn text(
        &self,
        unseen: &mut Unseen,
        sheet: &Sheet,
        (row, column): (usize, usize),
        value: &CellValue,
        stored: bool,
    ) -> Option<(String, Option<String>)> {
        let at = (row as u32, column as u32);
        let (style, _) = self.of(sheet, row, column)?;
        let read;
        let cell = match value {
            // Excel shows this error for bits that are no number.
            CellValue::Number(n) if !n.is_finite() => {
                return (!unseen.below(at)).then(|| ("#NUM!".to_owned(), None));
            }
            CellValue::Number(n) => DataRef::Float(*n),
            CellValue::String(s) => {
                read = self.page.text(s);
                DataRef::SharedString(&read)
            }
            CellValue::Bool(b) => DataRef::Bool(*b),
            // No format hides an error.
            error => return (!unseen.below(at)).then(|| (error.as_text(), None)),
        };
        let text = unseen.text(at, Some(&cell), 0, Some(style), &self.options)?;
        let stored = stored.then(|| display::stored(&cell, Some(style), &self.options, &text));
        Some((text, stored.flatten()))
    }

    /// Reads which of these rows show bold text.
    fn bold(&self, sheet: &Sheet, shown: &Shown, mut bold: Bold) -> Bold {
        for r in bold.rows() {
            let row = sheet.rows.get(r as usize).map_or(&[][..], Vec::as_slice);
            for (c, value) in row.iter().enumerate() {
                if filled(value)
                    && !shown.column(c as u32)
                    && let Some((_, heavy)) = self.of(sheet, r as usize, c)
                {
                    bold.add(r, heavy);
                }
            }
        }
        bold
    }
}

/// Says that damaged records cost a part of the workbook.
fn lost(out: &mut Builder, what: String) {
    out.warn(what);
    out.field("incomplete", true);
}

/// A copy of a sheet with the first cells of these merged areas where the areas begin to show, and
/// the first cells of those that have something below them there.
fn uncovered(sheet: &Sheet, spans: &mut [Dimensions], moved: &Moved) -> (Sheet, Vec<(u32, u32)>) {
    /// The cell at a place. The rows end with their last filled cell.
    fn at<T: Clone + Default>(rows: &mut Vec<Vec<T>>, (row, column): (u32, u32)) -> &mut T {
        let (row, column) = (row as usize, column as usize);
        rows.resize(rows.len().max(row + 1), Vec::new());
        let cells = &mut rows[row];
        cells.resize(cells.len().max(column + 1), T::default());
        &mut cells[column]
    }
    let mut copy = Sheet {
        rows: sheet.rows.clone(),
        xf: sheet.xf.clone(),
        ..Default::default()
    };
    let (mut below, mut bare) = (Vec::new(), HashMap::new());
    for (&first, &place) in moved {
        let look = std::mem::take(at(&mut copy.xf, first));
        let value = std::mem::take(at(&mut copy.rows, first));
        bare.extend((!filled(&value)).then_some((place, first)));
        *at(&mut copy.xf, place) = look;
        let covered = std::mem::replace(at(&mut copy.rows, place), value);
        below.extend(filled(&covered).then_some(first));
    }
    put_back(spans, &bare);
    (copy, below)
}

/// A copy of a sheet with marks around the raised and lowered letters in its cells, if there are any.
/// office_oxide reads the texts without the fonts in them.
fn marked(records: &Records, index: usize, sheet: &Sheet) -> Option<Sheet> {
    let mut texts = records.marked(index).peekable();
    texts.peek()?;
    let mut copy = Sheet {
        rows: sheet.rows.clone(),
        xf: sheet.xf.clone(),
        merged_cells: sheet.merged_cells.clone(),
        ..Default::default()
    };
    for (row, column, text) in texts {
        let cell = copy.rows.get_mut(row).and_then(|row| row.get_mut(column));
        // Both read the same letters, or else the fonts say nothing about these.
        if let Some(CellValue::String(own)) = cell
            && scripts::parts(text)
                .flat_map(|(_, part)| part.chars())
                .eq(own.chars())
        {
            text.clone_into(own);
        }
    }
    Some(copy)
}

/// Writes the tables of a worksheet.
fn table(
    out: &mut Builder,
    looks: &Looks,
    budget: &mut Budget,
    sheet: &Sheet,
    name: &str,
    shown: &Shown,
    behind: &dyn Fn() -> usize,
) -> Result<(Unseen, Option<u32>)> {
    let mut spans = bands::apart(out, name, merges(sheet));
    let moved = uncover(&mut spans, shown);
    let mut links = Links::default();
    for link in &shown.links {
        let [top, bottom, left, right] = link.area;
        let area = Dimensions {
            start: (top, left),
            end: (bottom, right),
        };
        if let Some(address) = link.outside().filter(|_| top <= bottom && left <= right) {
            links.add(area, &address);
        }
    }
    for (&from, &to) in &moved {
        links.follow(from, to);
    }
    let copy;
    let (sheet, below) = match moved.is_empty() {
        true => (sheet, Vec::new()),
        false => {
            let (uncovered, below) = uncovered(sheet, &mut spans, &moved);
            copy = uncovered;
            (&copy, below)
        }
    };
    let mut bands = Bands::default();
    let mut unknown = 0;
    let (before, mut end) = (budget.cells, None);
    let mut gauge = Gauge::cells(&out.limits, before);
    for (r, cells) in sheet.rows.iter().enumerate() {
        let row = r as u32;
        if end.is_some() {
            break;
        }
        if !cells.iter().any(filled) {
            continue;
        }
        bands.reached(row, shown);
        if shown.row(row) {
            bands.hidden_row(row);
            continue;
        }
        for (c, value) in cells.iter().enumerate() {
            let column = c as u32;
            if !filled(value) {
                continue;
            }
            if shown.column(column) {
                bands.hidden_column(row, column);
                continue;
            }
            let Some((style, _)) = looks.of(sheet, r, c) else {
                unknown += 1;
                continue;
            };
            let kind = match value {
                CellValue::String(s) => bands::Value::Text(s),
                CellValue::Number(n) if style.date() => bands::Value::Date(n.to_bits()),
                CellValue::Number(n) => bands::Value::Number(*n),
                _ => bands::Value::Other,
            };
            bands.cell(row, column, kind);
            budget.cells += 1;
            end = gauge.end(budget.cells, row, behind);
            if end.is_some() {
                break;
            }
        }
    }
    if unknown > 0 {
        let cells = match unknown {
            1 => "a cell".to_owned(),
            n => format!("{n} cells"),
        };
        lost(
            out,
            format!("Left out {cells} of sheet {name} whose number format cannot be read."),
        );
    }
    let (rows, columns) = bands.concealed();
    let mut bands = bands.finish();
    if let Some(end) = end {
        bands::cut(&mut bands, end.row);
    }
    let bands = bands::merge(bands, spans.clone(), shown, &mut budget.merged)?;
    let bold = looks.bold(sheet, shown, bands::undecided(&bands, shown));
    let mut bands = bands::join(bands, shown, &bold, &mut budget.spare);
    bands::attach(&mut bands, shown, budget.remaining, &mut budget.spare);
    budget.remaining = (bands.iter()).fold(budget.remaining, |n, b| n.saturating_sub(b.area()));
    let ((unseen, held), end) = room::sheet(out, end, &mut budget.links, |out, end, catalog| {
        if let Some(end) = end {
            bands::cut(&mut bands, end.row);
        }
        if let Some(full) = bands::fit(&mut bands, out, behind) {
            *end = Some(full);
        }
        let mut unseen = Unseen::new(spans.clone(), Vec::new());
        for &first in &below {
            if end.is_none_or(|end| moved[&first].0 < end.row) {
                unseen.under(first);
            }
        }
        let written = (looks, sheet, &links, catalog);
        self::written(out, written, name, shown, &bands, unseen, behind)
    })?;
    if let Some(end) = end {
        budget.cells = before + held;
        budget.lost.rows(name, end);
    }
    left_out(out, "rows", rows);
    left_out(out, "columns", columns);
    unseen.report(out, name, true);
    Ok((unseen, end.map(|end| end.row)))
}

/// Writes the tables of a sheet. Returns what they keep to themselves and how many cells they hold
/// or, where a limit is reached, the row that the sheet has to end with.
#[allow(clippy::too_many_arguments)]
fn written(
    out: &mut Builder,
    (looks, sheet, links, catalog): (&Looks, &Sheet, &Links, &mut crate::sheet_links::Catalog),
    name: &str,
    shown: &Shown,
    bands: &[Band],
    mut unseen: Unseen,
    behind: &dyn Fn() -> usize,
) -> Result<std::result::Result<(Unseen, usize), End>> {
    let mut names = Names::default();
    let mut held = 0;
    let mut gauge = Gauge::bytes(&out.limits, out.doc.content.len());
    for band in bands {
        let mut writer = Writer::new(out, name, band)?;
        for &r in &band.rows {
            let mut room = out.limits.max_output_bytes;
            let mut values = Vec::new();
            let first = catalog.len();
            let row = sheet.rows.get(r as usize).map_or(&[][..], Vec::as_slice);
            for (c, value) in row.iter().enumerate() {
                if !filled(value) || shown.column(c as u32) {
                    continue;
                }
                let (at, cells) = ((r as usize, c), out.include_table_cells);
                held += 1;
                let Some((text, stored)) = looks.text(&mut unseen, sheet, at, value, cells) else {
                    continue;
                };
                links.record(catalog, name, (r, c as u32), &text);
                let text = if out.plain_cells {
                    text
                } else {
                    links.on((r, c as u32), text)
                };
                let Some(rest) = room.checked_sub(text.len()) else {
                    return Ok(Err(gauge.full(r)));
                };
                room = rest;
                values.push((c as u32, text, stored));
            }
            if let Some(end) = writer.fits(out, &mut values, &mut gauge, r, behind)? {
                return Ok(Err(end));
            }
            writer.locate(out, catalog.since(first));
        }
        if let Some(end) = writer.ends(out, &mut names, &gauge)? {
            return Ok(Err(end));
        }
    }
    Ok(Ok((unseen, held)))
}

fn merges(sheet: &Sheet) -> Vec<Dimensions> {
    let merges = sheet.merged_cells.iter().copied();
    merges
        .filter(|&(top, bottom, left, right)| top <= bottom && left <= right)
        .map(|(top, bottom, left, right)| Dimensions {
            start: (top.into(), left.into()),
            end: (bottom.into(), right.into()),
        })
        .filter(|span| span.end.1 < bands::MAX_COLUMNS)
        .collect()
}

/// The text of a paragraph that has one only.
fn plain(paragraph: &Paragraph) -> Option<&str> {
    match paragraph.content.as_slice() {
        [InlineContent::Text(span)] => Some(&span.text),
        _ => None,
    }
}

/// Moves the pictures, which office_oxide puts behind the last sheet, to the sheets that show them.
/// It does not know those of the workbooks before Excel 97.
fn pictures(records: &Records, sections: &mut [Section]) {
    let mut images = Vec::new();
    for section in sections.iter_mut() {
        let found = section
            .elements
            .extract_if(.., |element| matches!(element, Element::Image(_)));
        images.extend(found);
    }
    let places = match images.is_empty() {
        true => HashMap::new(),
        false => records.pictures(),
    };
    for element in images {
        if let Element::Image(image) = &element
            && let Some(&sheet) = image.data.as_deref().and_then(|data| places.get(data))
            && let Some(section) = sections.get_mut(sheet)
        {
            section.elements.push(element);
        }
    }
    for (sheet, data) in records.own_pictures() {
        if let Some(section) = sections.get_mut(sheet) {
            section.elements.push(Element::Image(Image {
                data: Some(data.to_vec()),
                ..Image::default()
            }));
        }
    }
}

/// The sections that office_oxide makes of a workbook: one for each sheet, in their order.
pub(super) struct Sheets<'a> {
    book: &'a XlsDocument,
    names: Vec<String>,
    records: Records,
    formulas: Option<Inventory>,
    projection: Option<(Unseen, Option<u32>)>,
    looks: Looks,
    budget: Budget,
    /// For each sheet the notes and other texts that did not fit
    notes: BTreeMap<usize, (usize, room::Limit)>,
    /// The workbook until the first chart is read, and then its charts.
    file: Option<bytes::Bytes>,
    plots: Option<Plots>,
    ahead: charts::Ahead,
    /// The first table of the sheet at hand, and the bytes of all notes that an index got.
    first: usize,
    heard: usize,
}

impl<'a> Sheets<'a> {
    pub fn new(
        out: &mut Builder,
        mut records: Records,
        book: &'a XlsDocument,
        file: Option<bytes::Bytes>,
        formulas: Option<Inventory>,
        sections: &mut Vec<Section>,
    ) -> Self {
        // A last section holds the texts of all charts, each below a heading. They come with their
        // charts. What it says about the whole workbook stays.
        let texts = book.chart_text().len();
        if texts > 0
            && let Some(charts) = sections.pop()
            && let Some(last) = sections.last_mut()
        {
            last.elements
                .extend(charts.elements.into_iter().skip(2 * texts));
        }
        if records.cut {
            lost(
                out,
                "The workbook ends early. What follows is missing.".into(),
            );
        }
        if records.unsure {
            lost(
                out,
                "Left out pictures and charts: the workbook does not say clearly whether they show."
                    .into(),
            );
        }
        pictures(&records, sections);
        left_out(out, "pictures", records.unseen());
        for title in sections
            .iter_mut()
            .filter_map(|section| section.title.as_mut())
        {
            *title = records.page.text(title).into_owned();
        }
        let names = (book.sheets.iter()).map(|sheet| records.page.text(&sheet.name).into_owned());
        Self {
            book,
            names: names.collect(),
            formulas,
            projection: None,
            looks: Looks::new(&mut records),
            budget: Budget::new(&out.limits),
            notes: BTreeMap::new(),
            file,
            plots: None,
            ahead: charts::Ahead::default(),
            first: 0,
            heard: 0,
            records,
        }
    }

    /// Takes out of a section what its sheet hides, apart from its cells. False when nothing of the
    /// section may be told.
    pub fn strip(&self, out: &mut Builder, index: usize, section: &mut Section) -> bool {
        let Some(sheet) = self.book.sheets.get(index) else {
            return !section.elements.is_empty();
        };
        let shown = self.records.sheets.get(index);
        let Some((shown, true)) = shown.and_then(|shown| Some((shown, shown.open?))) else {
            match shown.and_then(|shown| shown.open) {
                Some(_) => left_out(out, "sheets", 1),
                None => lost(
                    out,
                    "Left out a sheet: the file does not say whether it is hidden.".into(),
                ),
            }
            return false;
        };
        let name = &self.names[index];
        if shown.short_cells {
            lost(
                out,
                format!("A cell record on sheet {name} is cut short. Some values may be missing."),
            );
        }
        if let Some(what) = shown.unclear {
            lost(
                out,
                format!(
                    "Left out the contents of sheet {name}: it hides {what}, and the file does not say which."
                ),
            );
        } else if shown.lost {
            lost(
                out,
                format!(
                    "Left out rows or columns of sheet {name}: their records do not say whether they show."
                ),
            );
        }
        // The texts of a sheet that is a chart itself come with that chart.
        let texts = sheet.chart_text.len().min(section.elements.len());
        section.elements.drain(..texts);
        section.elements.retain(|element| match element {
            Element::Table(_) => shown.unclear.is_none(),
            // See `Sheets::notes`.
            Element::Endnote(_) => false,
            // office_oxide says where it cut a table short. The one that is written here is whole.
            Element::Paragraph(paragraph) => !plain(paragraph).is_some_and(|text| {
                text.starts_with('[')
                    && (text.ends_with(" rows]") && text.contains(" worksheet truncated at ")
                        || text.ends_with(" too many overlapping ranges]"))
            }),
            _ => true,
        });
        true
    }

    /// Writes the title of a sheet. False where there is no room for it, nor for the sheets behind.
    pub fn title(
        &mut self,
        out: &mut Builder,
        index: usize,
        write: impl FnOnce(&mut Builder) -> Result<()>,
    ) -> Result<bool> {
        self.first = out.doc.tables.len();
        let name = self.names.get(index).map_or("", String::as_str);
        let sheets = self.records.sheets.get(index..).unwrap_or_default();
        let count = sheets.iter().filter(|sheet| sheet.open == Some(true));
        self.budget.lost.title(out, name, count.count(), write)
    }

    /// Writes something of a sheet that is no table.
    pub fn beside(
        &mut self,
        out: &mut Builder,
        index: usize,
        write: impl FnOnce(&mut Builder) -> Result<()>,
    ) -> Result<()> {
        if let Some(limit) = room::whole(out, write)? {
            self.notes.entry(index).or_insert((0, limit)).0 += 1;
        }
        Ok(())
    }

    /// Says what there was no room for.
    pub fn report(&mut self, out: &mut Builder) {
        for (index, (count, limit)) in std::mem::take(&mut self.notes) {
            let name = self.names.get(index).map_or("", String::as_str);
            room::missing(out, "note", &format!("sheet {name}"), count, limit);
        }
        std::mem::take(&mut self.budget.lost).report(out);
        self.budget.links.finish(out);
        if let Some(formulas) = self.formulas.take() {
            formulas.finish(out);
        }
    }

    /// Writes the tables of a sheet in place of the one that office_oxide made.
    pub fn write(&mut self, out: &mut Builder, index: usize) -> Result<()> {
        let sheet = self.book.sheets.get(index);
        match sheet.zip(self.records.sheets.get(index)) {
            Some((sheet, shown)) => {
                let name = &self.names[index];
                let marked = marked(&self.records, index, sheet);
                let sheet = marked.as_ref().unwrap_or(sheet);
                let (sheets, records) = (&self.book.sheets, &self.records);
                let behind = || {
                    let rows = sheets[index + 1..].iter().flat_map(|sheet| &sheet.rows);
                    let cells: usize = rows.map(|cells| cells.len() + 1).sum();
                    // A chart can have a table of a thousand rows.
                    let charts = |i| 1_000 * records.plotted(i).count();
                    let texts = |i| records.captions(i).visible.len();
                    let more = (index..sheets.len()).map(|i| texts(i) + charts(i) + 1);
                    // As many bytes as one of them takes in a file at least.
                    26 * (cells + more.sum::<usize>() - 1)
                };
                let (unseen, end) = table(
                    out,
                    &self.looks,
                    &mut self.budget,
                    sheet,
                    name,
                    shown,
                    &behind,
                )?;
                if self.formulas.is_some() && shown.formulas > 0 {
                    self.projection = Some((unseen, end));
                }
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// A sheet with only uncalculated formulas need not have a table of stored
    /// values. In that case the formulas' own records tell how the cells look.
    pub fn expressions(&mut self, direct: Option<&mut crate::workbook::XlsFormulas>, index: usize) {
        let (Some(reader), Some(shown), Some(sheet)) = (
            &mut self.formulas,
            self.records.sheets.get(index),
            self.book.sheets.get(index),
        ) else {
            return;
        };
        if shown.formulas == 0 {
            return;
        }
        let (unseen, end) = self
            .projection
            .take()
            .unwrap_or_else(|| (Unseen::new(Vec::new(), Vec::new()), None));
        let mut empty = Unseen::new(merges(sheet), Vec::new());
        reader.sheet(
            direct,
            index,
            &self.names[index],
            shown,
            &unseen,
            |at, id, uncached| {
                if end.is_some_and(|end| at.0 >= end) {
                    return false;
                }
                if uncached {
                    let Some((style, _)) = self.looks.by_id(id) else {
                        return false;
                    };
                    return empty
                        .text(at, None, 0, Some(style), &self.looks.options)
                        .is_some();
                }
                self.looks.of(sheet, at.0 as usize, at.1 as usize).is_some()
            },
        );
    }

    /// Text boxes can be the only content of a worksheet.
    pub fn shapes(&self, out: &mut Builder, index: usize) -> Result<()> {
        let Some(name) = self.names.get(index) else {
            return Ok(());
        };
        let captions = self.records.captions(index);
        left_out(out, "shapes", captions.hidden);
        if captions.lost != 0 {
            let what = match captions.lost {
                1 => "a shape".to_owned(),
                n => format!("{n} shapes"),
            };
            lost(
                out,
                format!(
                    "Left out text of {what} on sheet {name} because the drawing records are incomplete or inconsistent."
                ),
            );
        }
        crate::sheet_shapes::emit(out, None, name, captions.visible)
    }

    /// Analyze legacy VBA macros embedded in `_VBA_PROJECT_CUR/`, mapping only visible sheets.
    pub fn workflows(&self, out: &mut Builder, bytes: &[u8], with_source: bool) {
        let visible: Vec<(String, Option<String>)> = self
            .names
            .iter()
            .zip(&self.records.sheets)
            .filter(|(_, shown)| shown.open == Some(true))
            .map(|(name, shown)| (name.clone(), shown.code_name.clone()))
            .collect();
        crate::workflows::inspect_xls(
            out,
            bytes,
            self.records.workbook_code_name.as_deref(),
            &visible,
            self.records.macro_sheets,
            with_source,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_format_is_read_when_a_cell_has_it() {
        let mut records = Records::default();
        records.looks = Some(vec![
            Some((0, false)),
            Some((164, true)),
            Some((165, false)),
            None,
            Some((164, false)),
        ]);
        records.codes = Codes::from([(164, Some("0.0".into())), (165, None)]);
        let looks = Looks::new(&mut records);
        let sheet = Sheet {
            xf: vec![vec![1, 4, 2, 3, 9]],
            ..Default::default()
        };
        let read = || {
            let read = looks.styles.iter().filter(|(_, look)| look.get().is_some());
            read.map(|(format, _)| *format).collect::<Vec<_>>()
        };
        assert!(read().is_empty());
        let shows = |column| {
            let (style, bold) = looks.of(&sheet, 0, column)?;
            let text = display::text(&DataRef::Float(2.25), Some(style), &looks.options);
            Some((text, bold))
        };
        assert_eq!(shows(0), Some(("2.3".into(), true)));
        assert_eq!(shows(1), Some(("2.3".into(), false)));
        assert_eq!(read(), [164]);
        // A format that the file does not give, a style that is cut short, one that is not there and
        // a cell without one say nothing.
        assert_eq!([2, 3, 4, 5].map(shows), [None, None, None, None]);
        assert_eq!(read(), [164, 165]);
    }
}
