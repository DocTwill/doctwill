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
    pub rich: Vec<(usize, u32, u32)>,
    rows: HashSet<u32>,
    columns: HashSet<u32>,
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
        match xml.read_event_into(&mut buf).map_err(invalid)? {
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

pub(crate) fn worksheets(bytes: &[u8]) -> Result<HashMap<String, Hidden>> {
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
    for sheet in doc.descendants().filter(|n| n.tag_name().name() == "sheet") {
        if matches!(sheet.attribute("state"), Some("hidden" | "veryHidden")) {
            continue;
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
        info.part = part;
        result.insert(name.to_owned(), info);
    }
    Ok(result)
}
