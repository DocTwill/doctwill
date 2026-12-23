//! The charts of old worksheets, and the sheets that are charts, as those of later workbooks come.
use super::{Sheets, lost};
use crate::{
    charts::{Old, old},
    room,
    xls_book::plots::{Full, Grid, Plots, Value},
    xls_pages::Page,
};
use doctwill_core::{Builder, Result};
use office_oxide::xls::{CellValue, Sheet};

/// The cells of a sheet as office_oxide holds them.
struct Held<'a> {
    sheet: &'a Sheet,
    page: Page,
}

impl Grid for Held<'_> {
    fn at(&self, row: u16, column: u16) -> Option<(Value, u16)> {
        let (row, column) = (usize::from(row), usize::from(column));
        let value = match self.sheet.rows.get(row)?.get(column)? {
            CellValue::Empty => return None,
            CellValue::Number(number) => Value::Number(*number),
            CellValue::String(text) => Value::Text(self.page.text(text).as_ref().into()),
            CellValue::Bool(value) => Value::Bool(*value),
            CellValue::Error(code) => Value::Error(*code),
        };
        let look = self.sheet.xf.get(row).and_then(|row| row.get(column));
        Some((value, look.copied().unwrap_or_default()))
    }
}

impl Sheets<'_> {
    /// Writes the charts of a sheet that somebody can see.
    pub fn charts(&mut self, out: &mut Builder, index: usize) -> Result<()> {
        let Some(name) = self.names.get(index) else {
            return Ok(());
        };
        let mut charts: Vec<_> = self.records.plotted(index).collect();
        if charts.is_empty() {
            return Ok(());
        }
        if let Some(file) = self.file.take() {
            match Plots::open(&file, &self.records, out.limits.max_cells) {
                Ok(plots) => self.plots = Some(plots),
                Err(error) => lost(out, format!("Charts skipped: {error}")),
            }
        }
        let Some(plots) = &mut self.plots else {
            return Ok(());
        };
        // Reading order on the sheet rather than the order of creation.
        charts.sort_by_key(|chart| chart.corners[0]);
        let (dates, page) = (self.looks.options.date_system, self.looks.page);
        let cells = |index: usize| {
            let sheet = self.book.sheets.get(index)?;
            Some(Held { sheet, page })
        };
        let (mut full, mut wide) = (None, 0);
        for drawn in charts {
            let Some(start) = drawn.chart else {
                continue;
            };
            // Each of the others could name as many cells as the one that found no room.
            if let Some((count, _)) = &mut full {
                *count += 1;
                continue;
            }
            let (part, notes) = match plots.part(&self.records, start, cells) {
                Ok(found) => found,
                Err(Full::Workbook) => {
                    full = Some((1, ("max_cells", out.limits.max_cells)));
                    continue;
                }
                Err(Full::Chart) => {
                    wide += 1;
                    continue;
                }
            };
            let chart = Old {
                part: &part,
                notes,
                corners: drawn.corners,
                description: drawn.description,
            };
            let mut lines = plots.lines(&self.records);
            full = old(out, name, chart, dates, &mut lines)?.map(|limit| (1, limit));
        }
        if let Some((count, limit)) = full {
            room::missing(out, "chart", &format!("sheet {name}"), count, limit);
        }
        let wide = match wide {
            0 => return Ok(()),
            1 => "a chart".to_owned(),
            wide => format!("{wide} charts"),
        };
        let why = "with more points than Excel draws";
        lost(out, format!("Left out {wide} of sheet {name} {why}."));
        Ok(())
    }
}
