//! Charts of XLSX, XLSM, PPTX and DOCX, read from their chart parts.
//!
//! A chart binds a series, a category and a value. It becomes a table with one
//! row per category and one column per series, holding the values exactly as the
//! part caches them. Nothing is recalculated. The embedded workbook only tells
//! which of them are hidden, and a linked one is not opened.
mod binary;
mod concealed;
mod extended;
mod office;
mod sheets;
mod tables;
pub(crate) use office::{Exchange, StandIns};
pub(crate) use sheets::Sheets;

use crate::{sheet_media::links, visibility::flagged};
use concealed::Lines;
use doctwill_core::{
    Error, Result, invalid,
    scripts::{self, Script},
};
use ooxml_numfmt::{DateSystem, FormatOptions, NumberFormat};
use roxmltree::Node;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io::{Read, Seek},
};
use tables::Chart;
use zip::ZipArchive;

/// Excel draws at most 255 series in one chart.
const MAX_SERIES: usize = 255;
const MAX_LEVELS: usize = 32;
/// Excel allows 255 characters in a number format, here in UTF-8.
const MAX_FORMAT: usize = 255 * 4;
/// Levels between a chart and its sheet or slide. Groups are rarely nested at
/// all. The bound keeps hostile nesting linear.
const MAX_NESTING: usize = 64;

/// Text by stored point index, so that a gap in the cache stays a gap.
type Cells = BTreeMap<usize, String>;

#[derive(Clone, Copy)]
struct Point<'a> {
    text: &'a str,
    format: Option<&'a str>,
}

/// A reference with its cache, or literal values. Only categories have several
/// levels. They run from the outermost to the innermost.
#[derive(Default)]
struct List<'a> {
    range: &'a str,
    format: &'a str,
    /// Text can look like a number, but no number format applies to it.
    numbers: bool,
    levels: Vec<BTreeMap<usize, Point<'a>>>,
    /// The number of points that the cache counts, with those it leaves empty.
    count: Option<usize>,
    /// The length of the list in the file.
    size: usize,
}

impl List<'_> {
    fn cells(&self) -> Cells {
        let points = self.levels.last().into_iter().flatten();
        points.map(|(&i, p)| (i, p.text.to_owned())).collect()
    }
}

#[derive(Default)]
struct Series<'a> {
    name: String,
    /// Scatter and bubble charts place a point by two numbers, not by a category.
    xy: bool,
    /// The axis along which the points follow each other, as a position in `Plan::axes`.
    along: Option<usize>,
    /// The axis that measures the values.
    measure: Option<usize>,
    labels: Vec<Cells>,
    values: Cells,
    sizes: Cells,
    /// The text of the data labels, when it says more than the cached value.
    shown: Cells,
    /// The sources of the labels, values and sizes as the file writes them.
    ranges: [&'a str; 3],
}

impl Series<'_> {
    /// Leave out these points, with their categories, sizes and labels.
    fn leave_out(&mut self, points: &HashSet<usize>) {
        let lists =
            self.labels
                .iter_mut()
                .chain([&mut self.values, &mut self.sizes, &mut self.shown]);
        for list in lists {
            list.retain(|point, _| !points.contains(point));
        }
    }
}

/// What a chart part says, before it is arranged in tables.
#[derive(Default)]
struct Plan<'a> {
    title: String,
    kinds: Vec<String>,
    /// The titles of the axes.
    axes: Vec<String>,
    series: Vec<Series<'a>>,
    omitted_series: usize,
}

impl Plan<'_> {
    fn axis(&self, position: Option<usize>) -> &str {
        position.map_or("", |n| &self.axes[n])
    }
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.tag_name().name() == name)
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |n| n.tag_name().name() == name)
}

/// The `val` attribute of a child element, which is how charts store a setting.
fn setting<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(node, name)?.attribute("val")
}

fn flag(node: Node<'_, '_>, name: &str) -> bool {
    child(node, name).is_some_and(|n| !matches!(n.attribute("val"), Some("0" | "false")))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Close a sentence unless the author did.
fn sentence(mut text: String) -> String {
    if !text.ends_with(['.', '!', '?', ':', '。']) {
        text.push('.');
    }
    text
}

/// The number of a point binds it to its category and to the other series.
fn points<'a>(list: Node<'a, '_>) -> Result<BTreeMap<usize, Point<'a>>> {
    let mut points = BTreeMap::new();
    for pt in children(list, "pt") {
        let index = pt.attribute("idx").and_then(|i| i.parse::<u32>().ok());
        let index = index.ok_or_else(|| invalid("chart point without a number"))?;
        let point = Point {
            text: child(pt, "v").unwrap_or(pt).text().unwrap_or("").trim(),
            format: pt.attribute("formatCode"),
        };
        if !point.text.is_empty() && points.insert(index as usize, point).is_some() {
            return Err(invalid("two chart points with one number"));
        }
    }
    Ok(points)
}

fn list<'a>(owner: Option<Node<'a, '_>>) -> Result<List<'a>> {
    let Some(data) = owner.and_then(|n| n.first_element_child()) else {
        return Ok(List::default());
    };
    let cache = data
        .children()
        .find(|n| n.tag_name().name().ends_with("Cache"))
        .unwrap_or(data);
    let levels = children(cache, "lvl").take(MAX_LEVELS).map(points);
    let mut levels = levels.collect::<Result<Vec<_>>>()?;
    if levels.is_empty() {
        levels.push(points(cache)?);
    }
    levels.reverse();
    let text = |node: Option<Node<'a, '_>>| node.and_then(|n| n.text()).unwrap_or("").trim();
    Ok(List {
        range: text(child(data, "f")),
        format: text(child(cache, "formatCode")),
        numbers: cache.tag_name().name().starts_with("num"),
        levels,
        count: setting(cache, "ptCount").and_then(|n| n.parse().ok()),
        size: data.range().len(),
    })
}

/// Typed text, with paragraphs and line breaks as spaces, and with [marks](scripts) around what
/// stands higher or lower than the rest. Office writes a placeholder such as `[VALUE]` for a field,
/// which `resolve` may replace. Nothing is added once the text is longer than `room`.
fn typed<'s>(rich: Node<'_, '_>, room: usize, resolve: impl Fn(&str) -> Option<&'s str>) -> String {
    let mut text = String::new();
    for node in rich.descendants() {
        if text.len() > room {
            break;
        }
        match node.tag_name().name() {
            "p" | "br" => text.push(' '),
            "t" => {
                let run = node.parent();
                let field = run.filter(|p| p.tag_name().name() == "fld");
                let value = field.and_then(|f| resolve(f.attribute("type")?));
                let words = value.or(node.text()).unwrap_or("");
                let look = run.and_then(|run| child(run, "rPr"));
                match look.and_then(raised).filter(|_| !words.trim().is_empty()) {
                    Some(script) => text.push_str(&script.mark(words)),
                    None => text.push_str(words),
                }
            }
            _ => (),
        }
    }
    one_line(&text)
}

/// Whether the look of a run raises or lowers its text. The height is a part of the size of the
/// letters.
fn raised(look: Node<'_, '_>) -> Option<Script> {
    match look
        .attribute("baseline")?
        .trim_end_matches('%')
        .parse::<f64>()
    {
        Ok(height) if height > 0. => Some(Script::Raised),
        Ok(height) if height < 0. => Some(Script::Lowered),
        _ => None,
    }
}

/// A title or series name: typed text, a cached cell or a literal.
fn words(owner: Option<Node<'_, '_>>) -> String {
    let Some(tx) = owner.and_then(|n| child(n, "tx")) else {
        return String::new();
    };
    if let Some(rich) = child(tx, "rich") {
        return typed(rich, usize::MAX, |_| None);
    }
    let cached = tx.descendants().filter(|n| n.tag_name().name() == "v");
    one_line(
        &cached
            .filter_map(|n| n.text())
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// Number formats, parsed once for each code.
struct Formats<'a> {
    parsed: HashMap<&'a str, Option<NumberFormat>>,
    options: FormatOptions,
}

impl<'a> Formats<'a> {
    fn new(dates: DateSystem) -> Self {
        Self {
            parsed: HashMap::new(),
            options: FormatOptions {
                date_system: dates,
                ..Default::default()
            },
        }
    }

    fn get(&mut self, code: &'a str) -> Option<&NumberFormat> {
        let plain = code.is_empty() || code == "@" || code.eq_ignore_ascii_case("general");
        if plain || code.len() > MAX_FORMAT {
            return None;
        }
        let parse = || crate::display::read(code);
        self.parsed.entry(code).or_insert_with(parse).as_ref()
    }

    fn apply(&mut self, code: &'a str, text: &str) -> Option<String> {
        let number = text.parse().ok().filter(|n: &f64| n.is_finite())?;
        let options = self.options.clone();
        let shown = self.get(code)?.format(number, &options);
        Some(shown.trim().to_owned()).filter(|s| !s.is_empty())
    }

    /// Category labels as the axis shows them. Dates are stored as serial
    /// numbers. A format that would merge different points, such as a month
    /// for weekly data, gives way to the full date and then to the number. So
    /// does a format that makes the labels longer than the list in the file.
    fn labels(&mut self, list: &List<'a>, axis: &'a str, dates_only: bool) -> Vec<Cells> {
        if list.levels.iter().all(BTreeMap::is_empty) {
            return Vec::new();
        }
        let axis = if self.get(axis).is_some() { axis } else { "" };
        let code = if axis.is_empty() { list.format } else { axis };
        let date = self.get(code).is_some_and(NumberFormat::is_date_format);
        if !list.numbers || list.levels.len() > 1 || (dates_only && !date) {
            let raw = |level: &BTreeMap<usize, Point<'_>>| {
                level.iter().map(|(&i, p)| (i, p.text.into())).collect()
            };
            return list.levels.iter().map(raw).collect();
        }
        let points = &list.levels[0];
        let distinct = points
            .values()
            .map(|p| p.text)
            .collect::<HashSet<_>>()
            .len();
        let mut codes = vec![""];
        if date {
            codes.extend(["yyyy-mm-dd", "yyyy-mm-dd hh:mm:ss"]);
        }
        for full in codes {
            let mut room = list.size;
            let label = |(&i, p): (&usize, &Point<'a>)| {
                let own = [full, axis, p.format.unwrap_or(list.format)];
                let code = own.into_iter().find(|c| !c.is_empty()).unwrap_or("");
                let text = self.apply(code, p.text).unwrap_or_else(|| p.text.into());
                room = room.checked_sub(text.len())?;
                Some((i, text))
            };
            let cells: Option<Cells> = points.iter().map(label).collect();
            if let Some(cells) = cells
                && cells.values().collect::<HashSet<_>>().len() == distinct
            {
                return vec![cells];
            }
        }
        vec![list.cells()]
    }
}

struct Axis<'a> {
    id: &'a str,
    title: String,
    format: &'a str,
    category: bool,
    horizontal: bool,
    removed: bool,
    /// Whether the axis counts in a unit such as millions.
    scaled: bool,
}

/// The number format of an axis or a label. It is empty when that of the source
/// cells applies.
fn own_format<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    let format = child(node, "numFmt")?;
    match format.attribute("sourceLinked") {
        Some("1" | "true") => Some(""),
        _ => format.attribute("formatCode"),
    }
}

/// The axes in the order of the file.
fn axes<'a>(area: Node<'a, '_>) -> Vec<Axis<'a>> {
    area.children()
        .filter_map(|n| {
            let kind = n
                .tag_name()
                .name()
                .strip_suffix("Ax")
                .filter(|k| *k != "ser")?;
            let removed = flag(n, "delete");
            Some(Axis {
                id: setting(n, "axId")?,
                // The title of a removed axis is not drawn either.
                title: words(child(n, "title").filter(|_| !removed)),
                format: own_format(n).unwrap_or(""),
                category: matches!(kind, "cat" | "date"),
                horizontal: matches!(setting(n, "axPos"), Some("b" | "t")),
                removed,
                scaled: child(n, "dispUnits").is_some(),
            })
        })
        .collect()
}

fn kind(plot: Node<'_, '_>) -> Option<String> {
    let name = match plot.tag_name().name() {
        "barChart" | "bar3DChart" if setting(plot, "barDir") == Some("bar") => "bar",
        "barChart" | "bar3DChart" => "column",
        "lineChart" | "line3DChart" => "line",
        "areaChart" | "area3DChart" => "area",
        "pieChart" | "pie3DChart" | "ofPieChart" => "pie",
        "doughnutChart" => "doughnut",
        "scatterChart" => "scatter",
        "bubbleChart" => "bubble",
        "radarChart" => "radar",
        "stockChart" => "stock",
        "surfaceChart" | "surface3DChart" => "surface",
        _ => return None,
    };
    Some(match setting(plot, "grouping") {
        Some("stacked") => format!("stacked {name}"),
        Some("percentStacked") => format!("100% stacked {name}"),
        _ => name.into(),
    })
}

/// A setting that Office 2013 and later keep in an extension list.
fn extension<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    let mut nodes = child(node, "extLst")?.descendants();
    nodes.find(|n| n.tag_name().name() == name)
}

/// What data labels print when the author typed no text for them.
#[derive(Clone, Copy, Default)]
struct Shows<'a> {
    removed: bool,
    value: bool,
    /// Cells that the author chose as labels.
    cell: bool,
    format: Option<&'a str>,
}

impl<'a> Shows<'a> {
    fn new(label: Node<'a, '_>) -> Self {
        let cell = extension(label, "showDataLabelsRange");
        Self {
            removed: flag(label, "delete"),
            value: flag(label, "showVal"),
            cell: cell.is_some_and(|n| n.attribute("val") != Some("0")),
            format: own_format(label),
        }
    }
}

/// The text printed at the points of a series, when it says more than the values.
/// A data table under the plot prints every value. Office computes percentages,
/// and values on a `scaled` axis, while it draws. The file does not hold them.
fn printed<'a>(
    series: Node<'a, '_>,
    plot: Shows<'a>,
    data_table: bool,
    scaled: bool,
    item: &Series<'_>,
    values: &List<'a>,
    formats: &mut Formats<'a>,
) -> Result<Cells> {
    let own = child(series, "dLbls");
    let all = own.map_or(plot, Shows::new);
    let single: HashMap<&str, _> = own
        .iter()
        .flat_map(|labels| children(*labels, "dLbl"))
        .filter_map(|label| Some((setting(label, "idx")?, label)))
        .collect();
    let chosen = extension(series, "datalabelsRange").and_then(|n| child(n, "dlblRangeCache"));
    let chosen = chosen.map(points).transpose()?.unwrap_or_default();
    // Labels can repeat a long name at every point. All of them together stay
    // within the length that the series has in the file.
    let mut room = series.range().len();
    let mut cells = Cells::new();
    for (&i, point) in values.levels.last().into_iter().flatten() {
        let label = single.get(i.to_string().as_str()).copied();
        let shows = label.map_or(all, Shows::new);
        let format = shows.format.or(all.format).filter(|f| !f.is_empty());
        let format = format.or(point.format).unwrap_or(values.format);
        let value = formats.apply(format, point.text);
        let value = value.as_deref().unwrap_or(point.text);
        let value = if scaled { "" } else { value };
        let cell = chosen.get(&i).map_or("", |p| p.text);
        let category = item.labels.last().and_then(|l| l.get(&i));
        let category = category.map_or("", String::as_str);
        let typed = label
            .and_then(|l| child(child(l, "tx")?, "rich"))
            .map(|rich| {
                typed(rich, room, |field| match field {
                    "VALUE" | "YVALUE" => Some(value),
                    "CATEGORYNAME" | "XVALUE" => Some(category),
                    "SERIESNAME" => Some(&item.name),
                    "CELLRANGE" => Some(cell),
                    "PERCENTAGE" | "BUBBLESIZE" => Some(""),
                    _ => None,
                })
            });
        // The same words say nothing more when some of them are raised.
        let repeats = |text: &str| {
            let words: String = scripts::parts(text).map(|(_, words)| words).collect();
            words == category || words == item.name
        };
        let mut text = match &typed {
            _ if shows.removed => "",
            Some(text) if repeats(text) => "",
            Some(text) => text,
            None if shows.cell => cell,
            None if shows.value => value,
            None => "",
        };
        if text.is_empty() && data_table {
            text = value;
        }
        let Some(rest) = room.checked_sub(text.len()) else {
            break;
        };
        room = rest;
        if !text.is_empty() {
            cells.insert(i, text.to_owned());
        }
    }
    let repeats = |(i, text): (&usize, &String)| {
        let value = &item.values[i];
        match (text.replace(',', "").parse::<f64>(), value.parse::<f64>()) {
            (Ok(a), Ok(b)) => (a - b).abs() <= 1e-12 * b.abs(),
            _ => text == value,
        }
    };
    if cells.iter().all(repeats) {
        cells.clear();
    }
    Ok(cells)
}

/// `dates` is the date system of the workbook, for a chart that does not name one. `sheets` are
/// those of the workbook that the series refer to.
fn classic<'a>(
    root: Node<'a, '_>,
    chart: Node<'a, '_>,
    dates: DateSystem,
    sheets: &mut dyn Lines,
) -> Result<Plan<'a>> {
    let mut plan = Plan {
        title: words(child(chart, "title")),
        ..Default::default()
    };
    let Some(area) = child(chart, "plotArea") else {
        return Ok(plan);
    };
    let mut formats = Formats::new(match child(root, "date1904") {
        None => dates,
        Some(_) if flag(root, "date1904") => DateSystem::Date1904,
        Some(_) => DateSystem::Date1900,
    });
    let axes = axes(area);
    plan.axes = axes.iter().map(|a| a.title.clone()).collect();
    let positions: HashMap<_, _> = axes.iter().enumerate().map(|(n, a)| (a.id, n)).collect();
    // Categories have an axis of their own. Points run along the horizontal one.
    let runs = |xy: bool, n: usize| match &axes[n] {
        axis if xy => axis.horizontal && !axis.category,
        axis => axis.category,
    };
    // A plot whose own axis was removed is drawn along that of the others.
    let shared = [false, true].map(|xy| {
        let along = (0..axes.len()).filter(|&n| runs(xy, n));
        along.min_by_key(|&n| axes[n].removed)
    });
    let data_table = child(area, "dTable").is_some();
    // Charts plot the cells that show, unless the author asked for hidden ones too.
    let visible = match child(chart, "plotVisOnly") {
        Some(setting) => !matches!(setting.attribute("val"), Some("0" | "false")),
        None => !sheets.plotted_without_setting(),
    };
    let plots = area.children().filter_map(|n| Some((kind(n)?, n)));
    let plots: Vec<_> = plots.collect();
    let drawn = |plot: Node<'_, '_>| child(plot, "ser").is_some();
    let any = plots.iter().any(|(_, plot)| drawn(*plot));
    for (kind, plot) in plots {
        // A plot that lost its series is not part of the drawing.
        if any && !drawn(plot) {
            continue;
        }
        if !plan.kinds.contains(&kind) {
            plan.kinds.push(kind);
        }
        let xy = matches!(plot.tag_name().name(), "scatterChart" | "bubbleChart");
        let used: Vec<_> = children(plot, "axId")
            .filter_map(|n| positions.get(n.attribute("val")?).copied())
            .collect();
        let own = used.iter().copied().find(|&n| runs(xy, n));
        // Some writers put every axis on the same side. The axis of x comes first.
        let own = own.or(used.first().copied().filter(|_| xy));
        let measure = used.iter().copied().find(|&n| Some(n) != own);
        let along = match own {
            Some(n) if axes[n].removed => shared[usize::from(xy)],
            _ => own,
        };
        let scaled = measure.is_some_and(|n| axes[n].scaled);
        let format = along.map_or("", |n| axes[n].format);
        let shows = child(plot, "dLbls").map_or_else(Shows::default, Shows::new);
        for series in children(plot, "ser") {
            if plan.series.len() == MAX_SERIES {
                plan.omitted_series += 1;
                continue;
            }
            let labels = list(child(series, if xy { "xVal" } else { "cat" }))?;
            let values = list(child(series, if xy { "yVal" } else { "val" }))?;
            let sizes = list(child(series, "bubbleSize"))?;
            let mut item = Series {
                name: words(Some(series)),
                xy,
                along,
                measure,
                labels: formats.labels(&labels, format, xy),
                values: values.cells(),
                sizes: sizes.cells(),
                shown: Cells::new(),
                ranges: [labels.range, values.range, sizes.range],
            };
            item.shown = printed(
                series,
                shows,
                data_table,
                scaled,
                &item,
                &values,
                &mut formats,
            )?;
            let valued = !item.values.is_empty();
            // A category can have a name and no value. The chart shows it all the same.
            let named = item.labels.iter().flat_map(Cells::keys);
            let points: BTreeSet<_> = item.values.keys().chain(named).copied().collect();
            let concealed = match visible {
                false => None,
                true if valued => concealed::hidden(values.range, values.count, points, sheets),
                // Without a value, each list of cells can tell how many points there are.
                true => {
                    let count = values.count.filter(|&count| count > 0).or(labels.count);
                    if concealed::gone(values.range, sheets) {
                        continue;
                    }
                    [values.range, labels.range].into_iter().find_map(|range| {
                        concealed::hidden(range, count, points.iter().copied(), sheets)
                    })
                }
            };
            if let Some(concealed) = concealed.filter(|c| !c.is_empty()) {
                item.leave_out(&concealed);
                // A series whose points are all hidden is not drawn at all.
                let mut names = item.labels.iter();
                if item.values.is_empty() && (valued || names.all(Cells::is_empty)) {
                    continue;
                }
            }
            plan.series.push(item);
        }
    }
    // Office titles a chart by its only series unless the title was removed.
    if let ([only], true, false) = (
        plan.series.as_slice(),
        plan.title.is_empty(),
        flag(chart, "autoTitleDeleted"),
    ) {
        plan.title.clone_from(&only.name);
    }
    Ok(plan)
}

/// A part of the package, within the bounds of a tree.
fn part_text<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Result<String> {
    crate::tree::text(zip, name)
}

/// The paragraphs of text boxes that the author drew on the chart. One part
/// holds them all.
fn notes<R: Read + Seek>(zip: &mut ZipArchive<R>, part: &str) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    let shapes = links(zip, part, "chartUserShapes")?.into_values().min();
    let Some(shapes) = shapes else {
        return Ok(notes);
    };
    let xml = part_text(zip, &shapes)?;
    let doc = crate::tree::parse(&xml)?;
    for body in doc
        .descendants()
        .filter(|n| n.tag_name().name() == "txBody")
    {
        let shape = body
            .parent()
            .and_then(|s| child(child(s, "nvSpPr")?, "cNvPr"));
        if shape
            .and_then(|s| s.attribute("hidden"))
            .is_some_and(flagged)
        {
            continue;
        }
        let text = children(body, "p").map(|p| typed(p, usize::MAX, |_| None));
        notes.extend(text.filter(|t| !t.is_empty()));
    }
    Ok(notes)
}

fn load<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    part: &str,
    dates: DateSystem,
    sheets: &mut dyn Lines,
) -> Result<Chart> {
    let mut chart = read(&part_text(zip, part)?, dates, sheets)?;
    // Text boxes that cannot be read leave the chart as it is.
    match notes(zip, part) {
        Ok(notes) => chart.notes = notes,
        Err(error @ Error::Limit(..)) => {
            chart
                .skipped
                .push(format!("Text boxes of {part} skipped: {error}"));
        }
        Err(_) => {}
    }
    Ok(chart)
}

fn read(xml: &str, dates: DateSystem, sheets: &mut dyn Lines) -> Result<Chart> {
    let doc = crate::tree::parse(xml)?;
    let root = doc.root_element();
    let chart = child(root, "chart").ok_or_else(|| invalid("chart part without a chart"))?;
    let plan = match child(root, "chartData") {
        Some(data) => extended::plan(data, chart, dates)?,
        None => classic(root, chart, dates, sheets)?,
    };
    Ok(Chart::new(plan))
}
