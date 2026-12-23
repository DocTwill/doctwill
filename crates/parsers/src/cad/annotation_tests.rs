use super::{
    annotation::{Notes, formatted},
    assembly_tests::{add_block, read, reading, records},
    *,
};
use acadrust::{
    DwgWriter, DxfWriter, Handle, Layer, TextStyle,
    entities::{
        AttributeDefinition, AttributeEntity, Dimension, DimensionLinear, ExtendedEntity,
        ExtendedEntityData, MText, ProxyEntityData, ProxyGraphicRecord, ProxyGraphics,
        ProxyUnicodeText, Ray, Solid, Text, Tolerance, Underlay, UnderlayDefinition, UnderlayType,
        Viewport, XLine,
    },
    objects::{
        BlockEvaluationGraph, BlockEvaluationNode, BlockVisibilityParameter, BlockVisibilityState,
        Dictionary, DynamicBlockData, DynamicBlockObject, ProxyPayload, XRecord, XRecordEntry,
        XRecordValue,
    },
    types::DxfVersion,
};

pub(super) fn text(value: &str, style: &str) -> EntityType {
    let mut text = Text::with_value(value, V::ZERO);
    text.style = style.into();
    EntityType::Text(text)
}

fn mtext(value: &str) -> EntityType {
    EntityType::MText(Box::new(MText::with_value(value, V::ZERO)))
}

pub(super) fn drawing(entities: impl IntoIterator<Item = EntityType>) -> CadDocument {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let mut symbols = TextStyle::new("SYMBOLS");
    symbols.font_file = "gdt.shx".into();
    doc.text_styles.add(symbols).unwrap();
    for entity in entities {
        doc.add_entity(entity).unwrap();
    }
    doc
}

pub(super) fn both(doc: &CadDocument) -> [Builder; 2] {
    [
        (Format::Dxf, DxfWriter::new(doc).write_to_vec().unwrap()),
        (Format::Dwg, DwgWriter::write_to_vec(doc).unwrap()),
    ]
    .map(|(format, data)| read(format, data))
}

/// The reading view of a drawing, which must not depend on its container.
fn lines(doc: &CadDocument) -> Vec<String> {
    let [dxf, dwg] = both(doc).map(|out| reading(&out));
    assert_eq!(dxf, dwg);
    dxf
}

#[test]
fn single_line_codes_are_signs_and_a_backslash_is_text() {
    let cases = [
        (r"P:\Projects\Plan.dwg", r"P:\Projects\Plan.dwg"),
        ("%%uTITLE%%u 90%%d %%p0.5 %%C25", "TITLE 90° ±0.5 ⌀25"),
        ("90%%127 %%128 %%1292.5", "90° ± ⌀2.5"),
        ("100%%% 50%%%% 5% %%65%%zz%%", "100% 50% 5% A%%zz%%"),
        // A position without a sign stays as stored, so no digit is lost.
        ("%%7%%176 %%999", "%%7° %%999"),
        ("10%%20 KG %%150", "10%%20 KG %%150"),
        // AutoCAD \U+XXXX Unicode escapes decode while Windows paths stay literal.
        (
            r"C:\Users\Plan \U+65E5\U+672C\U+8A9E \U+20AC50 \U+ZZZZ",
            r"C:\Users\Plan 日本語 €50 \U+ZZZZ",
        ),
    ];
    let doc = drawing(cases.map(|(raw, _)| text(raw, "STANDARD")));
    assert_eq!(lines(&doc), cases.map(|(_, shown)| shown));
}

#[test]
fn stacked_text_never_runs_into_the_number_before_it() {
    for (raw, shown) in [
        (r#"3{\H0.7x;\S3#4;}""#, r#"3 3/4""#),
        (r"4'-0{\S1/4;}", "4'-0 1/4"),
        (r"350{\S+0.1^-0.15;}", "350 +0.1 -0.15"),
        (r"10{\S6^;} m{\S2^ ;} H{\S^2;}O", "10^6 m2 H2O"),
        // Not after a digit, so nothing has to be kept apart.
        (r#"12" OF {\S1#4;}""#, r#"12" OF 1/4""#),
        (r"\S6.5^9.5;", "6.5 9.5"),
        (r"unclosed \S1", "unclosed 1"),
    ] {
        assert_eq!(formatted(raw), shown, "{raw}");
    }
}

#[test]
fn only_a_symbol_font_turns_letters_into_signs() {
    let mut frame = Tolerance::new();
    frame.text = r"{\Fgdt;j}%%v{\Fgdt;n}0.5{\Fgdt;m}%%vA%%vB%%v%%v".into();
    let mut plain = Tolerance::new();
    plain.text = "%%v%%v".into();
    let doc = drawing([
        text("n25 x 7", "SYMBOLS"),
        text("n25 x 7", "STANDARD"),
        mtext(r"\fAIGDT|b0|i0;n\fArial|b0|i0;3.4 next\P\fAIGDT|b0|i0;v n\fArial|b0|i0;6.5"),
        mtext(r"\fArial|b0|i0;vn3.4"),
        EntityType::Tolerance(frame),
        EntityType::Tolerance(plain),
    ]);
    // All stand at one place, so only the set of texts is fixed.
    let mut shown = lines(&doc);
    shown.sort();
    let mut expected = [
        "⌀25 ↧ 7",
        "n25 x 7",
        "⌀3.4 next\n⌴ ⌀6.5",
        "vn3.4",
        "Tolerance position ⌖ | ⌀0.5Ⓜ | A | B",
    ];
    expected.sort();
    assert_eq!(shown, expected);
}

fn dimension(doc: &mut CadDocument, label: &str, picture: &str, shown: &str) {
    if !picture.is_empty() && doc.block_records.get(picture).is_none() {
        let id = add_block(doc, picture, 0);
        let EntityType::MText(mut content) = mtext(shown) else {
            unreachable!()
        };
        content.common.owner_handle = id;
        doc.add_entity(EntityType::MText(content)).unwrap();
    }
    let mut size = DimensionLinear::new(V::ZERO, V::new(46.71561670814141, 0., 0.));
    size.base.set_text_override(Some(label.into()));
    size.base.block_name = picture.into();
    doc.add_entity(EntityType::Dimension(Box::new(Dimension::Linear(size))))
        .unwrap();
}

#[test]
fn a_dimension_reads_as_the_drawing_shows_it() {
    let mut doc = drawing([]);
    // The picture carries the style's precision, the override its own codes.
    dimension(&mut doc, "", "*D1", r"\A1;46,72");
    dimension(&mut doc, "<> TYP", "*D2", r"\A1;46,72 TYP");
    dimension(&mut doc, r"{\H0.9x;BASIN\PWIDTH}", "*D3", r"\A1;stale");
    dimension(&mut doc, "90%%D (<>)", "", "");
    dimension(&mut doc, " ", "", "");
    // An ordinary block is not the picture of a dimension.
    dimension(&mut doc, "", "NOTE", "unrelated");
    // The measured value is written at the six decimals of a record.
    let shown = [
        "Dimension 46,72 (measured 46.715617)",
        "Dimension 46,72 TYP (measured 46.715617)",
        "Dimension BASIN WIDTH (measured 46.715617)",
        "Dimension 90° (46.715617) (measured 46.715617)",
        "Dimension 46.715617",
        "Dimension 46.715617",
    ];
    for out in both(&doc) {
        assert_eq!(reading(&out), shown);
        assert_eq!(records(&out)[0]["measures"], "horizontal distance");
        let cad = out.doc.cad.unwrap();
        let size = &cad["occurrences"][2];
        // The kind is the entity name of the file, like the block's source.
        assert_eq!(size["kind"], "DIMENSION");
        assert_eq!(size["subtype"], "DIMENSION_LINEAR");
        assert_eq!(size["world"]["override"], r"{\H0.9x;BASIN\PWIDTH}");
        assert_eq!(size["world"]["text"], "BASIN WIDTH");
        assert_eq!(cad["occurrences"][4]["world"]["text"], Value::Null);
        assert_eq!(
            out.doc.metadata.fields["cad_entities"]["DIMENSION_LINEAR"],
            6
        );
    }
}

#[test]
fn attribute_codes_are_decoded_and_a_drawn_definition_shows_its_tag() {
    let mut doc = drawing([]);
    let id = add_block(&mut doc, "TITLE", 0);
    let mut inside = AttributeDefinition::new("SHEET".into(), "Sheet?".into(), "none".into());
    inside.common.owner_handle = id;
    doc.add_entity(EntityType::AttributeDefinition(inside))
        .unwrap();
    let mut insert = Insert::new("TITLE", V::ZERO);
    for (tag, value) in [("SLOPE", "2%%p0.5%%d"), ("PATH", r"C:\Plans\A")] {
        let mut field = AttributeEntity::simple(tag, value);
        field.common.handle = doc.allocate_handle();
        insert.attributes.push(field);
    }
    doc.add_entity(EntityType::Insert(insert)).unwrap();
    let drawn = AttributeDefinition::new("SW-203".into(), "Sheet Name?".into(), "SW- ?".into());
    doc.add_entity(EntityType::AttributeDefinition(drawn))
        .unwrap();
    for out in both(&doc) {
        assert_eq!(
            reading(&out),
            ["Block TITLE\nSLOPE = 2±0.5°\nPATH = C:\\Plans\\A", "SW-203"]
        );
        // The placement's record keeps its block and the stored values.
        let placed = records(&out);
        let title = placed.iter().find(|r| r["type"] == "INSERT").unwrap();
        assert_eq!(title["name"], "TITLE");
        let stored: Vec<_> = title
            .as_object()
            .unwrap()
            .iter()
            .filter(|(k, _)| k.starts_with("attribute_"))
            .map(|(_, v)| v.clone())
            .collect();
        assert!(stored.contains(&json!({"tag":"SLOPE","value":"2%%p0.5%%d"})));
        let cad = out.doc.cad.unwrap();
        let fields = &cad["occurrences"][0]["attributes"];
        assert_eq!(fields[0]["value"], "2%%p0.5%%d");
        assert_eq!(fields[0]["text"], "2±0.5°");
        assert_eq!(fields[1].get("text"), None);
        assert_eq!(cad["occurrences"][2]["world"]["prompt"], "Sheet Name?");
    }
}

#[test]
fn references_and_construction_lines_are_named() {
    let mut doc = drawing([
        EntityType::XLine(XLine::new(V::new(1., 2., 0.), V::new(0., 1., 0.))),
        EntityType::Ray(Ray::new(V::new(3., 0., 0.), V::new(1., 0., 0.))),
    ]);
    let mut source = UnderlayDefinition::new(UnderlayType::Pdf);
    source.handle = doc.allocate_handle();
    source.file_path = r"..\survey.pdf".into();
    source.page_name = "3".into();
    let mut underlay = Underlay::new(UnderlayType::Pdf);
    underlay.definition_handle = source.handle;
    doc.objects
        .insert(source.handle, ObjectType::UnderlayDefinition(source));
    doc.add_entity(EntityType::Underlay(underlay)).unwrap();
    let id = add_block(&mut doc, "SITE", 0);
    let record = doc.block_records.get_mut("SITE").unwrap();
    assert_eq!(record.handle, id);
    record.flags.is_xref = true;
    record.xref_path = r"..\site.dwg".into();
    doc.add_entity(EntityType::Insert(Insert::new("SITE", V::ZERO)))
        .unwrap();
    let out = read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap());
    assert_eq!(reading(&out), [r"PDFUNDERLAY ..\survey.pdf page 3"]);
    let placed = records(&out);
    let find = |kind: &str| placed.iter().find(|r| r["type"] == kind).unwrap();
    assert_eq!(find("XLINE")["base"], json!([1., 2., 0.]));
    assert_eq!(find("XLINE")["direction"], json!([0., 1., 0.]));
    assert_eq!(find("RAY")["base"], json!([3., 0., 0.]));
    assert_eq!(find("INSERT")["name"], "SITE");
    assert_eq!(find("INSERT")["xref_path"], r"..\site.dwg");
    assert!(
        out.doc
            .content
            .contains(r"External references (not opened): SITE (..\site.dwg).")
    );
}

#[test]
fn a_viewport_states_its_scale_but_the_sheet_is_not_a_view() {
    let mut doc = drawing([text("model", "STANDARD")]);
    for (id, off) in [(1, false), (2, false), (3, true)] {
        let mut view = Viewport::new();
        view.id = id;
        (view.width, view.height, view.view_height) = (7.5, 9., 216.);
        view.status.is_off = off;
        doc.add_paper_space_entity(EntityType::Viewport(Box::new(view)))
            .unwrap();
    }
    let out = read(Format::Dwg, DwgWriter::write_to_vec(&doc).unwrap());
    // The model text is seen through view 2 and read on its sheet.
    assert_eq!(reading(&out), ["model"]);
    let content = &out.doc.content;
    assert!(content.contains("## Sheet Layout1 texts"));
    assert!(content.contains(
        "scale 1:24, centre (0, 0) on the sheet, 7.5 × 9; it shows model x -90 to 90, y -108 to 108, and 1 model texts in that area."
    ));
    assert!(
        content.contains("the model area it shows is not stated because the view is switched off")
    );
    assert!(!content.contains("View 1 "));
}

fn dictionary(doc: &mut CadDocument, owner: Handle, entries: &[(&str, Handle)]) -> Handle {
    let mut item = Dictionary::new();
    item.handle = doc.allocate_handle();
    item.owner = owner;
    for (key, id) in entries {
        item.entries.push((key.to_string(), *id));
    }
    let id = item.handle;
    doc.objects.insert(id, ObjectType::Dictionary(item));
    id
}

/// A placement of the anonymous copy that AutoCAD evaluates for DOOR when a
/// person picks one of its two visibility states.
fn evaluated(doc: &mut CadDocument, state: &str) -> Handle {
    let door = add_block(doc, "DOOR", 0);
    add_block(doc, "*U7", 0);
    let states = ["Open", "Closed"].map(|name| BlockVisibilityState {
        name: name.into(),
        ..Default::default()
    });
    let choice = BlockVisibilityParameter {
        handle: doc.allocate_handle(),
        eval_node_id: 4,
        show_properties: true,
        name: "Swing".into(),
        states: states.to_vec(),
        ..Default::default()
    };
    let node = BlockEvaluationNode {
        id: 4,
        expression: choice.handle,
        ..Default::default()
    };
    doc.objects
        .insert(choice.handle, ObjectType::BlockVisibilityParameter(choice));
    let extension = dictionary(doc, door, &[]);
    let mut graph = DynamicBlockObject::new("ACAD_EVALUATION_GRAPH", "AcDbEvalGraph");
    graph.handle = doc.allocate_handle();
    graph.owner = extension;
    graph.data = DynamicBlockData::EvaluationGraph(BlockEvaluationGraph {
        nodes: vec![node],
        ..Default::default()
    });
    let Some(ObjectType::Dictionary(item)) = doc.objects.get_mut(&extension) else {
        unreachable!()
    };
    item.entries
        .push(("ACAD_ENHANCEDBLOCK".into(), graph.handle));
    doc.objects
        .insert(graph.handle, ObjectType::DynamicBlock(graph));

    let mut saved = XRecord::new();
    saved.handle = doc.allocate_handle();
    saved
        .entries
        .push(XRecordEntry::new(1, XRecordValue::String(state.into())));
    let record = saved.handle;
    doc.objects.insert(record, ObjectType::XRecord(saved));
    let insert = doc
        .add_entity(EntityType::Insert(Insert::new("*U7", V::ZERO)))
        .unwrap();
    let cache = dictionary(doc, Handle::NULL, &[("4", record)]);
    let cache = dictionary(doc, Handle::NULL, &[("ACAD_ENHANCEDBLOCKDATA", cache)]);
    let data = doc.allocate_handle();
    doc.block_representations.insert(data, door);
    let representation = dictionary(
        doc,
        Handle::NULL,
        &[("AcDbRepData", data), ("AppDataCache", cache)],
    );
    let extension = dictionary(doc, insert, &[("AcDbBlockRepresentation", representation)]);
    let Some(EntityType::Insert(item)) = doc.get_entity_mut(insert) else {
        unreachable!()
    };
    item.common.xdictionary_handle = Some(extension);
    insert
}

fn placed(doc: &CadDocument, id: Handle) -> &Insert {
    match doc.get_entity(id) {
        Some(EntityType::Insert(insert)) => insert,
        _ => unreachable!(),
    }
}

#[test]
fn an_evaluated_copy_is_named_after_the_block_a_person_inserted() {
    let mut doc = drawing([]);
    let id = evaluated(&mut doc, "Closed");
    let notes = Notes::new(&doc);
    let source = notes.dynamic(placed(&doc, id)).unwrap();
    assert_eq!(
        annotation::placement(None, Some(&source)),
        [
            ("dynamic_block".to_owned(), json!("DOOR")),
            ("parameters".to_owned(), json!({"Swing":"Closed"}))
        ]
    );
    assert_eq!(
        source.json()["parameters"],
        json!([{"name":"Swing","value":"Closed"}])
    );
    // A block with a name of its own, and an anonymous one without a source.
    for name in ["DOOR", "*U9", "*T3"] {
        assert!(notes.dynamic(&Insert::new(name, V::ZERO)).is_none());
    }
}

#[test]
fn shared_dictionaries_are_read_within_the_work_limit() {
    let mut doc = drawing([]);
    let id = evaluated(&mut doc, "Closed");
    // A hostile dictionary that refers to itself and never holds the entry.
    let insert = placed(&doc, id);
    let extension = insert.common.xdictionary_handle.unwrap();
    let Some(ObjectType::Dictionary(item)) = doc.objects.get_mut(&extension) else {
        unreachable!()
    };
    item.entries = vec![("X".into(), extension); 1_000_000];
    let notes = Notes::new(&doc);
    let insert = placed(&doc, id);
    for _ in 0..1000 {
        assert!(notes.dynamic(insert).is_none());
    }
    assert!(notes.truncated.get());
}

#[test]
fn text_of_an_unknown_object_comes_from_its_picture() {
    let words = |text: &str| {
        ProxyGraphicRecord::UnicodeText(ProxyUnicodeText {
            position: V::ZERO,
            normal: V::new(0., 0., 1.),
            direction: V::new(1., 0., 0.),
            height: 1.,
            width_factor: 1.,
            oblique_angle: 0.,
            text: text.into(),
        })
    };
    let picture = ProxyGraphics {
        records: vec![
            ProxyGraphicRecord::FillOff,
            words("VALVE 12%%d"),
            words(" "),
        ],
    };
    let mut data = picture.encode().unwrap();
    for (tail, shown) in [
        (&[][..], "VALVE 12°"),
        // Padding after the stated length, and a stream that is cut.
        (&[0, 0, 0], "VALVE 12°"),
    ] {
        data.extend_from_slice(tail);
        assert_eq!(
            proxy(&data),
            format!("ACAD_PROXY_ENTITY AECC_VALVE\n{shown}")
        );
    }
    assert_eq!(proxy(&data[..40]), "ACAD_PROXY_ENTITY AECC_VALVE");
    assert_eq!(proxy(&[255; 9]), "ACAD_PROXY_ENTITY AECC_VALVE");
}

fn proxy(picture: &[u8]) -> String {
    let doc = drawing([]);
    let item = ProxyEntityData {
        proxy_id: 498,
        class_id: 500,
        dxf_subclass: "AECC_VALVE".into(),
        version: 0,
        dwg_version: 0,
        maintenance_version: 0,
        from_dxf: false,
        graphics: ProxyPayload::from_bytes(picture),
        payload: ProxyPayload::default(),
        text_payload: ProxyPayload::default(),
        object_ids: vec![],
        dxf_data: vec![],
    };
    let item = EntityType::Extended(Box::new(ExtendedEntity {
        common: Default::default(),
        data: ExtendedEntityData::Proxy(item),
    }));
    let (text, _) = description(&Notes::new(&doc), &item, "Model", false, Frame::identity());
    text.trim().to_owned()
}

#[test]
fn a_drawing_without_handles_or_version_says_so() {
    let line =
        |handle: &str| format!("0\nLINE\n{handle}8\n0\n10\n0\n20\n0\n30\n0\n11\n1\n21\n0\n31\n0\n");
    let file = |header: &str, entities: &str| {
        format!("{header}0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n").into_bytes()
    };
    let header = "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1006\n0\nENDSEC\n";
    let out = read(Format::Dxf, file(header, &(line("5\n2A\n") + &line(""))));
    assert_eq!(out.doc.metadata.fields["cad_version"], "AC1006");
    assert_eq!(out.doc.metadata.fields["cad_assigned_handles"], 1);
    assert!(out.doc.warnings[0].starts_with("1 of 2 placed entities"));
    let out = read(Format::Dxf, file("", &line("")));
    assert_eq!(out.doc.metadata.fields["cad_version"], "UNKNOWN");
    assert_eq!(out.doc.metadata.fields["cad_assigned_handles"], 1);
    let out = read(Format::Dxf, file(header, &line("5\n2A\n")));
    assert!(out.doc.warnings.is_empty());
    assert_eq!(out.doc.metadata.fields.get("cad_assigned_handles"), None);
}

#[test]
fn a_drawing_that_shows_nothing_says_what_it_holds() {
    let warning = |doc: &CadDocument| {
        let [dxf, dwg] = both(doc).map(|out| {
            // The overview says what is stored; nothing hidden is read.
            let content = &out.doc.content;
            assert!(content.contains(" Model (model space, "), "{content}");
            assert!(!content.contains("SECRET"), "{content}");
            (out.doc.warnings, out.doc.metadata.fields)
        });
        assert_eq!(dxf.0, dwg.0);
        (dwg.0, dwg.1.get("cad_hidden_entities").cloned())
    };
    let blank = ["The drawing is blank. No entity is placed in it.".to_owned()];
    assert_eq!(warning(&drawing([])), (blank.to_vec(), None));

    let on = |layer: &str| {
        let mut note = Text::with_value("SECRET", V::ZERO);
        note.common.layer = layer.into();
        EntityType::Text(note)
    };
    let mut doc = drawing([]);
    for (name, off, frozen) in [("NOTES", true, false), ("SURVEY", false, true)] {
        let mut layer = Layer::new(name);
        layer.flags.off = off;
        layer.flags.frozen = frozen;
        doc.layers.add(layer).unwrap();
    }
    for layer in ["NOTES", "SURVEY", "NOTES"] {
        doc.add_entity(on(layer)).unwrap();
    }
    let (warnings, hidden) = warning(&doc);
    assert_eq!(
        warnings,
        [
            "Nothing in the drawing is visible. Entities that are invisible or on layers that are off or frozen: 3 (NOTES, SURVEY)."
        ]
    );
    assert_eq!(hidden, Some(json!(3)));
    // A drawing that shows something only counts what it leaves out.
    doc.add_entity(on("0")).unwrap();
    for out in both(&doc) {
        assert_eq!(reading(&out), ["SECRET"]);
        assert!(
            out.doc
                .content
                .contains("Layout Model: 4 top-level objects stored, 1 shown, 3 hidden.")
        );
        assert!(out.doc.warnings.is_empty());
        assert_eq!(out.doc.metadata.fields["cad_hidden_entities"], 3);
    }
}

#[test]
fn a_block_library_lists_the_text_of_its_blocks() {
    let mut doc = drawing([]);
    let title = add_block(&mut doc, "TITLE", 4);
    let mut tag = AttributeDefinition::new("REVISION".into(), String::new(), "A".into());
    tag.common.owner_handle = title;
    let mut hidden = AttributeDefinition::new("COST".into(), String::new(), "9".into());
    hidden.common.owner_handle = title;
    hidden.flags.invisible = true;
    let mut scale = Text::with_value("%%uSCALE 1:50", V::ZERO);
    scale.common.owner_handle = title;
    doc.add_entity(EntityType::Text(scale)).unwrap();
    for tag in [tag, hidden] {
        doc.add_entity(EntityType::AttributeDefinition(tag))
            .unwrap();
    }
    for out in both(&doc) {
        let content = &out.doc.content;
        assert!(
            content.contains("Block TITLE: 0 placements; 3 objects stored directly, 1 of them hidden; shown: ATTDEF 1, TEXT 1;"),
            "{content}"
        );
        assert!(content.contains(r#""shown":"SCALE 1:50""#), "{content}");
        assert!(content.contains("attribute tags REVISION."), "{content}");
        assert!(!content.contains("COST"), "{content}");
        assert!(out.doc.warnings.is_empty());
    }
}

#[test]
fn a_trace_is_not_called_a_solid() {
    let mut shape = Solid::new(V::ZERO, V::new(1., 0., 0.), V::new(0., 1., 0.), V::ZERO);
    let solid = EntityType::Solid(shape.clone());
    shape.is_trace = true;
    for out in both(&drawing([solid, EntityType::Solid(shape)])) {
        let kinds: Vec<_> = records(&out).iter().map(|r| r["type"].clone()).collect();
        assert_eq!(kinds, [json!("SOLID"), json!("TRACE")]);
    }
}

#[test]
fn a_dimension_says_what_it_measures_and_where() {
    use acadrust::entities::{DimensionOrdinate, DimensionRadius};
    let mut doc = drawing([]);
    let upright = DimensionLinear::rotated(
        V::new(10., 0., 0.),
        V::new(10., 25., 0.),
        std::f64::consts::FRAC_PI_2,
    );
    doc.add_entity(EntityType::Dimension(Box::new(Dimension::Linear(upright))))
        .unwrap();
    let round = DimensionRadius::new(V::new(50., 50., 0.), V::new(53., 54., 0.));
    doc.add_entity(EntityType::Dimension(Box::new(Dimension::Radius(round))))
        .unwrap();
    let datum = DimensionOrdinate::new(V::new(7., 3., 0.), V::new(7., 12., 0.), true);
    doc.add_entity(EntityType::Dimension(Box::new(Dimension::Ordinate(datum))))
        .unwrap();
    // Points that coincide measure nothing, so the file's type is not stated.
    let flat = DimensionLinear::new(V::new(3., 3., 0.), V::new(3., 3., 0.));
    doc.add_entity(EntityType::Dimension(Box::new(Dimension::Linear(flat))))
        .unwrap();
    for out in both(&doc) {
        let mut texts = reading(&out);
        texts.sort();
        assert_eq!(
            texts,
            ["Dimension 0", "Dimension 25", "Dimension 5", "Dimension 7"]
        );
        let placed = records(&out);
        let of = |kind: &str| placed.iter().find(|r| r["dimtype"] == kind).unwrap();
        let what: Vec<Value> = placed.iter().map(|r| r["measures"].clone()).collect();
        let expected = [
            json!("vertical distance"),
            json!("radius"),
            json!("X ordinate"),
        ];
        assert_eq!(what, [&expected[..], &[Value::Null]].concat());
        let upright = &placed[0];
        assert_eq!(upright["defpoint2"], json!([10, 0, 0]));
        assert_eq!(upright["defpoint3"], json!([10, 25, 0]));
        assert_eq!(upright["angle"], json!(90));
        // The centre is group 10, the point on the circle group 15.
        let round = of("DIMENSION_RADIUS");
        assert_eq!(round["defpoint"], json!([50, 50, 0]));
        assert_eq!(round["defpoint4"], json!([53, 54, 0]));
        let datum = of("DIMENSION_ORDINATE");
        assert_eq!(datum["defpoint2"], json!([7, 3, 0]));
        assert_eq!(datum["ordinate"], "x");
    }
}
