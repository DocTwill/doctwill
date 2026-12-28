//! One document in the five outputs of `convert`: Markdown, plain text, HTML,
//! XML and JSON. All of them say what the Markdown says; HTML and XML add the
//! structure the blocks record, and JSON is the whole document model.
use crate::inline::{Span, plain};
use crate::outline::{self, Cell, Entry, Grid, Item, Part, Place, Role};
use doctwill_core::{Document, Error, Format, Reading, Result, plain::is_sign};
use serde_json::Value;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Markdown,
    Text,
    Html,
    Xml,
    Json,
}

impl Output {
    pub const NAMES: [&str; 5] = ["markdown", "text", "html", "xml", "json"];

    pub fn name(self) -> &'static str {
        match self {
            Self::Markdown => "markdown",
            Self::Text => "text",
            Self::Html => "html",
            Self::Xml => "xml",
            Self::Json => "json",
        }
    }
}

impl FromStr for Output {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "markdown" | "md" => Self::Markdown,
            "text" | "txt" => Self::Text,
            "html" => Self::Html,
            "xml" => Self::Xml,
            "json" => Self::Json,
            _ => {
                return Err(Error::Option(format!(
                    "unknown output {s:?}: choose markdown, text, html, xml or json"
                )));
            }
        })
    }
}

/// Render `doc` as `to`, failing rather than writing more than `limit` bytes.
pub fn render(doc: &Document, to: Output, limit: usize) -> Result<String> {
    doctwill_core::reading("document output", || output(doc, to, limit))
}

fn output(doc: &Document, to: Output, limit: usize) -> Result<String> {
    let out = match to {
        Output::Markdown => doc.content.clone(),
        Output::Json => serde_json::to_string(doc).map_err(doctwill_core::invalid)?,
        Output::Text => {
            let mut w = Writer::new(doc, limit);
            outline::walk(doc, false, |part| text_part(&mut w, &part))?;
            while w.buf.ends_with('\n') {
                w.buf.pop();
            }
            if !w.buf.is_empty() {
                w.buf.push('\n');
            }
            w.buf
        }
        Output::Html => html(doc, limit)?,
        Output::Xml => xml(doc, limit)?,
    };
    if out.len() > limit {
        return Err(Error::Limit("max_output_bytes", limit));
    }
    Ok(out)
}

struct Writer {
    buf: String,
    limit: usize,
    /// Whether the end of a line of the text only wraps it, as in a Markdown file.
    wraps: bool,
}

impl Writer {
    fn new(doc: &Document, limit: usize) -> Self {
        let hint = doc.content.len();
        Self {
            buf: String::with_capacity(hint.saturating_add(hint / 4).min(limit)),
            limit,
            wraps: matches!(doc.metadata.format, Format::Md | Format::Xml),
        }
    }
    fn raw(&mut self, s: &str) {
        self.buf.push_str(s);
    }
    /// Escaped text: `&`, `<` and `>`, and in attributes also quotes and line
    /// breaks. Characters XML forbids become U+FFFD.
    fn escaped(&mut self, s: &str, attribute: bool) {
        let mut from = 0;
        for (i, c) in s.char_indices() {
            let replacement = match c {
                '&' => "&amp;",
                '<' => "&lt;",
                '>' => "&gt;",
                '"' if attribute => "&quot;",
                '\n' if attribute => "&#10;",
                '\t' if attribute => "&#9;",
                '\r' => "&#13;",
                '\t' | '\n' => continue,
                '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => "\u{fffd}",
                _ => continue,
            };
            self.buf.push_str(&s[from..i]);
            self.buf.push_str(replacement);
            from = i + c.len_utf8();
        }
        self.buf.push_str(&s[from..]);
    }
    fn text(&mut self, s: &str) {
        self.escaped(s, false);
    }
    /// The text of a paragraph or a `cell`, with `mark` where one of its lines ends.
    fn lines(&mut self, text: &str, cell: bool, mark: &str) {
        if (self.wraps && !cell) || !text.contains('\n') {
            return self.text(text);
        }
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                self.raw(mark);
            }
            self.text(line);
        }
    }
    fn attribute(&mut self, name: &str, value: &str) {
        self.buf.push(' ');
        self.buf.push_str(name);
        self.buf.push_str("=\"");
        self.escaped(value, true);
        self.buf.push('"');
    }
    fn number(&mut self, name: &str, value: impl std::fmt::Display) {
        self.attribute(name, &value.to_string());
    }
    fn check(&self) -> Result<()> {
        if self.buf.len() > self.limit {
            return Err(Error::Limit("max_output_bytes", self.limit));
        }
        Ok(())
    }
    /// Name the reading of the item written from `start` on its first element.
    /// Text and attributes escape `>`, so the first one ends that element's tag.
    fn mark(&mut self, start: usize, name: &str, reading: Option<usize>) {
        let Some(reading) = reading else { return };
        if let Some(end) = self.buf[start..].find('>') {
            let at = start + end;
            let at = if self.buf[..at].ends_with('/') {
                at - 1
            } else {
                at
            };
            self.buf.insert_str(at, &format!(" {name}=\"{reading}\""));
        }
    }
}

/// A unit enum of the core as its JSON writes it: `read`, `no_text`.
fn json_name(value: std::result::Result<Value, serde_json::Error>) -> String {
    match value {
        Ok(Value::String(name)) => name,
        _ => String::new(),
    }
}

/// A picture's reading in words: `picture on page 3, tesseract eng: read, confidence 0.88`.
fn reading_words(reading: &Reading) -> String {
    let mut words = reading.object.clone();
    if !matches!(reading.source, doctwill_core::Source::Document) {
        words.push_str(" on ");
        words.push_str(&reading.source.place());
    }
    let by = format!("{} {}", reading.provider, reading.model);
    if !by.trim().is_empty() {
        words.push_str(", ");
        words.push_str(by.trim());
    }
    words.push_str(": ");
    words.push_str(&json_name(serde_json::to_value(reading.status)).replace('_', " "));
    if let Some(confidence) = reading.confidence.filter(|c| c.is_finite()) {
        words.push_str(&format!(", confidence {confidence}"));
    }
    if let Some(same) = reading.same_as {
        words.push_str(&format!(", as reading {same}"));
    }
    if let Some(reason) = &reading.reason {
        words.push_str("; ");
        words.push_str(reason);
    }
    words
}

fn format_name(doc: &Document) -> String {
    serde_json::to_value(doc.metadata.format)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// A line break of a page and of XML. The end of a line behind it keeps two words apart for a reader that
/// only drops the tags.
const BREAK: &str = "<br>\n";
const XML_BREAK: &str = "<br/>\n";

// ---------------------------------------------------------------- XML

fn xml(doc: &Document, limit: usize) -> Result<String> {
    let mut w = Writer::new(doc, limit);
    w.raw("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<document");
    w.number("schema_version", doc.schema_version);
    w.attribute("file", &doc.metadata.filename);
    w.attribute("format", &format_name(doc));
    w.number("bytes", doc.metadata.size_bytes);
    w.attribute("sha256", &doc.metadata.sha256);
    w.raw(">\n");
    for warning in &doc.warnings {
        w.raw("<warning>");
        w.text(warning);
        w.raw("</warning>\n");
    }
    for (index, reading) in doc.readings.iter().enumerate() {
        xml_reading(&mut w, index, reading);
    }
    let mut sections = Vec::new();
    // Some legacy Excel writers leave no value, hence no rendered row, for a
    // formula. XML can carry its expression without inventing a cached value.
    let mut pending = std::collections::HashMap::<&str, Vec<(&str, &str)>>::new();
    if doc.metadata.format == Format::Xls
        && let Some(Value::Array(items)) = doc.metadata.fields.get("formulas")
    {
        for item in items {
            if item["cached"].as_str().is_none_or(str::is_empty)
                && let (Some(sheet), Some(cell), Some(expr)) = (
                    item["sheet"].as_str(),
                    item["cell"].as_str(),
                    item["formula"].as_str(),
                )
            {
                pending.entry(sheet).or_default().push((cell, expr));
            }
        }
    }
    outline::walk(doc, true, |mut part| {
        if let Place::Sheet(sheet) = part.place
            && let Some(items) = pending.remove(sheet)
        {
            formula_cells(&mut part, items);
        }
        xml_part(&mut w, &part, &mut sections)
    })?;
    close_sections(&mut w, &mut sections, 0);
    w.raw("</document>\n");
    w.check()?;
    Ok(w.buf)
}

/// One picture given to OCR, as the JSON's `readings` holds it. The blocks read
/// from it name it with their `reading` attribute.
fn xml_reading(w: &mut Writer, index: usize, reading: &Reading) {
    w.raw("<reading");
    w.number("index", index);
    w.attribute("object", &reading.object);
    w.attribute("status", &json_name(serde_json::to_value(reading.status)));
    if !reading.provider.is_empty() {
        w.attribute("provider", &reading.provider);
    }
    if !reading.model.is_empty() {
        w.attribute("model", &reading.model);
    }
    if let Some(confidence) = reading.confidence.filter(|c| c.is_finite()) {
        w.number("confidence", confidence);
    }
    w.number("width", reading.width);
    w.number("height", reading.height);
    if !reading.sha256.is_empty() {
        w.attribute("sha256", &reading.sha256);
    }
    if let Some(frame) = reading.frame {
        w.number("frame", frame);
    }
    if let Some(same) = reading.same_as {
        w.number("same_as", same);
    }
    let found = &reading.found;
    for (name, value) in [("kind", &found.kind), ("legibility", &found.legibility)] {
        if let Some(value) = value {
            w.attribute(name, value);
        }
    }
    w.raw(">\n<source");
    if let Ok(Value::Object(fields)) = serde_json::to_value(&reading.source) {
        for (name, value) in &fields {
            match value {
                Value::String(text) => w.attribute(name, text),
                Value::Number(number) => w.attribute(name, &number.to_string()),
                _ => {}
            }
        }
    }
    w.raw("/>\n");
    for sent in &reading.sent {
        w.raw("<sent");
        w.attribute("media_type", &sent.media_type);
        w.number("width", sent.width);
        w.number("height", sent.height);
        w.number("bytes", sent.bytes);
        w.raw("/>\n");
    }
    if let Some(reason) = &reading.reason {
        w.raw("<reason>");
        w.text(reason);
        w.raw("</reason>\n");
    }
    // An element for each entry, with the names that the JSON has.
    let mut entry = |name: &str, fields: &[(&str, &String)]| {
        w.raw("<");
        w.raw(name);
        for (key, value) in fields.iter().filter(|(_, value)| !value.is_empty()) {
            w.attribute(key, value);
        }
        w.raw("/>\n");
    };
    for d in &found.unsure {
        let fields = [("read", &d.read), ("instead", &d.instead), ("why", &d.why)];
        entry("unsure", &fields);
    }
    for v in &found.values {
        let (label, value) = (("label", &v.label), ("value", &v.value));
        entry(
            "value",
            &[label, value, ("unit", &v.unit), ("series", &v.series)],
        );
    }
    for l in &found.links {
        entry(
            "link",
            &[("from", &l.from), ("to", &l.to), ("words", &l.words)],
        );
    }
    for b in &found.boxes {
        entry("box", &[("label", &b.label), ("state", &b.state)]);
    }
    w.raw("</reading>\n");
}

fn close_sections(w: &mut Writer, open: &mut Vec<u8>, level: u8) {
    while open.last().is_some_and(|&l| l >= level) {
        open.pop();
        w.raw("</section>\n");
    }
}

/// One sparse grid of cells with no displayed result, in workbook order. A
/// blank between other values can already be present in an ordinary row.
fn formula_cells<'a>(part: &mut Part<'a>, items: Vec<(&'a str, &'a str)>) {
    let mut present = std::collections::HashSet::new();
    for item in &part.items {
        if let Item::Table(grid) = item {
            for cell in grid.rows.iter().flat_map(|r| &r.cells) {
                if cell.formula.is_some()
                    && let Some(at) = cell.address.as_deref()
                {
                    present.insert(at);
                }
            }
        }
    }
    let mut grid = Grid {
        range: None,
        object: None,
        columns: 0,
        rows: Vec::new(),
    };
    for (at, expr) in items {
        let Some((column, row)) = outline::reference(at).filter(|_| !present.contains(at)) else {
            continue;
        };
        grid.columns = grid.columns.max(column);
        if grid.rows.last().is_none_or(|last| last.number != Some(row)) {
            grid.rows.push(outline::Row {
                number: Some(row),
                header: false,
                cells: Vec::new(),
            });
        }
        grid.rows.last_mut().unwrap().cells.push(Cell {
            column,
            rowspan: 1,
            colspan: 1,
            address: Some(at.to_owned()),
            formula: Some(expr),
            spans: Vec::new(),
            items: Vec::new(),
        });
    }
    if !grid.rows.is_empty() {
        part.readings.push((part.items.len(), None));
        part.items.push(Item::Table(grid));
    }
}

fn xml_part(w: &mut Writer, part: &Part<'_>, sections: &mut Vec<u8>) -> Result<()> {
    let name = match part.place {
        Place::Document => None,
        Place::Page(n) => Some(("page", "number", n.to_string())),
        Place::Slide(n) => Some(("slide", "number", n.to_string())),
        Place::Sheet(s) => Some(("sheet", "name", s.to_owned())),
        Place::Layout(s) => Some(("layout", "name", s.to_owned())),
    };
    if name.is_some() {
        close_sections(w, sections, 0);
    }
    if let Some((element, key, value)) = &name {
        w.raw("<");
        w.raw(element);
        w.attribute(key, value);
        w.raw(">\n");
    }
    // Sections inside a place end with it.
    let base = sections.len();
    for (i, item) in part.items.iter().enumerate() {
        if let Item::Heading { level, .. } = item {
            while sections.len() > base && sections.last().is_some_and(|&l| l >= *level) {
                sections.pop();
                w.raw("</section>\n");
            }
            sections.push(*level);
            w.raw("<section");
            w.number("level", level);
            w.raw(">\n");
        }
        let start = w.buf.len();
        xml_item(w, item);
        w.mark(start, "reading", part.reading(i));
        w.check()?;
    }
    if let Some((element, ..)) = &name {
        while sections.len() > base {
            sections.pop();
            w.raw("</section>\n");
        }
        w.raw("</");
        w.raw(element);
        w.raw(">\n");
    }
    Ok(())
}

fn xml_item(w: &mut Writer, item: &Item<'_>) {
    match item {
        Item::Heading { level, spans } => {
            w.raw("<heading");
            w.number("level", level);
            w.raw(">");
            xml_spans(w, spans, false);
            w.raw("</heading>\n");
        }
        Item::Paragraph {
            role,
            spans,
            object: Some(object),
        } => {
            w.raw("<object");
            w.attribute("entity", object.entity);
            w.attribute("layer", object.layer);
            if let Some(handle) = object.handle {
                w.attribute("handle", handle);
            }
            if let Some(block) = object.block {
                w.attribute("block", block);
            }
            if let Some(kind) = role.name() {
                w.attribute("kind", kind);
            }
            w.raw(">");
            xml_spans(w, spans, false);
            w.raw("</object>\n");
        }
        Item::Paragraph { role, spans, .. } => {
            w.raw("<p");
            if let Some(kind) = role.name() {
                w.attribute("kind", kind);
            }
            w.raw(">");
            xml_spans(w, spans, false);
            w.raw("</p>\n");
        }
        Item::List { ordered, entries } => xml_list(w, *ordered, entries),
        Item::Table(grid) => xml_table(w, grid),
        Item::Quote(_) | Item::Rule => {}
        Item::Code {
            language,
            text,
            place,
        } => {
            w.raw("<pre");
            if !language.is_empty() {
                w.attribute("language", language);
            }
            if let Some(place) = place {
                w.number("line", place);
            }
            w.raw(">");
            w.text(text);
            w.raw("</pre>\n");
        }
        Item::Figure { spans, .. } if signed(spans) => {
            xml_spans(w, spans, false);
            w.raw("\n");
        }
        Item::Figure { spans, size } => {
            w.raw("<figure");
            if let Some((width, height)) = size {
                w.number("width", width);
                w.number("height", height);
            }
            w.raw(">");
            xml_spans(w, spans, false);
            w.raw("</figure>\n");
        }
    }
}

fn xml_list(w: &mut Writer, ordered: bool, entries: &[Entry<'_>]) {
    w.raw(if ordered {
        "<list ordered=\"true\">\n"
    } else {
        "<list>\n"
    });
    for entry in entries {
        w.raw("<item");
        if let Some((number, ..)) = entry.number {
            w.number("number", number);
        }
        w.raw(">");
        xml_spans(w, &entry.spans, false);
        for item in &entry.below {
            if !w.buf.ends_with('\n') {
                w.raw("\n");
            }
            xml_item(w, item);
        }
        w.raw("</item>\n");
    }
    w.raw("</list>\n");
}

fn xml_table(w: &mut Writer, grid: &Grid<'_>) {
    w.raw("<table");
    w.number("columns", grid.columns);
    if let Some(range) = grid.range {
        w.attribute("range", range);
    }
    if let Some(object) = grid.object {
        w.attribute("entity", object.entity);
        w.attribute("layer", object.layer);
        if let Some(handle) = object.handle {
            w.attribute("handle", handle);
        }
    }
    w.raw(">\n");
    for row in &grid.rows {
        w.raw("<row");
        if let Some(number) = row.number {
            w.number("number", number);
        }
        if row.header {
            w.raw(" header=\"true\"");
        }
        w.raw(">");
        for cell in &row.cells {
            xml_cell(w, cell);
        }
        w.raw("</row>\n");
    }
    w.raw("</table>\n");
}

fn xml_cell(w: &mut Writer, cell: &Cell<'_>) {
    w.raw("<cell");
    w.number("column", cell.column);
    if let Some(address) = &cell.address {
        w.attribute("address", address);
    }
    if cell.rowspan > 1 {
        w.number("rowspan", cell.rowspan);
    }
    if cell.colspan > 1 {
        w.number("colspan", cell.colspan);
    }
    if let Some(formula) = cell.formula {
        w.attribute("formula", formula);
    }
    w.raw(">");
    xml_spans(w, &cell.spans, true);
    if !cell.items.is_empty() {
        w.raw("\n");
        cell.items.iter().for_each(|item| xml_item(w, item));
    }
    w.raw("</cell>");
}

/// The title of a link or a picture, which a page shows under the mouse.
fn titled(w: &mut Writer, title: &str) {
    if !title.is_empty() {
        w.attribute("title", title);
    }
}

fn xml_spans(w: &mut Writer, spans: &[Span<'_>], cell: bool) {
    for span in spans {
        match span {
            Span::Text(t) => w.lines(t, cell, XML_BREAK),
            Span::Strong(inner) => {
                w.raw("<strong>");
                xml_spans(w, inner, cell);
                w.raw("</strong>");
            }
            Span::Emphasis(inner) => {
                w.raw("<em>");
                xml_spans(w, inner, cell);
                w.raw("</em>");
            }
            Span::Struck(inner) => {
                w.raw("<del>");
                xml_spans(w, inner, cell);
                w.raw("</del>");
            }
            Span::Underlined(inner) => {
                w.raw("<u>");
                xml_spans(w, inner, cell);
                w.raw("</u>");
            }
            Span::Code(t) => {
                w.raw("<code>");
                w.text(t);
                w.raw("</code>");
            }
            Span::Link { href, title, text } => {
                w.raw("<link");
                w.attribute("href", href);
                titled(w, title);
                w.raw(">");
                xml_spans(w, text, cell);
                w.raw("</link>");
            }
            Span::Image { alt, src, title } => {
                w.raw("<figure");
                w.attribute("src", src);
                titled(w, title);
                w.raw(">");
                w.text(alt);
                w.raw("</figure>");
            }
            Span::Script { raised, text } => {
                w.raw(if *raised { "<sup>" } else { "<sub>" });
                xml_spans(w, text, cell);
                w.raw(if *raised { "</sup>" } else { "</sub>" });
            }
            Span::Tag { name, text } => {
                w.text(&format!("<{name}>"));
                xml_spans(w, text, cell);
                w.text(&format!("</{name}>"));
            }
            Span::Break => w.raw(XML_BREAK),
        }
    }
}

/// Whether a figure is nothing but the sign of a picture that the caller gets.
fn signed(spans: &[Span<'_>]) -> bool {
    matches!(spans, [Span::Image { src, .. }] if is_sign(src))
}

// ---------------------------------------------------------------- HTML

const STYLE: &str = "body{font-family:system-ui,sans-serif;line-height:1.5;max-width:60em;margin:2em auto;padding:0 1em}\
table{border-collapse:collapse;margin:1em 0}th,td{border:1px solid #bbb;padding:.2em .5em;text-align:left;vertical-align:top}\
th{background:#f3f3f3}pre{background:#f6f6f6;overflow:auto;padding:.5em}\
section.page,section.sheet,section.slide,section.layout{border-top:1px solid #ccc;margin-top:2em}\
aside{background:#fff8e0;border:1px solid #e0b000;padding:.2em 1em}p.caption{font-style:italic}";

fn html(doc: &Document, limit: usize) -> Result<String> {
    let mut w = Writer::new(doc, limit);
    w.raw("<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n");
    // The page loads nothing and runs nothing, whatever the document says. Only the pictures that its
    // caller asked for can stand beside it.
    w.raw("<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; ");
    if !doc.images.is_empty() {
        w.raw("img-src 'self' file:; ");
    }
    w.raw("style-src 'unsafe-inline'\">\n");
    w.raw("<meta name=\"generator\" content=\"DocTwill\">\n<title>");
    w.text(&doc.metadata.filename);
    w.raw("</title>\n<style>");
    w.raw(STYLE);
    w.raw("</style>\n</head>\n<body>\n");
    if !doc.warnings.is_empty() {
        w.raw("<aside class=\"warnings\">\n");
        for warning in &doc.warnings {
            w.raw("<p>");
            w.text(warning);
            w.raw("</p>\n");
        }
        w.raw("</aside>\n");
    }
    outline::page(doc, |part| html_part(&mut w, &part))?;
    if !doc.readings.is_empty() {
        // What OCR was given; the elements read from a picture name it in data-reading.
        w.raw("<aside class=\"readings\">\n<ol start=\"0\">\n");
        for (index, reading) in doc.readings.iter().enumerate() {
            w.raw("<li");
            w.attribute("id", &format!("reading-{index}"));
            w.attribute(
                "data-status",
                &json_name(serde_json::to_value(reading.status)),
            );
            w.raw(">");
            w.text(&reading_words(reading));
            w.raw("</li>\n");
        }
        w.raw("</ol>\n</aside>\n");
    }
    w.raw("</body>\n</html>\n");
    w.check()?;
    Ok(w.buf)
}

fn html_part(w: &mut Writer, part: &Part<'_>) -> Result<()> {
    let place = match part.place {
        Place::Document => None,
        Place::Page(n) => Some(("page", n.to_string())),
        Place::Slide(n) => Some(("slide", n.to_string())),
        Place::Sheet(s) => Some(("sheet", s.to_owned())),
        Place::Layout(s) => Some(("layout", s.to_owned())),
    };
    if let Some((kind, value)) = &place {
        w.raw("<section class=\"");
        w.raw(kind);
        w.raw("\"");
        w.attribute(&format!("data-{kind}"), value);
        w.raw(">\n");
    }
    for (i, item) in part.items.iter().enumerate() {
        let start = w.buf.len();
        html_item(w, item);
        w.mark(start, "data-reading", part.reading(i));
        w.check()?;
    }
    if place.is_some() {
        w.raw("</section>\n");
    }
    Ok(())
}

fn html_item(w: &mut Writer, item: &Item<'_>) {
    match item {
        Item::Heading { level, spans } => {
            let tag = format!("h{level}");
            w.raw("<");
            w.raw(&tag);
            w.raw(">");
            html_spans(w, spans, false);
            w.raw("</");
            w.raw(&tag);
            w.raw(">\n");
        }
        Item::Paragraph {
            role: Role::Quote,
            spans,
            ..
        } => {
            w.raw("<blockquote><p>");
            html_spans(w, spans, false);
            w.raw("</p></blockquote>\n");
        }
        Item::Paragraph {
            role,
            spans,
            object,
        } => {
            w.raw("<p");
            match (object, role.name()) {
                (Some(object), _) => {
                    w.raw(" class=\"object\"");
                    w.attribute("data-entity", object.entity);
                    w.attribute("data-layer", object.layer);
                    if let Some(handle) = object.handle {
                        w.attribute("data-handle", handle);
                    }
                }
                (None, Some(kind)) => w.attribute("class", kind),
                (None, None) => {}
            }
            w.raw(">");
            html_spans(w, spans, false);
            w.raw("</p>\n");
        }
        Item::List { ordered, entries } => html_list(w, *ordered, entries),
        Item::Table(grid) => html_table(w, grid),
        Item::Rule => w.raw("<hr>\n"),
        Item::Quote(items) => {
            w.raw("<blockquote>");
            for item in items {
                if !matches!(item, Item::Paragraph { spans, .. } if spans.is_empty()) {
                    html_item(w, item);
                }
            }
            w.raw("</blockquote>\n");
        }
        Item::Code { text, .. } => {
            w.raw("<pre><code>");
            w.text(text);
            w.raw("</code></pre>\n");
        }
        Item::Figure { spans, .. } => {
            w.raw("<figure>");
            if signed(spans) {
                html_spans(w, spans, false);
            } else if !spans.is_empty() {
                w.raw("<figcaption>");
                html_spans(w, spans, false);
                w.raw("</figcaption>");
            }
            w.raw("</figure>\n");
        }
    }
}

fn html_table(w: &mut Writer, grid: &Grid<'_>) {
    w.raw("<table>\n");
    for row in &grid.rows {
        w.raw("<tr>");
        for cell in &row.cells {
            let tag = if row.header { "th" } else { "td" };
            w.raw("<");
            w.raw(tag);
            if cell.rowspan > 1 {
                w.number("rowspan", cell.rowspan);
            }
            if cell.colspan > 1 {
                w.number("colspan", cell.colspan);
            }
            w.raw(">");
            html_spans(w, &cell.spans, true);
            if !cell.items.is_empty() {
                w.raw("\n");
                cell.items.iter().for_each(|item| html_item(w, item));
            }
            w.raw("</");
            w.raw(tag);
            w.raw(">");
        }
        w.raw("</tr>\n");
    }
    w.raw("</table>\n");
}

fn html_list(w: &mut Writer, ordered: bool, entries: &[Entry<'_>]) {
    let tag = if ordered { "ol" } else { "ul" };
    w.raw("<");
    w.raw(tag);
    w.raw(">\n");
    for entry in entries {
        w.raw("<li");
        if let Some((number, ..)) = entry.number {
            w.number("value", number);
        }
        w.raw(">");
        html_spans(w, &entry.spans, false);
        for item in &entry.below {
            if !w.buf.ends_with('\n') {
                w.raw("\n");
            }
            html_item(w, item);
        }
        w.raw("</li>\n");
    }
    w.raw("</");
    w.raw(tag);
    w.raw(">\n");
}

/// Links only to the web, to mail, or within the page: no scripts, no local files.
pub(super) fn safe(href: &str) -> bool {
    let lower = href.trim().to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || lower.starts_with('#')
}

fn html_spans(w: &mut Writer, spans: &[Span<'_>], cell: bool) {
    for span in spans {
        match span {
            Span::Text(t) => w.lines(t, cell, BREAK),
            Span::Strong(inner) => {
                w.raw("<strong>");
                html_spans(w, inner, cell);
                w.raw("</strong>");
            }
            Span::Emphasis(inner) => {
                w.raw("<em>");
                html_spans(w, inner, cell);
                w.raw("</em>");
            }
            Span::Struck(inner) => {
                w.raw("<del>");
                html_spans(w, inner, cell);
                w.raw("</del>");
            }
            Span::Underlined(inner) => {
                w.raw("<u>");
                html_spans(w, inner, cell);
                w.raw("</u>");
            }
            Span::Code(t) => {
                w.raw("<code>");
                w.text(t);
                w.raw("</code>");
            }
            Span::Link { href, title, text } if safe(href) => {
                w.raw("<a");
                w.attribute("href", href.trim());
                titled(w, title);
                w.raw(" rel=\"noopener noreferrer nofollow\">");
                html_spans(w, text, cell);
                w.raw("</a>");
            }
            Span::Link { text, .. } => html_spans(w, text, cell),
            Span::Image { alt, src, .. } if is_sign(src) => {
                w.raw("<img");
                w.attribute("src", src);
                w.attribute("alt", alt);
                w.raw(">");
            }
            Span::Image { alt, title, .. } => {
                w.raw("<span class=\"image\"");
                titled(w, title);
                w.raw(">");
                w.text(alt);
                w.raw("</span>");
            }
            Span::Script { raised, text } => {
                w.raw(if *raised { "<sup>" } else { "<sub>" });
                html_spans(w, text, cell);
                w.raw(if *raised { "</sup>" } else { "</sub>" });
            }
            Span::Tag { name, text } => {
                w.raw(&format!("<{name}>"));
                html_spans(w, text, cell);
                w.raw(&format!("</{name}>"));
            }
            Span::Break => w.raw(BREAK),
        }
    }
}

// ---------------------------------------------------------------- text

fn text_part(w: &mut Writer, part: &Part<'_>) -> Result<()> {
    for item in &part.items {
        text_item(w, item, 0);
        w.check()?;
    }
    Ok(())
}

fn text_item(w: &mut Writer, item: &Item<'_>, depth: usize) {
    match item {
        Item::Quote(_) | Item::Rule => {}
        // A picture that nobody described has no words.
        Item::Figure { spans, .. } if spans.is_empty() => (),
        Item::Heading { spans, .. }
        | Item::Paragraph { spans, .. }
        | Item::Figure { spans, .. } => {
            w.raw(plain(spans).trim_end());
            w.raw("\n\n");
        }
        Item::List { entries, .. } => {
            for entry in entries {
                if !w.buf.ends_with(' ') {
                    w.raw(&"  ".repeat(depth));
                }
                match &entry.number {
                    Some((_, digits, sign)) => w.raw(&format!("{digits}{sign} ")),
                    None => w.raw("- "),
                }
                let body = plain(&entry.spans);
                let indent = "  ".repeat(depth + 1);
                w.raw(&body.trim_end().replace('\n', &format!("\n{indent}")));
                // The list that an item begins with stands on its line: `- - one`.
                if !body.trim_end().is_empty() || entry.below.is_empty() {
                    w.raw("\n");
                }
                for item in &entry.below {
                    if let Item::List { .. } = item {
                        text_item(w, item, depth + 1);
                        continue;
                    }
                    // Anything else has a blank line above and below it.
                    let mut part = Writer {
                        buf: String::new(),
                        ..*w
                    };
                    text_item(&mut part, item, 0);
                    if !w.buf.ends_with("\n\n") {
                        w.raw("\n");
                    }
                    for line in part.buf.trim_end().split('\n') {
                        if !line.is_empty() {
                            w.raw(&indent);
                            w.raw(line);
                        }
                        w.raw("\n");
                    }
                    w.raw("\n");
                }
            }
            if depth == 0 && !w.buf.ends_with("\n\n") {
                w.raw("\n");
            }
        }
        Item::Table(grid) => {
            for row in &grid.rows {
                // No trailing tabs are emitted, so a ragged row never
                // needs storage for the rest of the widest row.
                let end = row
                    .cells
                    .last()
                    .map_or(1, |c| c.column.min(grid.columns).max(1));
                let mut fields = vec![String::new(); end];
                for cell in &row.cells {
                    if let Some(field) = fields.get_mut(cell.column.saturating_sub(1)) {
                        *field = plain(&cell.spans).replace(['\t', '\n', '\r'], " ");
                    } else {
                        fields.push(plain(&cell.spans).replace(['\t', '\n', '\r'], " "));
                    }
                }
                while fields.len() > 1 && fields.last().is_some_and(String::is_empty) {
                    fields.pop();
                }
                w.raw(&fields.join("\t"));
                w.raw("\n");
            }
            w.raw("\n");
        }
        Item::Code { text, .. } => {
            w.raw(text);
            w.raw("\n\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Grid as Writer2, table_row};
    use doctwill_core::{Builder, Format, Kind, Limits, Merge, ReadStatus, Source, Table};
    use std::path::Path;

    fn page(page: usize) -> Source {
        Source::Page { page }
    }

    fn report() -> Document {
        let mut out = Builder::new(
            Path::new("plant.docx"),
            Format::Docx,
            b"x",
            Limits::default(),
        )
        .unwrap();
        out.block("# Plant & <costs>", Kind::Heading, page(1), Some(1))
            .unwrap();
        out.block(
            "Some **bold** and *em* text, [a link](https://example.com) and [bad](javascript:alert). Area m<sup>2</sup>, H<sub>2</sub>O.",
            Kind::Text,
            page(1),
            None,
        )
        .unwrap();
        out.block("- one\n- two\n  - nested\n\u{1}", Kind::Text, page(1), None)
            .unwrap();
        out.block("1. first\n2. second", Kind::Text, page(1), None)
            .unwrap();
        let merges = vec![Merge {
            row: 1,
            column: 1,
            rowspan: 1,
            colspan: 2,
        }];
        let mut grid = Writer2::new(&out, page(2), 3, 2, merges, None).unwrap();
        grid.row(&mut out, &["Cost".into(), String::new()], page(2))
            .unwrap();
        grid.row(&mut out, &["Pump".into(), "1,200".into()], page(2))
            .unwrap();
        grid.row(&mut out, &["Valve | x".into(), "a\nb".into()], page(2))
            .unwrap();
        grid.finish(&mut out).unwrap();
        out.block("```rust\nfn main() {}\n```", Kind::Code, page(2), None)
            .unwrap();
        out.block("[Image 640 × 480]", Kind::Image, page(2), None)
            .unwrap();
        out.warn("Embedded image skipped: test".into());
        out.doc
    }

    fn sheet() -> Document {
        let mut out = Builder::new(
            Path::new("plant.xlsx"),
            Format::Xlsx,
            b"x",
            Limits::default(),
        )
        .unwrap();
        let source = |row| Source::Sheet {
            sheet: "Costs".into(),
            row: Some(row),
        };
        table_row(&mut out, ["Item", "Cost"].into_iter(), 2, true, source(2)).unwrap();
        table_row(&mut out, ["Pump", "2"].into_iter(), 2, false, source(3)).unwrap();
        out.doc.tables.push(Table {
            source: Source::Sheet {
                sheet: "Costs".into(),
                row: None,
            },
            start_block: 0,
            end_block: 2,
            rows: 2,
            columns: 2,
            headers: vec!["Item".into(), "Cost".into()],
            header_rows: vec![1],
            header_table: None,
            merges: vec![],
            range: Some("B2:C3".into()),
            cells: None,
            parent_cell: None,
        });
        out.field(
            "formulas",
            serde_json::json!([{"sheet": "Costs", "cell": "C3", "formula": "=1+1", "cached": "2"}]),
        );
        out.doc
    }

    #[test]
    fn xml_names_places_sections_lists_and_cells() {
        let xml = render(&report(), Output::Xml, usize::MAX).unwrap();
        for part in [
            "<document schema_version=\"1\" file=\"plant.docx\" format=\"docx\"",
            "<warning>Embedded image skipped: test</warning>",
            "<page number=\"1\">\n<section level=\"1\">\n<heading level=\"1\">Plant &amp; &lt;costs&gt;</heading>",
            "<strong>bold</strong> and <em>em</em>",
            "<link href=\"https://example.com\">a link</link>",
            "m<sup>2</sup>, H<sub>2</sub>O.",
            "<list>\n<item>one</item>\n<item>two\n<list>\n<item>nested</item>\n</list>\n</item>\n</list>",
            "<p>\u{fffd}</p>",
            "<list ordered=\"true\">\n<item number=\"1\">first</item>\n<item number=\"2\">second</item>",
            "</section>\n</page>\n<page number=\"2\">",
            "<row><cell column=\"1\" colspan=\"2\">Cost</cell></row>",
            "<cell column=\"1\">Valve | x</cell><cell column=\"2\">a<br/>\nb</cell>",
            "<pre language=\"rust\">fn main() {}</pre>",
            "<figure width=\"640\" height=\"480\">[Image 640 × 480]</figure>",
        ] {
            assert!(xml.contains(part), "{part}\n---\n{xml}");
        }
        assert!(xml.ends_with("</page>\n</document>\n"), "{xml}");
    }

    #[test]
    fn xml_gives_sheet_addresses_and_formulas() {
        let xml = render(&sheet(), Output::Xml, usize::MAX).unwrap();
        assert!(
            xml.contains("<sheet name=\"Costs\">\n<table columns=\"2\" range=\"B2:C3\">"),
            "{xml}"
        );
        assert!(
            xml.contains(
                "<row number=\"2\" header=\"true\"><cell column=\"1\" address=\"B2\">Item</cell>"
            ),
            "{xml}"
        );
        assert!(
            xml.contains("<cell column=\"2\" address=\"C3\" formula=\"=1+1\">2</cell>"),
            "{xml}"
        );
    }

    #[test]
    fn html_shows_spans_and_runs_nothing() {
        let html = render(&report(), Output::Html, usize::MAX).unwrap();
        assert!(html.contains("<td colspan=\"2\">Cost</td>"), "{html}");
        assert!(html.contains("<td>a<br>\nb</td>"), "{html}");
        assert!(html.contains(
            "<a href=\"https://example.com\" rel=\"noopener noreferrer nofollow\">a link</a>"
        ));
        assert!(!html.contains("javascript"), "{html}");
        assert!(html.contains("default-src 'none'"));
        assert!(html.contains("<ol>\n<li value=\"1\">first</li>"), "{html}");
        assert!(html.contains("m<sup>2</sup>, H<sub>2</sub>O."), "{html}");
        assert!(!html.contains("<script"));
    }

    #[test]
    fn a_line_break_is_an_element() {
        let shown = |format, blocks: &[&str]| {
            let path = Path::new("a");
            let mut out = Builder::new(path, format, b"x", Limits::default()).unwrap();
            for text in blocks {
                out.append(if text.starts_with('\n') { "  " } else { "" })
                    .unwrap();
                let (gap, text) = text.split_at(usize::from(text.starts_with('\n')));
                out.append(gap).unwrap();
                let start = out.start_block().unwrap();
                out.append(text).unwrap();
                out.finish_block(start, Kind::Text, Source::Document, None)
                    .unwrap();
            }
            let part = |to, open: &str, close: &str| {
                let page = render(&out.doc, to, usize::MAX).unwrap();
                let (_, page) = page.split_once(open).unwrap();
                page.rsplit_once(close).unwrap().0.trim().to_owned()
            };
            let text = render(&out.doc, Output::Text, usize::MAX).unwrap();
            let xml = part(Output::Xml, "\">\n", "</document>").replace("<br/>", "<br>");
            let html = part(Output::Html, "<body>", "</body>");
            (html, xml, text.trim_end().to_owned())
        };
        for (format, blocks, html, text) in [
            (
                Format::Docx,
                &["Kind regards  \n**Eva  \nLind**"][..],
                "<p>Kind regards<br>\n<strong>Eva<br>\nLind</strong></p>",
                "Kind regards\nEva\nLind",
            ),
            // Each line of an HTML file is a block.
            (
                Format::Html,
                &["**Kind regards", "\n1\\. Eva**", "\nLind"],
                "<p><strong>Kind regards<br>\n1. Eva</strong><br>\nLind</p>",
                "Kind regards\n1. Eva\nLind",
            ),
            (
                Format::Pdf,
                &["12 Mill Lane\nYork"],
                "<p>12 Mill Lane<br>\nYork</p>",
                "12 Mill Lane\nYork",
            ),
            (
                Format::Txt,
                &["a < b\nc"],
                "<p>a &lt; b<br>\nc</p>",
                "a < b\nc",
            ),
            // The end of a line in these files only wraps it, but for the breaks of Markdown.
            (
                Format::Md,
                &["one\ntwo  \n   three\\\nfour \\\\\nfive"],
                "<p>one\ntwo<br>\n   three<br>\nfour \\\nfive</p>",
                "one\ntwo\n   three\nfour \\\nfive",
            ),
            (Format::Xml, &["one\ntwo"], "<p>one\ntwo</p>", "one\ntwo"),
        ] {
            let same = |shown: String| shown.replace("strong>", "b>");
            let (page, xml, plain) = shown(format, blocks);
            assert_eq!(same(page), same(html.to_owned()), "{format:?}");
            assert_eq!(same(xml), same(html.to_owned()), "{format:?}");
            assert_eq!(plain, text, "{format:?}");
        }
    }

    #[test]
    fn text_has_no_markup_and_tabs_between_cells() {
        let text = render(&report(), Output::Text, usize::MAX).unwrap();
        assert!(text.starts_with("Plant & <costs>\n\nSome bold and em text, a link (https://example.com) and bad (javascript:alert). Area m², H₂O."), "{text}");
        assert!(text.contains("- one\n- two\n  - nested\n"), "{text}");
        assert!(
            text.contains("Cost\nPump\t1,200\nValve | x\ta b\n"),
            "{text}"
        );
        assert!(!text.contains("**") && !text.contains("<th"), "{text}");
        let sheet = render(&sheet(), Output::Text, usize::MAX).unwrap();
        assert_eq!(sheet, "Item\tCost\nPump\t2\n");
    }

    #[test]
    fn names_json_and_limits() {
        assert_eq!("md".parse::<Output>().unwrap(), Output::Markdown);
        assert_eq!("TXT".parse::<Output>().unwrap(), Output::Text);
        let error = "yaml".parse::<Output>().unwrap_err().to_string();
        assert!(
            error.contains("markdown, text, html, xml or json"),
            "{error}"
        );
        let doc = report();
        let json: serde_json::Value =
            serde_json::from_str(&render(&doc, Output::Json, usize::MAX).unwrap()).unwrap();
        assert_eq!(json["schema_version"], 1);
        assert_eq!(json["content"], doc.content.as_str());
        assert_eq!(
            render(&doc, Output::Markdown, usize::MAX).unwrap(),
            doc.content
        );
        for to in [
            Output::Markdown,
            Output::Text,
            Output::Html,
            Output::Xml,
            Output::Json,
        ] {
            assert!(
                matches!(
                    render(&doc, to, 100),
                    Err(Error::Limit("max_output_bytes", 100))
                ),
                "{to:?}"
            );
        }
    }

    fn read() -> Document {
        let mut out = Builder::new(
            Path::new("scan.docx"),
            Format::Docx,
            b"x",
            Limits::default(),
        )
        .unwrap();
        out.block("Typed before the picture.", Kind::Text, page(1), None)
            .unwrap();
        out.reading = Some(0);
        out.block("# INVOICE 78421", Kind::Heading, page(1), Some(1))
            .unwrap();
        out.block("Total due: 1,200", Kind::Text, page(1), None)
            .unwrap();
        out.reading = None;
        out.block("Typed after it.", Kind::Text, page(1), None)
            .unwrap();
        let reading = |status, reason: Option<&str>| Reading {
            source: page(1),
            object: "picture".into(),
            start_block: 1,
            end_block: 3,
            status,
            provider: "acme-vision".into(),
            model: "acme-7".into(),
            confidence: Some(0.88),
            width: 420,
            height: 160,
            sha256: "ab".repeat(32),
            sent: Vec::new(),
            frame: None,
            same_as: None,
            reason: reason.map(Into::into),
            found: doctwill_core::Found {
                kind: Some("form".into()),
                unsure: vec![doctwill_core::Doubt {
                    read: "1504".into(),
                    instead: "1564 & on".into(),
                    why: String::new(),
                }],
                ..Default::default()
            },
        };
        out.doc.readings.push(reading(ReadStatus::Read, None));
        out.doc.readings.push(reading(
            ReadStatus::Failed,
            Some("it is an EMF drawing, which is not rendered"),
        ));
        out.doc
    }

    #[test]
    fn text_read_from_a_picture_names_its_reading() {
        let doc = read();
        let xml = render(&doc, Output::Xml, usize::MAX).unwrap();
        for part in [
            "<reading index=\"0\" object=\"picture\" status=\"read\" provider=\"acme-vision\" model=\"acme-7\" confidence=\"0.88\" width=\"420\" height=\"160\"",
            "<source type=\"page\" page=\"1\"/>",
            "<reading index=\"1\" object=\"picture\" status=\"failed\"",
            "<reason>it is an EMF drawing, which is not rendered</reason>",
            " kind=\"form\">\n<source",
            "<unsure read=\"1504\" instead=\"1564 &amp; on\"/>",
            "<p>Typed before the picture.</p>",
            "<section level=\"1\">\n<heading level=\"1\" reading=\"0\">INVOICE 78421</heading>",
            "<p reading=\"0\">Total due: 1,200</p>",
            "<p>Typed after it.</p>",
        ] {
            assert!(xml.contains(part), "{part}\n{xml}");
        }
        let html = render(&doc, Output::Html, usize::MAX).unwrap();
        for part in [
            "<h1 data-reading=\"0\">INVOICE 78421</h1>",
            "<p data-reading=\"0\">Total due: 1,200</p>",
            "<p>Typed after it.</p>",
            "<li id=\"reading-0\" data-status=\"read\">picture on page 1, acme-vision acme-7: read, confidence 0.88</li>",
            "<li id=\"reading-1\" data-status=\"failed\">picture on page 1, acme-vision acme-7: failed, confidence 0.88; it is an EMF drawing, which is not rendered</li>",
        ] {
            assert!(html.contains(part), "{part}\n{html}");
        }
        let json: serde_json::Value =
            serde_json::from_str(&render(&doc, Output::Json, usize::MAX).unwrap()).unwrap();
        assert_eq!(json["readings"][0]["status"], "read");
        assert_eq!(json["blocks"][2]["reading"], 0);
        assert!(json["blocks"][3].get("reading").is_none());
        // Without readings nothing changes.
        let plain = render(&report(), Output::Xml, usize::MAX).unwrap();
        assert!(!plain.contains("reading"));
    }
}
