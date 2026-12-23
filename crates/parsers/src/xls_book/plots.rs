//! The charts of an old workbook for a document. Each comes as the chart part of a new workbook, like
//! in the package, without the rest of it. The values of the cells are those that the reader of the
//! document holds already.
use super::{
    Caps, Globals,
    charts::{Cells, Chart, POINT_ROOM},
    parts::Parts,
    sheets, stream,
};
use crate::{
    bands::Hiding,
    charts::{Everything, Lines},
    xls_records::{Records, Shown},
};
use doctwill_core::Result;
use std::collections::HashMap;

pub(crate) use super::{Value, charts::Grid};

/// Excel draws at most so many points of a series, and so many in one chart. Each has a value and
/// most have a category, which may be a text.
const SERIES: usize = 32_000;
pub(crate) const CHART: usize = 2 * 256_000 * 2 * POINT_ROOM;

/// Why there is no chart: it has more points than Excel draws, or those before it take all the room.
pub(crate) enum Full {
    Chart,
    Workbook,
}

/// The charts of a workbook, read one by one.
pub(crate) struct Plots {
    stream: Vec<u8>,
    globals: Globals,
    /// The place of a sheet among the records, by its place in the directory and by its name in
    /// references.
    places: HashMap<usize, usize>,
    names: HashMap<String, usize>,
    /// What the charts may still take, see `spend`.
    pub room: usize,
}

impl Plots {
    /// `cells` is how many cells the workbook may hold.
    pub fn open(bytes: &[u8], records: &Records, cells: usize) -> Result<Self> {
        let caps = Caps {
            sheets: usize::MAX,
            cells,
            merges: usize::MAX,
            annotations: usize::MAX,
            bytes: usize::MAX,
            points: SERIES,
        };
        let (stream, version) = stream(bytes)?;
        let mut globals = Globals::read(&stream, version, &caps, None)?;
        let (list, _) = sheets(records, &mut globals);
        Ok(Self {
            places: (list.iter())
                .filter_map(|sheet| Some((sheet.entry?, sheet.index)))
                .collect(),
            names: (list.iter())
                .map(|sheet| (sheet.name.to_lowercase(), sheet.index))
                .collect(),
            stream: stream.into_owned(),
            globals,
            room: cells.saturating_mul(POINT_ROOM),
        })
    }

    /// The part of the chart whose records begin at `start`, and the texts that stand on it, with what
    /// its points take of the `room` that it is given: that for all charts, or [`CHART`] if this is
    /// more. `cells` finds the cells of a sheet by its place among the records.
    pub fn part<G: Grid>(
        &self,
        records: &Records,
        start: usize,
        cells: impl Fn(usize) -> Option<G>,
        room: usize,
    ) -> (usize, std::result::Result<(String, Vec<String>), Full>) {
        let mut left = room;
        let mut chart = Chart::read(&self.stream, start, &self.globals, &mut left);
        for (entry, series) in chart.asks().collect::<Vec<_>>() {
            let index = self.places.get(&entry).copied();
            let shown = index.and_then(|index| records.sheets.get(index));
            if let Some((shown, grid)) = shown.zip(index.and_then(&cells)) {
                let cells = Cells {
                    cells: &grid,
                    shown,
                    globals: &self.globals,
                };
                chart.fill(series, entry, &cells, &mut left);
            }
        }
        let mut part = Parts::new(usize::MAX);
        let written = chart.write(&mut part, &self.globals, &mut left);
        // Without the rest of its points a chart would read as if it were whole.
        let part = match String::from_utf8(part.alone()) {
            Ok(part) if left > 0 && written.is_ok() => Ok((part, chart.notes)),
            _ if room == CHART => Err(Full::Chart),
            _ => Err(Full::Workbook),
        };
        (room - left, part)
    }

    /// What the sheets hide that the series of a chart name.
    pub fn lines<'a>(&'a self, records: &'a Records) -> impl Lines + 'a {
        Sheets {
            names: &self.names,
            sheets: &records.sheets,
        }
    }
}

struct Sheets<'a> {
    names: &'a HashMap<String, usize>,
    sheets: &'a [Shown],
}

impl Lines for Sheets<'_> {
    fn sheet(&mut self, name: &str) -> Option<&dyn Hiding> {
        let sheet = self.sheets.get(*self.names.get(&name.to_lowercase())?)?;
        Some(match sheet.unclear {
            Some(_) => &Everything,
            None => sheet,
        })
    }

    fn plotted_without_setting(&mut self) -> bool {
        false
    }

    fn skipped(&mut self) -> Vec<String> {
        Vec::new()
    }
}
