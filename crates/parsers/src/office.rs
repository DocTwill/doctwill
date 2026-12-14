use calamine::{Data, DataRef, Reader, SheetType, SheetVisible, Xlsx};
use doctwill_core::{Builder, Error, Format, Kind, Result, Source, invalid};
use doctwill_renderers::table_row;
use office_oxide::{
    Document, DocumentFormat as Office, DocumentIR,
    ir::{Element, Section},
};
use std::io::{Cursor, Read};
use zip::ZipArchive;

pub fn parse(out: &mut Builder, bytes: Vec<u8>) -> Result<()> {
    let format = out.doc.metadata.format;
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
        let mut package = ZipArchive::new(Cursor::new(&bytes)).map_err(invalid)?;
        if package.len() > out.limits.max_entries {
            return Err(Error::Limit("max_entries", out.limits.max_entries));
        }
        let mut remaining = out.limits.max_archive_bytes as u64;
        for i in 0..package.len() {
            let part = package.by_index_raw(i).map_err(invalid)?;
            remaining = remaining.checked_sub(part.size()).ok_or(Error::Limit(
                "max_archive_bytes",
                out.limits.max_archive_bytes,
            ))?;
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
            return odf(out, &xml);
        }
    }
    if matches!(format, Format::Xlsx | Format::Xlsm) {
        return xlsx(out, bytes);
    }
    let kind = match format {
        Format::Doc => Office::Doc,
        Format::Docx => Office::Docx,
        Format::Xls => Office::Xls,
        Format::Ppt | Format::Pps => Office::Ppt,
        Format::Pptx => Office::Pptx,
        _ => unreachable!(),
    };
    let ir = Document::from_reader(Cursor::new(bytes), kind)
        .map_err(invalid)?
        .to_ir();
    let slides = matches!(kind, Office::Ppt | Office::Pptx);
    if slides {
        out.field("slide_count", ir.sections.len());
    }
    let mut element = 0;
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
        if slides || kind == Office::Xls {
            let source = if slides {
                Source::Slide { slide: index + 1 }
            } else {
                Source::Sheet {
                    sheet: section
                        .title
                        .clone()
                        .unwrap_or_else(|| format!("Sheet {}", index + 1)),
                    row: None,
                }
            };
            let md = DocumentIR {
                sections: vec![section],
                ..Default::default()
            }
            .to_markdown();
            if md.trim().is_empty() {
                out.warn(format!("No text in section {}", index + 1));
                continue;
            }
            out.block(
                md.trim(),
                if slides { Kind::Text } else { Kind::Table },
                source,
                None,
            )?;
        } else {
            for item in section.elements {
                element += 1;
                let (kind, level) = match &item {
                    Element::Heading(h) => (Kind::Heading, Some(h.clamped_level())),
                    Element::Table(_) => (Kind::Table, None),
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
                if !md.trim().is_empty() {
                    out.block(md.trim(), kind, Source::Element { element }, level)?;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn sheet_title(out: &mut Builder, name: &str) -> Result<()> {
    out.block(
        &format!("# {name}"),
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

// Use the observed extents of occupied cells, never a rectangular allocation
// based on the dimensions claimed by a workbook.
fn xlsx(out: &mut Builder, bytes: Vec<u8>) -> Result<()> {
    let visibility = crate::visibility::worksheets(&bytes)?;
    let mut book = Xlsx::new(Cursor::new(bytes)).map_err(invalid)?;
    let names: Vec<_> = book
        .sheets_metadata()
        .iter()
        .filter(|s| s.visible == SheetVisible::Visible && s.typ == SheetType::WorkSheet)
        .map(|s| s.name.clone())
        .collect();
    let mut remaining = out.limits.max_cells;
    let mut total = 0;
    for name in &names {
        sheet_title(out, name)?;
        let hidden = visibility
            .get(name)
            .ok_or_else(|| invalid("missing worksheet relationship"))?;
        let mut width = 0;
        let mut last = None;
        let mut rows = 0usize;
        let mut cells = book.worksheet_cells_reader(name).map_err(invalid)?;
        while let Some(cell) = cells.next_cell().map_err(invalid)? {
            if matches!(cell.get_value(), DataRef::Empty) {
                continue;
            }
            let (r, c) = cell.get_position();
            if hidden.contains(r, c) {
                continue;
            }
            if c >= 16384 || r >= 1_048_576 {
                return Err(invalid("cell outside spreadsheet bounds"));
            }
            if last.is_some_and(|n| n > r) {
                return Err(invalid("out-of-order worksheet rows"));
            }
            if last != Some(r) {
                rows += 1;
                last = Some(r);
            }
            width = width.max(c as usize + 1);
            total += 1;
            if total > out.limits.max_cells || rows.saturating_mul(width) > remaining {
                return Err(Error::Limit("max_cells", out.limits.max_cells));
            }
        }
        remaining -= rows * width;
        drop(cells);
        let mut cells = book.worksheet_cells_reader(name).map_err(invalid)?;
        let mut fields = Vec::new();
        let mut header = true;
        let mut row = 0;
        while let Some(cell) = cells.next_cell().map_err(invalid)? {
            if matches!(cell.get_value(), DataRef::Empty) {
                continue;
            }
            let (r, c) = cell.get_position();
            if hidden.contains(r, c) {
                continue;
            }
            if row != r as usize + 1 {
                if row != 0 {
                    emit_row(out, name, row, &fields, width, header)?;
                    header = false;
                    fields.clear();
                }
                row = r as usize + 1;
            }
            if c as usize >= fields.len() {
                fields.resize_with(c as usize + 1, String::new);
            }
            fields[c as usize] = Data::from(cell.get_value().clone()).to_string();
        }
        if row != 0 {
            emit_row(out, name, row, &fields, width, header)?;
        }
    }
    out.field("sheet_names", names);
    out.field("total_cells", total);
    Ok(())
}

fn odf(out: &mut Builder, xml: &str) -> Result<()> {
    let tree = roxmltree::Document::parse(xml).map_err(invalid)?;
    let body = tree
        .descendants()
        .find(|n| n.tag_name().name() == "body")
        .ok_or_else(|| invalid("missing ODF body"))?;
    if out.doc.metadata.format == Format::Ods {
        return crate::ods::parse(out, body);
    }
    let mut slide = 0;
    let mut element = 0;
    for node in body.descendants().filter(|n| n.is_element()) {
        match node.tag_name().name() {
            "page" => slide += 1,
            "h" | "p" => {
                if node.ancestors().any(|n| n.tag_name().name() == "notes") {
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
                    out.block(&format!("## {text}"), Kind::Heading, source, Some(2))?;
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
