//! Where each top-level object stands: in model space, on a sheet, or in no
//! space that the file proves. Every object is read in each case; a sheet is
//! named only where the file proves it.
use super::{assembly_tests::read, compose_tests::parts_list, *};
use acadrust::{DxfReader, DxfWriter, Handle, entities::Text, types::DxfVersion};
use std::{collections::HashMap, path::Path};

fn text(value: &str, x: f64) -> EntityType {
    let mut t = Text::with_value(value, V::new(x, 0., 0.));
    t.height = 2.5;
    EntityType::Text(t)
}

/// Twenty room names in model space and one note on the sheet Layout1.
fn rooms() -> CadDocument {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    for i in 0..20 {
        doc.add_entity(text(&format!("ROOM{i:02}"), 10. * f64::from(i)))
            .unwrap();
    }
    doc.add_paper_space_entity(text("SHEETNOTE", 5.)).unwrap();
    doc
}

fn dxf(doc: &CadDocument) -> Vec<u8> {
    DxfWriter::new(doc).write_to_vec().unwrap()
}

/// The pairs of group code and value of a DXF.
fn pairs(dxf: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(dxf);
    let lines: Vec<&str> = text.lines().collect();
    lines
        .chunks(2)
        .filter(|p| p.len() == 2)
        .map(|p| (p[0].trim().to_owned(), p[1].trim().to_owned()))
        .collect()
}

fn write(pairs: &[(String, String)]) -> Vec<u8> {
    let mut out = String::new();
    for (code, value) in pairs {
        out.push_str(&format!("{code}\n{value}\n"));
    }
    out.into_bytes()
}

/// The DXF with the owner that each object of its ENTITIES section names
/// replaced by `owner` of the old one.
fn owners(dxf: &[u8], owner: impl Fn(&str) -> String) -> Vec<u8> {
    let mut out = pairs(dxf);
    let (mut section, mut naming, mut group, mut done) = (String::new(), false, false, true);
    for (code, value) in &mut out {
        match code.as_str() {
            "0" => {
                naming = value == "SECTION";
                done = false;
                group = false;
            }
            "2" if naming => {
                section = value.clone();
                naming = false;
            }
            "102" => group = value.starts_with('{'),
            "330" if section == "ENTITIES" && !group && !done => {
                *value = owner(value);
                done = true;
            }
            _ => (),
        }
    }
    write(&out)
}

/// The DXF without its table of block records, as short exports write it.
/// The records of model space and the sheet are numbered anew where the file
/// names them, as a program with its own numbering writes them, so that the
/// decoder cannot find them by the numbers it gives its own records.
fn without_records(dxf: &[u8]) -> Vec<u8> {
    let mut all = pairs(dxf);
    let start = (0..all.len() - 1)
        .find(|&k| all[k] == pair("0", "TABLE") && all[k + 1] == pair("2", "BLOCK_RECORD"))
        .unwrap();
    let end = (start..all.len())
        .find(|&k| all[k] == pair("0", "ENDTAB"))
        .unwrap();
    let mut renumbered = HashMap::new();
    for k in start..end {
        if all[k] != pair("0", "BLOCK_RECORD") {
            continue;
        }
        let entry = &all[k + 1..(k + 1..end).find(|&j| all[j].0 == "0").unwrap_or(end)];
        let value = |code: &str| entry.iter().find(|p| p.0 == code).map(|p| p.1.clone());
        if let (Some(id), Some(name)) = (value("5"), value("2"))
            && matches!(name.as_str(), "*Model_Space" | "*Paper_Space")
        {
            let new = format!("AAAA{}", renumbered.len());
            renumbered.insert(id, new);
        }
    }
    assert_eq!(renumbered.len(), 2, "{renumbered:?}");
    all.drain(start..=end);
    let handle_code = |c: &str| {
        c.parse::<u16>()
            .is_ok_and(|c| matches!(c, 5 | 105 | 320..=369 | 390..=399 | 1005))
    };
    for (code, value) in &mut all {
        if handle_code(code)
            && let Some(new) = renumbered.get(value.as_str())
        {
            *value = new.clone();
        }
    }
    write(&all)
}

fn pair(code: &str, value: &str) -> (String, String) {
    (code.to_owned(), value.to_owned())
}

/// The layout each text is read in, by its value.
fn placed(out: &Builder, doc: &CadDocument) -> BTreeMap<String, String> {
    let cad = out.doc.cad.as_ref().unwrap();
    let mut texts = BTreeMap::new();
    for o in cad["occurrences"].as_array().unwrap() {
        if o["kind"] != "TEXT" {
            continue;
        }
        let id = u64::from_str_radix(o["handle"].as_str().unwrap(), 16).unwrap();
        let Some(EntityType::Text(t)) = doc.get_entity(Handle::new(id)) else {
            panic!("{o}");
        };
        texts.insert(t.value.clone(), o["layout"].as_str().unwrap().to_owned());
    }
    texts
}

/// The document as the decoder reads the DXF.
fn decoded(data: &[u8]) -> CadDocument {
    DxfReader::from_reader(std::io::Cursor::new(data.to_vec()))
        .unwrap()
        .read_with_stats()
        .unwrap()
        .document
}

/// The document read as a DWG gives it, after the owner of every top-level
/// object is set to a handle that is no space.
fn unowned(doc: &mut CadDocument) -> Builder {
    let spaces: Vec<Handle> = doc
        .block_records
        .iter()
        .filter(|b| b.is_model_space() || b.is_paper_space())
        .flat_map(|b| b.entity_handles.clone())
        .collect();
    for h in spaces {
        if let Some(e) = doc.get_entity_mut(h) {
            e.common_mut().owner_handle = Handle::new(0xFFFF);
        }
    }
    let mut out = Builder::new(Path::new("owners"), Format::Dwg, &[], Default::default()).unwrap();
    let stats = acadrust::ReadStats {
        stream_completed: true,
        ..Default::default()
    };
    let read = Read {
        encoding: "dwg",
        version: "AC1032",
        bytes: &[],
        partial: false,
        positions: false,
    };
    read_document(&mut out, doc, &stats, read).unwrap();
    out
}

/// Every text is read, the rooms in model space, and the note where `note`
/// says.
fn check(out: &Builder, data: &[u8], note: &str) {
    let content = &out.doc.content;
    for i in 0..20 {
        assert!(content.contains(&format!("ROOM{i:02}")), "{content}");
    }
    assert!(content.contains("SHEETNOTE"), "{content}");
    let texts = placed(out, &decoded(data));
    assert_eq!(texts.len(), 21, "{texts:?}");
    for (value, layout) in &texts {
        let want = if value == "SHEETNOTE" { note } else { "Model" };
        assert_eq!(layout, want, "{value}: {texts:?}");
    }
}

fn warned(out: &Builder, part: &str) -> bool {
    out.doc.warnings.iter().any(|w| w.contains(part))
}

#[test]
fn a_well_formed_drawing_is_read_as_its_decoder_places_it() {
    let data = dxf(&rooms());
    let out = read(Format::Dxf, data.clone());
    check(&out, &data, "Layout1");
    assert!(out.doc.warnings.is_empty(), "{:?}", out.doc.warnings);
    assert!(out.doc.content.contains("## Sheet Layout1"));
    assert!(!out.doc.content.contains("sheet is not stated"));
    assert!(!out.doc.content.contains("Sheet not stated"));
}

#[test]
fn a_drawing_without_its_table_of_records_is_bound_by_the_blocks_of_its_spaces() {
    let data = without_records(&dxf(&rooms()));
    let out = read(Format::Dxf, data.clone());
    check(&out, &data, "Layout1");
    assert!(!warned(&out, "not stated"), "{:?}", out.doc.warnings);
    assert!(out.doc.content.contains("## Sheet Layout1"));
}

#[test]
fn owners_that_name_no_record_leave_the_paper_space_flag() {
    let data = owners(&dxf(&rooms()), |_| "FFFF".into());
    let out = read(Format::Dxf, data.clone());
    check(&out, &data, "Layout1");
    assert!(
        warned(&out, "is a handle that names no block record"),
        "{:?}",
        out.doc.warnings
    );
    assert!(!warned(&out, "not stated"), "{:?}", out.doc.warnings);
}

#[test]
fn an_owner_that_the_paper_space_flag_contradicts_states_no_sheet() {
    let data = dxf(&rooms());
    // Every object names model space as its owner; the note keeps its flag.
    let model = {
        let all = pairs(&data);
        let at = all
            .iter()
            .position(|p| p == &("1".to_owned(), "ROOM00".to_owned()))
            .unwrap();
        let start = (0..at).rev().find(|&k| all[k].0 == "0").unwrap();
        let owner = all[start..at].iter().find(|p| p.0 == "330").unwrap();
        owner.1.clone()
    };
    let data = owners(&data, |_| model.clone());
    let out = read(Format::Dxf, data.clone());
    check(&out, &data, binding::NOT_STATED);
    let content = &out.doc.content;
    let unstated = content
        .find("## Objects whose sheet is not stated")
        .unwrap();
    assert!(content[unstated..].contains("SHEETNOTE"), "{content}");
    assert!(
        warned(&out, "that the paper-space flag or the block contradicts"),
        "{:?}",
        out.doc.warnings
    );
}

#[test]
fn objects_whose_owners_fit_no_space_and_that_nothing_else_binds_are_read_without_a_sheet() {
    // As a DWG gives them: no statement of the file's own beside the owners.
    let mut doc = decoded(&dxf(&rooms()));
    let out = unowned(&mut doc);
    let content = &out.doc.content;
    for i in 0..20 {
        assert!(content.contains(&format!("ROOM{i:02}")), "{content}");
    }
    assert!(content.contains("SHEETNOTE"), "{content}");
    let texts = placed(&out, &doc);
    assert_eq!(texts.len(), 21, "{texts:?}");
    assert!(
        texts.values().all(|l| l == binding::NOT_STATED),
        "{texts:?}"
    );
    // No sheet and no model space is named for them.
    assert!(!content.contains("## Sheet Layout1"), "{content}");
    assert!(!content.contains("## Model space"), "{content}");
    assert!(
        content.contains("## Objects whose sheet is not stated"),
        "{content}"
    );
    assert!(warned(&out, "is another record"), "{:?}", out.doc.warnings);
    // The evidence says the same: no layout and no definition.
    let cad = out.doc.cad.as_ref().unwrap();
    let unstated = cad["layouts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == binding::NOT_STATED)
        .unwrap();
    assert!(unstated["model_space"].is_null(), "{unstated}");
}

#[test]
fn objects_whose_sheet_is_not_stated_are_not_joined_by_position() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    for entity in parts_list() {
        doc.add_entity(entity).unwrap();
    }
    let data = dxf(&doc);
    // With its owners the list is a table drawn with lines.
    let stated = read(Format::Dxf, data.clone());
    assert_eq!(stated.doc.tables.len(), 1, "{}", stated.doc.content);
    // Without them its lines and texts may stand in different spaces: every
    // text is read, and none is put in a table.
    let out = unowned(&mut decoded(&data));
    let content = &out.doc.content;
    assert!(out.doc.tables.is_empty(), "{content}");
    assert!(!content.contains("Table drawn with lines"), "{content}");
    for cell in ["ITEM", "FLANGE", "GASKET", "QTY", "PUMP DETAIL"] {
        assert!(content.contains(cell), "{cell}: {content}");
    }
    assert!(
        content.contains("## Objects whose sheet is not stated"),
        "{content}"
    );
}

#[test]
fn an_owner_that_names_a_sheet_needs_no_flag() {
    // A writer may leave out the optional paper-space flag where the owner
    // names the sheet: nothing then contradicts the owner.
    let all = pairs(&dxf(&rooms()));
    let at = all
        .iter()
        .position(|p| p == &pair("1", "SHEETNOTE"))
        .unwrap();
    let start = (0..at).rev().find(|&k| all[k].0 == "0").unwrap();
    let flag = (start..at).find(|&k| all[k] == pair("67", "1")).unwrap();
    let mut cut = all.clone();
    cut.remove(flag);
    let data = write(&cut);
    let out = read(Format::Dxf, data.clone());
    check(&out, &data, "Layout1");
    assert!(!warned(&out, "not stated"), "{:?}", out.doc.warnings);
}

#[test]
fn an_owner_that_is_another_kind_of_object_leaves_the_paper_space_flag() {
    let data = dxf(&rooms());
    let layer = {
        let all = pairs(&data);
        let at = all.iter().position(|p| p == &pair("0", "LAYER")).unwrap();
        all[at..].iter().find(|p| p.0 == "5").unwrap().1.clone()
    };
    let data = owners(&data, |_| layer.clone());
    let out = read(Format::Dxf, data.clone());
    check(&out, &data, "Layout1");
    assert!(!warned(&out, "not stated"), "{:?}", out.doc.warnings);
    assert!(
        warned(&out, "is a handle that names no block record"),
        "{:?}",
        out.doc.warnings
    );
}
