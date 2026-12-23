//! Arrange the series of a chart in tables, and write them with a heading or caption.
use super::{Cells, Plan, Series, sentence};
use crate::folders;
use doctwill_core::{Builder, Kind, ParentCell, Result, Source, marks, scripts};
use doctwill_renderers::Grid;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    cell::Cell,
    collections::{BTreeSet, HashMap, HashSet},
    rc::Rc,
};

/// A full 13.33 inch slide is 960 points wide. A longer axis puts several
/// categories on one point, so the drawing itself cannot tell them apart.
/// Of a longer list the first and last rows stay, which keeps the start and the
/// latest values of a time series.
pub(super) const MAX_ROWS: usize = 1_000;
/// Characters in the title of an axis, which names a column in every table. A longer
/// one stands once in the note. Excel cuts a title that comes from a cell here.
const MAX_TITLE: usize = 255;

struct Column<'c> {
    title: String,
    cells: Cow<'c, Cells>,
    /// The numbers behind the cells whose text is another.
    stored: Cow<'c, Cells>,
    /// A label of this column holds for the rows below it, up to the next label.
    spans: bool,
}

impl<'c> Column<'c> {
    fn new(title: &str, cells: Cow<'c, Cells>) -> Self {
        Self {
            title: title.into(),
            cells,
            stored: Cow::default(),
            spans: false,
        }
    }

    /// The column on its own, without the cells that no row of the table asks for.
    fn within(self, rows: &[usize]) -> Column<'static> {
        let of_rows = |cells: Cow<'_, Cells>| {
            if cells.len() <= rows.len() {
                let mut cells = cells.into_owned();
                cells.retain(|row, _| rows.binary_search(row).is_ok());
                return cells;
            }
            let of_row = |row| cells.get_key_value(row);
            let found = rows.iter().filter_map(of_row);
            found.map(|(&row, text)| (row, text.clone())).collect()
        };
        Column {
            title: self.title,
            cells: Cow::Owned(match self.spans {
                true => self.cells.into_owned(),
                false => of_rows(self.cells),
            }),
            stored: Cow::Owned(of_rows(self.stored)),
            spans: self.spans,
        }
    }

    /// `from` is the row where the label of the column before starts. A label ends
    /// where that one ends.
    fn at(&self, row: usize, from: &mut usize) -> String {
        if !self.spans {
            return self.cells.get(&row).cloned().unwrap_or_default();
        }
        let Some((&start, text)) = self.cells.range(*from..=row).next_back() else {
            return String::new();
        };
        *from = start;
        text.clone()
    }
}

struct Table {
    columns: Vec<Column<'static>>,
    rows: Vec<usize>,
    total: usize,
    /// Whether rows are missing in the middle.
    gap: bool,
}

impl Table {
    /// The first `labels` columns name a row and the others hold its values. A table without a
    /// value says nothing, unless its rows are `named`: the names of categories stand on the axis.
    fn new(columns: Vec<Column<'_>>, labels: usize, named: bool) -> Option<Self> {
        // Most columns have a cell in each row.
        let keys = |columns: &[Column<'_>]| -> Vec<usize> {
            let mut columns = columns.iter().map(|column| &*column.cells);
            let first = columns.next().into_iter().flat_map(Cells::keys);
            let others = columns.filter(|cells| !cells.keys().eq(first.clone()));
            let mut others: BTreeSet<_> = others.flat_map(Cells::keys).copied().collect();
            if others.is_empty() {
                return first.copied().collect();
            }
            others.extend(first);
            others.into_iter().collect()
        };
        let valued = keys(&columns[labels..]);
        let all = keys(&columns);
        if valued.is_empty() && !named || all.is_empty() {
            return None;
        }
        let total = all.len();
        // A category without a value is the first to go.
        let mut rows = match total > MAX_ROWS && !valued.is_empty() {
            true => valued,
            false => all,
        };
        let gap = rows.len() > MAX_ROWS;
        if gap {
            rows.drain(MAX_ROWS / 2..rows.len() - MAX_ROWS / 2);
        }
        let columns = columns.into_iter().map(|column| column.within(&rows));
        Some(Self {
            columns: columns.collect(),
            rows,
            total,
            gap,
        })
    }

    fn emit(&self, out: &mut Builder, source: &Source) -> Result<()> {
        let height = 1 + self.rows.len() + usize::from(self.gap);
        let width = self.columns.len();
        let mut grid = Grid::new(out, source.clone(), height, width, Vec::new(), None)?;
        let titles: Vec<_> = self.columns.iter().map(|c| c.title.clone()).collect();
        grid.row(out, &titles, source.clone())?;
        for (n, &row) in self.rows.iter().enumerate() {
            // The two ends must not read as neighbours.
            if self.gap && n == MAX_ROWS / 2 {
                grid.row(out, &vec!["…".to_owned(); width], source.clone())?;
            }
            let mut from = 0;
            let fields = self.columns.iter().map(|c| c.at(row, &mut from));
            grid.row(out, &fields.collect::<Vec<_>>(), source.clone())?;
        }
        grid.finish(out)?;
        let table = out.doc.tables.last_mut();
        for cell in table.into_iter().flat_map(|t| t.cells.iter_mut().flatten()) {
            // The first row has the titles, and one in the middle marks the gap.
            let gap = if self.gap {
                2 + MAX_ROWS / 2
            } else {
                usize::MAX
            };
            let row = match cell.row {
                row if row == gap => None,
                row => row.checked_sub(2 + usize::from(row > gap)),
            };
            let row = row.and_then(|row| self.rows.get(row));
            cell.value = row.and_then(|row| self.columns[cell.column - 1].stored.get(row).cloned());
        }
        Ok(())
    }
}

/// Office numbers the points of a chart without categories from one.
fn number(point: usize) -> String {
    (point as u64 + 1).to_string()
}

/// One row per category or shared x value, one column per series.
fn wide(labels: &[Cells], title: &str, series: &[&Series], named: bool) -> Option<Table> {
    let mut columns = Vec::new();
    for (n, level) in labels.iter().enumerate() {
        let title = match labels.len() {
            1 => title.to_owned(),
            _ => format!("{title} {}", n + 1),
        };
        columns.push(Column {
            spans: n + 1 < labels.len(),
            ..Column::new(&title, Cow::Borrowed(level))
        });
    }
    if columns.is_empty() {
        let points = series.iter().flat_map(|s| s.values.keys());
        let cells = points.map(|&i| (i, number(i))).collect();
        columns.push(Column::new("Point", Cow::Owned(cells)));
    }
    let lead = columns.len();
    for s in series {
        columns.push(Column {
            stored: Cow::Borrowed(&s.stored[0]),
            ..Column::new(&s.name, Cow::Borrowed(&s.values))
        });
        if !s.shown.is_empty() {
            let title = format!("{} (label)", s.name);
            columns.push(Column::new(&title, Cow::Borrowed(&s.shown)));
        }
    }
    Table::new(columns, lead, named)
}

/// One row per point, for series that each have their own x values.
fn long(series: &[&Series], x: &str, y: &str) -> Option<Table> {
    let titles = ["Series", x, y, "Size", "Label"];
    let mut columns: Vec<_> = titles.map(|t| Column::new(t, Cow::default())).into();
    columns[0].spans = true;
    let mut row = 0;
    for s in series.iter().filter(|s| !s.values.is_empty()) {
        columns[0].cells.to_mut().insert(row, s.name.clone());
        for (i, value) in &s.values {
            let across = match s.labels.last() {
                Some(labels) => labels.get(i).cloned(),
                None => Some(number(*i)),
            };
            let size = s.sizes.get(i).cloned();
            let label = s.shown.get(i).cloned();
            for (n, text) in [across, Some(value.clone()), size, label]
                .into_iter()
                .enumerate()
            {
                if let Some(text) = text {
                    columns[n + 1].cells.to_mut().insert(row, text);
                }
            }
            for (column, stored) in columns[2..].iter_mut().zip(&s.stored) {
                let stored = stored.get(i).cloned();
                let stored = stored.map(|number| (row, number));
                column.stored.to_mut().extend(stored);
            }
            row += 1;
        }
    }
    for n in [4, 3] {
        if columns[n].cells.is_empty() {
            columns.remove(n);
        }
    }
    Table::new(columns, 2, false)
}

fn too_long(title: &str) -> bool {
    title.chars().nth(MAX_TITLE).is_some()
}

/// The title of a column with the labels or values of an axis.
fn column_title<'t>(title: &'t str, default: &'t str) -> &'t str {
    if title.is_empty() || too_long(title) {
        default
    } else {
        title
    }
}

/// Series along one axis with the same labels share a table.
fn by_category(plan: &Plan<'_>) -> Vec<Table> {
    let series = || plan.series.iter().filter(|s| !s.xy);
    let mut groups: Vec<(&Series, Vec<&Series>)> = Vec::new();
    let mut known = HashMap::new();
    // The first group along each axis.
    let mut first = HashMap::new();
    let mut last: Option<(&Series, usize)> = None;
    let mut own = Vec::new();
    for s in series() {
        if s.labels.is_empty() {
            own.push(None);
            continue;
        }
        // To look up a long list takes a while, and most series share the one of their neighbour.
        let same = |other: &Series| other.along == s.along && Rc::ptr_eq(&other.labels, &s.labels);
        let group = match last.filter(|(other, _)| same(other)) {
            Some((_, group)) => group,
            None => *known.entry((s.along, &*s.labels)).or_insert_with(|| {
                groups.push((s, Vec::new()));
                groups.len() - 1
            }),
        };
        last = Some((s, group));
        first.entry(s.along).or_insert(group);
        own.push(Some(group));
    }
    for (s, own) in series().zip(own) {
        let group = match own {
            Some(group) => group,
            // Office draws a series without labels on those of its neighbours.
            None => *first.entry(s.along).or_insert_with(|| {
                groups.push((s, Vec::new()));
                groups.len() - 1
            }),
        };
        groups[group].1.push(s);
    }
    let table = |(labelled, members): (&Series, Vec<&Series>)| {
        let title = column_title(plan.axis(labelled.along), "Category");
        wide(&labelled.labels, title, &members, true)
    };
    groups.into_iter().filter_map(table).collect()
}

fn by_position(plan: &Plan<'_>) -> Vec<Table> {
    let mut groups: Vec<Vec<&Series>> = Vec::new();
    for s in plan.series.iter().filter(|s| s.xy) {
        match groups.iter_mut().find(|g| g[0].along == s.along) {
            Some(group) => group.push(s),
            None => groups.push(vec![s]),
        }
    }
    let table = |group: Vec<&Series>| {
        let first = group[0];
        let x = column_title(plan.axis(first.along), "X");
        let all = |same: fn(&Series, &Series) -> bool| group.iter().all(|s| same(s, first));
        if all(|s, first| s.labels == first.labels && s.sizes.is_empty()) {
            return wide(&first.labels, x, &group, false);
        }
        // Values of several axes share a column. The note names the axis of each series.
        let one = all(|s, first| s.measure == first.measure);
        let measure = first.measure.filter(|_| one);
        long(&group, x, column_title(plan.axis(measure), "Y"))
    };
    groups.into_iter().filter_map(table).collect()
}

fn heading(kinds: &[String], title: &str) -> String {
    let mut text = match kinds {
        [] => String::new(),
        [only] => format!("{only} "),
        [most @ .., last] => format!("{} and {last} ", most.join(", ")),
    } + "chart";
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    if !title.is_empty() {
        text.push_str(": ");
        text.push_str(title);
    }
    text
}

/// The sources of a series. The workbook that they stand in, when it is another one, has lost its
/// folders: they often hold the name of a person. PowerPoint writes `[C:\Plans\b.xlsx]Sheet1!$A$2` without
/// quotes too.
fn ranges<'a>(series: &Series<'a>) -> [Cow<'a, str>; 3] {
    series.ranges.map(|range| match range.contains('\'') {
        true => folders::formula(range),
        false => folders::text(range),
    })
}

/// The ranges behind the chart, also for a linked workbook.
fn sources(series: &[Series]) -> String {
    let ranges: Vec<_> = series.iter().map(ranges).collect();
    let labels = || ranges.iter().map(|r| &r[0]).filter(|r| !r.is_empty());
    let first = labels().next();
    let shared = labels().all(|r| Some(r) == first);
    let mut parts = Vec::new();
    if let (true, Some(range)) = (shared, first) {
        let word = if series.iter().all(|s| s.xy) {
            "X values"
        } else {
            "Categories"
        };
        parts.push(format!("{word}: {range}."));
    }
    let values: Vec<_> = std::iter::zip(series, &ranges)
        .filter(|(_, ranges)| !ranges[1].is_empty())
        .map(|(s, [labels, values, sizes])| {
            let mut text = format!("{} {values}", s.name);
            if !shared && !labels.is_empty() {
                text += &format!(" by {labels}");
            }
            if !sizes.is_empty() {
                text += &format!(" sized by {sizes}");
            }
            text
        })
        .collect();
    if !values.is_empty() {
        parts.push(format!("Values: {}.", values.join("; ")));
    }
    parts.join(" ")
}

/// A chart ready to be written, as often as the document places it.
pub(crate) struct Chart {
    /// The part a slide's graphic frame points to, for matching its bounds.
    pub slide_part: Option<String>,
    /// Whether its record tells which blocks it has, for a passage of its own.
    pub blocks_told: bool,
    kinds: String,
    title: String,
    heading: String,
    /// What the tables do not say: value axes and what is missing.
    details: String,
    sources: String,
    tables: Vec<Table>,
    /// Its trend lines, and paragraphs of text boxes drawn on the chart.
    pub notes: Vec<String>,
    /// How many trend lines show their equation, or how well they fit, and the file does not hold it.
    pub fitted: usize,
    /// Warnings about parts that were too large to read.
    pub skipped: Vec<String>,
    /// Names and ranges for the metadata, given out once for each chart part.
    series: Cell<Vec<Value>>,
}

impl Chart {
    pub(super) fn new(mut plan: Plan<'_>) -> Self {
        let mut details = Vec::new();
        let named: Vec<_> = plan.series.iter().map(|s| s.name.as_str()).collect();
        let named = named.into_iter().filter(|n| !n.is_empty());
        let named = named.collect::<Vec<_>>().join(", ");
        for (n, s) in plan.series.iter_mut().enumerate() {
            if s.name.is_empty() {
                s.name = format!("Series{}", n + 1);
            }
        }
        // The value axes in the order of their first series.
        let mut axes: Vec<(Option<usize>, Vec<&str>)> = Vec::new();
        for s in &plan.series {
            match axes.iter_mut().find(|(axis, _)| *axis == s.measure) {
                Some((_, names)) => names.push(&s.name),
                None => axes.push((s.measure, vec![&s.name])),
            }
        }
        for (axis, names) in &axes {
            let title = plan.axis(*axis);
            if title.is_empty() {
                continue;
            }
            details.push(match axes.len() {
                1 => format!("Value axis: {title}."),
                _ => format!("Value axis of {}: {title}.", names.join(", ")),
            });
        }
        let mut tables = by_category(&plan);
        tables.extend(by_position(&plan));
        // The title of the axis of categories or x values heads their column.
        // A long title, or one that no column carries because the chart has
        // no categories or the file stores no values, is told here instead.
        let carried = |title: &str| {
            let headers = tables.iter().flat_map(|t| &t.columns);
            headers.map(|c| c.title.as_str()).any(|header| {
                header == title
                    || header
                        .strip_prefix(title)
                        .and_then(|level| level.strip_prefix(' '))
                        .is_some_and(|level| level.parse::<usize>().is_ok())
            })
        };
        let mut told = HashSet::new();
        for s in &plan.series {
            let title = plan.axis(s.along);
            if !title.is_empty() && (too_long(title) || !carried(title)) && told.insert(s.along) {
                let axis = if s.xy { "X axis" } else { "Category axis" };
                details.push(format!("{axis}: {}", sentence(title.to_owned())));
            }
        }
        let valued = |s: &Series| !(s.values.is_empty() && s.shown.is_empty());
        if !plan.series.is_empty() && !plan.series.iter().any(valued) {
            if tables.is_empty() && !named.is_empty() {
                details.push(format!("Series: {named}."));
            }
            details.push("The file stores no values for this chart.".into());
        }
        for table in tables.iter().filter(|t| t.rows.len() < t.total) {
            let (kept, total) = (table.rows.len(), table.total);
            details.push(format!("The table lists {kept} of {total} points."));
        }
        if plan.omitted_series > 0 {
            details.push(format!("Series left out: {}.", plan.omitted_series));
        }
        let mut notes = Vec::new();
        for s in &plan.series {
            let lines = s.trends.iter().map(|line| {
                let name = Some(&line.name).filter(|name| **name != s.name);
                let parts = name.into_iter().chain([&line.kind, &line.label]);
                let parts = parts.map(String::as_str).filter(|part| !part.is_empty());
                parts.collect::<Vec<_>>().join(", ")
            });
            let lines: Vec<_> = lines.collect();
            let what = match lines.len() {
                0 => continue,
                1 => "Trend line",
                _ => "Trend lines",
            };
            notes.push(format!("{what} of {}: {}", s.name, lines.join("; ")));
        }
        let fitted = plan.series.iter().flat_map(|s| &s.trends);
        let fitted = fitted.filter(|line| line.fitted).count();
        let series = plan.series.iter().map(|s| {
            let [categories, values, sizes] = ranges(s);
            json!({"name": scripts::plain(&s.name), "categories": categories, "values": values, "sizes": sizes,
                "points": s.values.len()})
        });
        Self {
            slide_part: None,
            blocks_told: false,
            heading: heading(&plan.kinds, &plan.title),
            details: details.join(" "),
            sources: sources(&plan.series),
            series: Cell::new(series.collect()),
            kinds: plan.kinds.join(", "),
            title: plan.title,
            tables,
            notes,
            fitted,
            skipped: Vec::new(),
        }
    }

    /// Whether it has values, or says at least what they are about.
    pub fn tells(&self) -> bool {
        !self.tables.is_empty()
    }

    /// Write the chart under a heading when it belongs to a sheet, where `place`
    /// names the drawing and its cells, and under a caption in running text.
    pub fn emit(
        &self,
        out: &mut Builder,
        source: &Source,
        place: Option<&str>,
        parent: Option<(usize, usize, usize)>,
    ) -> Result<()> {
        let parts = [self.title.is_empty(), self.details.is_empty()];
        if parts == [true; 2] && self.tables.is_empty() && self.notes.is_empty() {
            return Ok(());
        }
        let start = out.doc.blocks.len();
        if let Some(place) = place {
            let heading = marks::own("## ") + &self.heading;
            out.prose(&heading, Kind::Heading, source.clone(), Some(2))?;
            let note = [place, &self.details, &self.sources];
            let note = note
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>();
            out.prose(&note.join(" "), Kind::Text, source.clone(), None)?;
        } else {
            let caption = match self.details.as_str() {
                "" => self.heading.clone(),
                details => format!("{} {details}", sentence(self.heading.clone())),
            };
            out.prose(&caption, Kind::Caption, source.clone(), None)?;
        }
        let first = out.doc.tables.len();
        for table in &self.tables {
            table.emit(out, source)?;
        }
        let tables: Vec<_> = (first..out.doc.tables.len()).collect();
        for &index in &tables {
            out.doc.tables[index].parent_cell =
                parent.map(|(table_index, row, column)| ParentCell {
                    table_index,
                    row,
                    column,
                });
        }
        for note in &self.notes {
            out.prose(note, Kind::Text, source.clone(), None)?;
        }
        let title = scripts::plain(&self.title);
        let mut record = json!({"kind": self.kinds, "title": title, "source": source, "tables": tables,
            "series": self.series.take()});
        if let Some(part) = &self.slide_part {
            record["part"] = json!(part);
        }
        if self.blocks_told {
            record["start_block"] = json!(start);
            record["end_block"] = json!(out.doc.blocks.len());
        }
        let fields = &mut out.doc.metadata.fields;
        let charts = fields.entry("charts".into()).or_insert_with(|| json!([]));
        if let Some(charts) = charts.as_array_mut() {
            charts.push(record);
        }
        Ok(())
    }
}
