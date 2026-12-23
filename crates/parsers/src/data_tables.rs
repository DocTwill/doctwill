//! The tables of a CSV file. Reports have several, with an empty line between them.
use csv::StringRecord;
use doctwill_core::{Builder, Result, Shown, Source, Table, TableCell};
use doctwill_renderers::{Header, table_row};
use std::{collections::HashSet, mem};

/// So many rows after an empty line show whether they begin a table: titles, the names of the
/// columns and the first values.
const TOP: usize = 6;
/// The most rows of titles above the names.
const TITLES: usize = 3;

fn filled(row: &StringRecord) -> impl Iterator<Item = &str> {
    row.iter().filter(|text| !text.trim().is_empty())
}

/// Whether a row holds no more than a title.
fn title(row: &StringRecord) -> bool {
    filled(row).nth(1).is_none()
}

/// Whether an empty line stands in front of a record, where the record above ends. That one can
/// have left the second sign of its line break.
fn apart(bytes: &[u8], at: usize) -> bool {
    let left = at > 0 && bytes.get(at - 1..=at) == Some(b"\r\n");
    at > 0 && matches!(bytes.get(at + usize::from(left)), Some(b'\r' | b'\n'))
}

/// Whether rows after an empty line begin a table of their own: they repeat the names of the
/// columns above, or have other names above numbers. An empty line can also part the rows of one
/// table, so two such columns are asked for, or one below a title or in a table of another width.
fn begins(above: &[StringRecord], rows: &[StringRecord]) -> bool {
    let rows: Vec<_> = rows
        .iter()
        .filter(|row| filled(row).next().is_some())
        .collect();
    let titles = rows.iter().take_while(|row| title(row)).count();
    let (Some(names), Some(values)) = (rows.get(titles), rows.get(titles + 1..)) else {
        return false;
    };
    if titles > TITLES || values.is_empty() {
        return false;
    }
    let unlike = filled(names).collect::<HashSet<_>>().len() == filled(names).count();
    if !unlike || filled(names).any(|text| Shown::of(text) == Shown::Number) {
        return false;
    }
    let number = |row: &&StringRecord, at| row.get(at).map(Shown::of) == Some(Shown::Number);
    let named = names
        .iter()
        .enumerate()
        .filter(|&(at, text)| !text.trim().is_empty() && values.iter().any(|row| number(row, at)));
    let other = titles > 0 || above.iter().all(|row| row.len() != names.len());
    above.iter().any(|row| row == *names) || named.count() >= if other { 1 } else { 2 }
}

/// A table while its rows arrive.
struct Open {
    source: Source,
    start_block: usize,
    rows: usize,
    /// Of the first rows, so many have several cells: names and values. A title has one.
    full: usize,
    /// So many cells has its first line.
    width: usize,
    columns: usize,
    header: Header,
    cells: Option<Vec<TableCell>>,
    top: Vec<StringRecord>,
}

impl Open {
    fn new(out: &Builder, source: Source, width: usize) -> Self {
        Self {
            source,
            start_block: out.doc.blocks.len(),
            rows: 0,
            full: 0,
            width,
            columns: width,
            header: Header::default(),
            cells: out.include_table_cells.then(Vec::new),
            top: Vec::new(),
        }
    }

    /// Writes the row as a whole or, with an error, nothing of it.
    fn row(&mut self, out: &mut Builder, record: &StringRecord, row: usize) -> Result<()> {
        // GFM §4.10 discards later cells beyond the header width. Only its two lines need padding.
        let first = self.rows == 0;
        let width = if first { self.width } else { record.len() };
        let place = out.place();
        table_row(out, record.iter(), width, first, Source::Row { row })
            .inspect_err(|_| out.back(place))?;
        self.rows += 1;
        self.columns = self.columns.max(record.len());
        if self.rows <= TOP {
            self.top.push(record.clone());
        }
        if self.full < 2 {
            self.full += usize::from(!title(record));
        }
        self.header.row(record.iter());
        if let Some(cells) = &mut self.cells {
            for (c, value) in record.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
                cells.push(TableCell::single(self.rows, c + 1, value));
            }
        }
        Ok(())
    }

    fn close(self, out: &mut Builder) {
        if self.rows == 0 {
            return;
        }
        let (headers, header_rows) = self.header.read(&[], 0, None);
        out.doc.tables.push(Table {
            source: self.source,
            parent_cell: None,
            start_block: self.start_block,
            end_block: out.doc.blocks.len(),
            rows: self.rows,
            columns: self.columns,
            headers,
            header_rows,
            header_table: None,
            merges: vec![],
            cells: self.cells,
            range: None,
        });
    }
}

/// Writes the rows of a file.
pub(crate) struct Tables<'a> {
    bytes: &'a [u8],
    open: Open,
    /// The rows after an empty line, until they show what they are
    held: Vec<StringRecord>,
    /// Rows that are read, and whether the last one is empty
    row: usize,
    empty: bool,
}

impl<'a> Tables<'a> {
    /// `width` is the most cells of a row.
    pub fn new(out: &Builder, bytes: &'a [u8], width: usize) -> Self {
        Self {
            bytes,
            open: Open::new(out, Source::Document, width),
            held: Vec::new(),
            row: 0,
            empty: false,
        }
    }

    /// With an error, the table can still be closed with the rows above the one that failed.
    pub fn row(&mut self, out: &mut Builder, record: &StringRecord) -> Result<()> {
        let empty = filled(record).next().is_none();
        let at = record.position().map_or(0, |at| at.byte() as usize);
        let apart = mem::replace(&mut self.empty, empty) || apart(self.bytes, at);
        // An empty line can stand below a title, but not below the names.
        if apart && !self.held.iter().all(title) {
            self.settle(out)?;
        }
        self.row += 1;
        if self.held.is_empty() && (empty || !apart || self.open.full < 2) {
            let written = self.open.row(out, record, self.row);
            return written.inspect_err(|_| self.row -= 1);
        }
        self.held.push(record.clone());
        if self.held.len() == TOP {
            self.settle(out)?;
        }
        Ok(())
    }

    /// Write the rows that are held back.
    fn settle(&mut self, out: &mut Builder) -> Result<()> {
        let held = mem::take(&mut self.held);
        let above = self.row - held.len();
        if begins(&self.open.top, &held) {
            let width = held.iter().map(StringRecord::len).max().unwrap_or(0);
            let next = Open::new(out, Source::Row { row: above + 1 }, width);
            mem::replace(&mut self.open, next).close(out);
        }
        for (i, record) in held.iter().enumerate() {
            let written = self.open.row(out, record, above + i + 1);
            written.inspect_err(|_| self.row = above + i)?;
        }
        Ok(())
    }

    /// The number of rows that are written, and what kept those that were held back from it.
    pub fn close(mut self, out: &mut Builder) -> (usize, Result<()>) {
        let settled = self.settle(out);
        self.open.close(out);
        (self.row, settled)
    }
}
