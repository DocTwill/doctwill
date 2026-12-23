//! The charts of an old workbook (MS-XLS 2.2.3) as the chart parts of a new one.
//!
//! Its numbers are those of the cells that it names, without the ones in hidden rows and columns when
//! the chart plots visible cells only, as Excel leaves them out of the copies in a new workbook. A
//! chart can hold copies too, as Excel writes them for cells of other sheets. They can be older than
//! the cells, and count only where the workbook does not hold these.
use super::{
    Cell, Globals, Pieces, Value, Version, formulas::error, graph::Datasheet, parts::Parts, spend,
    truth,
};
use crate::{
    bands::Hiding,
    display,
    xls_records::{Shown, record, style, word},
    xls_texts::{Fonts, Run, runs},
};
use calamine::DataRef;
use doctwill_core::{
    Result,
    scripts::{self, Script},
};
use ooxml_numfmt::{DateSystem, FormatOptions};
use std::{borrow::Cow, collections::BTreeSet};

/// Excel draws at most so many series in one chart. In the file each trend line and each side of an
/// error bar is one more.
const SERIES: usize = 255;
const RECORDS: usize = 8 * SERIES;
/// The readers of charts take so many levels of categories.
const LEVELS: usize = 8;
/// Excel numbers the groups of series from 0 to 9 (MS-XLS 2.4.48), and has two sets of three axes.
const GROUPS: usize = 10;
const AXES: usize = 6;
/// Texts stand one after the other. Damaged records may begin more than they end.
const TEXTS: usize = 64;
/// The letters that a cell can hold, and those of a number format.
const LETTERS: usize = 32_767;
const FORMAT: usize = 255 * 4;
/// What a series, a point and a cell that is passed over take from the room for what a file repeats:
/// about the memory that each needs until the workbook is read.
const SERIES_ROOM: usize = 1024;
pub(super) const POINT_ROOM: usize = 128;
const CELL_ROOM: usize = 8;

const SERIES_RECORD: u16 = 0x1003;
const DATA_FORMAT: u16 = 0x1006;
const CHART_FORMAT: u16 = 0x1014;
const AXIS: u16 = 0x101d;
const TEXT: u16 = 0x1025;
const AXIS_PARENT: u16 = 0x1041;

/// Cells on a sheet, by its place in the directory: the first and last row and column.
pub(super) type Area = (usize, [u16; 4]);

struct Point {
    index: usize,
    /// The number format, where it is not the one of the whole list.
    format: Option<u16>,
    value: Value,
}

/// Where a reader holds the cells of a sheet.
pub(crate) trait Grid {
    /// What a cell holds, and the number of its look.
    fn at(&self, row: u16, column: u16) -> Option<(Value, u16)>;
}

/// The cells in the order of their rows and columns.
impl Grid for Vec<Cell> {
    fn at(&self, row: u16, column: u16) -> Option<(Value, u16)> {
        let own = |cell: &Cell| (cell.row, cell.column);
        let at = self.binary_search_by_key(&(row, column), own).ok()?;
        Some((self[at].value.clone(), self[at].look))
    }
}

/// The cells of a sheet.
pub(super) struct Cells<'a> {
    pub cells: &'a dyn Grid,
    pub shown: &'a Shown,
    pub globals: &'a Globals,
}

impl Cells<'_> {
    /// Puts the values of some areas into a list. `visible` leaves out those that do not show.
    fn list(&self, list: &mut Source, areas: &[[u16; 4]], visible: bool, room: &mut usize) {
        let (shown, unclear) = (self.shown, self.shown.unclear.is_some());
        let places = areas.iter().flat_map(|&[top, bottom, left, right]| {
            (top..=bottom).flat_map(move |row| (left..=right).map(move |column| (row, column)))
        });
        list.count = 0;
        for (row, column) in places {
            if !spend(room, CELL_ROOM) {
                break;
            }
            if visible && (unclear || shown.row(row.into()) || shown.column(column.into())) {
                continue;
            }
            let index = list.count;
            list.count += 1;
            if index >= self.globals.points {
                break;
            }
            let Some((value, look)) = self.cells.at(row, column) else {
                continue;
            };
            // A text that cells share is not copied here.
            let copied = match &value {
                Value::Text(text) => text.len(),
                _ => 0,
            };
            if !spend(room, POINT_ROOM + copied) {
                break;
            }
            let format = self.globals.look(look).map(|look| look.format);
            // The first cell gives the format of the list, as in a new workbook. That in the chart can
            // be the number of a format that the workbook does not have.
            if let (true, Some(format)) = (list.points.is_empty(), format) {
                list.format = format;
            }
            list.points.push(Point {
                index,
                format: format.filter(|&format| format != list.format),
                value,
            });
        }
    }
}

/// Adds something to a list that may hold `most`. The next one replaces it when it is one too many:
/// the records behind it are about the last one in the list, and it must not be another one.
fn add<T>(list: &mut Vec<T>, most: usize, one: T) {
    list.truncate(most);
    list.push(one);
}

/// Where a name or a list of values comes from, and what it holds.
#[derive(Default)]
struct Source {
    /// Its row or column on the sheet of Microsoft Graph.
    line: u16,
    /// Whether a record says where it comes from. Copies without one may be those of hidden cells.
    known: bool,
    range: Option<String>,
    areas: Vec<Area>,
    format: u16,
    text: Option<String>,
    points: Vec<Point>,
    /// The names of categories in groups, the innermost level first. Then `points` is empty.
    levels: Vec<Vec<Point>>,
    count: usize,
}

#[derive(Default)]
struct Series {
    /// Its name, values, categories and sizes, in the order of their numbers.
    sources: [Source; 4],
    group: usize,
    order: u16,
    /// It is a trend line or belongs to error bars.
    extra: bool,
    /// The number of the series that it is about, counted from one
    parent: u16,
    trend: Option<Trend>,
}

/// A line that the program draws through the points of a series.
#[derive(Clone, Copy)]
struct Trend {
    kind: u8,
    /// The order of a polynomial, or how many points a moving average takes
    order: u8,
    /// Whether its equation shows, and how well it fits.
    shows: [bool; 2],
}

/// What stands at one point of a series, or at all of them.
struct Label {
    series: usize,
    point: Option<u16>,
    text: Option<String>,
    value: bool,
    deleted: bool,
    format: Option<u16>,
}

struct Axis {
    parent: u16,
    kind: u16,
    title: Option<String>,
    format: Option<u16>,
    removed: bool,
    scaled: bool,
}

struct Group {
    parent: u16,
    kind: &'static str,
    solid: bool,
    horizontal: bool,
    stacked: bool,
    percent: bool,
    /// Lines from the highest to the lowest value of a category, as charts of stocks have them.
    spans: bool,
    values: bool,
}

#[derive(Default)]
pub(super) struct Chart {
    title: Option<String>,
    untitled: bool,
    /// It plots only the cells that show.
    visible: bool,
    table: bool,
    axes: Vec<Axis>,
    groups: Vec<Group>,
    series: Vec<Series>,
    /// The numbers of the trend lines, each behind that of the series it is about.
    trends: Vec<(usize, usize)>,
    labels: Vec<Label>,
    /// Texts that somebody put on it.
    pub notes: Vec<String>,
}

/// A text while its records are read.
#[derive(Default)]
struct Text {
    flags: u16,
    value: bool,
    /// The font of its letters, and those of some
    font: Option<u16>,
    runs: Vec<Run>,
    string: Option<String>,
    format: Option<u16>,
    link: Option<[u16; 3]>,
}

impl Chart {
    /// The records from the first one of a chart to its last one, or to where the room ends.
    pub fn read(stream: &[u8], mut at: usize, globals: &Globals, room: &mut usize) -> Self {
        // A chart that has lost its setting shows nothing that is hidden.
        let mut chart = Self {
            visible: true,
            ..Self::default()
        };
        if globals.version < Version::Five {
            return chart;
        }
        _ = record(stream, &mut at);
        // The records between a first and a last one belong to the one before them.
        let (mut owners, mut last) = (Vec::new(), 0);
        let (mut parent, mut source, mut cache) = (0, 0, 0);
        // The point that the format of a data point is about.
        let mut about = (0, 0);
        let mut texts: Vec<Text> = Vec::new();
        let mut depth = 0usize;
        while let Some((tag, data)) = record(stream, &mut at) {
            match tag {
                super::BOF => depth += 1,
                super::EOF if depth > 0 => depth -= 1,
                super::EOF => break,
                _ if depth > 0 => continue,
                0x1033 => owners.push(last),
                0x1034 => {
                    if owners.pop() == Some(TEXT)
                        && let Some(text) = texts.pop()
                    {
                        chart.text(text, parent, &globals.fonts);
                    }
                }
                _ => {}
            }
            let owner = owners.last().copied();
            let flags = |at| word(data, at).unwrap_or_default();
            if !matches!(tag, 0x1033 | 0x1034) {
                last = tag;
            }
            match tag {
                SERIES_RECORD => {
                    let mut series = Series::default();
                    for (source, at) in [(1, 6), (2, 4), (3, 10)] {
                        series.sources[source].count = flags(at).into();
                    }
                    if chart.series.len() < RECORDS && !spend(room, SERIES_ROOM) {
                        break;
                    }
                    add(&mut chart.series, RECORDS, series);
                }
                TEXT => {
                    let text = Text {
                        flags: flags(24),
                        value: flags(24) & 4 != 0,
                        ..Text::default()
                    };
                    add(&mut texts, TEXTS, text);
                }
                // ALRUNS
                0x1050 if owner == Some(TEXT) => {
                    if let Some(text) = texts.last_mut() {
                        text.runs = runs(data);
                    }
                }
                // FONTX
                0x1026 if owner == Some(TEXT) => {
                    if let Some(text) = texts.last_mut() {
                        text.font = word(data, 0);
                    }
                }
                // BRAI
                0x1051 => {
                    let tokens = super::tokens(data, 6).map(|(tokens, _)| tokens);
                    let own = (flags(2) & 1 != 0).then(|| flags(4));
                    source = data.first().map_or(0, |&source| usize::from(source & 3));
                    match (owner, chart.series.last_mut(), texts.last_mut()) {
                        (Some(SERIES_RECORD), Some(series), _) => {
                            let source = &mut series.sources[source];
                            if globals.graph {
                                (source.format, source.line) = (flags(4), flags(6));
                                continue;
                            }
                            let whole = tokens.unwrap_or_default();
                            source.format = flags(4);
                            source.areas = globals.links.areas(whole);
                            source.range = globals.links.text(whole, &[], None, room);
                            // Values that somebody typed into the chart have no cells.
                            let typed = tokens == Some(&[]) && data.get(1) != Some(&2);
                            source.known = typed || source.range.is_some();
                        }
                        (Some(TEXT), _, Some(text)) => text.format = own,
                        _ => {}
                    }
                }
                // SERIESTEXT
                0x100d => {
                    let string = globals.brief(data.get(2..));
                    match (owner, chart.series.last_mut(), texts.last_mut()) {
                        (Some(SERIES_RECORD), Some(series), _) => {
                            series.sources[source].text = string;
                        }
                        (Some(TEXT), _, Some(text)) => text.string = string,
                        _ => {}
                    }
                }
                // OBJECTLINK
                0x1027 if owner == Some(TEXT) => {
                    if let Some(text) = texts.last_mut() {
                        text.link = Some([flags(0), flags(2), flags(4)]);
                    }
                }
                // DATALABEXTCONTENTS
                0x086b if owner == Some(TEXT) => {
                    if let Some(text) = texts.last_mut() {
                        text.value |= flags(12) & 4 != 0;
                    }
                }
                DATA_FORMAT => {
                    about = (flags(0), flags(2));
                    if let (Some(SERIES_RECORD), Some(series), u16::MAX) =
                        (owner, chart.series.last_mut(), about.0)
                    {
                        series.order = flags(4);
                    }
                }
                // ATTACHEDLABEL
                0x100c if owner == Some(DATA_FORMAT) => {
                    let value = flags(0) & 1 != 0;
                    match (owners.iter().rev().nth(1), chart.groups.last_mut()) {
                        (Some(&CHART_FORMAT), Some(group)) => group.values = value,
                        _ => chart.labels.push(Label {
                            series: about.1.into(),
                            point: Some(about.0).filter(|&point| point != u16::MAX),
                            text: None,
                            value,
                            deleted: false,
                            format: None,
                        }),
                    }
                }
                // SERTOCRT
                0x1045 => {
                    if let Some(series) = chart.series.last_mut() {
                        series.group = flags(0).into();
                    }
                }
                // SERPARENT
                0x104a => {
                    if let Some(series) = chart.series.last_mut() {
                        series.extra = true;
                        series.parent = flags(0);
                    }
                }
                // SERAUXTREND
                0x104b => {
                    if let (Some(series), Some(data)) =
                        (chart.series.last_mut(), data.first_chunk::<12>())
                    {
                        series.extra = true;
                        series.trend = Some(Trend {
                            kind: data[0],
                            order: data[1],
                            shows: [data[10] != 0, data[11] != 0],
                        });
                    }
                }
                AXIS_PARENT => parent = flags(0) & 1,
                AXIS => {
                    let axis = Axis {
                        parent,
                        kind: flags(0),
                        title: None,
                        format: None,
                        removed: false,
                        scaled: false,
                    };
                    add(&mut chart.axes, AXES, axis);
                }
                // The number format of an axis, its line and its unit
                0x104e | 0x1021 | 0x1007 | 0x0857 if owner == Some(AXIS) => {
                    if let Some(axis) = chart.axes.last_mut() {
                        match tag {
                            0x104e => axis.format = word(data, 0),
                            0x1021 => about.0 = flags(0),
                            0x1007 => axis.removed |= about.0 == 0 && flags(8) & 4 == 0,
                            _ => axis.scaled = flags(4) != 0,
                        }
                    }
                }
                CHART_FORMAT => {
                    let group = Group {
                        parent,
                        kind: "",
                        solid: false,
                        horizontal: false,
                        stacked: false,
                        percent: false,
                        spans: false,
                        values: false,
                    };
                    add(&mut chart.groups, GROUPS, group);
                }
                0x1017..=0x101c | 0x103a | 0x103e..=0x1040 | 0x1061
                    if owner == Some(CHART_FORMAT) =>
                {
                    if let Some(group) = chart.groups.last_mut() {
                        group.record(tag, data);
                    }
                }
                // SHTPROPS
                0x1044 => chart.visible = word(data, 0).is_none_or(|flags| flags & 2 != 0),
                // DAT
                0x1063 => chart.table = true,
                // SIINDEX
                0x1065 => cache = usize::from(flags(0)),
                0x0203..=0x0205 if (1..4).contains(&cache) => {
                    let value = data.get(6..).and_then(|rest| match tag {
                        0x0203 => super::float(rest),
                        0x0205 => truth(rest),
                        _ => {
                            let text = match globals.version {
                                Version::Eight => Pieces::new(stream, &mut at, rest).string(),
                                _ => globals.long(rest),
                            };
                            text.map(|text| Value::Text(text.into()))
                        }
                    });
                    let index = usize::from(flags(0));
                    let series = chart.series.get_mut(usize::from(flags(2)));
                    let source = series.map(|series| &mut series.sources[cache]);
                    if let (Some(value), Some(source)) = (value, source.filter(|s| s.known))
                        && index < globals.points
                    {
                        if !spend(room, POINT_ROOM) {
                            break;
                        }
                        source.count = source.count.max(index + 1);
                        source.points.push(Point {
                            index,
                            format: None,
                            value,
                        });
                    }
                }
                _ => {}
            }
            // Damaged records may begin more than they end.
            if owners.len() > 64 {
                break;
            }
        }
        chart.series.truncate(RECORDS);
        chart.axes.truncate(AXES);
        chart.groups.truncate(GROUPS);
        for source in chart.series.iter_mut().flat_map(|s| &mut s.sources) {
            source.points.sort_by_key(|point| point.index);
            source.points.dedup_by_key(|point| point.index);
        }
        // The labels of each series in the order of its points. The setting of the series comes last.
        // Of two for one point the later one counts.
        let place = |label: &Label| (label.series, label.point.map_or(u32::MAX, u32::from));
        chart.labels.reverse();
        chart.labels.sort_by_key(place);
        chart.labels.dedup_by_key(|label| place(label));
        let lines = chart.series.iter().enumerate();
        let lines = lines.filter(|(_, series)| series.extra && series.trend.is_some());
        let lines =
            lines.filter_map(|(own, line)| Some((usize::from(line.parent).checked_sub(1)?, own)));
        chart.trends = lines.collect();
        chart.trends.sort_unstable();
        chart
    }

    /// The series that are drawn, each with its number in the file.
    fn drawn(&self) -> impl Iterator<Item = (usize, &Series)> {
        let all = self.series.iter().enumerate();
        all.filter(|(_, series)| !series.extra).take(SERIES)
    }

    /// Puts a text in the place that its records name, with marks around raised and lowered letters.
    fn text(&mut self, text: Text, parent: u16, fonts: &Fonts) {
        let deleted = text.flags & 0x40 != 0;
        let string = text.string.filter(|string| !string.trim().is_empty());
        let string = string.map(|string| fonts.drawn(string, text.font, &text.runs));
        match text.link {
            Some([1, ..]) => (self.title, self.untitled) = (string.filter(|_| !deleted), deleted),
            Some([kind @ (2 | 3 | 7), ..]) if !deleted => {
                let kind = [1, 0, 2][usize::from(kind.min(4)) - 2];
                let own = |axis: &&mut Axis| (axis.parent, axis.kind) == (parent, kind);
                if let Some(axis) = self.axes.iter_mut().find(own) {
                    axis.title = string;
                }
            }
            Some([4, series, point]) => self.labels.push(Label {
                series: series.into(),
                point: Some(point).filter(|&point| point != u16::MAX),
                // The program writes the others itself.
                text: string.filter(|_| text.flags & 0x10 == 0),
                value: text.value,
                deleted,
                format: text.format,
            }),
            None if !deleted => self.notes.extend(string),
            _ => {}
        }
    }

    /// Takes the values of one of its series from the cells of a sheet, which is the one at this place
    /// in the directory.
    pub fn fill(&mut self, series: usize, entry: usize, cells: &Cells<'_>, room: &mut usize) {
        let visible = self.visible;
        let Some(series) = self.series.get_mut(series) else {
            return;
        };
        // Whether the values of the series stand in a row
        let along = match series.sources[1].areas[..] {
            [(_, [top, bottom, left, right])] if (top, left) != (bottom, right) => {
                Some(top == bottom)
            }
            _ => None,
        };
        for (kind, source) in series.sources.iter_mut().enumerate() {
            // Several areas are rarely on different sheets. Then the list stays empty.
            let away = source.areas.iter().any(|&(sheet, _)| sheet != entry);
            if !source.open(kind) || away {
                continue;
            }
            let areas: Vec<_> = source.areas.iter().map(|&(_, area)| area).collect();
            let mut found = Source {
                format: source.format,
                ..Source::default()
            };
            // The copies make room for the values.
            let copies = source.points.len() * POINT_ROOM;
            *room += copies;
            // Categories over several rows and columns are names in groups.
            if let (2, &[[top, bottom, left, right]]) = (kind, &areas[..])
                && top < bottom
                && left < right
            {
                let along = along.unwrap_or(right - left > bottom - top);
                let levels = if along { top..=bottom } else { left..=right };
                for level in levels.rev().take(LEVELS) {
                    let area = match along {
                        true => [level, level, left, right],
                        false => [top, bottom, level, level],
                    };
                    let mut list = Source {
                        format: source.format,
                        ..Source::default()
                    };
                    cells.list(&mut list, &[area], visible, room);
                    found.count = found.count.max(list.count);
                    found.levels.push(list.points);
                }
            } else {
                cells.list(&mut found, &areas, visible && kind > 0, room);
            }
            (source.points, source.levels) = (found.points, found.levels);
            (source.count, source.format) = (found.count, found.format);
        }
    }

    /// Leaves out the names of the categories where no series has a value. They stand in the cells, and
    /// say nothing more beside empty ones.
    pub fn bare(&mut self) {
        let valued = |(_, series): (usize, &Series)| !series.sources[1].points.is_empty();
        let told = |label: &Label| label.text.is_some();
        if self.drawn().any(valued) || self.labels.iter().any(told) {
            return;
        }
        for series in &mut self.series {
            let categories = &mut series.sources[2];
            categories.points.clear();
            categories.levels.clear();
        }
    }

    /// Takes the values of all series from the sheet that Microsoft Graph keeps with the chart.
    pub fn plot(&mut self, sheet: &Datasheet, globals: &Globals, room: &mut usize) {
        for series in &mut self.series {
            series.extra |= !sheet.shows(series.sources[1].line);
        }
        // Graph does not title a chart by its only series.
        self.untitled |= self.title.is_none();
        let shown = Shown::default();
        let cells = Cells {
            cells: &sheet.cells,
            shown: &shown,
            globals,
        };
        let drawn: Vec<usize> = self.drawn().map(|(number, _)| number).collect();
        for number in drawn {
            let line = self.series[number].sources[1].line;
            for (kind, source) in self.series[number].sources.iter_mut().enumerate() {
                let areas = match kind {
                    0 => sheet.name(line).into_iter().collect(),
                    // Only bubbles have sizes. Others name the row of the categories instead.
                    3 if source.line == 0 => Vec::new(),
                    _ => sheet.points(source.line),
                };
                // The chart names a series by its kind and number where the sheet has no name for it.
                let named = |&[row, _, column, _]: &[u16; 4]| cells.cells.at(row, column).is_some();
                if kind == 0 && !areas.iter().any(named) {
                    source.text = None;
                }
                source.areas = areas.into_iter().map(|area| (0, area)).collect();
            }
            self.fill(number, 0, &cells, room);
            let series = &mut self.series[number];
            for source in &mut series.sources {
                source.areas = Vec::new();
            }
            // An empty line of the sheet shows nowhere.
            let [name, values, ..] = &series.sources;
            let named = name.text.is_some() || !name.points.is_empty();
            series.extra = !named && values.points.is_empty();
        }
    }

    /// The sheets whose cells the series need, each with the number of the series.
    pub fn asks(&self) -> impl Iterator<Item = (usize, usize)> {
        self.drawn().flat_map(|(number, series)| {
            let open = series.sources.iter().enumerate();
            let open = open.filter(|(kind, source)| source.open(*kind));
            let sheets = open.flat_map(|(_, source)| source.areas.iter().map(|&(sheet, _)| sheet));
            let sheets: BTreeSet<usize> = sheets.collect();
            sheets.into_iter().map(move |sheet| (sheet, number))
        })
    }

    pub fn write(&self, parts: &mut Parts, globals: &Globals, room: &mut usize) -> Result<()> {
        parts.raw(
            b"<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" \
              xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><c:chart>",
        );
        if let Some(title) = &self.title {
            words(parts, "title", title);
        }
        if self.untitled {
            parts.raw(b"<c:autoTitleDeleted val=\"1\"/>");
        }
        parts.raw(b"<c:plotArea>");
        for (group, number) in self.groups.iter().zip(0..) {
            self.group(parts, globals, group, number, room)?;
        }
        for axis in self.axes.iter().filter(|axis| axis.kind < 3) {
            let xy = |group: &Group| matches!(group.kind, "scatter" | "bubble");
            let mut groups = self.groups.iter().filter(|g| g.parent == axis.parent);
            let kind = match axis.kind {
                0 if !groups.any(xy) => "catAx",
                0 | 1 => "valAx",
                _ => "serAx",
            };
            let id = 10 * (axis.parent + 1) + axis.kind;
            let place = if axis.kind == 1 { "l" } else { "b" };
            // The title of an axis stays when somebody removes the axis itself.
            let removed = u8::from(axis.removed && axis.title.is_none());
            parts.write(format_args!(
                "<c:{kind}><c:axId val=\"{id}\"/><c:delete val=\"{removed}\"/><c:axPos val=\"{place}\"/>"
            ));
            if let Some(title) = &axis.title {
                words(parts, "title", title);
            }
            if let Some(format) = axis.format {
                self::format(parts, globals, format, room);
            }
            if axis.scaled {
                parts.raw(b"<c:dispUnits/>");
            }
            parts.write(format_args!("</c:{kind}>"));
        }
        if self.table {
            parts.raw(b"<c:dTable/>");
        }
        let visible = u8::from(self.visible);
        parts.write(format_args!(
            "</c:plotArea><c:plotVisOnly val=\"{visible}\"/></c:chart></c:chartSpace>"
        ));
        Ok(())
    }

    fn group(
        &self,
        parts: &mut Parts,
        globals: &Globals,
        group: &Group,
        number: usize,
        room: &mut usize,
    ) -> Result<()> {
        let mut series: Vec<(usize, &Series)> = self.drawn().collect();
        series.retain(|(_, series)| series.group == number);
        series.sort_by_key(|(_, series)| series.order);
        let stock = group.kind == "line" && group.spans && matches!(series.len(), 3 | 4);
        let kind = if stock { "stock" } else { group.kind };
        if kind.is_empty() {
            return Ok(());
        }
        let solid = group.solid && matches!(kind, "bar" | "line" | "pie" | "area" | "surface");
        let kind = format!("{kind}{}Chart", if solid { "3D" } else { "" });
        parts.write(format_args!("<c:{kind}>"));
        if group.kind == "bar" {
            let side = if group.horizontal { "bar" } else { "col" };
            parts.write(format_args!("<c:barDir val=\"{side}\"/>"));
        }
        if let (true, percent) = (group.stacked, group.percent) {
            let how = if percent { "percentStacked" } else { "stacked" };
            parts.write(format_args!("<c:grouping val=\"{how}\"/>"));
        }
        let xy = matches!(group.kind, "scatter" | "bubble");
        for (index, series) in series {
            let order = series.order;
            parts.write(format_args!(
                "<c:ser><c:idx val=\"{index}\"/><c:order val=\"{order}\"/>"
            ));
            let [name, values, categories, sizes] = &series.sources;
            name.name(parts, room);
            self.labels(parts, globals, group, index, room);
            self.trends(parts, index);
            let (across, up) = if xy { ("xVal", "yVal") } else { ("cat", "val") };
            for (tag, source) in [(across, categories), (up, values), ("bubbleSize", sizes)] {
                source.list(parts, globals, tag, room)?;
            }
            parts.raw(b"</c:ser>");
            parts.check()?;
        }
        for axis in self
            .axes
            .iter()
            .filter(|a| a.parent == group.parent && a.kind < 3)
        {
            let id = 10 * (axis.parent + 1) + axis.kind;
            parts.write(format_args!("<c:axId val=\"{id}\"/>"));
        }
        parts.write(format_args!("</c:{kind}>"));
        Ok(())
    }

    /// The lines through the points of a series, each with its name and what stands beside it.
    fn trends(&self, parts: &mut Parts, series: usize) {
        let first = self.trends.partition_point(|&(parent, _)| parent < series);
        let own = self.trends[first..]
            .iter()
            .take_while(|&&(parent, _)| parent == series);
        for &(_, number) in own {
            let line = &self.series[number];
            let Some(Trend { kind, order, shows }) = line.trend else {
                continue;
            };
            let kind = match kind {
                0 if order < 2 => "linear",
                0 => "poly",
                1 => "exp",
                2 => "log",
                3 => "power",
                4 => "movingAvg",
                _ => continue,
            };
            parts.raw(b"<c:trendline>");
            if let Some(name) = &line.sources[0].text {
                parts.raw(b"<c:name>");
                parts.value(name);
                parts.raw(b"</c:name>");
            }
            let [equation, fit] = shows.map(u8::from);
            parts.write(format_args!(
                "<c:trendlineType val=\"{kind}\"/><c:order val=\"{order}\"/><c:period val=\"{order}\"/>\
                 <c:dispRSqr val=\"{fit}\"/><c:dispEq val=\"{equation}\"/>"
            ));
            let label = self.labels.partition_point(|label| label.series <= number);
            let label = self.labels[..label].last();
            let label = label
                .filter(|label| label.series == number && label.point.is_none() && !label.deleted);
            if let Some(text) = label.and_then(|label| label.text.as_ref()) {
                words(parts, "trendlineLbl", text);
            }
            parts.raw(b"</c:trendline>");
        }
    }

    /// What is printed at the points of a series.
    fn labels(
        &self,
        parts: &mut Parts,
        globals: &Globals,
        group: &Group,
        series: usize,
        room: &mut usize,
    ) {
        let first = self.labels.partition_point(|label| label.series < series);
        let labels = &self.labels[first..];
        let labels = &labels[..labels.partition_point(|label| label.series == series)];
        if labels.is_empty() && !group.values {
            return;
        }
        parts.raw(b"<c:dLbls>");
        for label in labels {
            if let Some(point) = label.point {
                parts.write(format_args!("<c:dLbl><c:idx val=\"{point}\"/>"));
                label.write(parts, globals, room);
                parts.raw(b"</c:dLbl>");
            }
        }
        match labels.last().filter(|label| label.point.is_none()) {
            Some(label) => label.write(parts, globals, room),
            None => show(parts, group.values),
        }
        parts.raw(b"</c:dLbls>");
    }
}

impl Label {
    fn write(&self, parts: &mut Parts, globals: &Globals, room: &mut usize) {
        if self.deleted {
            parts.raw(b"<c:delete val=\"1\"/>");
            return;
        }
        if let Some(text) = &self.text {
            rich(parts, text);
        }
        if let Some(format) = self.format {
            self::format(parts, globals, format, room);
        }
        show(parts, self.value);
    }
}

fn show(parts: &mut Parts, value: bool) {
    let value = u8::from(value);
    parts.write(format_args!("<c:showVal val=\"{value}\"/>"));
}

/// The code of a number format, unless it is longer than one can be or no room is left for it.
fn code<'a>(globals: &'a Globals, format: u16, room: &mut usize) -> Option<&'a str> {
    let code = globals.code(format);
    (code.len() <= FORMAT && spend(room, code.len())).then_some(code)
}

fn format(parts: &mut Parts, globals: &Globals, format: u16, room: &mut usize) {
    if let Some(code) = code(globals, format, room) {
        parts.raw(b"<c:numFmt formatCode=\"");
        parts.value(code);
        parts.raw(b"\" sourceLinked=\"0\"/>");
    }
}

fn words(parts: &mut Parts, tag: &str, text: &str) {
    parts.write(format_args!("<c:{tag}>"));
    rich(parts, text);
    parts.write(format_args!("</c:{tag}>"));
}

/// A text with marks around its raised and lowered letters as runs.
fn rich(parts: &mut Parts, text: &str) {
    parts.raw(b"<c:tx><c:rich>");
    let text = text.replace('\r', "\n");
    for line in scripts::settled(&text).split('\n') {
        parts.raw(b"<a:p>");
        for (script, text) in scripts::parts(line) {
            parts.raw(match script {
                Some(Script::Raised) => b"<a:r><a:rPr baseline=\"30000\"/><a:t>",
                Some(Script::Lowered) => b"<a:r><a:rPr baseline=\"-25000\"/><a:t>",
                None => b"<a:r><a:t>".as_slice(),
            });
            parts.value(text);
            parts.raw(b"</a:t></a:r>");
        }
        parts.raw(b"</a:p>");
    }
    parts.raw(b"</c:rich></c:tx>");
}

impl Group {
    /// The kind of a group of series and how they are drawn.
    fn record(&mut self, tag: u16, data: &[u8]) {
        let flags = |at| word(data, at).unwrap_or_default();
        let (kind, place) = match tag {
            0x1017 => ("bar", 4),
            0x1018 => ("line", 0),
            0x1019 if flags(2) > 0 => ("doughnut", 0),
            0x1019 => ("pie", 0),
            0x101a => ("area", 0),
            0x101b if flags(4) & 1 != 0 => ("bubble", 0),
            0x101b => ("scatter", 0),
            0x103e | 0x1040 => ("radar", 0),
            0x103f => ("surface", 0),
            0x1061 => ("ofPie", 0),
            0x103a => {
                self.solid = true;
                return;
            }
            // CRTLINE
            _ => {
                self.spans |= flags(0) == 1;
                return;
            }
        };
        self.kind = kind;
        let flags = flags(place);
        // A bar has one more flag, in front of the others.
        let how = if kind == "bar" { flags >> 1 } else { flags };
        if matches!(kind, "bar" | "line" | "area") {
            self.horizontal = kind == "bar" && flags & 1 != 0;
            self.stacked = how & 1 != 0;
            self.percent = how & 2 != 0;
        }
    }
}

impl Source {
    /// Whether its values are looked up in the cells. `kind` is the number of the source in its series:
    /// the name of a series stands in the chart itself.
    fn open(&self, kind: usize) -> bool {
        !self.areas.is_empty() && (kind > 0 || self.text.is_none())
    }

    /// The name of a series.
    fn name(&self, parts: &mut Parts, room: &mut usize) {
        let point = || self.points.first();
        if self.text.is_none() && point().is_none() {
            return;
        }
        parts.raw(b"<c:tx>");
        if let Some(range) = &self.range {
            parts.raw(b"<c:strRef><c:f>");
            parts.value(range);
            parts.raw(b"</c:f><c:strCache><c:pt idx=\"0\">");
        }
        parts.raw(b"<c:v>");
        match &self.text {
            Some(text) => parts.value(text),
            None => point()
                .into_iter()
                .for_each(|point| value(parts, &point.value, room)),
        }
        parts.raw(b"</c:v>");
        if self.range.is_some() {
            parts.raw(b"</c:pt></c:strCache></c:strRef>");
        }
        parts.raw(b"</c:tx>");
    }

    fn list(
        &self,
        parts: &mut Parts,
        globals: &Globals,
        tag: &str,
        room: &mut usize,
    ) -> Result<()> {
        if let (Some(range), false) = (&self.range, self.levels.is_empty()) {
            return self.groups(parts, globals, range, room);
        }
        if self.range.is_none() && self.points.is_empty() {
            return Ok(());
        }
        let text = |point: &Point| matches!(point.value, Value::Shared(_) | Value::Text(_));
        let numbers = !(matches!(tag, "cat" | "xVal") && self.points.iter().any(text));
        let kind = if numbers { "num" } else { "str" };
        let inner = if self.range.is_some() { "Cache" } else { "Lit" };
        parts.write(format_args!("<c:{tag}>"));
        if let Some(range) = &self.range {
            parts.write(format_args!("<c:{kind}Ref><c:f>"));
            parts.value(range);
            parts.raw(b"</c:f>");
        }
        parts.write(format_args!("<c:{kind}{inner}>"));
        if numbers && let Some(code) = code(globals, self.format, room) {
            parts.raw(b"<c:formatCode>");
            parts.value(code);
            parts.raw(b"</c:formatCode>");
        }
        let count = self.count;
        parts.write(format_args!("<c:ptCount val=\"{count}\"/>"));
        for point in &self.points {
            let index = point.index;
            parts.write(format_args!("<c:pt idx=\"{index}\""));
            let format = point.format.filter(|_| numbers);
            if let Some(code) = format.and_then(|format| code(globals, format, room)) {
                parts.raw(b" formatCode=\"");
                parts.value(code);
                parts.raw(b"\"");
            }
            parts.raw(b"><c:v>");
            match numbers {
                true => value(parts, &point.value, room),
                false => self.label(parts, globals, point, room),
            }
            parts.raw(b"</c:v></c:pt>");
            parts.check()?;
        }
        parts.write(format_args!("</c:{kind}{inner}>"));
        if self.range.is_some() {
            parts.write(format_args!("</c:{kind}Ref>"));
        }
        parts.write(format_args!("</c:{tag}>"));
        Ok(())
    }
}

impl Source {
    /// The names of categories in groups.
    fn groups(
        &self,
        parts: &mut Parts,
        globals: &Globals,
        range: &str,
        room: &mut usize,
    ) -> Result<()> {
        parts.raw(b"<c:cat><c:multiLvlStrRef><c:f>");
        parts.value(range);
        let count = self.count;
        parts.write(format_args!(
            "</c:f><c:multiLvlStrCache><c:ptCount val=\"{count}\"/>"
        ));
        for level in &self.levels {
            parts.raw(b"<c:lvl>");
            for point in level {
                parts.write(format_args!("<c:pt idx=\"{}\"><c:v>", point.index));
                self.label(parts, globals, point, room);
                parts.raw(b"</c:v></c:pt>");
                parts.check()?;
            }
            parts.raw(b"</c:lvl>");
        }
        parts.raw(b"</c:multiLvlStrCache></c:multiLvlStrRef></c:cat>");
        Ok(())
    }

    /// The name of a category. A number among texts is written as its cell shows it.
    fn label(&self, parts: &mut Parts, globals: &Globals, point: &Point, room: &mut usize) {
        let Value::Number(number) = point.value else {
            return value(parts, &point.value, room);
        };
        let format = point.format.unwrap_or(self.format);
        if code(globals, format, room).is_none() {
            return;
        }
        let look = style(format, &globals.codes);
        let options = FormatOptions {
            date_system: match globals.date1904 {
                true => DateSystem::Date1904,
                false => DateSystem::Date1900,
            },
            ..FormatOptions::default()
        };
        let text = look.map(|look| display::text(&DataRef::Float(number), Some(&look), &options));
        parts.value(&text.map_or(Cow::Borrowed(""), Cow::Owned));
    }
}

/// As many letters of a text as a cell can hold
fn cut(text: &str) -> &str {
    let end = text.char_indices().nth(LETTERS);
    end.map_or(text, |(end, _)| &text[..end])
}

fn value(parts: &mut Parts, value: &Value, room: &mut usize) {
    match value {
        Value::Number(number) => parts.write(format_args!("{}", number + 0.)),
        // Many points can have one text.
        Value::Shared(index) if *room > 0 => {
            let text = parts.shared(*index);
            let text = cut(&text);
            if spend(room, text.len()) {
                parts.value(text);
            }
        }
        Value::Shared(_) => {}
        Value::Text(text) => parts.value(cut(text)),
        Value::Bool(value) => parts.raw(if *value { b"TRUE" } else { b"FALSE" }),
        Value::Error(code) => parts.raw(error(*code).as_bytes()),
        Value::Empty | Value::Unknown => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xls_book::Caps;

    #[test]
    fn a_chart_keeps_as_many_records_as_one_can_have() {
        let caps = Caps {
            sheets: 1,
            cells: 1,
            merges: 1,
            annotations: 1,
            bytes: 1 << 20,
            points: 1,
        };
        let globals = Globals::read(&[], Version::Eight, &caps, None).unwrap();
        let mut stream = vec![9, 8, 0, 0];
        let mut add = |tag: u16, data: &[u8]| {
            stream.extend(tag.to_le_bytes());
            stream.extend((data.len() as u16).to_le_bytes());
            stream.extend(data);
        };
        for _ in 0..20_000 {
            add(SERIES_RECORD, &[0; 12]);
            add(AXIS, &[1; 18]);
            add(CHART_FORMAT, &[0; 20]);
            add(TEXT, &[0; 32]);
        }
        // It is about the last series in the file, which is one too many.
        add(0x104a, &[0; 2]);
        add(super::super::EOF, &[]);
        let mut room = 1 << 30;
        let chart = Chart::read(&stream, 0, &globals, &mut room);
        assert_eq!(chart.series.len(), RECORDS);
        assert_eq!((chart.axes.len(), chart.groups.len()), (AXES, GROUPS));
        assert_eq!(chart.drawn().count(), SERIES);
        assert!(chart.series.iter().all(|series| !series.extra));
        assert_eq!((1 << 30) - room, RECORDS * SERIES_ROOM);
        // Without room for them the rest of the chart is left out.
        let mut room = 10 * SERIES_ROOM + 1;
        let chart = Chart::read(&stream, 0, &globals, &mut room);
        assert_eq!((chart.series.len(), room), (10, 0));
    }
}
