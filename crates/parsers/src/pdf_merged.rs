//! Tables of a tagged PDF whose cells take several rows or columns.
//!
//! The tags state the merged cells. The Markdown of the page cannot show them, so its pipe table
//! has an empty cell for each place that a merged cell covers. Draw such a table as every other
//! table with merged cells, with the text that the page has by then.
use doctwill_core::{Builder, Merge, Result, Source};
use doctwill_pdf::{PdfDocument, structure::TableShape};

pub(super) struct Tables(Vec<TableShape>);

impl Tables {
    pub fn of(pdf: &PdfDocument, page: usize) -> Self {
        Self(pdf.take_table_shapes(page))
    }

    /// Draws a pipe table with its merged cells. `false` if it has none.
    pub fn draw(&mut self, out: &mut Builder, text: &str, page: usize) -> Result<bool> {
        if self.0.is_empty() {
            return Ok(false);
        }
        let rows = fields(text);
        let Some(at) = self.0.iter().position(|shape| fits(shape, &rows)) else {
            return Ok(false);
        };
        let shape = self.0.remove(at);
        let merges = shape
            .merges
            .iter()
            .map(|&[row, column, rows, columns]| Merge {
                row: row + 1,
                column: column + 1,
                rowspan: rows,
                colspan: columns,
            });
        // A table of header cells only tells nothing about its rows.
        let header = shape.header_rows.checked_rem(shape.rows).unwrap_or(0);
        let source = Source::Page { page };
        doctwill_renderers::headed_grid(out, &rows, merges.collect(), source, header)?;
        Ok(true)
    }
}

/// The cells of a pipe table without the line below its header.
pub(crate) fn fields(text: &str) -> Vec<Vec<String>> {
    let row = |line: &&str| !line.trim_matches(['|', '-', ' ']).is_empty() || !line.contains("---");
    text.lines().filter(row).map(cells).collect()
}

pub(super) fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.next_if_eq(&'|').is_some() => cells.last_mut().unwrap().push('|'),
            '|' => cells.push(String::new()),
            _ => cells.last_mut().unwrap().push(c),
        }
    }
    // Behind the last bar.
    if cells.last().is_some_and(|cell| cell.trim().is_empty()) {
        cells.pop();
    }
    cells.iter().map(|cell| cell.trim().to_owned()).collect()
}

/// Whether the merged cells of a table cover empty places only.
fn fits(shape: &TableShape, rows: &[Vec<String>]) -> bool {
    rows.len() == shape.rows
        && rows.iter().all(|row| row.len() == shape.columns)
        && shape.merges.iter().all(|&[row, column, high, wide]| {
            row + high <= shape.rows
                && column + wide <= shape.columns
                && (row..row + high).all(|r| {
                    let mut covered = (column..column + wide).filter(|&c| (r, c) != (row, column));
                    covered.all(|c| rows[r][c].is_empty())
                })
        })
}
