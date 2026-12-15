#[path = "office_word.rs"]
mod word;
use crate::services::Session;
use doctwill_core::{Builder, Error, Format, Kind, Result, Source, invalid};
use doctwill_renderers::table_row;
use office_oxide::{
    Document, DocumentFormat as Office, DocumentIR,
    ir::{Element, Section},
};
use std::io::{Cursor, Read};
use zip::ZipArchive;

pub fn parse(out: &mut Builder, bytes: Vec<u8>, session: &mut Session) -> Result<()> {
    let format = out.doc.metadata.format;
    let mut aligned = None;
    if matches!(
        format,
        Format::Xlsx
            | Format::Xlsm
            | Format::Docx
            | Format::Pptx
            | Format::Odt
            | Format::Odp
            | Format::Ods
    ) {
        let mut package = ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(invalid)?;
        if package.len() > out.limits.max_entries {
            return Err(Error::Limit("max_entries", out.limits.max_entries));
        }
        let mut remaining = out.limits.max_archive_bytes as u64;
        for i in 0..package.len() {
            let part = package.by_index_raw(i).map_err(invalid)?;
            if format == Format::Docx
                && part
                    .name()
                    .map_err(invalid)?
                    .starts_with("word/embeddings/")
            {
                out.field("embedded_packages_omitted", true);
            }
            remaining = remaining.checked_sub(part.size()).ok_or(Error::Limit(
                "max_archive_bytes",
                out.limits.max_archive_bytes,
            ))?;
        }
        if format == Format::Docx {
            aligned = word::align_rows(
                &mut package,
                remaining,
                out.limits.max_cells,
                out.limits.max_archive_bytes,
            )?;
        }
        if matches!(format, Format::Odt | Format::Odp | Format::Ods) {
            let mut xml = String::new();
            let limit = out.limits.max_archive_bytes;
            package
                .by_name("content.xml")
                .map_err(invalid)?
                .take((limit as u64).saturating_add(1))
                .read_to_string(&mut xml)?;
            if xml.len() > limit {
                return Err(Error::Limit("max_archive_bytes", limit));
            }
            let mut styles = String::new();
            if format == Format::Odp
                && let Ok(part) = package.by_name("styles.xml")
            {
                let max = limit.saturating_sub(xml.len());
                part.take((max as u64).saturating_add(1))
                    .read_to_string(&mut styles)?;
                if styles.len() > max {
                    return Err(Error::Limit("max_archive_bytes", limit));
                }
            }
            return odf(out, &xml, &styles);
        }
    }
    if matches!(format, Format::Xlsx | Format::Xlsm) {
        return crate::spreadsheet::xlsx(out, bytes, session);
    }
    let kind = match format {
        Format::Doc => Office::Doc,
        Format::Docx => Office::Docx,
        Format::Xls => Office::Xls,
        Format::Ppt | Format::Pps => Office::Ppt,
        Format::Pptx => Office::Pptx,
        _ => unreachable!(),
    };
    // An attached workbook is a separate source. Expanding its hidden
    // sheets into a Word paragraph destroys cell scope and inflates RAG inputs.
    let mut settings = office_oxide::options::ParseOptions::default();
    settings.limits.embedded_depth = 0;
    let ir = Document::from_reader_with(Cursor::new(aligned.unwrap_or(bytes)), kind, &settings)
        .map_err(invalid)?
        .to_ir();
    let slides = matches!(kind, Office::Ppt | Office::Pptx);
    if slides {
        out.field("slide_count", ir.sections.len());
    }
    let mut element = 0;
    let word_breaks = session.options.location_markers && kind == Office::Docx;
    let mut logical_page = 1usize;
    for (index, mut section) in ir.sections.into_iter().enumerate() {
        if section.hidden {
            continue;
        }
        if slides {
            section.speaker_notes = None;
            section
                .elements
                .retain(|e| !matches!(e, Element::Endnote(_)));
        }
        let location = if slides {
            if session.options.location_markers {
                out.mark("slide", index + 1);
            }
            Some(Source::Slide { slide: index + 1 })
        } else if kind == Office::Xls {
            let sheet = section
                .title
                .clone()
                .unwrap_or_else(|| format!("Sheet {}", index + 1));
            if session.options.location_markers {
                out.mark("sheet", index + 1);
            }
            sheet_title(out, &sheet, session.options.location_markers)?;
            Some(Source::Sheet { sheet, row: None })
        } else {
            None
        };
        let before = out.doc.blocks.len();
        for item in section.elements {
            element += 1;
            // Word has logical page breaks, not authoritative print geometry.
            if word_breaks {
                let before = match &item {
                    Element::Paragraph(p) => p.page_break_before,
                    Element::Heading(h) => h.page_break_before,
                    Element::PageBreak => true,
                    _ => false,
                };
                if before && element > 1 {
                    logical_page += 1;
                    out.mark("page", logical_page);
                }
            }
            let source = location.clone().unwrap_or(Source::Element { element });
            render(out, session, item, source)?;
        }
        if slides && before == out.doc.blocks.len() {
            out.warn(format!("No text in slide {}", index + 1));
        }
    }
    Ok(())
}

fn render(
    out: &mut Builder,
    session: &mut Session,
    mut item: Element,
    source: Source,
) -> Result<()> {
    let (kind, level) = match &mut item {
        Element::TextBox(frame) => {
            for child in std::mem::take(&mut frame.content) {
                render(out, session, child, source.clone())?;
            }
            return Ok(());
        }
        Element::Table(table) => return render_table(out, session, table, source, None, 0),
        Element::Image(im) if session.media() => {
            if let Some(data) = &im.data {
                return crate::media::embedded(out, session, source, data);
            }
            (Kind::Image, None)
        }
        Element::Heading(h) => (Kind::Heading, Some(h.clamped_level())),
        _ => (Kind::Text, None),
    };
    let section = Section {
        elements: vec![item],
        ..Default::default()
    };
    let md = DocumentIR {
        sections: vec![section],
        ..Default::default()
    }
    .to_markdown();
    let text = md.trim();
    if !text.is_empty() {
        let trimmed = text.trim_matches('*');
        let kind = if kind == Kind::Text
            && ["Table ", "Figure ", "表 ", "圖 "].iter().any(|prefix| {
                trimmed.starts_with(prefix)
                    && trimmed[prefix.len()..].starts_with(|c: char| c.is_ascii_digit())
            }) {
            Kind::Caption
        } else {
            kind
        };
        out.block(text, kind, source, level)?;
    }
    Ok(())
}

fn render_table(
    out: &mut Builder,
    session: &mut Session,
    table: &mut office_oxide::ir::Table,
    source: Source,
    parent: Option<doctwill_core::ParentCell>,
    depth: usize,
) -> Result<()> {
    if depth > 32 {
        return Err(Error::Limit("table nesting", 32));
    }
    let mut nested = Vec::new();
    let mut literals = std::collections::HashMap::new();
    let height = table.rows.len();
    let mut occupied = Vec::new();
    let mut grid = Vec::new();
    let mut merges = Vec::new();
    for (r, row) in table.rows.iter_mut().enumerate() {
        let mut values = Vec::new();
        for cell in &mut row.cells {
            while occupied.get(values.len()).is_some_and(|&end| end > r) {
                values.push(String::new());
            }
            let column = values.len();
            let colspan = cell.col_span.max(1) as usize;
            let rowspan = (cell.row_span.max(1) as usize).min(height - r);
            let end = column.saturating_add(colspan);
            if height.saturating_mul(end) > out.limits.max_cells {
                return Err(Error::Limit("max_cells", out.limits.max_cells));
            }
            if colspan > 1 || rowspan > 1 {
                merges.push(doctwill_core::Merge {
                    row: r + 1,
                    column: column + 1,
                    rowspan,
                    colspan,
                });
                occupied.resize(occupied.len().max(end), 0);
                occupied[column..end].fill(r + rowspan);
            }
            if session.media() {
                for el in &cell.content {
                    if let Element::Image(image) = el
                        && let Some(data) = &image.data
                    {
                        crate::media::embedded(out, session, source.clone(), data)?;
                    }
                }
            }
            let section = Section {
                elements: std::mem::take(&mut cell.content)
                    .into_iter()
                    .filter_map(|element| {
                        if matches!(element, Element::Table(_)) {
                            nested.push((r + 1, column + 1, element));
                            None
                        } else {
                            Some(element)
                        }
                    })
                    .collect(),
                ..Default::default()
            };
            let mut ir = DocumentIR {
                sections: vec![section],
                ..Default::default()
            };
            let text = ir.plain_text();
            if out.include_table_cells
                && out.doc.metadata.format == Format::Docx
                && let Some(plain) = word::literal(&mut ir)
            {
                literals.insert((r + 1, column + 1), plain);
            }
            values.push(text.trim().to_owned());
            values.resize_with(end, String::new);
        }
        grid.push(values);
    }
    let table_index = out.doc.tables.len();
    doctwill_renderers::grid(out, &grid, merges, source.clone())?;
    if let Some(table) = out.doc.tables.get_mut(table_index) {
        table.parent_cell = parent;
        if !literals.is_empty()
            && let Some(cells) = &mut table.cells
        {
            cells.retain_mut(|cell| {
                if let Some(plain) = literals.remove(&(cell.row, cell.column)) {
                    cell.text = plain;
                }
                !cell.text.is_empty() || cell.rowspan > 1 || cell.colspan > 1
            });
        }
        for (row, column, mut element) in nested {
            let Element::Table(child) = &mut element else {
                unreachable!()
            };
            let parent = doctwill_core::ParentCell {
                table_index,
                row,
                column,
            };
            render_table(out, session, child, source.clone(), Some(parent), depth + 1)?;
        }
    }
    Ok(())
}

pub(super) fn sheet_title(out: &mut Builder, name: &str, labeled: bool) -> Result<()> {
    let label = if labeled { "Sheet: " } else { "" };
    out.block(
        &format!("# {label}{name}"),
        Kind::Heading,
        Source::Sheet {
            sheet: name.into(),
            row: None,
        },
        Some(1),
    )
}

pub(super) fn emit_row(
    out: &mut Builder,
    name: &str,
    row: usize,
    values: &[String],
    width: usize,
    header: bool,
) -> Result<()> {
    table_row(
        out,
        values.iter().map(String::as_str),
        width,
        header,
        Source::Sheet {
            sheet: name.into(),
            row: Some(row),
        },
    )
}

fn attribute<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

// Only include the static content of the slide's active master. The notes
// master and placeholder examples in styles.xml are not slide evidence.
fn master_text(
    out: &mut Builder,
    page: roxmltree::Node<'_, '_>,
    slide: usize,
    masters: &std::collections::HashMap<&str, roxmltree::Node<'_, '_>>,
    properties: &std::collections::HashMap<&str, roxmltree::Node<'_, '_>>,
) -> Result<()> {
    let Some(master) = attribute(page, "master-page-name").and_then(|key| masters.get(key)) else {
        return Ok(());
    };
    let style = attribute(page, "style-name").and_then(|key| properties.get(key));
    let disabled = |key| style.and_then(|p| attribute(*p, key)) == Some("false");
    if disabled("background-objects-visible") {
        return Ok(());
    }
    for frame in master.children().filter(|n| n.tag_name().name() == "frame") {
        let role = attribute(frame, "class").unwrap_or_default();
        if !matches!(role, "header" | "footer")
            || disabled(if role == "footer" {
                "display-footer"
            } else {
                "display-header"
            })
            || attribute(frame, "placeholder") == Some("true")
        {
            continue;
        }
        for p in frame.descendants().filter(|n| n.tag_name().name() == "p") {
            let label: String = p
                .descendants()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect();
            if !label.trim().is_empty() {
                out.block(label.trim(), Kind::Text, Source::Slide { slide }, None)?;
            }
        }
    }
    Ok(())
}

fn odf(out: &mut Builder, xml: &str, styles: &str) -> Result<()> {
    let tree = roxmltree::Document::parse(xml).map_err(invalid)?;
    let body = tree
        .descendants()
        .find(|n| n.tag_name().name() == "body")
        .ok_or_else(|| invalid("missing ODF body"))?;
    if out.doc.metadata.format == Format::Ods {
        return crate::ods::parse(out, body);
    }
    let style_tree = if styles.is_empty() {
        None
    } else {
        roxmltree::Document::parse(styles).ok()
    };
    let mut masters = std::collections::HashMap::new();
    let mut properties = std::collections::HashMap::new();
    if let Some(styles) = &style_tree {
        for n in styles
            .descendants()
            .filter(|n| n.tag_name().name() == "master-page")
        {
            if let Some(key) = attribute(n, "name") {
                masters.insert(key, n);
            }
        }
        for prop in tree
            .descendants()
            .filter(|n| n.tag_name().name() == "drawing-page-properties")
        {
            if let Some(key) = prop.parent().and_then(|p| attribute(p, "name")) {
                properties.insert(key, prop);
            }
        }
    }
    let mut slide = 0;
    let mut element = 0;
    for node in body.descendants().filter(|n| n.is_element()) {
        match node.tag_name().name() {
            "page" => {
                slide += 1;
                if attribute(node, "visibility") != Some("hidden") {
                    master_text(out, node, slide, &masters, &properties)?;
                }
            }
            "h" | "p" => {
                if node.ancestors().any(|n| {
                    n.tag_name().name() == "notes"
                        || (n.tag_name().name() == "page"
                            && attribute(n, "visibility") == Some("hidden"))
                }) {
                    continue;
                }
                let text: String = node
                    .descendants()
                    .filter(|n| n.is_text())
                    .filter_map(|n| n.text())
                    .collect();
                if text.trim().is_empty() {
                    continue;
                }
                element += 1;
                let source = match out.doc.metadata.format {
                    Format::Odp if slide > 0 => Source::Slide { slide },
                    _ => Source::Element { element },
                };
                if node.tag_name().name() == "h" {
                    let level = attribute(node, "outline-level")
                        .and_then(|s| s.parse::<u8>().ok())
                        .unwrap_or(1)
                        .clamp(1, 6);
                    out.block(
                        &format!("{} {text}", "#".repeat(level as usize)),
                        Kind::Heading,
                        source,
                        Some(level),
                    )?;
                } else {
                    out.block(&text, Kind::Text, source, None)?;
                }
            }
            _ => (),
        }
    }
    if slide > 0 {
        out.field("slide_count", slide);
    }
    Ok(())
}
