//! A single file, read in order. Keep the passage and its citation, without
//! serializing the index, evidence graph, search units or raw macro source.
use crate::{
    Beside, Document, Error, Format, Loader, Result, Source, is_workbook, label, route_input,
};
use serde_json::Value;
use std::{borrow::Cow, collections::HashSet, path::Path};

/// The short text and the document whose warnings and readings apply to it.
pub struct Explanation {
    pub text: String,
    pub document: Document,
}

const SIZE: usize = 4096;

impl Loader {
    /// Read one file as passages with their places. Never execute workbook programs.
    pub fn explain(&self, path: impl AsRef<Path>) -> Result<Explanation> {
        let path = path.as_ref();
        self.explain_bytes(path, self.read_input(path)?)
    }

    /// The same reading for a file already held in memory.
    pub fn explain_bytes(&self, path: impl AsRef<Path>, bytes: Vec<u8>) -> Result<Explanation> {
        let path = path.as_ref();
        let mut options = self.options;
        let limits = options.limits;
        if bytes.len() > limits.max_input_bytes {
            return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
        }
        let (route, _) = route_input(path, &bytes, limits)?;
        let format = route.format;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // A wrong extension must not send the workbook pass to the wrong reader.
        let reader = if Format::detect(path).ok() == Some(format) {
            Cow::Borrowed(path)
        } else {
            Cow::Owned(path.with_extension(label(format)))
        };
        let mut out = Text::new(safe(&name), limits.max_output_bytes);
        options.include_macro_source = false;
        options.include_formulas = true;
        options.include_workflows = is_workbook(format) || format == Format::Xls;
        options.include_table_cells = !is_workbook(format) && format != Format::Pbix;
        let mut doc = if is_workbook(format) {
            let mut book = self.services.passages(&reader, bytes, options, SIZE, &|| {
                let counter = std::cell::RefCell::new(crate::tokens::Counter::default());
                Box::new(move |s| counter.borrow_mut().tokens(s))
            })?;
            for p in std::mem::take(&mut book.packets) {
                let text = table_reading(&book, &p).unwrap_or(p.text);
                out.add(workbook_place(&p.evidence), text)?;
            }
            let mut doc = book.document;
            for message in book.lost {
                if !doc.warnings.contains(&message) {
                    doc.warnings.push(message);
                }
            }
            doc
        } else {
            let (mut doc, _, notes, stored) = if format == Format::Pbix {
                (
                    self.services.powerbi_passages(&reader, &bytes, options)?,
                    None,
                    Vec::new(),
                    None,
                )
            } else {
                self.services
                    .indexed(&reader, bytes.into(), options, true, true)?
            };
            for part in doctwill_chunking::for_reading(&doc, SIZE)? {
                let place = location(&part.sources);
                let body = match &part.sources[..] {
                    [
                        Source::Cad {
                            layout,
                            layer,
                            handle,
                            ..
                        },
                    ] if part.text.starts_with('{') => {
                        drawing(&part.text, layout, layer, handle.as_deref()).unwrap_or(part.text)
                    }
                    _ => part.text,
                };
                out.add(place, body)?;
            }
            for (place, text) in notes {
                let at = match place {
                    // The slide does not show these words. Say so, as the passages do.
                    Beside::Slide(n) => {
                        Place::new(format!("slide {n}, notes"), format!("s{n} notes"))
                    }
                    Beside::Cell(sheet, cell) => {
                        Place::new(format!("{sheet}, {cell}"), format!("{sheet}!{cell}"))
                    }
                };
                out.add(at, text)?;
            }
            if format == Format::Xls {
                let counter = std::cell::RefCell::new(crate::tokens::Counter::default());
                let (formulas, lost) = crate::workbook::legacy_formulas(
                    &doc,
                    SIZE,
                    doc.blocks.len(),
                    limits.max_output_bytes,
                    stored.as_deref(),
                    &|s| counter.borrow_mut().tokens(s),
                );
                for p in formulas {
                    out.add(workbook_place(&p.evidence), p.text)?;
                }
                doc.warnings.extend(lost);
            }
            doc
        };
        if let Some(flows) = doc.metadata.fields.get("workflows") {
            out.workflows(flows)?;
        }
        if let Some(notice) = route.notice
            && !doc.warnings.contains(&notice)
        {
            doc.warnings.insert(0, notice);
        }
        Ok(Explanation {
            text: out.finish(&mut doc.warnings)?,
            document: doc,
        })
    }
}

/// CAD records are written by our drawing reader. Keep their values and
/// coordinates together and put layout, layer and handle in the citation.
fn drawing(text: &str, layout: &str, layer: &str, handle: Option<&str>) -> Option<String> {
    use std::fmt::Write;
    fn show(out: &mut String, value: &Value) {
        match value {
            Value::Array(items) => {
                out.push('(');
                for (i, x) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    show(out, x);
                }
                out.push(')');
            }
            Value::Object(fields) => {
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(k);
                    out.push('=');
                    show(out, v);
                }
            }
            Value::String(s) => out.push_str(s),
            other => {
                let _ = write!(out, "{other}");
            }
        }
    }
    let value: Value = serde_json::from_str(text).ok()?;
    let fields = value.as_object()?;
    let mut result = fields.get("type")?.as_str()?.to_owned();
    for (key, v) in fields {
        match key.as_str() {
            "type" => continue,
            // The same words again, with the codes of their format.
            "text" if fields.contains_key("shown") => continue,
            "layout" if v == layout => continue,
            "layer" if v == layer => continue,
            "handle" if handle.is_some() && v.as_str() == handle => continue,
            _ => (),
        }
        result.push_str(" · ");
        result.push_str(key);
        result.push('=');
        show(&mut result, v);
    }
    Some(result)
}

/// A name from the caller or the file cannot begin another citation.
fn safe(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

#[derive(Default)]
struct Place {
    full: String,
    short: String,
}

impl Place {
    fn new(full: String, short: String) -> Self {
        Self {
            full: safe(&full),
            short: safe(&short),
        }
    }
    fn span(what: &str, letter: &str, first: usize, last: usize) -> Self {
        let range = if first == last {
            first.to_string()
        } else {
            format!("{first}-{last}")
        };
        Self::new(
            format!("{what}{} {range}", if first == last { "" } else { "s" }),
            format!("{letter}{range}"),
        )
    }
}

fn first(names: &[&str], sep: &str) -> String {
    let mut visible = names[..names.len().min(3)].join(sep);
    if names.len() > 3 {
        visible.push('…');
    }
    visible
}

fn distinct<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    names.filter(|name| seen.insert(*name)).take(4).collect()
}

/// The workbook reader writes A1 addresses. Sort columns by length
/// first so that Z precedes AA, and retain the original letters.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Column<'a>(usize, &'a str);

fn coordinate(cell: &str) -> Option<(Column<'_>, usize)> {
    let at = cell.find(|c: char| c.is_ascii_digit())?;
    let (column, row) = cell.split_at(at);
    if column.is_empty() || !column.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some((Column(at, column), row.parse().ok()?))
}

/// Keep each complete range, including isolated formula cells. When
/// they would make the place too long, cite the enclosing rectangle.
fn workbook_cells(sheet: &str, cells: &[&str]) -> Option<String> {
    const WIDTH: usize = 80;
    let commas = cells.len().checked_sub(1)?;
    let width =
        sheet.chars().count() + 2 + commas + cells.iter().map(|s| s.chars().count()).sum::<usize>();
    if width <= WIDTH || cells.len() == 1 {
        return Some(cells.join(","));
    }
    let mut corners = cells.iter().flat_map(|s| s.split(':')).map(coordinate);
    let (mut left, mut top) = corners.next()??;
    let (mut right, mut bottom) = (left, top);
    for corner in corners {
        let (col, row) = corner?;
        left = left.min(col);
        right = right.max(col);
        top = top.min(row);
        bottom = bottom.max(row);
    }
    Some(format!("{}{top}:{}{bottom}", left.1, right.1))
}

/// The index keeps one line per row. Only the short reading groups
/// equal neighbours or numbers a row with no first cell. The range
/// can cross blank and hidden rows, so take numbers from visible cells.
fn table_reading(book: &crate::workbook::Workbook, p: &crate::workbook::Packet) -> Option<String> {
    use std::fmt::Write;

    if p.kind != "row" || p.part.is_some() || p.cells.is_empty() {
        return None;
    }
    let mut cells = book.cells(p).peekable();
    let mut blocks = p.text.split("\n\n");
    let mut out = String::with_capacity(p.text.len());
    // The reader may have joined several tables on one sheet. Each
    // has its own heading, range and run of cell references.
    for evidence in p.evidence.iter().filter(|e| e["role"] != "title") {
        evidence.get("table")?;
        let area = evidence["range"].as_str()?;
        let (a, b) = area.split_once(':').unwrap_or((area, area));
        let (left, first) = coordinate(a)?;
        let (right, last) = coordinate(b)?;
        let mut rows = Vec::new();
        while let Some(cell) = cells.peek() {
            let (col, row) = coordinate(&cell.address)?;
            // Titles and column names precede the first data row.
            if rows.is_empty() && row < first {
                cells.next();
                continue;
            }
            if !(first..=last).contains(&row) || !(left..=right).contains(&col) {
                break;
            }
            match rows.last_mut() {
                Some((previous, _)) if *previous > row => return None,
                Some((previous, missing)) if *previous == row => *missing &= col != left,
                _ => rows.push((row, col != left)),
            }
            cells.next();
        }
        if rows.first()?.0 != first || rows.last()?.0 != last {
            return None;
        }
        // A label merged down the first column still identifies the
        // rows it covers. A merged title above the table does not.
        if let Some(merged) = p.data.get("merged") {
            for span in merged.as_array()? {
                let (a, b) = span.as_str()?.split_once(':')?;
                let (from, top) = coordinate(a)?;
                let (to, bottom) = coordinate(b)?;
                if !(from..=to).contains(&left) || bottom < first || top >= last {
                    continue;
                }
                let at = rows.partition_point(|&(row, _)| row <= top);
                for (row, missing) in &mut rows[at..] {
                    if *row > bottom {
                        break;
                    }
                    *missing = false;
                }
            }
        }
        let mut lines = blocks.next()?.rsplitn(rows.len() + 1, '\n');
        let mut body: Vec<_> = lines.by_ref().take(rows.len()).collect();
        let head = lines.next()?;
        if !head.lines().next()?.contains(area) {
            return None;
        }
        body.reverse();
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(head);
        let mut start = 0;
        while start < rows.len() {
            let (number, missing) = rows[start];
            let mut end = start;
            while end + 1 < rows.len()
                && rows[end].0.checked_add(1) == Some(rows[end + 1].0)
                && body[end] == body[end + 1]
            {
                end += 1;
            }
            out.push('\n');
            if end > start {
                write!(out, "rows {number}-{}: ", rows[end].0).ok()?;
            } else if missing {
                write!(out, "row {number}: ").ok()?;
            }
            out.push_str(body[start]);
            start = end + 1;
        }
    }
    // An incomplete or ambiguous mapping leaves the passage intact.
    (cells.next().is_none() && blocks.next().is_none()).then_some(out)
}

/// The same locations a workbook passage gives as sheet, cells or row range.
fn workbook_place(evidence: &[Value]) -> Place {
    let sheets = distinct(evidence.iter().filter_map(|e| e["sheet"].as_str()));
    let Some(sheet) = sheets.first().copied() else {
        return Place::default();
    };
    let on_sheet = || {
        evidence
            .iter()
            .filter(|e| e["sheet"].as_str() == Some(sheet))
    };
    fn address(e: &Value) -> Option<&str> {
        e["range"].as_str().or_else(|| e["cell"].as_str())
    }
    let titles = !on_sheet().any(|e| e["role"] != "title" && address(e).is_some());
    let mut seen = HashSet::new();
    let cells: Vec<_> = on_sheet()
        .filter(|e| titles || e["role"] != "title")
        .filter_map(address)
        .filter(|cell| seen.insert(*cell))
        .collect();
    if let Some(at) = workbook_cells(sheet, &cells) {
        return Place::new(format!("{sheet}, {at}"), format!("{sheet}!{at}"));
    }
    let rows = || {
        on_sheet()
            .flat_map(|e| [e["row"].as_u64(), e["last_row"].as_u64()])
            .flatten()
    };
    if let Some(row) = rows().min() {
        let end = rows().max().unwrap_or(row);
        let place = Place::span("row", "r", row as usize, end as usize);
        return Place::new(
            format!("{sheet}, {}", place.full),
            format!("{sheet}!{}", place.short),
        );
    }
    if sheets.len() > 1 {
        let names = first(&sheets, ", ");
        return Place::new(format!("sheets {names}"), names);
    }
    Place::new(sheet.into(), sheet.into())
}

fn location(sources: &[&Source]) -> Place {
    // The header and footer of a page are read with the text of their section. They
    // do not tell where that text stands.
    let text = |s: &&&Source| !matches!(s, Source::Header { .. } | Source::Footer { .. });
    let Some(&src) = sources.iter().find(text).or(sources.first()) else {
        return Place::default();
    };
    // The caption below a table opens its passage, so the first source can stand
    // behind the last. Take the lowest and the highest number of the same kind.
    let number = |s: &Source| match (s, src) {
        (Source::Page { page: n }, Source::Page { .. })
        | (Source::Slide { slide: n }, Source::Slide { .. })
        | (Source::Row { row: n }, Source::Row { .. })
        | (Source::Element { element: n }, Source::Element { .. }) => Some((*n, *n)),
        (Source::Lines { first, last }, Source::Lines { .. }) => Some((*first, *last)),
        (Source::Sheet { sheet: a, row }, Source::Sheet { sheet: b, .. }) if a == b => {
            row.map(|n| (n, n))
        }
        _ => None,
    };
    let numbers = sources.iter().filter_map(|s| number(s));
    let (low, high) = numbers
        .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
        .unwrap_or_default();
    match src {
        Source::Page { .. } => Place::span("page", "p", low, high),
        Source::Slide { .. } => Place::span("slide", "s", low, high),
        Source::Row { .. } => Place::span("row", "r", low, high),
        Source::Lines { .. } => Place::span("line", "L", low, high),
        Source::Element { .. } => Place::span("item", "#", low, high),
        Source::Sheet { sheet, row } => {
            if row.is_some() {
                let span = Place::span("row", "r", low, high);
                Place::new(
                    format!("{sheet}, {}", span.full),
                    format!("{sheet}!{}", span.short),
                )
            } else {
                Place::new(sheet.clone(), sheet.clone())
            }
        }
        Source::Cell { sheet, row, column } => Place::new(
            format!("{sheet}, row {row}, column {column}"),
            format!("{sheet}!R{row}C{column}"),
        ),
        Source::Cad { layout, layer, .. } => {
            let handles = distinct(sources.iter().filter_map(|s| match s {
                Source::Cad { handle, .. } => handle.as_deref(),
                _ => None,
            }));
            let mut full = format!("{layout}, layer {layer}");
            let short = if handles.is_empty() {
                layer.clone()
            } else {
                let name = first(&handles, ", ");
                full.push_str(if handles.len() == 1 {
                    ", handle "
                } else {
                    ", handles "
                });
                full.push_str(&name);
                name
            };
            let short = if handles.is_empty() {
                format!("{layout}/{layer}")
            } else {
                format!("{layout}/{layer} {short}")
            };
            Place::new(full, short)
        }
        Source::Header { section } => {
            Place::new(format!("section {section}, header"), format!("h{section}"))
        }
        Source::Footer { section } => {
            Place::new(format!("section {section}, footer"), format!("f{section}"))
        }
        Source::Document => Place::default(),
    }
}

struct Text {
    name: String,
    limit: usize,
    body: usize,
    parts: Vec<(Place, String)>,
}
impl Text {
    fn new(name: String, limit: usize) -> Self {
        Self {
            name,
            limit,
            body: 0,
            parts: Vec::new(),
        }
    }
    fn add(&mut self, place: Place, text: String) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        self.body = self.body.saturating_add(text.len());
        if self.body > self.limit {
            return Err(Error::Limit("max_output_bytes", self.limit));
        }
        self.parts.push((place, text));
        Ok(())
    }

    /// A resolved control is already named on the procedure it starts.
    fn workflows(&mut self, flows: &Value) -> Result<()> {
        let list = |key: &str| flows[key].as_array().map_or(&[][..], Vec::as_slice);
        let key = |c: &Value| {
            (
                c["module"].as_str().unwrap_or("").to_owned(),
                c["procedure"].as_str().unwrap_or("").to_owned(),
            )
        };
        let bound: HashSet<_> = list("controls").iter().map(key).collect();
        let mut known = HashSet::new();
        for p in list("procedures") {
            let module = p["module"].as_str().unwrap_or("");
            let name = p["name"].as_str().unwrap_or("");
            let id = (module.to_owned(), name.to_owned());
            if !bound.contains(&id)
                && ["steps", "dynamic_lines"]
                    .iter()
                    .all(|k| p[*k].as_array().is_none_or(Vec::is_empty))
            {
                continue;
            }
            known.insert(id);
            let Some(description) = p["description"].as_str() else {
                continue;
            };
            let first = p["start_line"].as_u64().unwrap_or(1) as usize;
            let last = p["end_line"].as_u64().unwrap_or(first as u64) as usize;
            let loc = Place::span("line", "L", first, last);
            let prefix = flows["code_names"]
                .get(module)
                .and_then(Value::as_str)
                .map(|s| format!("{s}, "))
                .unwrap_or_default();
            let place = Place::new(
                format!("{prefix}macro {module}.{name}, {}", loc.full),
                format!("{module}.{name} {}", loc.short),
            );
            self.add(place, description.to_owned())?;
        }
        for c in list("controls") {
            if known.contains(&key(c)) {
                continue;
            }
            let place = workbook_place(std::slice::from_ref(c));
            let caption = c["label"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("Control");
            self.add(
                place,
                format!("{caption} → {}", c["target"].as_str().unwrap_or("")),
            )?;
        }
        Ok(())
    }

    /// Prefer the complete citation. Short fragments such as a page with
    /// only a caption should spend their space on the place, not the filename.
    fn finish(self, notes: &mut Vec<String>) -> Result<String> {
        let extra = self.body.saturating_mul(3) / 10;
        let full = self.parts.iter().fold(0usize, |n, (p, _)| {
            n.saturating_add(self.name.len() + p.full.len() + if p.full.is_empty() { 3 } else { 5 })
        });
        let local = self
            .parts
            .iter()
            .map(|(p, _)| p.full.len() + 3)
            .sum::<usize>();
        let single = self.parts.len() == 1;
        let mut out = String::with_capacity(self.body.min(self.limit));
        for (place, text) in self.parts {
            if !out.is_empty() {
                out.push_str(if local.min(full) <= extra {
                    "\n\n"
                } else {
                    "\n"
                });
            }
            if full <= extra {
                out.push_str(&self.name);
                if !place.full.is_empty() {
                    out.push_str(", ");
                    out.push_str(&place.full);
                }
                out.push('\n');
            } else {
                let at = if local <= extra {
                    &place.full
                } else {
                    &place.short
                };
                // A short sheet often starts with its own address. For a lone
                // fragment of a few bytes even a page number can cost more
                // than the allowed overhead. Keep the text intact and put the
                // citation in the reader's note before the text.
                if !at.is_empty() && text.lines().next() != Some(at.as_str()) {
                    if single && at.len() + 1 > extra {
                        notes.push(format!(
                            "This short passage comes from {}, {}.",
                            self.name, place.full
                        ));
                    } else {
                        out.push_str(at);
                        out.push('\n');
                    }
                }
            }
            if out.len().saturating_add(text.len()) > self.limit {
                return Err(Error::Limit("max_output_bytes", self.limit));
            }
            out.push_str(&text);
        }
        Ok(out)
    }
}
