//! Worksheets of an OpenDocument spreadsheet. One element can stand for a million rows, so rows
//! stay as they are in the file until they are written.
use super::{
    bands::{self, Bands, Hiding, MAX_COLUMNS, MAX_ROWS, Names, Writer},
    display,
    frames::Frames,
    media::Pictures,
    merged_start::{Order, put_back, uncover},
    odf::{Element, Runs, Styles, attr, axis, count, tag},
    office::sheet_title,
    room::{self, Budget, End, Gauge},
    spreadsheet::address,
    uncached::Uncached,
    unseen::Unseen,
};
use crate::tree::Document;
use calamine::Dimensions;
use doctwill_core::{Builder, Error, Kind, Result, Source, marks, scripts};
use std::{
    cell::OnceCell,
    collections::{BTreeSet, HashMap},
};

#[path = "ods_long.rs"]
pub(crate) mod long;

#[derive(Default)]
struct Hidden {
    rows: Runs,
    columns: Runs,
    /// Rows and columns that show and are thinner than `bands::LINE`, with their size in points.
    low: Vec<(std::ops::Range<usize>, f32)>,
    narrow: Vec<(std::ops::Range<usize>, f32)>,
    /// The empty cells between filled rows. The number of a style is its place in `SIDES`.
    frames: Frames,
}

/// Whether a cell has a line at the left and at the right.
const SIDES: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

/// The size of a row or a column in a list of small ones.
fn small(sizes: &[(std::ops::Range<usize>, f32)], at: u32) -> Option<f32> {
    let i = sizes.partition_point(|(lines, _)| lines.end <= at as usize);
    let (lines, size) = sizes.get(i)?;
    lines.contains(&(at as usize)).then_some(*size)
}

impl Hiding for Hidden {
    fn row(&self, row: u32) -> bool {
        self.rows.contains(row as usize)
    }
    fn column(&self, column: u32) -> bool {
        self.columns.contains(column as usize)
    }
    fn behind(&self, row: u32) -> u32 {
        let end = self
            .rows
            .end(row as usize)
            .map(|end| end.min(MAX_ROWS as usize) as u32);
        end.unwrap_or(row + 1)
    }
    fn low(&self, row: u32) -> Option<f32> {
        small(&self.low, row)
    }
    fn narrow(&self, column: u32) -> Option<f32> {
        small(&self.narrow, column)
    }
    fn lines(&self, row: u32, columns: &[u32]) -> usize {
        self.frames.lines(row, columns)
    }
}

/// A filled cell and the columns it stands for.
#[derive(Clone)]
struct Cell<'a> {
    columns: std::ops::Range<u32>,
    node: Element<'a>,
    text: String,
}

impl Cell<'_> {
    fn value(&self) -> bands::Value<'_> {
        let types = self.node.attributes().filter(|a| a.name() == "value-type");
        if types.clone().any(|a| a.value() == "error") {
            return bands::Value::Other;
        }
        match types.map(|a| a.value()).next() {
            Some("float" | "currency" | "percentage") => {
                number(self.node).map_or(bands::Value::Other, bands::Value::Number)
            }
            Some("date" | "time") => bands::Value::Date(bands::mark(&self.text)),
            Some("boolean") => bands::Value::Other,
            _ => bands::Value::Text(&self.text),
        }
    }
}

struct Row<'a> {
    rows: std::ops::Range<u32>,
    node: Element<'a>,
    cells: Vec<Cell<'a>>,
    /// Merges by their first column, with the number of rows and columns
    spans: Vec<(u32, u32, u32)>,
}

fn number(cell: Element<'_>) -> Option<f64> {
    attr(cell, "value")?
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite())
}

/// A value whose file has no text for it, in the form a sheet would show.
fn stored(cell: Element<'_>) -> Option<String> {
    let text = match attr(cell, "value-type") {
        Some("float" | "currency") => number(cell).map(display::general),
        Some("percentage") => number(cell).map(|n| display::general(n * 100.0) + "%"),
        Some("boolean") => attr(cell, "boolean-value").map(str::to_uppercase),
        Some("time") => attr(cell, "time-value").and_then(clock),
        _ => None,
    };
    text.or_else(|| {
        [
            "string-value",
            "date-value",
            "time-value",
            "boolean-value",
            "value",
        ]
        .iter()
        .find_map(|key| attr(cell, key))
        .map(str::to_owned)
    })
}

/// `PT08H30M00S` as `08:30:00`
fn clock(duration: &str) -> Option<String> {
    let (hours, rest) = duration.strip_prefix("PT")?.split_once('H')?;
    let (minutes, rest) = rest.split_once('M')?;
    let seconds = rest.strip_suffix('S')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    (digits(hours) && digits(minutes) && digits(seconds))
        .then(|| format!("{hours:0>2}:{minutes:0>2}:{seconds:0>2}"))
}

/// `2024-01-31T08:30:00` as `2024-01-31 08:30:00`, and a midnight as the day alone
fn moment(date: &str) -> Option<String> {
    let whole = date.split_once('.').map_or(date, |(whole, _)| whole);
    let whole = whole.strip_suffix("T00:00:00").unwrap_or(whole);
    let plain = |b: u8| b.is_ascii_digit() || matches!(b, b'-' | b':' | b'T');
    (whole.bytes().all(plain)).then(|| whole.replacen('T', " ", 1))
}

/// The number that the conditions of a data style are about. Those of days and times only ask for
/// its sign, so any day and any time will do.
fn sized(cell: Element<'_>) -> Option<f64> {
    match attr(cell, "value-type")? {
        "float" | "currency" | "percentage" => number(cell),
        "date" => Some(45_000.0),
        "time" => Some(0.5),
        "boolean" => Some(f64::from(attr(cell, "boolean-value") == Some("true"))),
        _ => None,
    }
}

/// The value behind the text of a cell, as [`display::stored`] gives it for other workbooks.
/// `tells` says whether the format of the cell shows something of it.
fn behind(cell: Element<'_>, text: &str, tells: impl FnOnce() -> bool) -> Option<String> {
    let mut dash = false;
    let value = match attr(cell, "value-type")? {
        "float" | "currency" | "percentage" => {
            let n = number(cell)?;
            // The dash that many formats show for zero tells it. Other words tell no number.
            dash = n == 0.0 && !text.contains(char::is_alphanumeric);
            if !dash && !text.contains(char::is_numeric) {
                return None;
            }
            display::general(n)
        }
        "date" => attr(cell, "date-value").and_then(moment)?,
        "time" => attr(cell, "time-value").and_then(clock)?,
        _ => return None,
    };
    display::unless_shown(value, text).filter(|_| dash || tells())
}

/// The lines of text in a cell or a drawing. A cell can be divided into a table of its own, and
/// each row of that is one line.
fn collect<'a>(
    styles: &Styles<'a>,
    nodes: &[Element<'a>],
    lines: &mut Vec<String>,
    depth: usize,
    links: bool,
) -> Result<()> {
    let mut inside = Vec::new();
    for node in nodes {
        styles.lines(*node, lines, &mut inside, depth, links)?;
    }
    for table in inside.into_iter().filter(|n| tag(*n) == "table") {
        for (row, _, _) in axis(table, "table-row").filter(|row| !row.1) {
            let cells = row.children().filter(|n| tag(*n) == "table-cell");
            let parts = cells.flat_map(|n| n.children()).filter(|n| n.is_element());
            let mut line = Vec::new();
            collect(
                styles,
                &parts.collect::<Vec<_>>(),
                &mut line,
                depth + 1,
                links,
            )?;
            lines.push(line.join("\t"));
        }
    }
    Ok(())
}

/// Whether a cell annotation holds note text (beyond creator/date metadata).
fn annotation_has_text(node: Element<'_>) -> bool {
    node.children()
        .filter(|n| n.is_element() && !matches!(tag(*n), "creator" | "date" | "date-string"))
        .any(|n| {
            n.descendants()
                .any(|d| d.is_text() && d.text().is_some_and(|t| !t.trim().is_empty()))
        })
}

/// What a cell shows, if the file says it. Drawings float over the sheet, so they go to `shapes`.
fn content<'a>(
    styles: &Styles<'a>,
    cell: Element<'a>,
    shapes: &mut Vec<Element<'a>>,
    notes: &mut usize,
) -> Result<Option<String>> {
    let mut lines = Vec::new();
    let mut has_note = false;
    for child in cell.children().filter(|n| n.is_element()) {
        match tag(child) {
            "p" | "h" | "list" | "section" | "numbered-paragraph" | "table" => {
                collect(styles, &[child], &mut lines, 0, false)?;
            }
            // Cell notes are left out of the sheet text and counted, like Excel notes.
            "annotation" => has_note |= annotation_has_text(child),
            "detective" | "cell-range-source" | "title" | "desc" => (),
            _ => shapes.push(child),
        }
    }
    if has_note {
        *notes = notes.saturating_add(1);
    }
    Ok(match lines.len() {
        0 => None,
        1 => Some(lines.remove(0)),
        _ => Some(lines.join("\n").trim_matches('\n').to_owned()),
    })
}

struct Linked {
    marked: String,
    targets: Vec<(String, String)>,
}

/// What a cell shows with the addresses of its links, if it has any. `text` is the same without them.
fn linked<'a>(styles: &Styles<'a>, cell: Element<'a>, text: &str) -> Result<Option<Linked>> {
    if !cell.descendants().any(|node| tag(node) == "a") {
        return Ok(None);
    }
    // What does not show was counted with the text.
    let counted = (styles.concealed.get(), styles.unseen.get());
    let mut lines = Vec::new();
    for child in cell.children().filter(|n| n.is_element()) {
        if let "p" | "h" | "list" | "section" | "numbered-paragraph" | "table" = tag(child) {
            collect(styles, &[child], &mut lines, 0, true)?;
        }
    }
    styles.concealed.set(counted.0);
    styles.unseen.set(counted.1);
    let linked = lines.join("\n").trim_matches('\n').to_owned();
    let same = marks::marked(&linked) && marks::words(&linked) == scripts::plain(text);
    if !same {
        return Ok(None);
    }
    // Only the reader's link marks survive style visibility and paragraph checks.
    // Ordinary bracketed text and hidden XML descendants are not evidence.
    let (text, parts) = marks::parts(&linked);
    let mut targets = Vec::new();
    let mut from = None;
    for part in parts {
        let mark = &text[part.clone()];
        if mark == "[" {
            from = Some(part.end);
        } else if let Some(url) = mark.strip_prefix("](").and_then(|s| s.strip_suffix(')'))
            && let Some(start) = from.take()
            && let Some(url) = super::odf::link_target(url)
        {
            targets.push((text[start..part.start].to_owned(), url));
        }
    }
    Ok(Some(Linked {
        marked: linked,
        targets,
    }))
}

/// Reads the sheets one by one.
pub(super) fn parse<'a>(
    out: &mut Builder,
    body: Element<'a>,
    styles: &Styles<'a>,
    common: &str,
    markers: bool,
    mut pictures: Option<Pictures<'_, '_, '_>>,
) -> Result<()> {
    // Bold type and number formats can come from the common styles. They are read when a table
    // depends on them.
    let (shared, full, skipped) = (OnceCell::new(), OnceCell::new(), OnceCell::new());
    let all = || {
        full.get_or_init(|| {
            let shared: &Option<Document<'_>> = shared.get_or_init(|| {
                crate::tree::parse(common)
                    .inspect_err(|error| {
                        if crate::tree::exceeded(error) {
                            let _ = skipped.set(format!("styles.xml skipped: {error}"));
                        }
                    })
                    .ok()
            });
            let shared = shared.as_ref().map(|tree| tree.root_element());
            Styles::new(body.document().root_element(), shared)
        })
    };
    let mut names = Vec::new();
    let mut budget = Budget::new(&out.limits);
    let mut uncached = Uncached::new(&out.limits);
    let mut sheets = Vec::new();
    let mut end = 0;
    for table in body.descendants().filter(|n| tag(*n) == "table") {
        // A table inside a cell is not a sheet. Neither is the stored copy of linked data.
        let linked = table.parent().is_some_and(|n| tag(n) == "dde-link");
        if linked || table.range().start < end {
            continue;
        }
        end = table.range().end;
        if attr(table, "display") == Some("false") || styles.hides("table", table) {
            crate::visibility::left_out(out, "sheets", 1);
            continue;
        }
        sheets.push(table);
    }
    for (index, &table) in sheets.iter().enumerate() {
        let name = attr(table, "name").unwrap_or("Sheet");
        let rest = sheets.len() - index;
        let title = |out: &mut Builder| {
            if markers {
                out.mark("sheet", index + 1);
            }
            sheet_title(out, name, markers)
        };
        if !budget.lost.title(out, name, rest, title)? {
            break;
        }
        names.push(name);
        let more = rest > 1;
        let found = sheet(
            out,
            styles,
            &all,
            name,
            table,
            &mut budget,
            &mut uncached,
            more,
        )?;
        // With OCR, the pictures of the shapes, at their row of the sheet.
        if let Some(pictures) = pictures.as_mut() {
            for (row, image) in found {
                let source = Source::Sheet {
                    sheet: name.into(),
                    row,
                };
                pictures.session.handed.words = super::odf::words(image);
                match attr(image, "href").filter(|h| !h.is_empty()) {
                    Some(href)
                        if href.contains(':') || href.starts_with('/') || href.contains("..") =>
                    {
                        let reason = format!("it is the separate file {href}, which is not opened");
                        pictures.session.not_read(out, &source, reason);
                    }
                    Some(href) => pictures.part(out, href.trim_start_matches("./"), source)?,
                    None => {
                        if let Some(data) = image.children().find(|n| tag(*n) == "binary-data") {
                            pictures.inline(out, data.text().unwrap_or_default(), source)?;
                        }
                    }
                }
            }
        }
    }
    if let Some(warning) = skipped.into_inner() {
        out.warn(warning);
    }
    uncached.report(out);
    budget.lost.report(out);
    budget.links.finish(out);
    out.field("sheet_names", names);
    Ok(())
}

/// The cells, drawings and notes of a sheet. Returns the pictures, each with its row. `more` says
/// whether another sheet follows.
#[allow(clippy::too_many_arguments)]
fn sheet<'a, 's: 'f, 'f>(
    out: &mut Builder,
    styles: &Styles<'a>,
    all: &dyn Fn() -> &'f Styles<'s>,
    name: &str,
    table: Element<'a>,
    budget: &mut Budget,
    uncached: &mut Uncached,
    more: bool,
) -> Result<Vec<(Option<usize>, Element<'a>)>> {
    let limit = out.limits.max_cells;
    let mut hidden = Hidden::default();
    let mut defaults = Vec::new();
    let mut at = 0usize;
    for (column, gone, _) in axis(table, "table-column") {
        let end = at.saturating_add(count(column, "number-columns-repeated")?);
        if gone {
            hidden.columns.push(at, end);
        } else if let Some(width) = styles.size("table-column", column) {
            hidden.narrow.push((at..end, width));
        }
        if let Some(style) = attr(column, "default-cell-style-name") {
            defaults.push((at..end, style));
        }
        at = end;
    }
    // The style of a cell can stand in its row or its column.
    let style = |cell: Element<'a>, column: usize, row: Element<'a>| {
        let own = attr(cell, "style-name").or_else(|| attr(row, "default-cell-style-name"));
        own.or_else(|| {
            let i = defaults.partition_point(|(columns, _)| columns.end <= column);
            let (columns, style) = defaults.get(i)?;
            columns.contains(&column).then_some(*style)
        })
    };
    // What the sheet shows for a cell, and whether the cell keeps its content to itself. Some cells
    // of a protected sheet do, and so does one whose format shows nothing of its value.
    let protected = attr(table, "protected") == Some("true");
    let read = |text: Option<String>, cell: Element<'a>, column: usize, row: Element<'a>| {
        let value = || stored(cell).filter(|value| !value.trim().is_empty());
        let told = text.is_some();
        let text = text.or_else(value).unwrap_or_default();
        if text.trim().is_empty() {
            return (String::new(), told && value().is_some());
        }
        // Without a text in the file, only the format can say what shows.
        let silent = |style: &str| {
            protected && styles.is_secret(style)
                || !told && all().tells(style, sized(cell)) == Some(false)
        };
        match (protected || !told) && style(cell, column, row).is_some_and(silent) {
            true => (String::new(), true),
            false => (text, false),
        }
    };
    let mut concealed = 0usize;
    let mut notes = 0usize;
    let mut bands = Bands::default();
    let mut rows: Vec<Row<'a>> = Vec::new();
    let mut shapes: Vec<(Option<usize>, Element<'a>)> = table
        .children()
        .filter(|n| tag(*n) == "shapes")
        .map(|n| (None, n))
        .collect();
    // A few bytes can stand for any number of cells, so another sheet may need all that is left.
    let follows = || if more { usize::MAX } else { 0 };
    let mut at = 0usize;
    let (mut overflow, mut beyond) = (Vec::new(), 0usize);
    let mut abbreviated = false;
    // The texts of cells with links, by the places of these cells in the file
    let mut links = HashMap::new();
    let source = &table.document().input_text().as_bytes()[table.range()];
    let has_links = memchr::memmem::find(source, b"href=").is_some();
    // Formulas without a stored result: their rows, the first column and how many there are in each.
    let mut open: Vec<(std::ops::Range<usize>, usize, usize)> = Vec::new();
    for (node, gone, _) in axis(table, "table-row") {
        let start = at;
        let repeat = count(node, "number-rows-repeated")?;
        at = at
            .checked_add(repeat)
            .ok_or(Error::Limit("ODS rows", MAX_ROWS as usize))?;
        if gone {
            hidden.rows.push(start, at);
        } else if let Some(height) = styles.size("table-row", node) {
            hidden.low.push((start..at, height));
        }
        let (mut cells, mut spans) = (Vec::new(), Vec::new());
        // The empty cells before the first filled one, with the places of their styles in `SIDES`
        let mut empty = Vec::new();
        let (mut column, mut filled) = (0usize, 0usize);
        for cell in node.children() {
            let covered = match tag(cell) {
                "table-cell" => false,
                "covered-table-cell" => true,
                _ => continue,
            };
            let first = column;
            column = column
                .checked_add(count(cell, "number-columns-repeated")?)
                .ok_or(Error::Limit("ODS row cells", MAX_COLUMNS as usize))?;
            let mut floating = Vec::new();
            let (before, pictures) = (styles.concealed.get(), styles.unseen.get());
            let text = content(styles, cell, &mut floating, &mut notes)?;
            let (mut text, silent) = read(text, cell, first, node);
            // A formula that has been calculated has a result of some type, also an empty one.
            if text.trim().is_empty()
                && !silent
                && !covered
                && let Some(formula) = attr(cell, "formula")
                && attr(cell, "value-type").is_none()
                && !style(cell, first, node).is_some_and(|style| {
                    protected && styles.is_secret(style)
                        || all().tells(style, Some(1.0)) == Some(false)
                })
            {
                text = crate::uncached::placeholder();
                if !protected {
                    text += &uncached.beside(&crate::uncached::spoken(formula));
                }
                let columns = first..column.min(MAX_COLUMNS as usize);
                let mut shown = columns.filter(|&column| !gone && !hidden.columns.contains(column));
                if let Some(first) = shown.next() {
                    open.push((start..at, first, 1 + shown.count()));
                }
            }
            if !gone && !hidden.columns.contains(first) {
                shapes.extend(floating.into_iter().map(|node| (Some(start + 1), node)));
            } else {
                // What a hidden row or column holds counts with it.
                styles.concealed.set(before);
                styles.unseen.set(pictures);
            }
            if !covered {
                let tall = count(cell, "number-rows-spanned")?.min(MAX_ROWS as usize);
                let wide = count(cell, "number-columns-spanned")?.min(MAX_COLUMNS as usize);
                if (tall > 1 || wide > 1) && first < MAX_COLUMNS as usize {
                    spans.push((first as u32, tall as u32, wide as u32));
                }
            }
            if text.trim().is_empty() {
                if silent && !gone {
                    let columns = first..column.min(MAX_COLUMNS as usize);
                    let columns = columns.filter(|&column| !hidden.columns.contains(column));
                    let cells = columns.count().saturating_mul(at - start);
                    concealed = concealed.saturating_add(cells);
                }
                if !gone
                    && !covered
                    && cells.is_empty()
                    && column <= MAX_COLUMNS as usize
                    && let Some(style) = style(cell, first, node)
                {
                    let sides = styles.sides(style);
                    let style = SIDES.iter().position(|&own| own == sides);
                    empty.push((first as u32..column as u32, style.map(|style| style as u32)));
                }
                continue;
            }
            // ODF stores a repeated row or cell only once. A run that
            // cannot fit the supported grid still has an explicit value.
            // Do not fill the sheet with copies or relocate later cells.
            if first >= MAX_COLUMNS as usize || start >= MAX_ROWS as usize {
                if !gone && !hidden.columns.contains(first) {
                    match overflow.len() < out.limits.max_blocks {
                        true => overflow.push((start + 1, first + 1, text)),
                        false => beyond += 1,
                    }
                    abbreviated = true;
                }
                continue;
            }
            let last = if column > MAX_COLUMNS as usize {
                abbreviated = true;
                first + 1
            } else {
                column
            };
            filled += last - first;
            if has_links && let Some(text) = linked(styles, cell, &text)? {
                links.insert(cell.range().start, text);
            }
            cells.push(Cell {
                columns: first as u32..last as u32,
                node: cell,
                text,
            });
        }
        if !gone {
            // A gap with more rows is one, whatever they look like.
            for row in (start..at.min(MAX_ROWS as usize)).take(bands::FAR as usize) {
                for (columns, style) in &empty {
                    hidden.frames.cells(row as u32, columns.clone(), *style);
                }
                if !cells.is_empty() {
                    hidden.frames.filled(row as u32);
                    break;
                }
            }
        }
        // Even a valid whole-column fill can contain more rows than
        // the default output block budget. Preserve the first occurrence
        // and keep later rows at their true addresses. Lower user limits
        // on otherwise representable grids still apply.
        let mut last = at;
        if filled > 0
            && (at > MAX_ROWS as usize
                || (repeat > doctwill_core::Limits::default().max_blocks
                    && repeat > out.limits.max_blocks))
        {
            abbreviated = true;
            last = start + 1;
        }
        if gone {
            // Only what is merged with rows below can show.
            spans.retain(|&(_, tall, _)| tall > 1);
            if spans.is_empty() {
                cells.truncate(1);
            }
        }
        if start < MAX_ROWS as usize && !(cells.is_empty() && spans.is_empty()) {
            rows.push(Row {
                rows: start as u32..last.min(MAX_ROWS as usize) as u32,
                node,
                cells,
                spans,
            });
        }
    }
    hidden.frames.end_row();
    hidden.frames.look(|| SIDES.into());
    let (mut spans, over) = merges(&rows, limit);
    let (mut rows, below) = placed(rows, &mut spans, &hidden)?;
    // What stands below this row may lie behind an area that is not known.
    let over = over.map(|row| End {
        row,
        limit: ("max_cells", limit),
    });
    let mut end = None;
    let mut gauge = Gauge::cells(&out.limits, budget.cells);
    // The cells that show, those with a value in a column that does not, and the bytes of both.
    let before = budget.cells;
    let (mut used, mut aside, mut size) = (before, 0usize, 0usize);
    'rows: for row in rows.iter().filter(|row| !row.cells.is_empty()) {
        if hidden.row(row.rows.start) {
            bands.reached(row.rows.start, &hidden);
            bands.hidden_rows(row.rows.clone());
            continue;
        }
        for r in row.rows.clone() {
            if over.is_some_and(|over| over.row <= r) {
                end = over;
                break 'rows;
            }
            bands.reached(r, &hidden);
            for cell in &row.cells {
                for c in cell.columns.clone() {
                    if hidden.column(c) {
                        bands.hidden_column(r, c);
                        aside += 1;
                    } else {
                        bands.cell(r, c, cell.value());
                        used += 1;
                        size = size.saturating_add(cell.text.len());
                    }
                }
            }
            end = gauge.end(used, r, &follows);
            if used - before + aside > limit {
                end.get_or_insert(End {
                    row: r,
                    limit: ("max_cells", limit),
                });
            }
            if end.is_some() {
                break 'rows;
            }
        }
    }
    let short = long::end(table);
    let end = end.or(short.map(|(end, _)| end));
    let (concealed_rows, concealed_columns) = bands.concealed();
    crate::visibility::left_out(out, "rows", concealed_rows);
    crate::visibility::left_out(out, "columns", concealed_columns);
    let mut bands = bands.finish();
    if let Some(end) = end {
        bands::cut(&mut bands, end.row);
    }
    let bands = bands::merge(bands, spans.clone(), &hidden, &mut budget.merged)?;
    let bold = |cell: &Cell<'a>, row: &Row<'a>| {
        style(cell.node, cell.columns.start as usize, row.node)
            .is_some_and(|style| all().is_bold("table-cell", style))
    };
    let mut heavy = bands::undecided(&bands, &hidden);
    for r in heavy.rows() {
        let row = &rows[rows.partition_point(|row| row.rows.end <= r)];
        for cell in &row.cells {
            if (cell.columns.clone()).any(|column| !hidden.column(column)) {
                heavy.add(r, bold(cell, row));
            }
        }
    }
    let mut bands = bands::join(bands, &hidden, &heavy, &mut budget.spare);
    bands::attach(&mut bands, &hidden, budget.remaining, &mut budget.spare);
    let area = (bands.iter()).fold(0usize, |n, band| n.saturating_add(band.area()));
    budget.remaining = budget.remaining.saturating_sub(area);
    // A sheet that may come near the limit keeps its texts, for it may have to be written again. A
    // letter can take several in the document, and a cell of a table with merged areas has tags.
    let each = if spans.is_empty() { 4 } else { 60 };
    let most = size
        .saturating_mul(8)
        .saturating_add(area.saturating_mul(each));
    let left = out.limits.max_output_bytes - out.doc.content.len();
    let near = out.include_table_cells || most > left;
    let over = |end: End| match near {
        true => Ok(Err(end)),
        false => Err(Error::Limit(end.limit.0, end.limit.1)),
    };
    // What follows can need any part of the room.
    let follows = || match more || !shapes.is_empty() || !overflow.is_empty() {
        true => usize::MAX,
        false => 0,
    };
    let ((unseen, held), end) = room::sheet(out, end, &mut budget.links, |out, end, catalog| {
        if let Some(end) = end {
            bands::cut(&mut bands, end.row);
        }
        if let Some(full) = bands::fit(&mut bands, out, &follows) {
            *end = Some(full);
        }
        let (mut unseen, mut held) = (Unseen::new(spans.clone(), Vec::new()), 0);
        for &(row, first) in &below {
            if end.is_none_or(|end| row < end.row) {
                unseen.under(first);
            }
        }
        let mut shown = Vec::new();
        let mut rows = rows.iter_mut().peekable();
        let mut names = Names::default();
        let mut gauge = Gauge::bytes(&out.limits, out.doc.content.len());
        for band in &bands {
            let mut writer = Writer::new(out, name, band)?;
            for &r in &band.rows {
                let first = catalog.len();
                let mut budget = out.limits.max_output_bytes;
                while let Some(row) = rows.next_if(|row| row.rows.end <= r) {
                    if !near {
                        row.cells = Vec::new();
                    }
                }
                let mut values = Vec::new();
                if let Some(row) = rows.peek_mut().filter(|row| row.rows.start <= r) {
                    let again = near || r + 1 < row.rows.end;
                    for cell in &mut row.cells {
                        let columns = cell.columns.clone();
                        shown.clear();
                        shown.extend(
                            columns.filter(|&c| !hidden.column(c) && !unseen.below((r, c))),
                        );
                        let tells = || {
                            let style = style(cell.node, cell.columns.start as usize, row.node);
                            style.is_none_or(|s| all().tells(s, sized(cell.node)) == Some(true))
                        };
                        let cells = out.include_table_cells && !shown.is_empty();
                        let stored = cells
                            .then(|| behind(cell.node, &cell.text, tells))
                            .flatten();
                        let link = links.get(&cell.node.range().start);
                        if let Some(link) = link {
                            'cells: for &column in &shown {
                                for (label, target) in &link.targets {
                                    if catalog.full() {
                                        break 'cells;
                                    }
                                    catalog.add(name, (r, column), label, target);
                                }
                            }
                        }
                        let link = link.filter(|_| !out.plain_cells).map(|link| &link.marked);
                        let size = link.unwrap_or(&cell.text).len();
                        let size = size + stored.as_ref().map_or(0, String::len);
                        let size = shown.len().saturating_mul(size);
                        let Some(rest) = budget.checked_sub(size) else {
                            return over(gauge.full(r));
                        };
                        budget = rest;
                        held += shown.len();
                        let shown = shown.iter().copied();
                        if let Some(text) = link {
                            values.extend(shown.map(|c| (c, text.clone(), stored.clone())));
                        } else if !again && cell.columns.len() == 1 {
                            let text = &mut cell.text;
                            values.extend(shown.map(|c| (c, std::mem::take(text), stored.clone())));
                        } else {
                            values.extend(shown.map(|c| (c, cell.text.clone(), stored.clone())));
                        }
                    }
                }
                if let Some(end) = writer.fits(out, &mut values, &mut gauge, r, &follows)? {
                    return over(end);
                }
                writer.locate(out, catalog.since(first));
            }
            if let Some(end) = writer.ends(out, &mut names, &gauge)? {
                return over(end);
            }
        }
        Ok(Ok((unseen, held)))
    })?;
    budget.cells = used;
    if let Some(end) = end {
        budget.cells = before + held;
        if short != Some((end, false)) {
            budget.lost.rows(name, end);
        }
    }
    for (rows, first, count) in open {
        let last = end.map_or(rows.end, |end| rows.end.min(end.row as usize));
        let place = || address(rows.start as u32, first as u32);
        uncached.add(
            name,
            place,
            count.saturating_mul(last.saturating_sub(rows.start)),
        );
    }
    let place = format!("sheet {name}");
    if abbreviated {
        out.warn(format!("Sheet {name} has repetitions beyond the supported grid or block budget. Oversized runs are shown once and cells outside the grid are listed by position."));
        let mut full = (beyond > 0).then_some(("max_blocks", out.limits.max_blocks));
        for (row, column, text) in overflow {
            let source = Source::Sheet {
                sheet: name.into(),
                row: Some(row),
            };
            let text = format!("Row {row}, column {column}: {text}");
            let written = room::whole(out, |out| out.prose(&text, Kind::Text, source, None))?;
            beyond += usize::from(written.is_some());
            full = written.or(full);
        }
        if let Some(limit) = full {
            room::missing(out, "value", &place, beyond, limit);
        }
    }
    crate::visibility::left_out(out, "cells", concealed);
    crate::visibility::left_out(out, "notes", notes);
    unseen.report(out, name, true);
    // With OCR, the pictures of the shapes, for the caller to read.
    let mut images = Vec::new();
    let mut full: Option<(usize, room::Limit)> = None;
    for (row, shape) in shapes {
        let mut lines = Vec::new();
        collect(styles, &[shape], &mut lines, 0, false)?;
        let mut found = Vec::new();
        styles.shown_pictures(shape, &mut found);
        if styles.named {
            // What describes a picture stands in its sign.
            let told: Vec<&str> = (found.iter().copied())
                .flat_map(super::odf::described)
                .collect();
            lines.retain(|line| !told.contains(&line.trim()));
        }
        let written = room::whole(out, |out| {
            for line in &lines {
                let line = line.trim();
                if !line.is_empty() {
                    let source = Source::Sheet {
                        sheet: name.into(),
                        row,
                    };
                    let text = line.replace('\n', &marks::own("  \n"));
                    out.prose(&text, Kind::Text, source, None)?;
                }
            }
            Ok(())
        })?;
        if let Some(limit) = written {
            full = Some((full.map_or(1, |(count, _)| count + 1), limit));
        }
        if styles.pictures || styles.hands {
            images.extend(found.into_iter().map(|n| (row, n)));
        }
    }
    if let Some((count, limit)) = full {
        room::missing(out, "text box", &place, count, limit);
    }
    Ok(images)
}

/// The rows of a sheet, and the merged areas that hide something below their text: the row in which
/// each begins to show, and its first cell.
type Placed<'a> = (Vec<Row<'a>>, Vec<(u32, (u32, u32))>);

/// Puts the first cells of merged areas where the areas begin to show. Equal rows stay one, but for
/// the first of them: only there a text can come from a hidden row above.
fn placed<'a>(rows: Vec<Row<'a>>, spans: &mut [Dimensions], hidden: &Hidden) -> Result<Placed<'a>> {
    let moved = &uncover(spans, hidden);
    if moved.is_empty() {
        return Ok((rows, Vec::new()));
    }
    let lines = moved.iter().flat_map(|(first, place)| [first.0, place.0]);
    let lines: BTreeSet<u32> = lines.collect();
    let part = |row: &Row<'_>| lines.range(row.rows.clone()).next().is_some();
    let (apart, mut placed): (Vec<_>, Vec<_>) = rows.into_iter().partition(part);
    let runs = apart.iter().flat_map(|row| {
        let second = row.rows.start + 1;
        let runs = [row.rows.start..second, second..row.rows.end].into_iter();
        runs.filter(|rows| !rows.is_empty())
            .map(move |rows| (rows, row))
    });
    let mut cells = runs.flat_map(|(rows, row)| {
        row.cells.iter().flat_map(move |cell| {
            let rows = rows.clone();
            let columns = cell.columns.clone();
            columns.map(move |c| ((rows.start, c), (rows.clone(), row.node, cell)))
        })
    });
    let mut order = Order::new(moved, false);
    while let Some(((r, c), (rows, node, cell))) = order.next(|| Ok(cells.next()))? {
        let cell = Cell {
            columns: c..c + 1,
            ..cell.clone()
        };
        match placed.last_mut().filter(|row| row.rows.start == r) {
            Some(row) => row.cells.push(cell),
            None => placed.push(Row {
                rows: if rows.start == r { rows } else { r..r + 1 },
                node,
                cells: vec![cell],
                spans: Vec::new(),
            }),
        }
    }
    // Of equal rows, only the first two were looked at. The others are like the second one.
    let bare = |&(row, column): &(u32, u32)| {
        let i = apart.partition_point(|line| line.rows.end <= row);
        let looked = apart
            .get(i)
            .map_or(row, |line| row.min(line.rows.start + 1));
        order.bare.contains_key(&(looked, column))
    };
    let bare = order.bare.iter().filter(|(place, _)| bare(place));
    put_back(
        spans,
        &bare.map(|(&place, &first)| (place, first)).collect(),
    );
    let below = order.below.iter().flat_map(|((r, c), (rows, ..))| {
        let (r, c) = (*r, *c);
        let rows = rows.clone().zip(r..);
        rows.map(move |(row, r)| (row, (r, c)))
    });
    let below = below.collect();
    placed.sort_by_key(|row| row.rows.start);
    Ok((placed, below))
}

/// The merges down to the last row with data. Where two of them overlap, the first one counts. From
/// the row on that comes back with them, they are not known.
fn merges(rows: &[Row<'_>], limit: usize) -> (Vec<Dimensions>, Option<u32>) {
    let mut merges = Vec::new();
    // For each column, the first row below the merge that reaches into it
    let mut covered: Vec<u32> = Vec::new();
    let mut steps = 0usize;
    let last = rows.iter().rfind(|row| !row.cells.is_empty());
    let end = last.map_or(0, |last| last.rows.end);
    for row in rows.iter().take_while(|row| row.rows.start < end) {
        let several = row.rows.len() > 1;
        for r in row.rows.start..row.rows.end.min(end) {
            for &(column, tall, wide) in &row.spans {
                let tall = if several { 1 } else { tall };
                let mut right = (column + wide).min(MAX_COLUMNS);
                steps += wide as usize;
                if steps > limit {
                    return (merges, Some(r));
                }
                covered.resize(covered.len().max(right as usize), 0);
                if covered[column as usize] > r {
                    continue;
                }
                if let Some(next) = (column + 1..right).find(|&c| covered[c as usize] > r) {
                    right = next;
                }
                let bottom = (r + tall).min(MAX_ROWS);
                covered[column as usize..right as usize].fill(bottom);
                if bottom > r + 1 || right > column + 1 {
                    merges.push(Dimensions {
                        start: (r, column),
                        end: (bottom - 1, right - 1),
                    });
                }
            }
        }
    }
    (merges, None)
}
