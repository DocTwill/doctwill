//! The charts of old worksheets, and the sheets that are charts, as those of later workbooks come.
//!
//! A chart names the cells that it plots, up to 256,000 of them. So the charts of all sheets are read on
//! several threads, some at a time, when the first one is asked for. They are written in their places.
use super::{Sheets, lost};
use crate::{
    charts::{self, Chart, Old, old},
    room, threads,
    xls_book::plots::{CHART, Full, Grid, Plots, Value},
    xls_pages::Page,
    xls_records::{Drawn, Records},
};
use doctwill_core::{Builder, Result, quietly};
use office_oxide::xls::{CellValue, Sheet};
use ooxml_numfmt::DateSystem;
use std::{
    collections::VecDeque,
    convert::Infallible,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

/// So many charts are read before the first of them is written. Each keeps its tables until then.
const AHEAD: usize = 64;
/// The threads that may help with that.
const HELPERS: usize = 3;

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

/// The charts of a sheet that somebody can see, in reading order rather than that of their creation.
fn shown(records: &Records, index: usize) -> Vec<Drawn<'_>> {
    let mut charts: Vec<_> = records.plotted(index).collect();
    charts.sort_by_key(|chart| chart.corners[0]);
    charts
}

/// A chart as it is before it is written.
struct Found {
    /// What its points take of the room for those of all charts.
    took: usize,
    /// Its tables, and the texts that stand on it.
    read: std::result::Result<(Result<Chart>, Vec<String>), Full>,
}

/// The charts that come next, by the places where their records begin.
#[derive(Default)]
pub(super) struct Ahead {
    /// Those of all sheets that show, in the order in which they are written, once the first one is.
    starts: Option<VecDeque<usize>>,
    /// Those that are read.
    found: VecDeque<(usize, Option<Found>)>,
}

/// Everything that a thread needs to read a chart.
struct Reader<'a> {
    plots: &'a Plots,
    records: &'a Records,
    sheets: &'a [Sheet],
    page: Page,
    dates: DateSystem,
}

impl Reader<'_> {
    /// Reads a chart that may take so much `room`.
    fn read(&self, start: usize, room: usize) -> Found {
        let cells = |index: usize| {
            let sheet = self.sheets.get(index)?;
            Some(Held {
                sheet,
                page: self.page,
            })
        };
        let (took, part) = self.plots.part(self.records, start, cells, room);
        let read = part.map(|(part, notes)| {
            let mut lines = self.plots.lines(self.records);
            (charts::read(&part, self.dates, &mut lines), notes)
        });
        Found { took, read }
    }

    /// The same for several charts at the same time, which take no more memory than one long chart: the
    /// last ones may be left for later. Nothing comes of a long one here, nor of one that cannot be read.
    /// It ends the document when it is its turn, and not before.
    fn all(&self, starts: &[usize]) -> Vec<Option<Found>> {
        let taken = AtomicUsize::new(0);
        let read = |(): &mut (), at: usize| {
            if taken.load(Relaxed) >= CHART {
                return Ok::<_, Infallible>(None);
            }
            let found = quietly(|| self.read(starts[at], CHART / (1 + HELPERS))).ok();
            taken.fetch_add(found.as_ref().map_or(0, |found| found.took), Relaxed);
            Ok(found.filter(|found| found.read.is_ok()))
        };
        let Ok(found) = threads::each(starts.len(), HELPERS, || (), read);
        found
    }
}

impl Ahead {
    /// The chart that begins here, if it is read already and nothing before it took the room for it.
    fn take(&mut self, start: usize, reader: &Reader<'_>, room: usize) -> Option<Found> {
        if room < CHART {
            return None;
        }
        if !self.found.iter().any(|(at, _)| *at == start) {
            let starts = self.starts.get_or_insert_with(|| {
                let sheets = reader.records.sheets.iter().enumerate();
                let open = sheets.filter(|(_, sheet)| sheet.open == Some(true));
                let charts = open.flat_map(|(index, _)| shown(reader.records, index));
                charts.filter_map(|drawn| drawn.chart).collect()
            });
            let at = starts.iter().position(|&at| at == start)?;
            starts.drain(..at);
            let next: Vec<_> = starts.iter().copied().take(AHEAD).collect();
            let found = reader.all(&next);
            let done = found
                .iter()
                .rposition(Option::is_some)
                .map_or(1, |last| last + 1);
            starts.drain(..done);
            self.found = next.into_iter().zip(found).take(done).collect();
        }
        let at = self.found.iter().position(|(at, _)| *at == start)?;
        self.found.drain(..=at).next_back()?.1
    }
}

impl Sheets<'_> {
    /// Writes the charts of a sheet that somebody can see.
    pub fn charts(&mut self, out: &mut Builder, index: usize) -> Result<()> {
        let Some(name) = self.names.get(index) else {
            return Ok(());
        };
        let charts = shown(&self.records, index);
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
            let reader = Reader {
                plots,
                records: &self.records,
                sheets: &self.book.sheets,
                page: self.looks.page,
                dates: self.looks.options.date_system,
            };
            let ahead = self.ahead.take(start, &reader, plots.room);
            let found = ahead.unwrap_or_else(|| reader.read(start, plots.room.min(CHART)));
            plots.room -= found.took;
            let (chart, notes) = match found.read {
                Ok(read) => read,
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
                chart,
                notes,
                corners: drawn.corners,
                description: drawn.description,
            };
            full = old(out, name, chart)?.map(|limit| (1, limit));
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
