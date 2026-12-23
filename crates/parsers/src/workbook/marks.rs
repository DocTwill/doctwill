//! Places of a sheet that the file itself calls a header: Excel tables, filters, frozen rows and
//! rows that repeat on every printed page. And the areas that it calls a table.
use super::{layout::Marks, model::Book, structured::Tables};
use crate::{sheet_media::links, spreadsheet::area, visibility::attribute};
use calamine::Dimensions;
use std::{
    collections::HashSet,
    io::{Cursor, Read, Seek},
};
use zip::ZipArchive;

/// How many lists and pivot tables of a sheet cut it.
const LISTS: usize = 256;
/// The bytes of a pivot table in which to look for its place, which stands first in it.
const START: u64 = 1 << 16;

pub(super) fn read(book: &Book, bytes: &[u8], tables: &mut Tables) -> Vec<Marks> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).ok();
    let mut seen = HashSet::new();
    // Nothing on a sheet itself says that it has pivot tables.
    let pivots = zip.as_ref().is_some_and(|zip| {
        let mut names = zip.file_names().flatten();
        names.any(|name| name.contains("pivotTable"))
    });
    let result = book
        .sheets
        .iter()
        .enumerate()
        .map(|(index, sheet)| {
            let mut marks = Marks::default();
            let Some(hidden) = book.hidden.get(&sheet.name) else {
                return marks;
            };
            marks.frozen = hidden.frozen;
            marks
                .tables
                .extend(attribute(&hidden.rest, "autoFilter", "ref").and_then(area));
            if let Some(zip) = &mut zip
                && hidden.rest.contains("tablePart")
                && let Ok(parts) = links(zip, &sheet.part, "table")
            {
                for part in parts.into_values().filter(|part| seen.insert(part.clone())) {
                    if let Ok(xml) = crate::tree::text(zip, &part)
                        && let Ok(tree) = crate::tree::parse(&xml)
                    {
                        let table = tree.root_element();
                        if table.tag_name().name() != "table" {
                            continue;
                        }
                        let place = table.attribute("ref").and_then(area);
                        if table.attribute("headerRowCount") != Some("0") {
                            marks.tables.extend(place);
                        }
                        marks.lists.extend(place);
                        tables.add(index, table);
                    }
                }
            }
            if pivots
                && let Some(zip) = &mut zip
                && let Ok(parts) = links(zip, &sheet.part, "pivotTable")
            {
                for part in parts.into_values().take(LISTS) {
                    if seen.insert(part.clone()) {
                        marks.lists.extend(place(zip, &part));
                    }
                }
            }
            marks.lists.truncate(LISTS);
            marks.lists.sort_by_key(|area| (area.start.1, area.start.0));
            // Where two of them begin in one region, the upper one names its columns.
            marks.tables.sort_by_key(|area| area.start);
            marks
        })
        .collect();
    tables.finish();
    result
}

/// Where a pivot table stands. Its fields for the whole report stand above that.
fn place<R: Read + Seek>(zip: &mut ZipArchive<R>, part: &str) -> Option<Dimensions> {
    let mut start = Vec::new();
    let part = zip.by_name(part).ok()?;
    part.take(START).read_to_end(&mut start).ok()?;
    attribute(&String::from_utf8_lossy(&start), "location", "ref").and_then(area)
}
