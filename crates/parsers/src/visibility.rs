//! Calamine exposes cell values but not hidden row and column flags.
//! Resolve worksheet parts by relationship id, then stream the visibility attributes.
use doctwill_core::{Result, invalid};
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use std::{
    collections::{HashMap, HashSet},
    io::{BufReader, Cursor, Read},
};
use zip::ZipArchive;

#[derive(Default)]
pub(crate) struct Hidden {
    pub part: String,
    pub code_name: Option<String>,
    pub rich: Vec<(usize, u32, u32)>,
    rows: HashSet<u32>,
    columns: HashSet<u32>,
    dimension: Option<std::ops::Range<usize>>,
}
impl Hidden {
    pub fn row_hidden(&self, row: u32) -> bool {
        self.rows.contains(&row)
    }
    pub fn contains(&self, row: u32, col: u32) -> bool {
        self.rows.contains(&row) || self.columns.contains(&col)
    }
}

fn number(tag: &BytesStart<'_>, key: &str) -> Result<Option<u32>> {
    tag.try_get_attribute(key)
        .map_err(invalid)?
        .map(|a| a.value.parse().map_err(invalid))
        .transpose()
}

fn scan(input: impl Read) -> Result<Hidden> {
    let mut xml = Reader::from_reader(BufReader::new(input));
    let mut buf = Vec::new();
    let mut hidden = Hidden::default();
    let mut row = 0u32;
    loop {
        let start = xml.buffer_position() as usize;
        match xml.read_event_into(&mut buf).map_err(invalid)? {
            // A row-only or column-only dimension is not a usable bounding
            // rectangle. The optional hint can be dropped because the reader
            // streams the actual cell coordinates independently.
            Event::Empty(tag) if tag.local_name().as_ref() == "dimension" => {
                if let Some(attr) = tag.try_get_attribute("ref").map_err(invalid)?
                    && let Some((a, b)) = attr.value.split_once(':')
                    && !a.is_empty()
                    && !b.is_empty()
                    && (a.bytes().chain(b.bytes()).all(|v| v.is_ascii_digit())
                        || a.bytes().chain(b.bytes()).all(|v| v.is_ascii_alphabetic()))
                {
                    hidden.dimension = Some(start..xml.buffer_position() as usize);
                }
            }
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == "sheetPr" => {
                hidden.code_name = tag
                    .try_get_attribute("codeName")
                    .map_err(invalid)?
                    .map(|a| a.value.into_owned());
            }
            Event::Start(tag) | Event::Empty(tag)
                if matches!(tag.local_name().as_ref(), "row" | "col") =>
            {
                let is_row = tag.local_name().as_ref() == "row";
                if is_row {
                    row = number(&tag, "r")?.unwrap_or(row.saturating_add(1));
                }
                if tag
                    .try_get_attribute("hidden")
                    .map_err(invalid)?
                    .is_some_and(|a| matches!(a.value.as_ref(), "1" | "true"))
                {
                    if is_row {
                        if !(1..=1_048_576).contains(&row) {
                            return Err(invalid("invalid hidden row"));
                        }
                        hidden.rows.insert(row - 1);
                    } else if let (Some(min), Some(max)) =
                        (number(&tag, "min")?, number(&tag, "max")?)
                    {
                        if min < 1 || max > 16384 || max < min {
                            return Err(invalid("invalid column interval"));
                        }
                        hidden.columns.extend(min - 1..max);
                    }
                }
            }
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == "c" => {
                if let Some(id) = number(&tag, "vm")?
                    && let Some(reference) = tag.try_get_attribute("r").map_err(invalid)?
                {
                    let col = reference
                        .value
                        .bytes()
                        .take_while(u8::is_ascii_alphabetic)
                        .take(4)
                        .fold(0u32, |acc, b| {
                            acc * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1)
                        });
                    if col > 0 && row > 0 {
                        hidden.rich.push((id as usize, row - 1, col - 1));
                    }
                }
            }
            Event::Eof => break,
            _ => (),
        }
        buf.clear();
    }
    Ok(hidden)
}

pub(super) struct WorksheetIndex {
    pub sheets: HashMap<String, Hidden>,
    pub repaired: Option<Vec<u8>>,
}

pub(super) fn worksheets(bytes: &[u8]) -> Result<WorksheetIndex> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
    let mut workbook = String::new();
    let mut rels = String::new();
    archive
        .by_name("xl/workbook.xml")
        .map_err(invalid)?
        .read_to_string(&mut workbook)?;
    archive
        .by_name("xl/_rels/workbook.xml.rels")
        .map_err(invalid)?
        .read_to_string(&mut rels)?;
    let relations = roxmltree::Document::parse(&rels).map_err(invalid)?;
    let targets: HashMap<_, _> = relations
        .descendants()
        .filter_map(|rel| {
            if !rel.attribute("Type")?.ends_with("/worksheet") {
                return None;
            }
            Some((rel.attribute("Id")?, rel.attribute("Target")?))
        })
        .collect();
    let mut result = HashMap::new();
    let doc = roxmltree::Document::parse(&workbook).map_err(invalid)?;
    let mut state_edits = Vec::new();
    let mut dimensions = HashMap::new();
    for sheet in doc.descendants().filter(|n| n.tag_name().name() == "sheet") {
        if matches!(sheet.attribute("state"), Some("hidden" | "veryHidden")) {
            continue;
        }
        if let Some(state) = sheet.attribute_node("state")
            && state.value() == "show"
        {
            state_edits.push(state.range_value());
        }
        let name = sheet
            .attribute("name")
            .ok_or_else(|| invalid("sheet without name"))?;
        let id = sheet
            .attributes()
            .find(|a| a.name() == "id")
            .ok_or_else(|| invalid("sheet without relationship"))?
            .value();
        let Some(path) = targets.get(id) else {
            continue;
        };
        let part = match path.strip_prefix('/') {
            Some(full) => full.to_owned(),
            None => format!("xl/{}", path.trim_start_matches("./")),
        };
        let mut info = scan(archive.by_name(&part).map_err(invalid)?)?;
        if let Some(span) = info.dimension.take() {
            dimensions.insert(part.clone(), span);
        }
        info.part = part;
        result.insert(name.to_owned(), info);
    }
    let repaired = if state_edits.is_empty() && dimensions.is_empty() {
        None
    } else {
        let mut xml = String::new();
        let mut pos = 0;
        for span in state_edits {
            xml.push_str(&workbook[pos..span.start]);
            xml.push_str("visible");
            pos = span.end;
        }
        xml.push_str(&workbook[pos..]);
        Some(rewrite(archive, &xml, dimensions)?)
    };
    Ok(WorksheetIndex {
        sheets: result,
        repaired,
    })
}

/// Make a private value-reader view on a missing relationship. The original
/// workbook remains the source for names, sheet indices, signatures and hashes.
pub(super) fn without_unlinked_hidden(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
    let mut main = String::new();
    let mut rels = String::new();
    zip.by_name("xl/workbook.xml")
        .map_err(invalid)?
        .read_to_string(&mut main)?;
    zip.by_name("xl/_rels/workbook.xml.rels")
        .map_err(invalid)?
        .read_to_string(&mut rels)?;
    let registry = roxmltree::Document::parse(&rels).map_err(invalid)?;
    let known: HashSet<_> = registry
        .descendants()
        .filter_map(|n| n.attribute("Id"))
        .collect();
    let wb = roxmltree::Document::parse(&main).map_err(invalid)?;
    let mut cleaned = String::new();
    let mut pos = 0;
    for node in wb.descendants().filter(|n| {
        n.tag_name().name() == "sheet"
            && n.parent_element()
                .is_some_and(|p| p.tag_name().name() == "sheets")
    }) {
        let linked = node
            .attributes()
            .any(|a| a.name() == "id" && known.contains(a.value()));
        if linked {
            continue;
        }
        if !matches!(node.attribute("state"), Some("hidden" | "veryHidden")) {
            return Ok(None);
        }
        let span = node.range();
        cleaned.push_str(&main[pos..span.start]);
        pos = span.end;
    }
    if pos == 0 {
        return Ok(None);
    }
    cleaned.push_str(&main[pos..]);
    rewrite(zip, &cleaned, HashMap::new()).map(Some)
}

// Only the value reader consumes this in-memory repair. All source identities,
// links, hidden rows, workflow inventory and other parts use the original bytes.
fn rewrite(
    mut zip: ZipArchive<Cursor<&[u8]>>,
    cleaned: &str,
    dimensions: HashMap<String, std::ops::Range<usize>>,
) -> Result<Vec<u8>> {
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(invalid)?;
        let name = file.name().map_err(invalid)?;
        if name == "xl/workbook.xml" {
            writer
                .start_file("xl/workbook.xml", SimpleFileOptions::default())
                .map_err(invalid)?;
            writer.write_all(cleaned.as_bytes())?;
        } else if let Some(span) = dimensions.get(name.as_ref()) {
            writer
                .start_file(name.as_ref(), SimpleFileOptions::default())
                .map_err(invalid)?;
            let size = file.size();
            let mut raw = Vec::new();
            file.take(size.saturating_add(1)).read_to_end(&mut raw)?;
            if raw.len() as u64 != size
                || raw
                    .get(span.clone())
                    .is_none_or(|tag| !tag.starts_with(b"<") || !tag.ends_with(b"/>"))
            {
                return Err(invalid("invalid worksheet dimension offset"));
            }
            writer.write_all(&raw[..span.start])?;
            writer.write_all(&raw[span.end..])?;
        } else {
            writer.raw_copy_file(file).map_err(invalid)?;
        }
    }
    Ok(writer.finish().map_err(invalid)?.into_inner())
}
