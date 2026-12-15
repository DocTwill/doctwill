//! Word table compatibility. Keep explicit empty coordinates distinct from
//! cells which are covered by a merge or populated with list/image markup.
use doctwill_core::{Error, Result, invalid};
use office_oxide::{DocumentIR, ir::Element};
use std::io::{Cursor, Read, Write};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

// The Office IR stores rows as a list of cells. Word also permits omitted
// columns before the first cell and after the last cell. Materialize these
// before the IR computes vMerge spans, using an empty, private cell per gap.
pub(super) fn align_rows(
    package: &mut ZipArchive<Cursor<&[u8]>>,
    available: u64,
    max_cells: usize,
    max_archive: usize,
) -> Result<Option<Vec<u8>>> {
    const PART: &str = "word/document.xml";
    let mut raw = Vec::new();
    {
        let Ok(part) = package.by_name(PART) else {
            return Ok(None);
        };
        let expected = part.size();
        part.take(expected.saturating_add(1))
            .read_to_end(&mut raw)?;
        if raw.len() as u64 != expected {
            return Err(invalid("mismatched Word part length"));
        }
    }
    let Ok(xml) = std::str::from_utf8(&raw) else {
        return Ok(None);
    };
    if !xml.contains("gridBefore") && !xml.contains("gridAfter") {
        return Ok(None);
    }
    // Compatibility markup that this optional pass cannot interpret stays
    // with the original parser. Never enable external entities.
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Ok(None);
    };
    let mut extra = 0usize;
    let mut total = 0u64;
    let mut insertions = Vec::new();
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
            let n = key
                .attributes()
                .find(|a| a.name() == "val")
                .and_then(|a| a.value().parse::<usize>().ok())
                .unwrap_or(0);
            if n == 0 {
                continue;
            }
            extra = extra.saturating_add(n);
            if n > 16384 || extra > max_cells {
                return Err(Error::Limit("max_cells", max_cells));
            }
            let prefix = cell
                .tag_name()
                .namespace()
                .and_then(|ns| tr.lookup_prefix(ns));
            let pad = match prefix {
                Some(p) => format!("<{p}:tc><{p}:p/></{p}:tc>"),
                None => "<tc><p/></tc>".into(),
            };
            total = total.saturating_add((pad.len() as u64).saturating_mul(n as u64));
            if total > available {
                return Err(Error::Limit("max_archive_bytes", max_archive));
            }
            insertions.push((pos, n, pad));
        }
    }
    if insertions.is_empty() {
        return Ok(None);
    }
    insertions.sort_by_key(|i| i.0);
    let mut updated = Vec::new();
    let mut from = 0;
    for (pos, n, pad) in insertions {
        updated.extend_from_slice(&xml.as_bytes()[from..pos]);
        for _ in 0..n {
            updated.extend_from_slice(pad.as_bytes());
        }
        from = pos;
    }
    updated.extend_from_slice(&xml.as_bytes()[from..]);
    let mut output = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..package.len() {
        let file = package.by_index(i).map_err(invalid)?;
        if file.name().map_err(invalid)? == PART {
            output
                .start_file(PART, SimpleFileOptions::default())
                .map_err(invalid)?;
            output.write_all(&updated)?;
        } else {
            output.raw_copy_file(file).map_err(invalid)?;
        }
    }
    Ok(Some(output.finish().map_err(invalid)?.into_inner()))
}

// Plain rendering intentionally decorates list items and embeds image alt
// text. These decorations belong to the reading view, not typed cell values.
// Flatten lists at the IR level so a literal "-42" is never stripped.
pub(super) fn literal(ir: &mut DocumentIR) -> Option<String> {
    let elements = &mut ir.sections[0].elements;
    if !elements
        .iter()
        .any(|el| matches!(el, Element::List(_) | Element::Image(_)))
    {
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
    Some(ir.plain_text().trim().to_owned())
}
