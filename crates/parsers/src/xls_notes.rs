//! The notes on the cells of an old workbook.
//!
//! Excel shows a note only to somebody who points at its cell. So the text of a workbook leaves the
//! notes out and counts them, as it does for later workbooks, and an index gets each one behind the
//! name of its cell.
use super::{Looks, Sheets, marked, merges};
use crate::{
    bands::Hiding,
    services::Beside,
    spreadsheet::{address, area},
    unseen::Unseen,
    visibility::left_out,
    workbook::{Name, label},
    xls_records::{Note, Shown},
};
use calamine::Dimensions;
use doctwill_core::{Builder, Document, Source, Table, scripts};
use office_oxide::xls::{CellValue, Sheet};
use std::{borrow::Cow, collections::HashMap};

/// Where a table stands on its sheet, and its first row below the names of its columns.
struct Place<'a> {
    area: Dimensions,
    body: u32,
    table: &'a Table,
    /// The names of the columns with notes, by the columns of the sheet
    names: HashMap<u32, Option<String>>,
}

impl<'a> Place<'a> {
    fn of(doc: &'a Document, table: &'a Table) -> Option<Self> {
        let area = area(table.range.as_deref()?)?;
        let body = match (table.header_rows.last(), table.header_table) {
            // Each row is a block that knows its number on the sheet.
            (Some(&last), _) => {
                let at = table.start_block + last - 1;
                match doc.blocks.get(at).map(|block| &block.source) {
                    Some(&Source::Sheet { row: Some(row), .. }) if at < table.end_block => {
                        row as u32
                    }
                    _ => area.start.0 + last as u32,
                }
            }
            (None, Some(_)) => area.start.0,
            // No row names the columns.
            (None, None) => u32::MAX,
        };
        Some(Self {
            area,
            body,
            table,
            names: HashMap::new(),
        })
    }

    fn holds(&self, row: u32, column: u32) -> bool {
        (self.area.start.0..=self.area.end.0).contains(&row)
            && (self.area.start.1..=self.area.end.1).contains(&column)
    }

    /// The name of a column of the sheet for a cell below it. The table has none for those that are
    /// hidden.
    fn name(&mut self, words: &Words<'_>, row: u32, column: u32) -> Option<String> {
        if row < self.body {
            return None;
        }
        let (area, headers) = (self.area, &self.table.headers);
        let name = self.names.entry(column).or_insert_with(|| {
            let columns = (area.start.1..column).filter(|&c| !words.shown.column(c));
            let mut name = Cow::Borrowed(headers.get(columns.count())?.as_str());
            // The table has the plain form of raised and lowered letters.
            for text in (area.start.0..self.body).filter_map(|above| words.raised(above, column)) {
                let plain = scripts::plain(text);
                if name.contains(&*plain) {
                    name = name.replace(&*plain, &scripts::tagged(text)).into();
                }
            }
            label(&name)
        });
        name.clone()
    }
}

/// The words that a sheet shows. Rows have to come in ascending order.
struct Words<'a> {
    looks: &'a Looks,
    /// With marks around raised and lowered letters
    sheet: &'a Sheet,
    shown: &'a Shown,
    unseen: Unseen,
    lead: Option<Lead>,
}

/// The first words of a row in a table, with their column. Many notes can stand in one row.
struct Lead {
    row: u32,
    left: u32,
    words: Option<(u32, String)>,
}

impl Words<'_> {
    /// Those of a cell with a text.
    fn of(&mut self, row: u32, column: u32) -> Option<String> {
        let at = (row as usize, column as usize);
        let value = self.sheet.rows.get(at.0)?.get(at.1)?;
        if !matches!(value, CellValue::String(_)) {
            return None;
        }
        let looks = self.looks;
        let (text, _) = looks.text(&mut self.unseen, self.sheet, at, value, false)?;
        label(&scripts::tagged(&text))
    }

    /// The text of a cell that holds raised or lowered letters.
    fn raised(&self, row: u32, column: u32) -> Option<&str> {
        match self.sheet.rows.get(row as usize)?.get(column as usize)? {
            CellValue::String(text) => Some(text.as_str()).filter(|text| scripts::marked(text)),
            _ => None,
        }
    }

    /// Those that name a row of a table for a cell further right.
    fn before(&mut self, place: &Place<'_>, row: u32, column: u32) -> Option<String> {
        let left = place.area.start.1;
        let known = |lead: &Lead| (lead.row, lead.left) == (row, left);
        if !self.lead.as_ref().is_some_and(known) {
            let shown = self.shown;
            let mut columns = (left..=place.area.end.1).filter(|&c| !shown.column(c));
            let words = columns.find_map(|c| Some((c, self.of(row, c)?)));
            self.lead = Some(Lead { row, left, words });
        }
        let (at, words) = self.lead.as_ref()?.words.as_ref()?;
        (*at < column).then(|| words.clone())
    }
}

/// A note as an index gets it: what its cell is called, the cell, and who wrote it where the text
/// does not begin with that. Excel begins a new note with the name of its author, but not every
/// program does.
fn written(note: &Note, about: Option<String>, cell: &str) -> String {
    let text = note.text.replace('\r', "\n");
    let text = scripts::tagged(&text);
    let lines = text.split('\n').map(str::trim);
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    let text = lines.join("\n");
    let author = note.author.as_deref().and_then(label);
    let author = author.filter(|author| !text.starts_with(author.as_str()));
    match (about, author) {
        (Some(name), Some(author)) => format!("{name} ({cell}, {author}): {text}"),
        (Some(name), None) => format!("{name} ({cell}): {text}"),
        (None, Some(author)) => format!("{cell} ({author}): {text}"),
        (None, None) => format!("{cell}: {text}"),
    }
}

impl Sheets<'_> {
    /// Counts the notes of the sheet that was written last. An index gets those of the cells that
    /// show, and only the others are counted then.
    pub fn notes(
        &mut self,
        out: &mut Builder,
        index: usize,
        told: Option<&mut Vec<(Beside, String)>>,
    ) {
        let sheets = self.book.sheets.get(index);
        let Some((sheet, shown)) = sheets.zip(self.records.sheets.get(index)) else {
            return;
        };
        let says = |note: &&Note| !note.text.trim().is_empty();
        let mut notes: Vec<_> = shown.notes.iter().filter(says).collect();
        let all = notes.len();
        let Some(told) = told.filter(|_| all > 0) else {
            return left_out(out, "notes", all);
        };
        notes.retain(|note| {
            let (row, column) = note.cell;
            shown.unclear.is_none()
                && !shown.disputed.contains(&note.cell)
                && !shown.row(row.into())
                && !shown.column(column.into())
        });
        left_out(out, "notes", all - notes.len());
        notes.sort_by_key(|note| note.cell);
        let raised = marked(&self.records, index, sheet);
        let sheet = raised.as_ref().unwrap_or(sheet);
        let mut words = Words {
            looks: &self.looks,
            sheet,
            shown,
            unseen: Unseen::new(merges(sheet), Vec::new()),
            lead: None,
        };
        let tables = out.doc.tables.iter().skip(self.first);
        let mut waiting: Vec<_> = tables.filter_map(|t| Place::of(&out.doc, t)).collect();
        waiting.sort_by_key(|place| std::cmp::Reverse(place.area.start.0));
        // Those that go on in the row at hand
        let mut open: Vec<Place<'_>> = Vec::new();
        let (size, blocks) = (out.doc.content.len(), out.doc.blocks.len());
        for note in notes {
            let (row, column) = (note.cell.0.into(), note.cell.1.into());
            open.retain(|place| place.area.end.0 >= row);
            while let Some(place) = waiting.pop_if(|place| place.area.start.0 <= row) {
                open.push(place);
            }
            let about = words.of(row, column).or_else(|| {
                let place = open.iter_mut().find(|place| place.holds(row, column))?;
                let name = Name {
                    row: words.before(place, row, column),
                    column: place.name(&words, row, column),
                };
                name.say()
            });
            let cell = address(row, column);
            let text = written(note, about, &cell);
            let (bytes, most) = (out.limits.max_output_bytes, out.limits.max_blocks);
            let limit = match size + self.heard + text.len() > bytes {
                true => Some(("max_output_bytes", bytes)),
                false => (blocks + told.len() >= most).then_some(("max_blocks", most)),
            };
            if let Some(limit) = limit {
                self.notes.entry(index).or_insert((0, limit)).0 += 1;
                continue;
            }
            self.heard += text.len();
            told.push((Beside::Cell(self.names[index].clone(), cell), text));
        }
    }
}
