//! The charts of an old workbook for a document. Each comes as the chart part of a new workbook, like
//! in the package, without the rest of it. The values of the cells are those that the reader of the
//! document holds already. A chart within a file of another kind brings its own, see [`Alone`].
use super::{
    BOF, Caps, EOF, Globals, Sheet,
    charts::{Cells, Chart, POINT_ROOM},
    graph::Datasheet,
    locked,
    parts::Parts,
    sheets, stream,
};
use crate::{
    bands::Hiding,
    charts::{Everything, Lines},
    xls_records::{Records, Shown, long, record, word},
};
use doctwill_core::Result;
use ooxml_numfmt::DateSystem;
use std::collections::HashMap;

pub(crate) use super::{Value, charts::Grid};

/// Excel draws at most so many points of a series, and so many in one chart. Each has a value and
/// most have a category, which may be a text.
const SERIES: usize = 32_000;
pub(crate) const CHART: usize = 2 * 256_000 * 2 * POINT_ROOM;

/// The room for the points of all charts in a file that may hold so many cells.
pub(crate) fn points(cells: usize) -> usize {
    cells.saturating_mul(POINT_ROOM)
}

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

/// `cells` is how many cells the workbook may hold.
fn caps(cells: usize) -> Caps {
    Caps {
        sheets: usize::MAX,
        cells,
        merges: usize::MAX,
        annotations: usize::MAX,
        bytes: usize::MAX,
        points: SERIES,
    }
}

/// The place of each sheet among the records, by its place in the directory and by its name.
fn directory(
    records: &Records,
    globals: &mut Globals,
) -> (HashMap<usize, usize>, HashMap<String, usize>) {
    let (list, _) = sheets(records, globals);
    let places = list
        .iter()
        .filter_map(|sheet| Some((sheet.entry?, sheet.index)));
    let names = list
        .iter()
        .map(|sheet| (sheet.name.to_lowercase(), sheet.index));
    (places.collect(), names.collect())
}

impl Plots {
    /// `cells` is how many cells the workbook may hold.
    pub fn open(bytes: &[u8], records: &Records, cells: usize) -> Result<Self> {
        let (stream, version) = stream(bytes)?;
        let mut globals = Globals::read(&stream, version, &caps(cells), None)?;
        let (places, names) = directory(records, &mut globals);
        Ok(Self {
            places,
            names,
            stream: stream.into_owned(),
            globals,
            room: points(cells),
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
        chart.bare();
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

/// A chart that is a file within another file: an object of Microsoft Graph, or of Excel. It comes as
/// the chart part of a new workbook.
pub(crate) struct Alone {
    /// Nothing without the room for all of its points: it would read as if it were whole.
    pub part: Option<String>,
    /// The texts that somebody put on it.
    pub notes: Vec<String>,
    pub dates: DateSystem,
    names: HashMap<String, usize>,
    sheets: Vec<Shown>,
}

impl Alone {
    /// The chart that such an object shows. Nothing if it shows something else or cannot be read. `room`
    /// is for the points of the chart, and `cells` is how many cells the workbook may hold.
    pub fn read(bytes: &[u8], cells: usize, room: &mut usize) -> Option<Self> {
        let (stream, version) = stream(bytes).ok()?;
        let front = front(&stream)?;
        let caps = caps(cells);
        let mut parts = Parts::new(usize::MAX);
        let globals = Globals::read(&stream, version, &caps, Some((&mut parts, true)));
        let mut globals = globals.ok()?;
        let (mut names, mut sheets) = (HashMap::new(), Vec::new());
        let mut chart;
        if globals.graph {
            chart = Chart::read(&stream, front, &globals, room);
            chart.plot(&Datasheet::read(&stream, front, &globals), &globals, room);
        } else {
            let records = Records::read(bytes, false);
            let places;
            (places, names) = directory(&records, &mut globals);
            chart = Chart::read(&stream, front, &globals, room);
            let (mut left, mut asked) = (cells, HashMap::<usize, Vec<usize>>::new());
            for (entry, series) in chart.asks() {
                asked.entry(entry).or_default().push(series);
            }
            for (entry, asking) in asked {
                let shown = places
                    .get(&entry)
                    .and_then(|&index| records.sheets.get(index));
                let Some(shown) = shown else {
                    continue;
                };
                let sheet = Sheet::read(&stream, shown.start, &globals, &caps, &mut left).ok()?;
                let cells = Cells {
                    cells: &sheet.cells,
                    shown,
                    globals: &globals,
                };
                for series in asking {
                    chart.fill(series, entry, &cells, room);
                }
            }
            // Text boxes on the chart
            let own = records.sheets.iter().position(|sheet| sheet.start == front);
            let boxes = own.map(|own| records.captions(own).visible);
            let boxes = boxes.into_iter().flatten();
            chart.notes.extend(boxes.flat_map(|shape| shape.lines));
            sheets = records.sheets;
        }
        parts.begin(String::new());
        chart.write(&mut parts, &globals, room).ok()?;
        let part = String::from_utf8(parts.last()).ok();
        Some(Self {
            part: part.filter(|_| *room > 0),
            notes: chart.notes,
            dates: match globals.date1904 {
                true => DateSystem::Date1904,
                false => DateSystem::Date1900,
            },
            names,
            sheets,
        })
    }

    pub fn lines(&self) -> impl Lines + '_ {
        Sheets {
            names: &self.names,
            sheets: &self.sheets,
        }
    }
}

/// Where the records of the chart begin that an object shows: that of Microsoft Graph, or the sheet of
/// the workbook that is open, if it is a chart.
fn front(stream: &[u8]) -> Option<usize> {
    if locked(stream) {
        return None;
    }
    let (mut at, mut tab, mut sheets) = (0, None, Vec::new());
    while let Some((tag, data)) = record(stream, &mut at) {
        match tag {
            EOF => break,
            // WINDOW1. The first one counts.
            0x003d => tab = tab.or(word(data, 10)),
            0x0085 => sheets.push((long(data, 0), data.get(4..6))),
            _ => {}
        }
    }
    let kind = |mut at| {
        record(stream, &mut at)
            .filter(|&(tag, _)| tag == BOF)?
            .1
            .get(2..4)
    };
    if word(stream, 4) == Some(super::GRAPH) {
        return Some(at).filter(|&at| kind(at) == Some(&[0, 0x80]));
    }
    let (place, sort) = sheets.get(usize::from(tab?))?;
    // A chart, and not a hidden one
    let shows = sort.is_some_and(|sort| sort[0] & 3 == 0 && sort[1] == 2);
    let place = place.filter(|_| shows)? as usize;
    Some(place).filter(|&at| kind(at) == Some(&[0x20, 0]))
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
