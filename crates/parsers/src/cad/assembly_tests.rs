use super::*;
use acadrust::{
    DwgWriter, DxfWriter, Handle,
    entities::{AttributeDefinition, AttributeEntity},
    types::DxfVersion,
};
use std::path::Path;

pub(super) fn add_block(doc: &mut CadDocument, name: &str, units: i16) -> Handle {
    let mut record = BlockRecord::new(name);
    record.handle = doc.allocate_handle();
    record.block_entity_handle = doc.allocate_handle();
    record.block_end_handle = doc.allocate_handle();
    record.units = units;
    let id = record.handle;
    doc.block_records.add(record).unwrap();
    id
}

/// The texts a reader sees on the sheets, in reading order.
pub(super) fn reading(out: &Builder) -> Vec<String> {
    let blocks = out.doc.blocks.iter();
    let texts = blocks.filter(|b| b.kind == Kind::Text && matches!(b.source, Source::Cad { .. }));
    texts
        .filter_map(|b| out.doc.block_text(b).map(str::to_owned))
        .collect()
}

/// The record of each placed object, from the first line of its block.
pub(super) fn records(out: &Builder) -> Vec<Value> {
    let blocks = out.doc.blocks.iter();
    let placed =
        blocks.filter(|b| b.kind == Kind::Record && matches!(b.source, Source::Cad { .. }));
    placed
        .filter_map(|b| serde_json::from_str(out.doc.block_text(b)?.lines().next()?).ok())
        .collect()
}

pub(super) fn read(format: Format, data: Vec<u8>) -> Builder {
    let mut out = Builder::new(Path::new("assembly"), format, &data, Default::default()).unwrap();
    parse(&mut out, data, None).unwrap();
    out
}

#[test]
fn assembly_preserves_nested_instances_attributes_and_source_coordinates() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    doc.header.insertion_units = 4;
    let rack = add_block(&mut doc, "Rack", 4);
    let sensor = add_block(&mut doc, "Sensor", 6);
    add_block(&mut doc, "Spare", 6);
    let mut part = AttributeDefinition::constant("PART", "00B");
    part.common.owner_handle = sensor;
    part.set_position(V::new(2., 4., 1.));
    let part_handle = doc
        .add_entity(EntityType::AttributeDefinition(part))
        .unwrap();
    let mut missing =
        AttributeDefinition::new("ZONE".into(), String::new(), "not installed".into());
    missing.common.owner_handle = sensor;
    doc.add_entity(EntityType::AttributeDefinition(missing))
        .unwrap();
    let mut child = Insert::new("Sensor", V::new(10., 20., 30.));
    child.common.owner_handle = rack;
    child.common.handle = doc.allocate_handle();
    let mut code = AttributeEntity::simple("SERIAL", "0013");
    code.set_position(V::new(13., 21., 36.));
    code.common.handle = doc.allocate_handle();
    let code_handle = code.common.handle;
    child.attributes.push(code);
    let mut hidden = AttributeEntity::simple("INTERNAL", "079");
    hidden.flags.invisible = true;
    hidden.common.handle = doc.allocate_handle();
    child.attributes.push(hidden);
    let child_handle = doc.add_entity(EntityType::Insert(child)).unwrap();
    let mut root = Insert::new("Rack", V::new(90., 10., 0.));
    root.row_count = 2;
    root.column_count = 3;
    root.row_spacing = 100.;
    root.column_spacing = 80.;
    let root_handle = doc.add_entity(EntityType::Insert(root)).unwrap();
    doc.add_paper_space_entity(EntityType::Insert(Insert::new("Sensor", V::ZERO)))
        .unwrap();

    for (format, data) in [
        (Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap()),
        (
            Format::Dxf,
            DxfWriter::new_binary(&doc).write_to_vec().unwrap(),
        ),
        (Format::Dwg, DwgWriter::write_to_vec(&doc).unwrap()),
    ] {
        let out = read(format, data);
        // A hidden attribute is not written, and the default of a definition
        // that was never filled in is named as a default, never as shown text.
        assert!(!out.doc.content.contains("INTERNAL"));
        assert!(!reading(&out).join("\n").contains("not installed"));
        assert!(!out.doc.content.contains(r#""text":"not installed""#));
        assert!(out.doc.content.contains(r#""default":"not installed""#));
        let cad = out.doc.cad.unwrap();
        let assembly = &cad["assembly"];
        assert_eq!(assembly["units"], json!({"code":4,"label":"mm"}));
        assert_eq!(assembly["instance_count"], 13);
        let model = &assembly["layouts"][0];
        assert_eq!(model["instance_count"], 12);
        assert_eq!(model["roots"].as_array().unwrap().len(), 6);
        let groups = &model["blocks"];
        assert_eq!(groups[0]["block"], "Rack");
        assert_eq!(groups[0]["root_count"], 6);
        assert_eq!(groups[0]["instances"], model["roots"]);
        assert_eq!(groups[1]["block"], "Sensor");
        assert_eq!(groups[1]["nested_count"], 6);
        let paper = &assembly["layouts"][1];
        assert_eq!(paper["instance_count"], 1);
        assert_eq!(paper["blocks"][0]["root_count"], 1);
        let instances = assembly["instances"].as_array().unwrap();
        for (cell, [outer, inner]) in instances.as_chunks::<2>().0.iter().enumerate() {
            assert_eq!(outer["array"]["row"], cell / 3 + 1);
            assert_eq!(outer["array"]["column"], cell % 3 + 1);
            assert_eq!(outer["handle"], handle(root_handle));
            assert_eq!(outer["children"], json!([inner["id"]]));
            assert_eq!(inner["parent"], outer["id"]);
            assert_eq!(inner["handle"], handle(child_handle));
            assert_eq!(inner["block_units"], json!({"code":6,"label":"m"}));
            let source = &cad["occurrences"][inner["id"].as_u64().unwrap() as usize - 1];
            assert_eq!(source["attributes"].as_array().unwrap().len(), 1);
            let attrs = inner["attributes"].as_array().unwrap();
            assert_eq!(attrs.len(), 3);
            assert_eq!(attrs[0]["handle"], handle(code_handle));
            assert_eq!(attrs[0]["entity"], "ATTRIB");
            assert_eq!(attrs[0]["value"], "0013");
            assert_eq!(attrs[0]["space"], "owner_ocs");
            assert_eq!(attrs[0]["position"], json!([13., 21., 36.]));
            assert_eq!(attrs[1]["visible"], false);
            assert_eq!(attrs[1]["value"], "079");
            assert_eq!(attrs[2]["handle"], handle(part_handle));
            assert_eq!(attrs[2]["entity"], "ATTDEF");
            assert_eq!(attrs[2]["space"], "definition_ocs");
            assert_eq!(attrs[2]["position"], json!([2., 4., 1.]));
        }
        let paper_insert = instances.last().unwrap();
        assert_eq!(paper_insert["attributes"].as_array().unwrap().len(), 1);
        assert_eq!(paper_insert["attributes"][0]["tag"], "PART");
    }
}

#[test]
fn hidden_attributes_are_bounded_even_when_markdown_is_empty_for_them() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    doc.header.insertion_units = 21;
    add_block(&mut doc, "Fixture", 4);
    let mut insert = Insert::new("Fixture", V::ZERO);
    for value in ["A", "B"] {
        let mut hidden = AttributeEntity::simple("INTERNAL", value);
        hidden.flags.invisible = true;
        hidden.common.handle = doc.allocate_handle();
        insert.attributes.push(hidden);
    }
    doc.add_entity(EntityType::Insert(insert)).unwrap();
    let data = DxfWriter::new(&doc).write_to_vec().unwrap();
    let limits = doctwill_core::Limits {
        max_blocks: 1,
        ..Default::default()
    };
    let mut out = Builder::new(Path::new("fixture.dxf"), Format::Dxf, &data, limits).unwrap();
    parse(&mut out, data, None).unwrap();
    let cad = out.doc.cad.unwrap();
    // The text stops at the block limit and says so; doc.cad keeps the rest.
    assert_eq!(out.doc.blocks.len(), 1);
    assert_eq!(out.doc.content, "# DXF drawing with blocks Fixture");
    assert!(
        out.doc
            .warnings
            .iter()
            .any(|w| w.contains("stops at max_blocks (1)"))
    );
    assert_eq!(
        cad["assembly"]["units"],
        json!({"code":21,"label":"US survey ft"})
    );
    assert_eq!(cad["assembly"]["partial"], true);
    assert_eq!(cad["assembly"]["attributes_truncated"], true);
    assert_eq!(
        cad["assembly"]["instances"][0]["attributes"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
