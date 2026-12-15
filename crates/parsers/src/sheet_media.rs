//! Resolve worksheet images through package relationships. Only referenced
//! images on visible sheets are eligible for OCR.
use super::{services::Session, visibility::Hidden};
use doctwill_core::{Builder, Error, Result, Source, invalid};
use roxmltree::Node;
use std::{
    collections::HashMap,
    io::{Read, Seek},
};
use zip::ZipArchive;

fn relative(owner: &str, target: &str) -> Option<String> {
    let mut path = Vec::new();
    if !target.starts_with('/') {
        path.extend(owner.split('/'));
        path.pop();
    }
    for bit in target.split('/') {
        match bit {
            "" | "." => (),
            ".." => {
                path.pop()?;
            }
            _ => path.push(bit),
        }
    }
    Some(path.join("/"))
}

fn text<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Result<String> {
    let mut data = String::new();
    zip.by_name(name)
        .map_err(invalid)?
        .read_to_string(&mut data)?;
    Ok(data)
}

pub(super) fn links<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    part: &str,
    kind: &str,
) -> Result<HashMap<String, String>> {
    let (parent, name) = part
        .rsplit_once('/')
        .ok_or_else(|| invalid("invalid spreadsheet part"))?;
    let rels = format!("{parent}/_rels/{name}.rels");
    if zip.index_for_name(&rels).is_none() {
        return Ok(HashMap::new());
    }
    let xml = text(zip, &rels)?;
    let doc = roxmltree::Document::parse(&xml).map_err(invalid)?;
    Ok(doc
        .descendants()
        .filter_map(|n| {
            if n.attribute("TargetMode") == Some("External")
                || n.attribute("Type")?.rsplit('/').next()? != kind
            {
                return None;
            }
            Some((
                n.attribute("Id")?.to_owned(),
                relative(part, n.attribute("Target")?)?,
            ))
        })
        .collect())
}

fn attribute<'a>(node: Node<'a, '_>, key: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == key)
        .map(|a| a.value())
}

fn index(node: Node<'_, '_>, key: &str) -> Option<usize> {
    node.attribute(key)?.parse().ok()
}

fn in_cell<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<HashMap<usize, String>> {
    let parts: HashMap<_, _> = zip
        .file_names()
        .filter_map(|n| {
            let name = n.ok()?;
            Some((name.to_ascii_lowercase(), name.into_owned()))
        })
        .collect();
    let (Some(meta), Some(values), Some(structures), Some(rels)) = (
        parts.get("xl/metadata.xml"),
        parts.get("xl/richdata/rdrichvalue.xml"),
        parts.get("xl/richdata/rdrichvaluestructure.xml"),
        parts.get("xl/richdata/richvaluerel.xml"),
    ) else {
        return Ok(HashMap::new());
    };
    let files = links(zip, rels, "image")?;
    let rel_xml = text(zip, rels)?;
    let rel_doc = roxmltree::Document::parse(&rel_xml).map_err(invalid)?;
    let images: Vec<_> = rel_doc
        .descendants()
        .filter(|n| n.tag_name().name() == "rel")
        .map(|n| attribute(n, "id").and_then(|id| files.get(id)))
        .collect();
    let key_xml = text(zip, structures)?;
    let key_doc = roxmltree::Document::parse(&key_xml).map_err(invalid)?;
    let offsets: Vec<_> = key_doc
        .descendants()
        .filter(|n| n.tag_name().name() == "s")
        .map(|s| {
            s.children()
                .filter(|n| n.tag_name().name() == "k")
                .position(|n| n.attribute("n") == Some("_rvRel:LocalImageIdentifier"))
        })
        .collect();
    let value_xml = text(zip, values)?;
    let value_doc = roxmltree::Document::parse(&value_xml).map_err(invalid)?;
    let entries: Vec<_> = value_doc
        .descendants()
        .filter(|n| n.tag_name().name() == "rv")
        .map(|entry| {
            let pos = (*offsets.get(index(entry, "s")?)?)?;
            let id: usize = entry
                .children()
                .filter(|n| n.tag_name().name() == "v")
                .nth(pos)?
                .text()?
                .parse()
                .ok()?;
            *images.get(id)?
        })
        .collect();
    let xml = text(zip, meta)?;
    let doc = roxmltree::Document::parse(&xml).map_err(invalid)?;
    let kinds: Vec<_> = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "metadataType")
        .collect();
    let future: Vec<_> = doc
        .descendants()
        .filter(|n| {
            n.tag_name().name() == "rvb"
                && n.ancestors()
                    .any(|a| a.attribute("name") == Some("XLRICHVALUE"))
        })
        .collect();
    Ok(doc
        .descendants()
        .filter(|n| {
            n.tag_name().name() == "bk"
                && n.parent_element()
                    .is_some_and(|p| p.tag_name().name() == "valueMetadata")
        })
        .enumerate()
        .filter_map(|(i, block)| {
            let rc = block.children().find(|c| c.tag_name().name() == "rc")?;
            if kinds
                .get(index(rc, "t")?.checked_sub(1)?)?
                .attribute("name")?
                != "XLRICHVALUE"
            {
                return None;
            }
            let future = future.get(index(rc, "v")?)?;
            Some((i + 1, entries.get(index(*future, "i")?)?.cloned()?))
        })
        .collect())
}

fn coordinate(node: Node<'_, '_>, part: &str) -> Option<u32> {
    node.children()
        .find(|n| n.tag_name().name() == part)?
        .text()?
        .parse()
        .ok()
}

pub fn extract<R: Read + Seek>(
    out: &mut Builder,
    session: &mut Session,
    zip: &mut ZipArchive<R>,
    names: &[String],
    sheets: &HashMap<String, Hidden>,
) -> Result<()> {
    let inline = in_cell(zip)?;
    for (index, name) in names.iter().enumerate() {
        if session.options.location_markers {
            out.mark("sheet", index + 1);
        }
        let sheet = &sheets[name];
        let mut images = Vec::new();
        for &(id, row, col) in &sheet.rich {
            if let Some(part) = inline.get(&id) {
                images.push((part.clone(), row, col));
            }
        }
        let mut parts: Vec<_> = links(zip, &sheet.part, "drawing")?.into_values().collect();
        parts.sort();
        for drawing in parts {
            let targets = links(zip, &drawing, "image")?;
            if targets.is_empty() {
                continue;
            }
            let xml = text(zip, &drawing)?;
            let doc = roxmltree::Document::parse(&xml).map_err(invalid)?;
            for anchor in doc.root_element().children().filter(|a| a.is_element()) {
                let from = anchor.children().find(|n| n.tag_name().name() == "from");
                let row = from.and_then(|n| coordinate(n, "row")).unwrap_or(0);
                let col = from.and_then(|n| coordinate(n, "col")).unwrap_or(0);
                for node in anchor
                    .descendants()
                    .filter(|n| n.tag_name().name() == "blip")
                {
                    if let Some(part) = attribute(node, "embed").and_then(|id| targets.get(id)) {
                        images.push((part.clone(), row, col));
                    }
                }
            }
        }
        for (part, row, col) in images {
            if sheet.contains(row, col) || row >= 1048576 || col >= 16384 {
                continue;
            }
            let mut data = Vec::new();
            let max = out.limits.max_media_bytes;
            zip.by_name(&part)
                .map_err(invalid)?
                .take((max as u64).saturating_add(1))
                .read_to_end(&mut data)?;
            if data.len() > max {
                return Err(Error::Limit("max_media_bytes", max));
            }
            let source = Source::Cell {
                sheet: name.clone(),
                row: row as usize + 1,
                column: col as usize + 1,
            };
            super::media::embedded(out, session, source, &data)?;
        }
    }
    Ok(())
}
