//! Word content which the shared reader would misplace or count in its own way.
//! The document part is completed before it opens the package.
use super::{
    columns, containers, notes, numbering,
    package::{self, Edits, Package},
    xml::Tags,
};
use crate::{media_files::names, tree::Document};
use doctwill_core::{Error, Result};
use memchr::memmem;
use office_oxide::{DocumentIR, ir::Element};
use quick_xml::events::Event;
use std::{collections::HashMap, ops::Range};

/// What the pass finds besides the document part.
#[derive(Default)]
pub(super) struct Found {
    /// Tables nested too deeply, which are read as paragraphs.
    pub nested: usize,
    /// The top-level body tables with text-relative placement.
    pub floating: Vec<bool>,
    /// A warning for each part too large to read.
    pub skipped: Vec<String>,
    /// The marks that the document shows for its notes.
    pub marks: notes::Marks,
    /// Stretches of hidden text.
    pub hidden: usize,
    /// Pictures that the document does not show.
    pub pictures: usize,
    /// Text-bearing shapes or diagrams that the document does not show.
    pub shapes: usize,
    /// Even pages have headers and footers of their own.
    pub even: bool,
    /// Parts with text that the package names and does not have, or that hold no text at all.
    pub lost: Vec<String>,
    /// Inline `<w:altChunk>` parts queued for native parsing at render time.
    pub chunks: super::altchunk::Chunks,
    /// Which styles hide their text.
    pub styles: crate::word_pictures::Styles,
    /// Signs of symbol fonts for which no character is known.
    pub symbols: super::symbols::Symbols,
}

/// Write omitted table columns and automatic numbers into the document part
/// and take links apart that hold another one. Tables below the nesting limit
/// are flattened first, so every position belongs to the text that the shared
/// reader sees. `available` is what the archive budget leaves for the additions.
/// The result holds each part that has changed, by its name.
pub(super) fn prepare(
    package: &mut Package<'_>,
    available: u64,
    max_cells: usize,
    max_archive: usize,
    found: &mut Found,
    media: &mut crate::media_files::Inventory,
    limits: &doctwill_core::Limits,
) -> Result<HashMap<String, String>> {
    const PART: &str = "word/document.xml";
    let xml = match package::text(package, PART) {
        Err(error @ Error::Limit(..)) => {
            found.skipped.push(format!(
                "Automatic numbers and tables of {PART} skipped: {error}"
            ));
            return Ok(HashMap::new());
        }
        xml => xml?,
    };
    let Some(xml) = xml else {
        return Ok(HashMap::new());
    };
    let loose = package::ampersands(&xml);
    let escaped = loose.is_some();
    let xml = loose.unwrap_or(xml);
    media.word(package, limits, PART, &xml, None);
    let normal = super::names::canonical(&xml);
    let mut rewritten = escaped || normal.is_some();
    let xml = normal.unwrap_or(xml);
    let whole = package::closed(&xml);
    rewritten |= whole.is_some();
    let xml = whole.unwrap_or(xml);
    // The two style passes share one read of the part. Only the visibility
    // pass needs the XML afterwards, and only where it names hidden runs.
    let sheet = crate::tree::text(package, "word/styles.xml").unwrap_or_default();
    let toggles = super::toggles::Styles::read(&sheet);
    found.styles = crate::word_pictures::Styles::from_xml(sheet);
    let mut content = containers::Content::new(available, max_archive, toggles);
    let mut misplaced = false;
    let flat = super::nesting::flatten(&xml, &mut misplaced);
    rewritten |= flat.is_some();
    let xml = flat.map_or(xml, |(text, count)| {
        found.nested = count;
        text
    });
    let prepared = content.rewrite(package, &xml, misplaced)?;
    rewritten |= prepared.is_some();
    let xml = prepared.unwrap_or(xml);
    let chunked = found.chunks.rewrite(package, PART, &xml, limits)?;
    rewritten |= chunked.is_some();
    let xml = chunked.unwrap_or(xml);
    // Remove hidden pictures and text-bearing shapes before lifting boxes,
    // joining vanished paragraphs, numbering lists or rewriting links so
    // nothing inside a hidden shape alters numbering or overlaps later edits.
    let hidden_cuts =
        crate::word_pictures::hidden(&found.styles, &xml, &mut found.pictures, &mut found.shapes);
    let xml = if hidden_cuts.is_empty() {
        xml
    } else {
        rewritten = true;
        package::splice(&xml, hidden_cuts)
    };
    let mut ff_cuts = form_fields(&xml);
    ff_cuts.extend(super::fields::codes(&xml));
    ff_cuts.extend(super::fields::outer_links(&xml));
    let xml = if ff_cuts.is_empty() {
        xml
    } else {
        rewritten = true;
        package::splice(&xml, ff_cuts)
    };
    // The text boxes of list items follow their paragraph, as those of others.
    found.floating = floating_tables(&xml);
    let lifted = memmem::find(xml.as_bytes(), b"txbxContent").and_then(|_| {
        let sheet = package::text(package, "word/styles.xml").ok().flatten();
        let sheet = sheet.map(|text| super::names::canonical(&text).unwrap_or(text));
        super::boxes::lift(&xml, sheet.as_deref().unwrap_or_default())
    });
    rewritten |= lifted.is_some();
    let xml = lifted.unwrap_or(xml);
    let concealed = super::heads::conceal(&xml, &found.styles);
    rewritten |= concealed.is_some();
    let xml = concealed.unwrap_or(xml);
    // Paragraphs that Word does not show run into the next one.
    let joined = super::marks::join(&xml, &mut found.hidden);
    rewritten |= joined.is_some();
    let xml = joined.unwrap_or(xml);
    let notes = crate::word_pictures::notes(
        package,
        &found.styles,
        &mut found.pictures,
        &mut found.shapes,
        &mut found.lost,
    );
    let mut referred = notes::Ids::default();
    if !notes.is_empty() {
        notes::refer(&xml, &mut referred);
    }
    let mut parts = HashMap::new();
    for (name, xml, cut) in notes {
        let edited = !cut.is_empty();
        let xml = if edited {
            package::splice(&xml, cut)
        } else {
            xml
        };
        let normal = super::names::canonical(&xml);
        let mut changed = edited || normal.is_some();
        let xml = normal.unwrap_or(xml);
        let prepared = content.rewrite(package, &xml, super::nesting::candidate(&xml))?;
        changed |= prepared.is_some();
        let xml = prepared.unwrap_or(xml);
        let chunked = found.chunks.rewrite(package, &name, &xml, limits)?;
        changed |= chunked.is_some();
        let xml = chunked.unwrap_or(xml);
        let mut ff_cuts = form_fields(&xml);
        ff_cuts.extend(super::fields::codes(&xml));
        ff_cuts.extend(super::fields::outer_links(&xml));
        ff_cuts.extend(found.symbols.edits(package, &xml));
        let xml = if ff_cuts.is_empty() {
            xml
        } else {
            changed = true;
            package::splice(&xml, ff_cuts)
        };
        // Notes and comments hold links as the body does, nested ones too.
        let links = nested_links(&xml);
        changed |= !links.is_empty();
        let xml = if links.is_empty() {
            xml
        } else {
            package::splice(&xml, links)
        };
        let concealed = super::heads::conceal(&xml, &found.styles);
        changed |= concealed.is_some();
        let xml = concealed.unwrap_or(xml);
        super::marks::join(&xml, &mut found.hidden);
        notes::refer(&xml, &mut referred);
        if changed {
            parts.insert(name, xml);
        }
    }
    let (even, margins) =
        super::margins::prepare(package, &xml, found, media, limits, &mut content)?;
    found.even = even;
    for (name, xml) in margins {
        match xml {
            Some(xml) => parts.extend([(name, xml)]),
            None => found.lost.push(name),
        }
    }
    if content.missing_page {
        found.skipped.push(super::fields::PAGE_NOTICE.into());
    }
    let available = content.left;
    let exceeded = || Error::Limit("max_archive_bytes", max_archive);
    let (mut edits, mut used) = (Edits::new(), 0);
    // Compatibility markup that this optional pass cannot interpret stays
    // with the original parser. Never enable external entities.
    if names(&xml, &["gridBefore", "gridAfter"]) {
        match crate::tree::parse(&xml) {
            Ok(doc) => {
                (edits, used) = align_rows(&doc, available, max_cells)?.ok_or_else(exceeded)?;
            }
            Err(error @ Error::Limit(..)) => {
                found
                    .skipped
                    .push(format!("Omitted table columns of {PART} skipped: {error}"));
            }
            Err(_) => {}
        }
    }
    let numbers = numbering::markers(
        package,
        &xml,
        available - used,
        &mut found.skipped,
        &mut parts,
    )?;
    edits.extend(numbers.ok_or_else(exceeded)?);
    // Only notes need the settings. Without them, marks take their defaults.
    if notes::any(&xml) || content.deleted_notes.iter().any(|s| !s.is_empty()) {
        const SETTINGS: &str = "word/settings.xml";
        let settings = match package::text(package, SETTINGS) {
            Ok(settings) => settings,
            Err(error @ Error::Limit(..)) => {
                found
                    .skipped
                    .push(format!("Note settings of {SETTINGS} skipped: {error}"));
                None
            }
            Err(_) => None,
        };
        let (shown, custom) = notes::marks(
            &xml,
            settings.as_deref().unwrap_or_default(),
            &content.deleted_notes,
        );
        found.marks = shown;
        edits.extend(custom);
    }
    found.marks.referred = Some(referred);
    edits.extend(notes::comment_marks(&xml));
    edits.extend(nested_links(&xml));
    edits.extend(table_titles(&xml));
    // The mark of a note can be such a sign, so this comes after the notes.
    edits.extend(found.symbols.edits(package, &xml));
    // Reorder Word SmartArt diagram points into hierarchy reading order and
    // preserve explicit line breaks / equations inside diagram text bodies.
    let diagram_names: Vec<String> = package
        .file_names()
        .flatten()
        .filter(|n| n.starts_with("word/diagrams/") && n.ends_with(".xml"))
        .map(|n| n.into_owned())
        .collect();
    for name in diagram_names {
        let Ok(Some(dxml)) = package::text(package, &name) else {
            continue;
        };
        if let Some(updated) = super::slides::prepare_diagram(&dxml, limits, true)? {
            parts.insert(name, updated);
        }
    }
    if !edits.is_empty() || rewritten || !parts.is_empty() {
        parts.insert(PART.to_owned(), package::splice(&xml, edits));
    }
    Ok(parts)
}

/// Document defaults, paragraph styles and character styles can hide a
/// run without a vanish element on it. Count those stretches in the same
/// parsed runs the converter uses, before they disappear from the IR.
/// Directly hidden stretches are already counted in the paragraph pass.
pub(super) fn inherited(doc: &office_oxide::docx::DocxDocument, even: bool) -> usize {
    use office_oxide::docx::{BlockElement, HeaderFooterType, ParagraphContent, RunContent};
    let Some(sheet) = &doc.styles else { return 0 };
    let defaults = sheet
        .doc_defaults
        .as_ref()
        .and_then(|d| d.run_properties.as_ref())
        .and_then(|p| p.hidden);
    if defaults != Some(true)
        && !sheet
            .styles
            .values()
            .any(|style| style.run_properties.as_ref().and_then(|props| props.hidden) == Some(true))
    {
        return 0;
    }

    let mut blocks = vec![doc.body.elements.as_slice()];
    for part in &doc.headers_footers {
        if part.active && (even || part.hf_type != HeaderFooterType::Even) {
            blocks.push(&part.content);
        }
    }
    for note in doc
        .footnotes
        .iter()
        .chain(&doc.endnotes)
        .chain(&doc.comments)
    {
        blocks.push(&note.content);
    }
    let mut extra = 0;
    while let Some(items) = blocks.pop() {
        for item in items {
            let p = match item {
                BlockElement::Paragraph(p) => p,
                BlockElement::Table(table) => {
                    for row in &table.rows {
                        blocks.extend(row.cells.iter().map(|cell| cell.content.as_slice()));
                    }
                    continue;
                }
            };
            let pid = p
                .properties
                .as_ref()
                .and_then(|props| props.style_id.as_deref());
            let (mut in_stretch, mut direct) = (false, false);
            for part in &p.content {
                let runs = match part {
                    ParagraphContent::Run(run) => std::slice::from_ref(run),
                    ParagraphContent::Hyperlink(link) => link.runs.as_slice(),
                };
                for run in runs {
                    let props = run.properties.as_ref();
                    let hidden = sheet.effective_hidden(pid, props);
                    for piece in &run.content {
                        match piece {
                            RunContent::TextBox(content) => blocks.push(content),
                            RunContent::Text(text) if !text.is_empty() && hidden => {
                                in_stretch = true;
                                direct |= props.and_then(|p| p.hidden) == Some(true);
                            }
                            RunContent::Text(_) | RunContent::Drawing(_) if !hidden => {
                                extra += usize::from(in_stretch && !direct);
                                (in_stretch, direct) = (false, false);
                            }
                            _ => {}
                        }
                    }
                }
            }
            extra += usize::from(in_stretch && !direct);
        }
    }
    extra
}

/// The shared reader drops the text of a link inside another link. A click
/// follows the inner one, so the tags of the outer link go.
pub(super) fn nested_links(xml: &str) -> Edits {
    const NAME: &str = "hyperlink";
    let mut edits = Edits::new();
    // Links are common and nested ones are not. Searching the text for two that
    // begin before one ends takes a small part of the time of reading it.
    let (mut begun, mut from) = (0, 0);
    let nested = memmem::find_iter(xml.as_bytes(), NAME).any(|at| {
        let text = &xml[std::mem::replace(&mut from, at + NAME.len())..at];
        let before = text.trim_end_matches(|c: char| c == ':' || c.is_alphanumeric());
        if before.ends_with("</") {
            begun = 0;
        } else if before.ends_with('<') {
            begun += 1;
        }
        begun > 1
    });
    if !nested && !xml.contains("<w:fldSimple") {
        return edits;
    }
    // A simple field can itself be a link or a transparent wrapper. Count links
    // at each opening tag so a wrapper never hides a nested link from its parent.
    let mut links = 0;
    let mut open = Vec::new();
    let mut reader = Tags::new(xml, true);
    loop {
        let from = reader.buffer_position() as usize;
        let event = reader.read_event();
        let tag = from..reader.buffer_position() as usize;
        match event {
            Ok(Event::Start(e)) => {
                let link = match e.name().as_ref() {
                    "w:fldSimple" => e
                        .try_get_attribute("w:instr")
                        .ok()
                        .flatten()
                        .is_some_and(|attr| super::fields::is_link(&attr.value)),
                    _ if e.local_name().as_ref() == NAME => true,
                    _ => continue,
                };
                links += usize::from(link);
                open.push((tag, link.then_some(links)));
            }
            Ok(Event::End(e))
                if e.local_name().as_ref() == NAME || e.name().as_ref() == "w:fldSimple" =>
            {
                if let Some((start, Some(before))) = open.pop()
                    && links > before
                {
                    edits.extend([(start, String::new()), (tag, String::new())]);
                }
            }
            Ok(Event::Eof) | Err(_) => return edits,
            _ => {}
        }
    }
}

/// Word stores a table before the paragraph it hangs from. Only a
/// current, text-relative position on a direct body table can use that
/// paragraph. Page placements, revisions and nested tables cannot.
fn floating_tables(xml: &str) -> Vec<bool> {
    if memmem::find(xml.as_bytes(), b"tblpPr").is_none() {
        return Vec::new();
    }
    let mut body = Vec::new();
    // Only the four direct ancestors of a position matter.
    let mut open = [""; 4];
    let mut depth = 0usize;
    let mut reader = Tags::new(xml, true);
    loop {
        let (tag, start) = match reader.read_event() {
            Ok(Event::Start(tag)) => (tag, true),
            Ok(Event::Empty(tag)) => (tag, false),
            Ok(Event::End(_)) => {
                depth = depth.saturating_sub(1);
                continue;
            }
            Ok(Event::Eof) if depth == 0 => break,
            Err(_) | Ok(Event::Eof) => return Vec::new(),
            _ => continue,
        };
        let name = match tag.name().as_ref() {
            "w:document" => "document",
            "w:body" => "body",
            "w:tbl" => "table",
            "w:tblPr" => "properties",
            "w:tblpPr" => "position",
            _ => "",
        };
        match (open.get(..depth).unwrap_or_default(), name) {
            (["document", "body"], "table") => body.push(false),
            (["document", "body", "table", "properties"], "position") => {
                let vertical = numbering::attribute(&tag, "vertAnchor");
                let y = numbering::attribute(&tag, "tblpY").and_then(|y| y.parse::<i32>().ok());
                if let Some(placed) = body.last_mut() {
                    *placed = vertical.as_deref() == Some("text")
                        && y.is_some_and(|y| y >= 0)
                        && numbering::attribute(&tag, "tblpYSpec").is_none();
                }
            }
            _ => {}
        }
        if start {
            if let Some(slot) = open.get_mut(depth) {
                *slot = name;
            }
            depth += 1;
        }
    }
    if body.contains(&true) {
        body
    } else {
        Vec::new()
    }
}

/// The shared reader takes the paragraph above a table for a copy of the table's
/// alternative title if both say the same, and drops the paragraph. Word shows the
/// paragraph and never the title, so the title goes.
fn table_titles(xml: &str) -> Edits {
    const NAME: &str = "tblCaption";
    let mut edits = Edits::new();
    if memmem::find(xml.as_bytes(), NAME.as_bytes()).is_none() {
        return edits;
    }
    let mut reader = Tags::new(xml, true);
    loop {
        let from = reader.buffer_position() as usize;
        let event = reader.read_event();
        let (tag, filled) = match &event {
            Ok(Event::Start(tag)) => (tag, true),
            Ok(Event::Empty(tag)) => (tag, false),
            Ok(Event::Eof) | Err(_) => return edits,
            _ => continue,
        };
        if tag.local_name().as_ref() != NAME {
            continue;
        }
        if filled && reader.read_to_end(tag.name()).is_err() {
            return edits;
        }
        edits.push((from..reader.buffer_position() as usize, String::new()));
    }
}

/// Remove shadowed `<w:default>` elements inside legacy `<w:ffData>` form
/// fields before `office_oxide` reads them:
/// - For `<w:textInput>`, `office_oxide` emits `<w:default>` on the `begin`
///   run even when the field carries a visible cached result between
///   `separate` and `end`, doubling or prepending the old default to the value.
/// - For `<w:ddList>`, ECMA-376 places `<w:result>` before `<w:default>`, so
///   `office_oxide` lets `<w:default>` overwrite `<w:result>` unless removed.
pub(super) fn form_fields(xml: &str) -> Edits {
    if memmem::find(xml.as_bytes(), b"ffData").is_none() {
        return Edits::new();
    }
    #[derive(Default)]
    struct FieldFrame {
        in_result: bool,
        has_result_text: bool,
        text_default: Option<Range<usize>>,
    }
    let mut edits = Edits::new();
    let mut reader = Tags::new(xml, true);
    let mut fields: Vec<FieldFrame> = Vec::new();
    let mut ff_depth = 0usize;
    let mut in_text_input = false;
    let mut in_dd_list = false;
    let mut dd_has_result = false;
    let mut dd_default: Option<Range<usize>> = None;
    let mut default_start: Option<usize> = None;
    let mut deleted_depth = 0usize;
    let mut in_rpr = false;
    let mut run_vanished = false;
    let mut in_t = false;

    let attr_val = |tag: &quick_xml::events::BytesStart<'_>, key: &str| -> Option<String> {
        let mut attrs = tag.attributes();
        attrs.with_checks(false);
        let found = attrs
            .flatten()
            .find(|a| a.key.local_name().as_ref() == key)?;
        Some(quick_xml::escape::unescape(&found.value).ok()?.into_owned())
    };

    loop {
        let from = reader.buffer_position() as usize;
        let event = match reader.read_event() {
            Ok(ev) => ev,
            Err(_) => return Edits::new(),
        };
        let to = reader.buffer_position() as usize;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let empty = matches!(event, Event::Empty(_));
                let name = tag.local_name();
                match name.as_ref() {
                    "r" => {
                        run_vanished = false;
                        in_rpr = false;
                    }
                    "rPr" if !empty => in_rpr = true,
                    "vanish" if in_rpr => {
                        run_vanished = numbering::is_on(attr_val(tag, "val").as_deref());
                    }
                    "del" | "moveFrom" if !empty => deleted_depth += 1,
                    "t" if !empty => in_t = true,
                    "fldChar" => match attr_val(tag, "fldCharType").as_deref() {
                        Some("begin") => fields.push(FieldFrame::default()),
                        Some("separate") => {
                            if let Some(top) = fields.last_mut() {
                                top.in_result = true;
                            }
                        }
                        Some("end") => {
                            if let Some(done) = fields.pop()
                                && done.has_result_text
                                && let Some(range) = done.text_default
                            {
                                edits.push((range, String::new()));
                            }
                        }
                        _ => {}
                    },
                    "ffData" if !empty => ff_depth += 1,
                    "textInput" if ff_depth > 0 && !empty => in_text_input = true,
                    "ddList" if ff_depth > 0 && !empty => {
                        in_dd_list = true;
                        dd_has_result = false;
                        dd_default = None;
                    }
                    "result" if in_dd_list => {
                        if attr_val(tag, "val")
                            .as_deref()
                            .is_some_and(|v| v.trim().parse::<usize>().is_ok())
                        {
                            dd_has_result = true;
                        }
                    }
                    "default" if in_text_input || in_dd_list => {
                        if empty {
                            if in_text_input && let Some(top) = fields.last_mut() {
                                top.text_default = Some(from..to);
                            } else if in_dd_list {
                                dd_default = Some(from..to);
                            }
                        } else {
                            default_start = Some(from);
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(ref text) if in_t && deleted_depth == 0 && !run_vanished => {
                if !text.xml10_content().trim().is_empty() {
                    for frame in fields.iter_mut().rev() {
                        if frame.in_result {
                            frame.has_result_text = true;
                        }
                    }
                }
            }
            Event::CData(ref text) if in_t && deleted_depth == 0 && !run_vanished => {
                if !text.xml10_content().trim().is_empty() {
                    for frame in fields.iter_mut().rev() {
                        if frame.in_result {
                            frame.has_result_text = true;
                        }
                    }
                }
            }
            Event::GeneralRef(_) if in_t && deleted_depth == 0 && !run_vanished => {
                for frame in fields.iter_mut().rev() {
                    if frame.in_result {
                        frame.has_result_text = true;
                    }
                }
            }
            Event::End(ref tag) => match tag.local_name().as_ref() {
                "rPr" => in_rpr = false,
                "del" | "moveFrom" => deleted_depth = deleted_depth.saturating_sub(1),
                "t" => in_t = false,
                "ffData" => {
                    ff_depth = ff_depth.saturating_sub(1);
                    if ff_depth == 0 {
                        in_text_input = false;
                        in_dd_list = false;
                    }
                }
                "textInput" => in_text_input = false,
                "ddList" => {
                    if dd_has_result && let Some(range) = dd_default.take() {
                        edits.push((range, String::new()));
                    }
                    in_dd_list = false;
                }
                "default" => {
                    if let Some(start) = default_start.take() {
                        if in_text_input && let Some(top) = fields.last_mut() {
                            top.text_default = Some(start..to);
                        } else if in_dd_list {
                            dd_default = Some(start..to);
                        }
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    edits
}

/// The Office IR stores rows as a list of cells. Word also permits omitted
/// columns before the first cell and after the last cell. Materialize these
/// before the IR computes vMerge spans, see `columns::absent`.
/// Returns the insertions and their size, or `None` beyond the budget.
fn align_rows(
    doc: &Document<'_>,
    available: u64,
    max_cells: usize,
) -> Result<Option<(Edits, u64)>> {
    let mut extra = 0usize;
    let mut total = 0u64;
    let mut insertions = Edits::new();
    for prop in doc.descendants().filter(|n| n.tag_name().name() == "trPr") {
        let Some(tr) = prop
            .parent_element()
            .filter(|n| n.tag_name().name() == "tr")
        else {
            continue;
        };
        let mut cells = tr.children().filter(|n| n.tag_name().name() == "tc");
        let Some(first) = cells.next() else { continue };
        let last = cells.next_back().unwrap_or(first);
        for key in prop.children().filter(|p| p.is_element()) {
            let (cell, pos) = match key.tag_name().name() {
                "gridBefore" => (first, first.range().start),
                "gridAfter" => (last, last.range().end),
                _ => continue,
            };
            let n = package::attribute(key, "val")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            if n == 0 {
                continue;
            }
            extra = extra.saturating_add(n);
            if n > 16384 || extra > max_cells {
                return Err(Error::Limit("max_cells", max_cells));
            }
            let pad = columns::gap(&package::prefix(cell), n);
            total = total.saturating_add(pad.len() as u64);
            if total > available {
                return Ok(None);
            }
            insertions.push((pos..pos, pad));
        }
    }
    Ok(Some((insertions, total)))
}

// Plain rendering intentionally decorates list items and embeds image alt
// text. These decorations belong to the reading view, not typed cell values.
// Flatten lists at the IR level so a literal "-42" is never stripped. A cell
// that holds nothing but an automatic number keeps it as its value. `marked`
// says that the text has such a number or the mark of a note.
pub(super) fn literal(ir: &mut DocumentIR, marked: bool) -> Option<String> {
    let elements = &mut ir.sections[0].elements;
    let decorated = elements.iter().any(|el| {
        matches!(
            el,
            Element::List(_) | Element::Image(_) | Element::Heading(_)
        )
    });
    if !decorated && !marked {
        return None;
    }
    let mut pending = std::mem::take(elements);
    pending.reverse();
    while let Some(mut e) = pending.pop() {
        match &mut e {
            Element::Image(_) => {}
            Element::List(list) => {
                for mut item in std::mem::take(&mut list.items).into_iter().rev() {
                    if let Some(child) = item.nested.take() {
                        pending.push(Element::List(child))
                    }
                    pending.extend(item.content.drain(..).rev());
                }
            }
            _ => elements.push(e),
        }
    }
    let text = super::cell_text(ir);
    let typed = numbering::typed(&text);
    let value = match typed.trim() {
        "" => numbering::numbers(&text),
        _ => typed,
    };
    Some(value.trim().to_owned())
}
