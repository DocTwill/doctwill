//! Resolve worksheet images through package relationships. Only referenced
//! images on visible sheets are eligible for OCR.
use super::{
    media::Known,
    services::Session,
    sheet_shapes::Shape,
    visibility::{Hidden, hider, left_out},
};
use crate::tree::Node;
use doctwill_core::{Builder, Error, Result, Source, invalid};
use std::{
    collections::{BTreeMap, HashMap},
    io::{Read, Seek},
};
use zip::ZipArchive;

pub(super) fn relative(owner: &str, target: &str) -> Option<String> {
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

/// Where a part stands in the package, if it is there. To miss a name the archive decodes every name
/// that it stores, once for each sheet without a part of its own. A stored name that is not ASCII never
/// decodes to one that is, so the bytes decide here.
pub(super) fn find<R: Read + Seek>(zip: &ZipArchive<R>, name: &str) -> Option<usize> {
    if name.is_ascii() {
        zip.index_for_name_raw(name.as_bytes())
    } else {
        zip.index_for_name(name)
    }
}

/// A part of the package that another one refers to.
pub(super) struct Link {
    pub id: String,
    pub kind: String,
    pub part: String,
}

/// The parts that a part refers to, in the order of the file.
pub(super) fn relations<R: Read + Seek>(zip: &mut ZipArchive<R>, part: &str) -> Result<Vec<Link>> {
    let (parent, name) = part
        .rsplit_once('/')
        .ok_or_else(|| invalid("invalid spreadsheet part"))?;
    let rels = format!("{parent}/_rels/{name}.rels");
    if find(zip, &rels).is_none() {
        return Ok(Vec::new());
    }
    let xml = crate::tree::text(zip, &rels)?;
    let doc = crate::tree::parse(&xml)?;
    Ok(doc
        .descendants()
        .filter_map(|n| {
            if n.attribute("TargetMode") == Some("External") {
                return None;
            }
            Some(Link {
                id: n.attribute("Id")?.to_owned(),
                kind: n.attribute("Type")?.rsplit('/').next()?.to_owned(),
                part: relative(part, n.attribute("Target")?)?,
            })
        })
        .collect())
}

/// The parts of one kind that a part refers to, by the ids of the relationships. They come in the
/// same order each time, so that nothing that is made from them depends on chance.
pub(super) fn links<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    part: &str,
    kind: &str,
) -> Result<BTreeMap<String, String>> {
    let links = relations(zip, part)?.into_iter();
    let links = links.filter(|link| link.kind == kind);
    Ok(links.map(|link| (link.id, link.part)).collect())
}

pub(super) fn attribute<'a>(node: Node<'a, '_>, key: &str) -> Option<&'a str> {
    if matches!(key, "id" | "embed" | "link") {
        return crate::office::names::relationship(node, key);
    }
    node.attributes()
        .find(|a| a.name() == key)
        .map(|a| a.value())
}

fn index(node: Node<'_, '_>, key: &str) -> Option<usize> {
    node.attribute(key)?.parse().ok()
}

pub(super) fn in_cell<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<HashMap<usize, String>> {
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
    let rel_xml = crate::tree::text(zip, rels)?;
    let rel_doc = crate::tree::parse(&rel_xml)?;
    let images: Vec<_> = rel_doc
        .descendants()
        .filter(|n| n.tag_name().name() == "rel")
        .map(|n| attribute(n, "id").and_then(|id| files.get(id)))
        .collect();
    let key_xml = crate::tree::text(zip, structures)?;
    let key_doc = crate::tree::parse(&key_xml)?;
    let offsets: Vec<_> = key_doc
        .descendants()
        .filter(|n| n.tag_name().name() == "s")
        .map(|s| {
            s.children()
                .filter(|n| n.tag_name().name() == "k")
                .position(|n| n.attribute("n") == Some("_rvRel:LocalImageIdentifier"))
        })
        .collect();
    let value_xml = crate::tree::text(zip, values)?;
    let value_doc = crate::tree::parse(&value_xml)?;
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
    let xml = crate::tree::text(zip, meta)?;
    let doc = crate::tree::parse(&xml)?;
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

pub(super) fn coordinate(node: Node<'_, '_>, part: &str) -> Option<u32> {
    node.children()
        .find(|n| n.tag_name().name() == part)?
        .text()?
        .parse()
        .ok()
}

/// The row and the column of the cell under a corner of an anchor.
pub(super) fn corner(anchor: Node<'_, '_>, name: &str) -> Option<(u32, u32)> {
    let corner = anchor.children().find(|n| n.tag_name().name() == name)?;
    let (row, column) = (coordinate(corner, "row")?, coordinate(corner, "col")?);
    (row < 1_048_576 && column < 16_384).then_some((row, column))
}

/// The rows and the columns between two corners, each given as row and column. A lower corner that is
/// at the start of a row or a column takes nothing of it.
pub(super) fn taken(first: [u32; 2], mut last: [u32; 2], start: [bool; 2]) -> ([u32; 2], [u32; 2]) {
    for (line, (first, start)) in last.iter_mut().zip(first.iter().zip(start)) {
        if start && *line > *first {
            *line -= 1;
        }
    }
    ([first[0], last[0]], [first[1], last[1]])
}

/// The rows and columns under a drawing that moves and sizes with its cells
/// (`twoCellAnchor`, `editAs` absent or `twoCell`): hiding all of its rows
/// or all of its columns hides it. A drawing that keeps its size or its place
/// (`oneCell`, `absolute`, `oneCellAnchor`, `absoluteAnchor`) shows.
pub(super) fn moves_with_cells(anchor: Node<'_, '_>) -> Option<([u32; 2], [u32; 2])> {
    if anchor.tag_name().name() != "twoCellAnchor"
        || !matches!(anchor.attribute("editAs"), None | Some("twoCell"))
    {
        return None;
    }
    let corner = |tag| anchor.children().find(|n| n.tag_name().name() == tag);
    let (from, to) = (corner("from")?, corner("to")?);
    let first = [coordinate(from, "row")?, coordinate(from, "col")?];
    let last = [coordinate(to, "row")?, coordinate(to, "col")?];
    let start = ["rowOff", "colOff"].map(|offset| {
        let offset = to.children().find(|n| n.tag_name().name() == offset);
        offset
            .and_then(|n| n.text())
            .is_some_and(|t| t.trim() == "0")
    });
    Some(taken(first, last, start))
}

/// Pictures add to the cells. A damaged part costs the pictures that it
/// names, with a warning, and never the workbook. A limit of the caller
/// still ends the reading.
fn usable<T: Default>(
    out: &mut Builder,
    session: &mut Session,
    part: &str,
    result: Result<T>,
) -> Result<T> {
    match result {
        Err(error) if crate::tree::exceeded(&error) || !matches!(error, Error::Limit(..)) => {
            session.incomplete = true;
            out.warn(format!("{part} skipped: {error}"));
            Ok(T::default())
        }
        result => result,
    }
}

/// Reads the pictures of the sheets, or gives them to the caller. With `shapes`, those of each sheet in the
/// order of `names`, their signs stand among them, each with the words that describe its picture.
pub fn extract<R: Read + Seek>(
    out: &mut Builder,
    session: &mut Session,
    zip: &mut ZipArchive<R>,
    names: &[String],
    sheets: &HashMap<String, Hidden>,
    mut shapes: Option<&mut [Vec<Shape>]>,
) -> Result<()> {
    let inline = usable(out, session, "Pictures in cells", in_cell(zip))?;
    // Many anchors can name one part. It is unpacked and decoded once.
    let mut known: HashMap<String, Known> = HashMap::new();
    for (index, name) in names.iter().enumerate() {
        if session.options.location_markers && shapes.is_none() {
            out.mark("sheet", index + 1);
        }
        let mut shapes = shapes.as_mut().and_then(|shapes| shapes.get_mut(index));
        let sheet = &sheets[name];
        let mut images = Vec::new();
        // A picture in a cell is part of it: the count of hidden rows or
        // columns stands for it. A drawing is not, and counts as a picture.
        let mut concealed = 0;
        for &(id, row, col) in &sheet.rich {
            if let Some(part) = inline.get(&id)
                && !sheet.contains(row, col)
            {
                images.push((part.clone(), row, col));
            }
        }
        let found = links(zip, &sheet.part, "drawing");
        let drawings = usable(out, session, &format!("Pictures on sheet {name}"), found)?;
        let mut parts: Vec<_> = drawings.into_values().collect();
        parts.sort();
        let mut folds = None;
        for drawing in parts {
            let found = links(zip, &drawing, "image");
            let targets = usable(out, session, &drawing, found)?;
            if targets.is_empty() {
                continue;
            }
            let found = crate::tree::text(zip, &drawing).map(Some);
            let Some(xml) = usable(out, session, &drawing, found)? else {
                continue;
            };
            let found = crate::tree::parse(&xml).map(Some);
            let Some(doc) = usable(out, session, &drawing, found)? else {
                continue;
            };
            let folds = folds.get_or_insert_with(|| sheet.folds_of_pictures());
            for top in doc.root_element().children().filter(|a| a.is_element()) {
                // An anchor can stand among alternatives.
                let is_anchor = |n: &Node<'_, '_>| n.tag_name().name().ends_with("Anchor");
                let anchor = top.descendants().find(is_anchor).unwrap_or(top);
                let from = anchor.children().find(|n| n.tag_name().name() == "from");
                let row = from.and_then(|n| coordinate(n, "row")).unwrap_or(0);
                let col = from.and_then(|n| coordinate(n, "col")).unwrap_or(0);
                let folded = folds.hide(moves_with_cells(anchor));
                let mut last = None;
                for node in top.descendants().filter(|n| n.tag_name().name() == "blip") {
                    let Some(part) = attribute(node, "embed").and_then(|id| targets.get(id)) else {
                        continue;
                    };
                    match hider(node, anchor, folded) {
                        // What one group holds stands together in the file.
                        Some(hider) if last == Some(hider.id()) => (),
                        Some(hider) => {
                            last = Some(hider.id());
                            concealed += 1;
                        }
                        None => images.push((part.clone(), row, col)),
                    }
                }
            }
        }
        left_out(out, "pictures", concealed);
        for (part, row, col) in images {
            if row >= 1048576 || col >= 16384 {
                continue;
            }
            let source = Source::Cell {
                sheet: name.clone(),
                row: row as usize + 1,
                column: col as usize + 1,
            };
            let at = Some((row, col));
            let described = shapes.as_ref().and_then(|shapes| {
                (shapes.iter())
                    .position(|shape| shape.is_picture() && !shape.sign && shape.at == at)
            });
            if let Some(shapes) = &shapes {
                let words = described.map(|place| shapes[place].lines.join(" "));
                session.handed.words = words;
                session.handed.aside = Some(Vec::new());
            }
            let sign = |session: &mut Session, shapes: &mut Option<&mut Vec<Shape>>| {
                session.handed.words = None;
                let signs = session.handed.aside.take().unwrap_or_default();
                let Some(shapes) = shapes.as_mut().filter(|_| !signs.is_empty()) else {
                    return;
                };
                let place = described.unwrap_or_else(|| shapes.partition_point(|s| s.at <= at));
                shapes.splice(
                    place..place + usize::from(described.is_some()),
                    signs.into_iter().map(|line| Shape {
                        at,
                        lines: vec![line],
                        sign: true,
                        ..Shape::picture()
                    }),
                );
            };
            if let Some(part) = known.get(&part) {
                part.again(out, session, &source)?;
                sign(session, &mut shapes);
                continue;
            }
            if session.full() {
                sign(session, &mut shapes);
                continue;
            }
            let read = Known::first(out, session, |out, session| {
                let mut data = Vec::new();
                let max = out.limits.max_media_bytes;
                let taken = zip.by_name(&part).map_err(invalid).and_then(|file| {
                    let mut file = file.take((max as u64).saturating_add(1));
                    Ok(file.read_to_end(&mut data)?)
                });
                match taken {
                    // A missing or damaged picture must not cost the cells.
                    Err(error) => session.skipped_image(out, &source, error),
                    Ok(_) if data.len() > max => {
                        let error = Error::Limit("max_media_bytes", max);
                        super::media::refused(out, session, &source, error)?;
                    }
                    Ok(_) => super::media::embedded(out, session, source, &data)?,
                }
                Ok(())
            })?;
            sign(session, &mut shapes);
            known.insert(part, read);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn parts_are_found_by_their_stored_or_decoded_name() {
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["xl/cafe.xml", "xl/b\u{fc}ro.xml", "xl/plain.xml"] {
            out.start_file(name, SimpleFileOptions::default()).unwrap();
            out.write_all(b"x").unwrap();
        }
        // A name from a program that writes code page 437, in which 0x82 is an e with an acute accent.
        let mut bytes = out.finish().unwrap().into_inner();
        for at in 0..bytes.len() {
            if bytes[at..].starts_with(b"xl/cafe.xml") {
                bytes[at + 6] = 0x82;
            }
        }
        let zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        for (name, there) in [
            ("xl/caf\u{e9}.xml", true),
            ("xl/b\u{fc}ro.xml", true),
            ("xl/plain.xml", true),
            ("xl/cafe.xml", false),
            ("xl/caf\u{e8}.xml", false),
            ("xl/_rels/plain.xml.rels", false),
        ] {
            assert_eq!(find(&zip, name), zip.index_for_name(name), "{name}");
            assert_eq!(find(&zip, name).is_some(), there, "{name}");
        }
    }
}
