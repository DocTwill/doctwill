//! Places of a sheet that the file itself calls a header: Excel tables, filters, frozen rows and
//! rows that repeat on every printed page.
use super::{layout::Marks, model::Book, structured::Tables};
use crate::{sheet_media::links, spreadsheet::area, visibility::attribute};
use std::{collections::HashSet, io::Cursor};
use zip::ZipArchive;

pub(super) fn read(book: &Book, bytes: &[u8], tables: &mut Tables) -> Vec<Marks> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).ok();
    let mut seen = HashSet::new();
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
                        if table.attribute("headerRowCount") != Some("0") {
                            marks.tables.extend(table.attribute("ref").and_then(area));
                        }
                        tables.add(index, table);
                    }
                }
            }
            // Where two of them begin in one region, the upper one names its columns.
            marks.tables.sort_by_key(|area| area.start);
            marks
        })
        .collect();
    tables.finish();
    result
}
