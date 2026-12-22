//! Word content which the shared reader would misplace or count in its own way.
//! The document part is completed before it opens the package.
use super::{
    containers, notes, numbering,
    package::{self, Edits, Package},
    xml::Tags,
};
use doctwill_core::{Error, Result};
use office_oxide::{DocumentIR, ir::Element};
use quick_xml::events::Event;
use roxmltree::Document;
use std::{collections::HashMap, ops::Range};

/// What the pass finds besides the document part.
#[derive(Default)]
pub(super) struct Found {
    /// Tables nested too deeply, which are read as paragraphs.
    pub nested: usize,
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
}

/// Write omitted table columns and automatic numbers into the document part
/// and take links apart that hold another one. Tables below the nesting limit
/// are flattened first, so every position belongs to the text that the shared
/// reader sees. `available` is what the archive budget leaves for the additions.
pub(super) fn prepare(
    package: &mut Package<'_>,
    available: u64,
    max_cells: usize,
    max_archive: usize,
    found: &mut Found,
    media: &mut crate::media_files::Inventory,
    limits: &doctwill_core::Limits,
) -> Result<Option<Vec<u8>>> {
    const PART: &str = "word/document.xml";
    let xml = match package::text(package, PART) {
        Err(error @ Error::Limit(..)) => {
            found.skipped.push(format!(
                "Automatic numbers and tables of {PART} skipped: {error}"
            ));
            return Ok(None);
        }
        xml => xml?,
    };
    let Some(xml) = xml else {
        return Ok(None);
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
    let mut content = containers::Content::new(available, max_archive);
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
        crate::word_pictures::hidden(package, &xml, &mut found.pictures, &mut found.shapes);
    let xml = if hidden_cuts.is_empty() {
        xml
    } else {
        rewritten = true;
        package::splice(&xml, hidden_cuts)
    };
    // The text boxes of list items follow their paragraph, as those of others.
    let lifted = memchr::memmem::find(xml.as_bytes(), b"txbxContent").and_then(|_| {
        let sheet = package::text(package, "word/styles.xml").ok().flatten();
        let sheet = sheet.map(|text| super::names::canonical(&text).unwrap_or(text));
        super::boxes::lift(&xml, sheet.as_deref().unwrap_or_default())
    });
    rewritten |= lifted.is_some();
    let xml = lifted.unwrap_or(xml);
    // Paragraphs that Word does not show run into the next one.
    let joined = super::marks::join(&xml, &mut found.hidden);
    rewritten |= joined.is_some();
    let xml = joined.unwrap_or(xml);
    let notes = crate::word_pictures::notes(
        package,
        &mut found.pictures,
        &mut found.shapes,
        &mut found.lost,
    );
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
        // Notes and comments hold links as the body does, nested ones too.
        let links = nested_links(&xml);
        changed |= !links.is_empty();
        let xml = if links.is_empty() {
            xml
        } else {
            package::splice(&xml, links)
        };
        super::marks::join(&xml, &mut found.hidden);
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
    let available = content.left;
    let exceeded = || Error::Limit("max_archive_bytes", max_archive);
    let (mut edits, mut used) = (Edits::new(), 0);
    // Compatibility markup that this optional pass cannot interpret stays
    // with the original parser. Never enable external entities.
    if xml.contains("gridBefore") || xml.contains("gridAfter") {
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
    if xml.contains("noteReference") || content.deleted_notes.iter().any(|s| !s.is_empty()) {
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
    edits.extend(nested_links(&xml));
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
    if edits.is_empty() && !rewritten && parts.is_empty() {
        return Ok(None);
    }
    parts.insert(PART.to_owned(), package::splice(&xml, edits));
    package::replace(package, &parts).map(Some)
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
fn nested_links(xml: &str) -> Edits {
    const NAME: &str = "hyperlink";
    let mut edits = Edits::new();
    // Links are common and nested ones are not. Searching the text for two that
    // begin before one ends takes a small part of the time of reading it.
    let mut begun = 0;
    let nested = xml.split(NAME).any(|text| {
        let before = text.trim_end_matches(|c: char| c == ':' || c.is_alphanumeric());
        if before.ends_with("</") {
            begun = 0;
        } else if before.ends_with('<') {
            begun += 1;
        }
        begun > 1
    });
    if !nested {
        return edits;
    }
    // Start tags, and whether another link began behind them.
    let mut open: Vec<(Range<usize>, bool)> = Vec::new();
    let mut reader = Tags::new(xml, true);
    loop {
        let from = reader.buffer_position() as usize;
        let event = reader.read_event();
        let tag = from..reader.buffer_position() as usize;
        match event {
            Ok(Event::Start(e)) if e.local_name().as_ref() == NAME => {
                if let Some((_, holds)) = open.last_mut() {
                    *holds = true;
                }
                open.push((tag, false));
            }
            Ok(Event::End(e)) if e.local_name().as_ref() == NAME => {
                if let Some((start, true)) = open.pop() {
                    edits.extend([(start, String::new()), (tag, String::new())]);
                }
            }
            Ok(Event::Eof) | Err(_) => return edits,
            _ => {}
        }
    }
}

/// The Office IR stores rows as a list of cells. Word also permits omitted
/// columns before the first cell and after the last cell. Materialize these
/// before the IR computes vMerge spans, using an empty, private cell per gap.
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
            let prefix = package::prefix(cell);
            let pad = format!("<{prefix}tc><{prefix}p/></{prefix}tc>");
            total = total.saturating_add((pad.len() as u64).saturating_mul(n as u64));
            if total > available {
                return Ok(None);
            }
            insertions.push((pos..pos, pad.repeat(n)));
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
        "" => numbering::shown(&text),
        _ => typed,
    };
    Some(value.trim().to_owned())
}
