//! Worksheets of an OpenDocument spreadsheet. One element can stand for a million rows, so rows
//! stay as they are in the file until they are written.
use super::{
    bands::{self, Bands, Hiding, MAX_COLUMNS, MAX_ROWS, Names, Writer},
    display,
    media::Pictures,
    merged_start::{Order, put_back, uncover},
    odf::{Element, Runs, Styles, attr, axis, count, tag},
    office::sheet_title,
    spreadsheet::address,
    uncached::Uncached,
    unseen::Unseen,
};
use calamine::Dimensions;
use doctwill_core::{Builder, Error, Kind, Result, Source, scripts};
use roxmltree::Document;
use std::{cell::OnceCell, collections::BTreeSet};

#[path = "ods_compact.rs"]
pub(crate) mod compact;

#[derive(Default)]
struct Hidden {
    rows: Runs,
    columns: Runs,
    /// Rows and columns that show and are thinner than `bands::LINE`, with their size in points.
    low: Vec<(std::ops::Range<usize>, f32)>,
    narrow: Vec<(std::ops::Range<usize>, f32)>,
}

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
) -> Result<()> {
    let mut inside = Vec::new();
    for node in nodes {
        styles.lines(*node, lines, &mut inside, depth)?;
    }
    for table in inside.into_iter().filter(|n| tag(*n) == "table") {
        for (row, _, _) in axis(table, "table-row").filter(|row| !row.1) {
            let cells = row.children().filter(|n| tag(*n) == "table-cell");
            let parts = cells.flat_map(|n| n.children()).filter(|n| n.is_element());
            let mut line = Vec::new();
            collect(styles, &parts.collect::<Vec<_>>(), &mut line, depth + 1)?;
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
                collect(styles, &[child], &mut lines, 0)?;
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
    let mut remaining = out.limits.max_cells;
    let mut spare = out.limits.max_cells / 8;
    let mut uncached = Uncached::new(&out.limits);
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
        let name = attr(table, "name").unwrap_or("Sheet");
        names.push(name);
        if markers {
            out.mark("sheet", names.len());
        }
        sheet_title(out, name, markers)?;
        let found = sheet(
            out,
            styles,
            &all,
            name,
            table,
            &mut remaining,
            &mut spare,
            &mut uncached,
        )?;
        // With OCR, the pictures of the shapes, at their row of the sheet.
        if let Some(pictures) = pictures.as_mut() {
            for (row, image) in found {
                let source = Source::Sheet {
                    sheet: name.into(),
                    row,
                };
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
    out.field("sheet_names", names);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn sheet<'a, 's: 'f, 'f>(
    out: &mut Builder,
    styles: &Styles<'a>,
    all: &dyn Fn() -> &'f Styles<'s>,
    name: &str,
    table: Element<'a>,
    remaining: &mut usize,
    spare: &mut usize,
    uncached: &mut Uncached,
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
    let (mut at, mut total) = (0usize, 0usize);
    let mut overflow = Vec::new();
    let mut abbreviated = false;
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
                let shown = columns.filter(|&column| !gone && !hidden.columns.contains(column));
                let shown: Vec<_> = shown.collect();
                let place =
                    || address(start as u32, shown.first().copied().unwrap_or(first) as u32);
                uncached.add(name, place, shown.len().saturating_mul(at - start));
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
                continue;
            }
            // ODF stores a repeated row or cell only once. A run that
            // cannot fit the supported grid still has an explicit value.
            // Do not fill the sheet with copies or relocate later cells.
            if first >= MAX_COLUMNS as usize || start >= MAX_ROWS as usize {
                if !gone && !hidden.columns.contains(first) {
                    if overflow.len() >= out.limits.max_blocks {
                        return Err(Error::Limit("max_blocks", out.limits.max_blocks));
                    }
                    total = total.saturating_add(1);
                    overflow.push((start + 1, first + 1, text));
                    abbreviated = true;
                }
                continue;
            }
            let end = if column > MAX_COLUMNS as usize {
                abbreviated = true;
                first + 1
            } else {
                column
            };
            filled += end - first;
            cells.push(Cell {
                columns: first as u32..end as u32,
                node: cell,
                text,
            });
        }
        // Even a valid whole-column fill can contain more rows than
        // the default output block budget. Preserve the first occurrence
        // and keep later rows at their true addresses. Lower user limits
        // on otherwise representable grids still apply.
        let mut end = at;
        if filled > 0
            && (at > MAX_ROWS as usize
                || (repeat > doctwill_core::Limits::default().max_blocks
                    && repeat > out.limits.max_blocks))
        {
            abbreviated = true;
            end = start + 1;
        }
        total = total.saturating_add(filled.saturating_mul(end - start));
        if total > limit {
            return Err(Error::Limit("max_cells", limit));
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
                rows: start as u32..end.min(MAX_ROWS as usize) as u32,
                node,
                cells,
                spans,
            });
        }
    }
    let mut spans = merges(&rows, limit)?;
    let (rows, below) = placed(rows, &mut spans, &hidden)?;
    for row in rows.iter().filter(|row| !row.cells.is_empty()) {
        for r in row.rows.clone() {
            bands.reached(r, &hidden);
            if hidden.row(r) {
                bands.hidden_row(r);
                continue;
            }
            for cell in &row.cells {
                for c in cell.columns.clone() {
                    if hidden.column(c) {
                        bands.hidden_column(r, c);
                    } else {
                        bands.cell(r, c, cell.value());
                    }
                }
            }
        }
    }
    let (concealed_rows, concealed_columns) = bands.concealed();
    crate::visibility::left_out(out, "rows", concealed_rows);
    crate::visibility::left_out(out, "columns", concealed_columns);
    let bands = bands::merge(bands.finish(), spans.clone(), &hidden, &out.limits)?;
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
    let mut bands = bands::join(bands, &hidden, &heavy, spare);
    bands::attach(&mut bands, &hidden, *remaining, spare);
    let mut unseen = Unseen::new(spans, Vec::new());
    below.into_iter().for_each(|first| unseen.under(first));
    let mut shown = Vec::new();
    let mut rows = rows.into_iter().peekable();
    let mut names = Names::default();
    for band in &bands {
        *remaining = remaining
            .checked_sub(band.area())
            .ok_or(Error::Limit("max_cells", limit))?;
        let mut writer = Writer::new(out, name, band)?;
        let mut budget = out.limits.max_output_bytes;
        for &r in &band.rows {
            while rows.next_if(|row| row.rows.end <= r).is_some() {}
            let mut values = Vec::new();
            if let Some(row) = rows.peek_mut().filter(|row| row.rows.start <= r) {
                let again = r + 1 < row.rows.end;
                for cell in &mut row.cells {
                    let columns = cell.columns.clone();
                    shown.clear();
                    shown.extend(columns.filter(|&c| !hidden.column(c) && !unseen.below((r, c))));
                    let tells = || {
                        let style = style(cell.node, cell.columns.start as usize, row.node);
                        style.is_none_or(|s| all().tells(s, sized(cell.node)) == Some(true))
                    };
                    let cells = out.include_table_cells && !shown.is_empty();
                    let stored = cells
                        .then(|| behind(cell.node, &cell.text, tells))
                        .flatten();
                    let size = cell.text.len() + stored.as_ref().map_or(0, String::len);
                    let size = shown.len().saturating_mul(size);
                    budget = budget.checked_sub(size).ok_or(Error::Limit(
                        "max_output_bytes",
                        out.limits.max_output_bytes,
                    ))?;
                    let shown = shown.iter().copied();
                    if !again && cell.columns.len() == 1 {
                        let text = &mut cell.text;
                        values.extend(shown.map(|c| (c, std::mem::take(text), stored.clone())));
                    } else {
                        values.extend(shown.map(|c| (c, cell.text.clone(), stored.clone())));
                    }
                }
            }
            writer.row(out, &mut values)?;
        }
        writer.finish(out, &mut names)?;
    }
    if abbreviated {
        out.warn(format!("Sheet {name} has repetitions beyond the supported grid or block budget. Oversized runs are shown once and cells outside the grid are listed by position."));
        for (row, column, text) in overflow {
            let text = scripts::tagged(&text);
            out.block(
                &format!("Row {row}, column {column}: {text}"),
                Kind::Text,
                Source::Sheet {
                    sheet: name.into(),
                    row: Some(row),
                },
                None,
            )?;
        }
    }
    crate::visibility::left_out(out, "cells", concealed);
    crate::visibility::left_out(out, "notes", notes);
    unseen.report(out, name, true);
    // With OCR, the pictures of the shapes, for the caller to read.
    let mut images = Vec::new();
    for (row, shape) in shapes {
        let mut lines = Vec::new();
        collect(styles, &[shape], &mut lines, 0)?;
        for line in &lines {
            let line = scripts::tagged(line);
            let line = line.trim();
            if !line.is_empty() {
                let source = Source::Sheet {
                    sheet: name.into(),
                    row,
                };
                out.block(&line.replace('\n', "  \n"), Kind::Text, source, None)?;
            }
        }
        let mut found = Vec::new();
        styles.shown_pictures(shape, &mut found);
        if styles.pictures {
            images.extend(found.into_iter().map(|n| (row, n)));
        }
    }
    Ok(images)
}

/// The rows of a sheet, and the first cells of the merged areas that hide something below their text.
type Placed<'a> = (Vec<Row<'a>>, Vec<(u32, u32)>);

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
    let mut order = Order::new(moved);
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
    put_back(spans, &order.bare);
    let below = order.below.iter().flat_map(|((r, c), (rows, ..))| {
        let (r, c) = (*r, *c);
        (0..rows.len() as u32).map(move |i| (r + i, c))
    });
    let below = below.collect();
    placed.sort_by_key(|row| row.rows.start);
    Ok((placed, below))
}

/// The merges down to the last row with data. Where two of them overlap, the first one counts.
fn merges(rows: &[Row<'_>], limit: usize) -> Result<Vec<Dimensions>> {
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
                    return Err(Error::Limit("max_cells", limit));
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
    Ok(merges)
}
