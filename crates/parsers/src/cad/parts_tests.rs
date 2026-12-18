//! What a file stores apart but draws as one is read as one: a text set in
//! columns and the frame of a text are parts of that text, and a polyline
//! fitted to a spline is its curve, not the frame it was fitted to. Totals
//! add the stored lengths, never the rounded ones of the records.
use super::{
    assembly_tests::{add_block, read, records},
    *,
};
use acadrust::{
    DwgWriter, DxfWriter, Handle,
    entities::{
        BoundaryEdge, BoundaryPath, Hatch, Line, LwPolyline, MText, Polyline2D, Polyline3D,
        PolylineEdge, PolylineFlags, Vertex2D, Vertex3DPolyline, VertexFlags,
    },
    types::{DxfVersion, Vector2},
    xdata::{ExtendedDataRecord, XDataValue},
};

fn both(doc: &CadDocument) -> [Builder; 2] {
    [
        (Format::Dxf, DxfWriter::new(doc).write_to_vec().unwrap()),
        (Format::Dwg, DwgWriter::write_to_vec(doc).unwrap()),
    ]
    .map(|(format, data)| read(format, data))
}

/// The fitted curve: 20 wide, 5 high, 23.004288 long. Its frame reaches
/// 10 high and is 28.284271 long.
const CURVE: [(f64, f64); 5] = [(0., 0.), (5., 4.), (10., 5.), (15., 4.), (20., 0.)];
const FRAME: [(f64, f64); 3] = [(0., 0.), (10., 10.), (20., 0.)];

#[test]
fn a_polyline_fitted_to_a_spline_is_its_curve_and_not_its_frame() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    for name in ["FLAT", "SOLID"] {
        doc.layers.add(acadrust::Layer::new(name)).unwrap();
    }
    let mut flat = Polyline2D::new();
    flat.flags = PolylineFlags::from_bits(4);
    flat.common.layer = "FLAT".into();
    let mut solid = Polyline3D::new();
    solid.flags.spline_fit = true;
    solid.common.layer = "SOLID".into();
    for (points, flag) in [(&CURVE[..], 8), (&FRAME[..], 16)] {
        for &(x, y) in points {
            let mut v = Vertex2D::new(V::new(x, y, 0.));
            v.flags = VertexFlags::from_bits(flag);
            flat.add_vertex(v);
            let mut w = Vertex3DPolyline::new(V::new(x, y + 100., 0.));
            w.flags = 32 | i32::from(flag);
            solid.add_vertex_full(w);
        }
    }
    doc.add_entity(EntityType::Polyline2D(flat)).unwrap();
    doc.add_entity(EntityType::Polyline3D(solid)).unwrap();
    for out in both(&doc) {
        let content = &out.doc.content;
        assert!(
            content
                .contains("Layout Model: what is drawn spans 20 × 105, from (0, 0) to (20, 105)"),
            "{content}"
        );
        for layer in ["FLAT", "SOLID"] {
            assert!(
                content.contains(&format!(
                    "Layer {layer}: on; color 7; linetype Continuous; lineweight Default; objects in Model POLYLINE 1, total length 23 (23.004288)."
                )),
                "{content}"
            );
        }
        let polylines: Vec<_> = records(&out)
            .into_iter()
            .filter(|r| r["type"] == "POLYLINE")
            .collect();
        assert_eq!(polylines.len(), 2, "{content}");
        for r in polylines {
            assert_eq!(r["vertex_count"], 5, "{r}");
            assert_eq!(r["frame_vertices"], 3, "{r}");
            assert_eq!(r["length"], 23.004288, "{r}");
        }
    }
}

#[test]
fn a_layer_total_adds_the_lengths_as_stored() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    // Each line rounds to 1 in its record; the three make 3.0000012.
    for y in 0..3 {
        let y = f64::from(y);
        doc.add_entity(EntityType::Line(Line::from_points(
            V::new(0., y, 0.),
            V::new(1.000_000_4, y, 0.),
        )))
        .unwrap();
    }
    for out in both(&doc) {
        let content = &out.doc.content;
        assert!(
            content.contains("objects in Model LINE 3, total length 3 (3.000001)."),
            "{content}"
        );
    }
}

#[test]
fn a_total_over_fewer_objects_says_how_many() {
    // A line whose start is not a number has no length; writers will not
    // store one, so the file is written as text.
    let dxf = [
        "0", "SECTION", "2", "ENTITIES", "0", "LINE", "8", "0", "10", "0", "20", "0", "11", "10",
        "21", "0", "0", "LINE", "8", "0", "10", "nan", "20", "0", "11", "10", "21", "10", "0",
        "ENDSEC", "0", "EOF", "",
    ]
    .join("\n");
    let out = read(Format::Dxf, dxf.into_bytes());
    let content = &out.doc.content;
    assert!(
        content.contains("objects in Model LINE 2, total length 10 of 1 of them."),
        "{content}"
    );
}

fn mtext(value: &str, x: f64) -> MText {
    let mut t = MText::with_value(value, V::new(x, 0., 0.));
    t.height = 2.5;
    t
}

fn acad(sections: &[(&str, &[Handle])]) -> ExtendedDataRecord {
    let mut record = ExtendedDataRecord::new("ACAD");
    for (name, handles) in sections {
        record
            .values
            .push(XDataValue::String(format!("{name}_BEGIN")));
        record.values.push(XDataValue::Integer16(47));
        record.values.push(XDataValue::Integer16(
            i16::try_from(handles.len() + 1).unwrap(),
        ));
        record
            .values
            .extend(handles.iter().map(|h| XDataValue::Handle(*h)));
        record
            .values
            .push(XDataValue::String(format!("{name}_END")));
    }
    record
}

/// A text in three columns, two of them stored as MTEXT of their own, and
/// a text whose frame is stored as an LWPOLYLINE; `owner` places them in a
/// block, else in model space.
fn texts(doc: &mut CadDocument, owner: Option<Handle>) {
    let mut add = |mut e: EntityType| {
        if let Some(owner) = owner {
            e.common_mut().owner_handle = owner;
        }
        doc.add_entity(e).unwrap()
    };
    let second = add(EntityType::MText(Box::new(mtext("Charlie\\PDelta", 30.))));
    let third = add(EntityType::MText(Box::new(mtext("Echo", 60.))));
    let mut first = mtext("Alpha\\PBravo", 0.);
    first
        .common
        .extended_data
        .add_record(acad(&[("ACAD_MTEXT_COLUMNS", &[second, third])]));
    add(EntityType::MText(Box::new(first)));
    let mut frame = LwPolyline::new();
    for (x, y) in [(0., -40.), (31., -40.), (31., -20.), (0., -20.)] {
        frame.add_point(Vector2::new(x, y));
    }
    frame.is_closed = true;
    let frame = add(EntityType::LwPolyline(frame));
    let mut framed = mtext("Boxed legend", 1.);
    framed.insertion_point = V::new(1., -21., 0.);
    framed
        .common
        .extended_data
        .add_record(acad(&[("ACAD_MTEXT_TEXT_BORDERS", &[frame])]));
    add(EntityType::MText(Box::new(framed)));
}

#[test]
fn a_text_in_columns_and_a_framed_text_are_one_text_each() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1027);
    texts(&mut doc, None);
    let note = add_block(&mut doc, "LEGEND", 0);
    texts(&mut doc, Some(note));
    for out in both(&doc) {
        let content = &out.doc.content;
        assert!(
            content.contains("Model (model space, 2 top-level objects)"),
            "{content}"
        );
        assert!(
            content.contains("Layout Model objects shown: MTEXT 2."),
            "{content}"
        );
        assert!(!content.contains("LWPOLYLINE"), "{content}");
        assert!(!content.contains("closed shapes"), "{content}");
        assert!(
            content.contains(
                "Block LEGEND: 0 placements; 2 objects stored directly: MTEXT 2; base point"
            ),
            "{content}"
        );
        // The columns read on in order, once.
        let at = content.find("Alpha").unwrap();
        let after = &content[at..];
        let (four, seven) = (after.find("Charlie").unwrap(), after.find("Echo").unwrap());
        assert!(four < seven, "{content}");
        // No column is an object of its own, at the top or in the block.
        assert!(!content.contains(r#""text":"Echo""#), "{content}");
        assert!(
            !content.contains(r#""text":"Charlie\\PDelta""#),
            "{content}"
        );
        let main = records(&out)
            .into_iter()
            .find(|r| {
                r["type"] == "MTEXT" && r["shown"].as_str().is_some_and(|s| s.contains("Echo"))
            })
            .unwrap_or_else(|| panic!("{content}"));
        assert!(
            main["text"].as_str().unwrap().starts_with("Alpha"),
            "{main}"
        );
        let cad = out.doc.cad.as_ref().unwrap();
        let columned = cad["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["columns"].as_array().is_some_and(|c| c.len() == 2))
            .count();
        assert_eq!(columned, 1, "{content}");
    }
}

#[test]
fn closed_shapes_are_counted_and_their_sizes_left_to_their_records() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let many = add_block(&mut doc, "MANY", 0);
    let square = |side: f64| {
        let mut p = LwPolyline::new();
        for (x, y) in [(0., 0.), (side, 0.), (side, side), (0., side)] {
            p.add_point(Vector2::new(x, y));
        }
        p
    };
    // Twenty squares of twenty sizes in a block, and on a layer of the model
    // three closed ones and an open one.
    for i in 1..=20 {
        let mut p = square(f64::from(i));
        p.is_closed = true;
        let mut e = EntityType::LwPolyline(p);
        e.common_mut().owner_handle = many;
        doc.add_entity(e).unwrap();
    }
    doc.layers.add(acadrust::Layer::new("KERB")).unwrap();
    for (i, shut) in [true, true, true, false].into_iter().enumerate() {
        let mut p = square(f64::from(i as u8) + 1.);
        p.is_closed = shut;
        p.common.layer = "KERB".into();
        doc.add_entity(EntityType::LwPolyline(p)).unwrap();
    }
    doc.add_entity(EntityType::Insert(Insert::new("MANY", V::ZERO)))
        .unwrap();
    for out in both(&doc) {
        let content = &out.doc.content;
        let block = content
            .lines()
            .find(|l| l.starts_with("Block MANY:"))
            .unwrap_or_else(|| panic!("{content}"));
        assert!(block.contains("; 20 closed shapes"), "{block}");
        assert!(
            content.contains("Layer KERB: 3 closed shapes."),
            "{content}"
        );
        // Sizes are stated once, by each shape's record, not listed again.
        assert!(!content.contains(" square"), "{content}");
        assert!(!content.contains("centres"), "{content}");
    }
}

#[test]
fn equal_closed_shapes_are_counted_by_size_in_a_section_of_their_own() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    doc.header.insertion_units = 4;
    let rectangle = |x: f64, w: f64, h: f64| {
        let mut p = LwPolyline::new();
        for (a, b) in [(x, 0.), (x + w, 0.), (x + w, h), (x, h)] {
            p.add_point(Vector2::new(a, b));
        }
        p.is_closed = true;
        p.common.layer = "COLUMN".into();
        EntityType::LwPolyline(p)
    };
    let circle = |x: f64, d: f64, layer: &str| {
        let mut c = acadrust::entities::Circle::from_center_radius(V::new(x, 50., 0.), d / 2.);
        c.common.layer = layer.into();
        EntityType::Circle(c)
    };
    // On one layer: four columns of 14 × 14, one of them stored a hair
    // smaller, two circles of diameter 6, and one rectangle of its own size.
    doc.layers.add(acadrust::Layer::new("COLUMN")).unwrap();
    for (i, side) in [14., 14., 13.999906, 14.].into_iter().enumerate() {
        doc.add_entity(rectangle(30. * i as f64, side, side))
            .unwrap();
    }
    for x in [200., 300.] {
        doc.add_entity(circle(x, 6., "COLUMN")).unwrap();
    }
    doc.add_entity(rectangle(400., 3., 5.)).unwrap();
    // A block of three equal circles and one square.
    let piers = add_block(&mut doc, "PIERS", 0);
    for mut e in [
        circle(0., 2., "0"),
        circle(10., 2., "0"),
        circle(20., 2., "0"),
    ] {
        e.common_mut().owner_handle = piers;
        doc.add_entity(e).unwrap();
    }
    let mut lone = rectangle(40., 4., 4.);
    lone.common_mut().owner_handle = piers;
    lone.common_mut().layer = "0".into();
    doc.add_entity(lone).unwrap();
    doc.add_entity(EntityType::Insert(Insert::new(
        "PIERS",
        V::new(0., 500., 0.),
    )))
    .unwrap();
    for out in both(&doc) {
        let content = &out.doc.content;
        // The counts keep their own section, without sizes.
        assert!(
            content.contains("Layer COLUMN: 7 closed shapes."),
            "{content}"
        );
        let counts = content
            .find("## Model space shapes")
            .unwrap_or_else(|| panic!("{content}"));
        let equal = content
            .find("## Model space equal shapes")
            .unwrap_or_else(|| panic!("{content}"));
        assert!(counts < equal, "{content}");
        // Most numerous first, as a person writes the sizes, without the
        // decimals stored and without places. A size that occurs once is not
        // listed.
        assert!(
            content.contains("Layer COLUMN: 4 squares 14 × 14 mm; 2 circles of diameter 6 mm."),
            "{content}"
        );
        assert!(!content.contains("rectangle"), "{content}");
        assert!(!content.contains("13.999906 to"), "{content}");
        assert!(!content.contains("centres"), "{content}");
        assert!(content.contains("## Equal shapes in blocks"), "{content}");
        assert!(
            content.contains("Block PIERS: 3 circles of diameter 2 mm."),
            "{content}"
        );
        assert!(!content.contains("1 square"), "{content}");
    }
}

#[test]
fn a_drawing_before_autocad_2000_has_no_line_weights() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1014);
    let mut layer = acadrust::Layer::new("PARTITION");
    layer.line_weight = acadrust::types::LineWeight::Value(0);
    doc.layers.add(layer).unwrap();
    let mut wall = EntityType::Line(Line::from_points(V::ZERO, V::new(5., 0., 0.)));
    wall.common_mut().layer = "PARTITION".into();
    doc.add_entity(wall).unwrap();
    for out in both(&doc) {
        let content = &out.doc.content;
        assert!(
            content
                .contains("Layer PARTITION: on; color 7; linetype Continuous; lineweight Default;"),
            "{content}"
        );
        assert!(!content.contains("lineweight 0.00 mm"), "{content}");
        let line = records(&out)
            .into_iter()
            .find(|r| r["type"] == "LINE")
            .unwrap_or_else(|| panic!("{content}"));
        assert!(line.get("lineweight").is_none(), "{line}");
    }
}

#[test]
fn a_polygon_stored_as_its_own_class_keeps_its_name() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    for is_mpolygon in [false, true] {
        let mut hatch = Hatch::solid();
        let mut path = BoundaryPath::new();
        path.add_edge(BoundaryEdge::Polyline(PolylineEdge::new(
            vec![
                Vector2::new(0., 0.),
                Vector2::new(4., 0.),
                Vector2::new(4., 3.),
                Vector2::new(0., 3.),
            ],
            true,
        )));
        hatch.add_path(path);
        hatch.is_mpolygon = is_mpolygon;
        doc.add_entity(EntityType::Hatch(Box::new(hatch))).unwrap();
    }
    let out = read(Format::Dwg, DwgWriter::write_to_vec(&doc).unwrap());
    let content = &out.doc.content;
    assert!(
        content.contains("Layout Model objects shown: HATCH 1, MPOLYGON 1."),
        "{content}"
    );
    let kinds: Vec<_> = records(&out).iter().map(|r| r["type"].clone()).collect();
    assert_eq!(kinds, [json!("HATCH"), json!("MPOLYGON")], "{content}");
}
