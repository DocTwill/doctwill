//! A leader names the object at the tip of its arrow only when the drawing
//! proves it: that object, and no other, passes within a sixteenth of an
//! arrow of the tip, and does not run under the leader's own shaft. It names
//! its text when the file names it or when exactly one free text stands
//! within a text height of its landing.
use super::{
    assembly_tests::{add_block, read, records},
    *,
};
use acadrust::{
    DwgWriter, DxfWriter, Handle,
    entities::{
        AttributeDefinition, BoundaryEdge, BoundaryPath, Circle, Dimension, DimensionLinear, Hatch,
        HatchStyleType, Insert, Leader, Line, LineEdge, MText, MultiLeader, PolylineEdge,
        SplineEdge, Table, Text, Wipeout,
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

/// A leader from `tip` to `landing` whose arrow is 2.5 long, set as the
/// override a drawing program keeps on the leader.
fn leader(tip: (f64, f64), landing: (f64, f64)) -> Leader {
    let mut l = Leader::two_point(V::new(tip.0, tip.1, 0.), V::new(landing.0, landing.1, 0.));
    let mut style = ExtendedDataRecord::new("ACAD");
    style.values = vec![
        XDataValue::String("DSTYLE".into()),
        XDataValue::ControlString("{".into()),
        XDataValue::Integer16(41),
        XDataValue::Real(2.5),
        XDataValue::Integer16(40),
        XDataValue::Real(1.),
        XDataValue::ControlString("}".into()),
    ];
    l.common.extended_data.add_record(style);
    l
}

fn line(doc: &mut CadDocument, a: (f64, f64), b: (f64, f64)) -> Handle {
    let l = Line::from_points(V::new(a.0, a.1, 0.), V::new(b.0, b.1, 0.));
    doc.add_entity(EntityType::Line(l)).unwrap()
}

fn hex(h: Handle) -> String {
    format!("{:X}", h.value())
}

fn find<'a>(placed: &'a [Value], kind: &str, handle: &str) -> &'a Value {
    placed
        .iter()
        .find(|r| r["type"] == kind && r["handle"] == handle)
        .unwrap_or_else(|| panic!("no {kind} {handle} in {placed:?}"))
}

#[test]
fn a_leader_names_the_one_object_its_arrow_ends_on_and_lends_it_its_text() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let wall = line(&mut doc, (0., 0.), (100., 0.));
    // Far from the tip: a circle and a second line.
    let mut c = Circle::new();
    c.center = V::new(50., 40., 0.);
    c.radius = 5.;
    doc.add_entity(EntityType::Circle(c)).unwrap();
    line(&mut doc, (0., 10.), (100., 10.));
    let mut note = MText::new();
    note.value = "VALVE BOX".into();
    note.insertion_point = V::new(60., 22., 0.);
    note.height = 2.5;
    let note = doc.add_entity(EntityType::MText(Box::new(note))).unwrap();
    // The tip is 0.1 from the wall: within a sixteenth of the 2.5 arrow.
    let mut l = leader((30., 0.1), (58., 20.));
    l.annotation_handle = note;
    let l = doc.add_entity(EntityType::Leader(l)).unwrap();
    for out in both(&doc) {
        let placed = records(&out);
        let lead = find(&placed, "LEADER", &hex(l));
        assert_eq!(lead["text"], "VALVE BOX", "{lead}");
        assert_eq!(lead["arrows"], json!([[30, 0.1]]), "{lead}");
        let to = &lead["points_to"][0];
        assert_eq!(to["type"], "LINE", "{lead}");
        assert_eq!(to["handle"], hex(wall), "{lead}");
        let target = find(&placed, "LINE", &hex(wall));
        assert_eq!(target["leaders"][0]["text"], "VALVE BOX", "{target}");
        assert_eq!(target["leaders"][0]["handle"], hex(l), "{target}");
        let text = find(&placed, "MTEXT", &hex(note));
        assert_eq!(text["leader"], hex(l), "{text}");
    }
}

#[test]
fn a_leader_names_nothing_where_two_objects_meet_or_none_is_near() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    line(&mut doc, (0., 0.), (100., 0.));
    line(&mut doc, (30., -50.), (30., 50.));
    // On the corner of both lines.
    let corner = doc
        .add_entity(EntityType::Leader(leader((30.05, 0.05), (50., 20.))))
        .unwrap();
    // 0.3 from the only line near it: past a sixteenth of the 2.5 arrow, as
    // an arrow that ends beyond a line it crosses.
    let short = doc
        .add_entity(EntityType::Leader(leader((70., -0.3), (90., 20.))))
        .unwrap();
    for out in both(&doc) {
        let placed = records(&out);
        for (handle, tip) in [
            (corner, json!([[30.05, 0.05]])),
            (short, json!([[70, -0.3]])),
        ] {
            let lead = find(&placed, "LEADER", &hex(handle));
            assert_eq!(lead["arrows"], tip, "{lead}");
            assert!(lead.get("points_to").is_none(), "{lead}");
        }
        assert!(
            placed
                .iter()
                .filter(|r| r["type"] == "LINE")
                .all(|r| r.get("leaders").is_none()),
            "{placed:?}"
        );
    }
}

#[test]
fn a_multileader_lends_its_text_to_the_circle_it_points_at() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let mut c = Circle::new();
    c.center = V::new(0., 0., 0.);
    c.radius = 10.;
    let hole = doc.add_entity(EntityType::Circle(c)).unwrap();
    let edge = 10. * std::f64::consts::FRAC_1_SQRT_2;
    let mut m = MultiLeader::with_text(
        "MANHOLE 600",
        V::new(30., 30., 0.),
        vec![V::new(edge, edge, 0.), V::new(25., 30., 0.)],
    );
    m.arrowhead_size = 2.5;
    m.context.arrowhead_size = 2.5;
    m.context.text_height = 2.5;
    let m = doc
        .add_entity(EntityType::MultiLeader(Box::new(m)))
        .unwrap();
    for out in both(&doc) {
        let placed = records(&out);
        let lead = find(&placed, "MULTILEADER", &hex(m));
        assert_eq!(lead["points_to"][0]["type"], "CIRCLE", "{lead}");
        let target = find(&placed, "CIRCLE", &hex(hole));
        assert_eq!(target["leaders"][0]["text"], "MANHOLE 600", "{target}");
    }
}

#[test]
fn the_text_at_a_landing_is_the_leaders_text_only_when_it_stands_alone() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let add_text = |doc: &mut CadDocument, value: &str, at: (f64, f64)| {
        let mut t = Text::new();
        t.value = value.into();
        t.insertion_point = V::new(at.0, at.1, 0.);
        t.height = 2.5;
        doc.add_entity(EntityType::Text(t)).unwrap()
    };
    add_text(&mut doc, "PIPE", (51., 19.));
    let alone = doc
        .add_entity(EntityType::Leader(leader((0., 0.), (50., 20.))))
        .unwrap();
    add_text(&mut doc, "INLET", (151., 19.));
    add_text(&mut doc, "OUTLET", (151., 22.));
    let crowded = doc
        .add_entity(EntityType::Leader(leader((100., 0.), (150., 20.))))
        .unwrap();
    // A text 3.5 above the landing: past one text height, as the end of a
    // cut line under the title of a view.
    add_text(&mut doc, "ABOVE", (250., 23.5));
    let below = doc
        .add_entity(EntityType::Leader(leader((200., 0.), (250., 20.))))
        .unwrap();
    // The text of a dimension at the landing belongs to the dimension.
    let mut size = DimensionLinear::new(V::new(320., 0., 0.), V::new(380., 0., 0.));
    size.base.text_middle_point = V::new(352., 21., 0.);
    size.base.set_text_override(Some("4'".into()));
    doc.add_entity(EntityType::Dimension(Box::new(Dimension::Linear(size))))
        .unwrap();
    let measured = doc
        .add_entity(EntityType::Leader(leader((300., -30.), (350., 20.))))
        .unwrap();
    // A field of a block left standing alone is no note.
    let mut field = AttributeDefinition::constant("PART", "00B");
    field.insertion_point = V::new(451., 19., 0.);
    field.height = 2.5;
    doc.add_entity(EntityType::AttributeDefinition(field))
        .unwrap();
    let tagged = doc
        .add_entity(EntityType::Leader(leader((400., -30.), (450., 20.))))
        .unwrap();
    for out in both(&doc) {
        let placed = records(&out);
        assert_eq!(find(&placed, "LEADER", &hex(alone))["text"], "PIPE");
        for h in [crowded, below, measured, tagged] {
            let lead = find(&placed, "LEADER", &hex(h));
            assert!(lead.get("text").is_none(), "{lead}");
        }
    }
}

#[test]
fn a_leader_that_ends_on_a_block_names_its_placement() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let valve = add_block(&mut doc, "VALVE", 0);
    let mut c = Circle::new();
    c.radius = 2.;
    let mut e = EntityType::Circle(c);
    e.common_mut().owner_handle = valve;
    doc.add_entity(e).unwrap();
    let placed_at = doc
        .add_entity(EntityType::Insert(Insert::new(
            "VALVE",
            V::new(100., 100., 0.),
        )))
        .unwrap();
    // On the circle of the block, and in the middle of it, where nothing is drawn.
    let on = doc
        .add_entity(EntityType::Leader(leader((102., 100.), (120., 120.))))
        .unwrap();
    let inside = doc
        .add_entity(EntityType::Leader(leader((100., 100.), (80., 120.))))
        .unwrap();
    for out in both(&doc) {
        let placed = records(&out);
        let to = &find(&placed, "LEADER", &hex(on))["points_to"][0];
        assert_eq!(to["type"], "INSERT", "{to}");
        assert_eq!(to["handle"], hex(placed_at), "{to}");
        assert_eq!(to["block"], "VALVE", "{to}");
        let lead = find(&placed, "LEADER", &hex(inside));
        assert!(lead.get("points_to").is_none(), "{lead}");
    }
}

#[test]
fn a_tip_on_the_curved_edge_of_a_hatch_names_the_hatch_and_not_its_control_points() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    // A filled cap: a quadratic curve from (0, 0) over (10, 5) to (20, 0),
    // whose middle control point stands at (10, 10), closed by a line.
    let mut path = BoundaryPath::new();
    path.add_edge(BoundaryEdge::Spline(SplineEdge {
        degree: 2,
        rational: false,
        periodic: false,
        knots: vec![0., 0., 0., 1., 1., 1.],
        control_points: vec![
            V::new(0., 0., 1.),
            V::new(10., 10., 1.),
            V::new(20., 0., 1.),
        ],
        fit_points: vec![],
        start_tangent: Vector2::new(0., 0.),
        end_tangent: Vector2::new(0., 0.),
    }));
    path.add_edge(BoundaryEdge::Line(LineEdge {
        start: Vector2::new(20., 0.),
        end: Vector2::new(0., 0.),
    }));
    let mut cap = Hatch::solid();
    cap.add_path(path);
    let cap = doc.add_entity(EntityType::Hatch(Box::new(cap))).unwrap();
    // Just above the top of the curve, outside the filled area.
    let on = doc
        .add_entity(EntityType::Leader(leader((10., 5.1), (30., 20.))))
        .unwrap();
    // At the middle control point, where nothing is drawn.
    let off = doc
        .add_entity(EntityType::Leader(leader((10., 9.8), (-10., 20.))))
        .unwrap();
    for out in both(&doc) {
        let placed = records(&out);
        let to = &find(&placed, "LEADER", &hex(on))["points_to"][0];
        assert_eq!(to["type"], "HATCH", "{to}");
        assert_eq!(to["handle"], hex(cap), "{to}");
        let lead = find(&placed, "LEADER", &hex(off));
        assert!(lead.get("points_to").is_none(), "{lead}");
    }
}

#[test]
fn a_tip_in_a_hole_of_a_hatch_meets_it_only_where_its_style_fills() {
    // Three squares in each other, 60, 40 and 20 wide, around (x, 0); the
    // arrows end 25, 15 and 5 from the middle, between them.
    let square = |x: f64, half: f64| {
        let corners = [(-half, -half), (half, -half), (half, half), (-half, half)];
        let mut path = BoundaryPath::new();
        path.add_edge(BoundaryEdge::Polyline(PolylineEdge::new(
            corners
                .iter()
                .map(|(dx, dy)| Vector2::new(x + dx, *dy))
                .collect(),
            true,
        )));
        path
    };
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let mut cases = vec![];
    for (k, style) in [
        HatchStyleType::Normal,
        HatchStyleType::Outer,
        HatchStyleType::Ignore,
    ]
    .into_iter()
    .enumerate()
    {
        let x = 200. * k as f64;
        let mut hatch = Hatch::solid();
        hatch.style = style;
        for half in [30., 20., 10.] {
            hatch.add_path(square(x, half));
        }
        let h = doc.add_entity(EntityType::Hatch(Box::new(hatch))).unwrap();
        let tips: Vec<Handle> = [25., 15., 5.]
            .into_iter()
            .map(|d| {
                doc.add_entity(EntityType::Leader(leader((x + d, 0.), (x + 50., 50.))))
                    .unwrap()
            })
            .collect();
        cases.push((style, h, tips));
    }
    for out in both(&doc) {
        let placed = records(&out);
        for (style, h, tips) in &cases {
            // Filled in the outer band, the inner square or both, by style.
            let filled = match style {
                HatchStyleType::Normal => [true, false, true],
                HatchStyleType::Outer => [true, false, false],
                HatchStyleType::Ignore => [true, true, true],
            };
            for (tip, filled) in tips.iter().zip(filled) {
                let lead = find(&placed, "LEADER", &hex(*tip));
                match lead.get("points_to") {
                    Some(to) => {
                        assert!(filled, "{style:?} {lead}");
                        assert_eq!(to[0]["handle"], hex(*h), "{lead}");
                    }
                    None => assert!(!filled, "{style:?} {lead}"),
                }
            }
        }
    }
}

#[test]
fn a_wipeout_leaves_a_tip_inside_it_unnamed_and_one_beside_it_named() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let wall = line(&mut doc, (0., 0.), (100., 0.));
    // A rectangle over the wall from 40 to 60, and a triangle from 70 to 90
    // whose slanted side runs from (70, -5) to (90, 5).
    let square = Wipeout::from_corners(V::new(40., -5., 0.), V::new(60., 5., 0.));
    doc.add_entity(EntityType::Wipeout(square)).unwrap();
    let triangle = Wipeout::polygonal(
        &[
            Vector2::new(70., -5.),
            Vector2::new(90., -5.),
            Vector2::new(90., 5.),
        ],
        0.,
    );
    doc.add_entity(EntityType::Wipeout(triangle)).unwrap();
    let mut add = |tip: (f64, f64)| {
        doc.add_entity(EntityType::Leader(leader(tip, (tip.0, 30.))))
            .unwrap()
    };
    // Under the masks: inside the rectangle and inside the triangle.
    let hidden = [add((50., 0.1)), add((85., 0.1))];
    // Beside them: within reach of the rectangle's edge, and inside the
    // triangle's extent but above its slanted side.
    let seen = [add((39.9, 0.1)), add((75., 0.1))];
    for out in both(&doc) {
        let placed = records(&out);
        for h in hidden {
            let lead = find(&placed, "LEADER", &hex(h));
            assert!(lead.get("points_to").is_none(), "{lead}");
        }
        for h in seen {
            let to = &find(&placed, "LEADER", &hex(h))["points_to"][0];
            assert_eq!(to["handle"], hex(wall), "{to}");
        }
    }
}

#[test]
fn a_leader_that_ends_on_a_line_of_a_drawn_table_names_the_table() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let grid = add_block(&mut doc, "*T1", 0);
    for (a, b) in [
        ((0., 0.), (50., 0.)),
        ((0., 10.), (50., 10.)),
        ((0., 20.), (50., 20.)),
        ((0., 0.), (0., 20.)),
        ((50., 0.), (50., 20.)),
    ] {
        let mut e = EntityType::Line(Line::from_points(
            V::new(a.0, a.1, 0.),
            V::new(b.0, b.1, 0.),
        ));
        e.common_mut().owner_handle = grid;
        doc.add_entity(e).unwrap();
    }
    let mut table = Table::new(V::new(100., 100., 0.), 2, 1);
    table.block_name = "*T1".into();
    table.block_record_handle = Some(grid);
    let table = doc.add_entity(EntityType::Table(Box::new(table))).unwrap();
    // On the line between the rows, and inside a cell where nothing is drawn.
    let on = doc
        .add_entity(EntityType::Leader(leader((120., 110.1), (140., 140.))))
        .unwrap();
    let inside = doc
        .add_entity(EntityType::Leader(leader((120., 105.), (80., 140.))))
        .unwrap();
    for out in both(&doc) {
        let placed = records(&out);
        let to = &find(&placed, "LEADER", &hex(on))["points_to"][0];
        assert_eq!(to["handle"], hex(table), "{to}");
        let lead = find(&placed, "LEADER", &hex(inside));
        assert!(lead.get("points_to").is_none(), "{lead}");
    }
}

#[test]
fn a_line_drawn_under_the_leaders_own_shaft_is_part_of_the_callout() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    // A line that ends at the tip and runs back under the shaft.
    line(&mut doc, (0., 0.), (50., 0.));
    let along = doc
        .add_entity(EntityType::Leader(leader((50., 0.), (20., 0.))))
        .unwrap();
    // A line that starts at the tip and runs away from the leader.
    let away = line(&mut doc, (100., 0.), (150., 0.));
    let ahead = doc
        .add_entity(EntityType::Leader(leader((100., 0.), (80., 0.))))
        .unwrap();
    // A filled square whose fill holds the tip and the shaft alike.
    let mut path = BoundaryPath::new();
    for (a, b) in [
        ((200., 0.), (260., 0.)),
        ((260., 0.), (260., 60.)),
        ((260., 60.), (200., 60.)),
        ((200., 60.), (200., 0.)),
    ] {
        path.add_edge(BoundaryEdge::Line(LineEdge {
            start: Vector2::new(a.0, a.1),
            end: Vector2::new(b.0, b.1),
        }));
    }
    let mut square = Hatch::solid();
    square.add_path(path);
    let square = doc.add_entity(EntityType::Hatch(Box::new(square))).unwrap();
    let into = doc
        .add_entity(EntityType::Leader(leader((230., 30.), (300., 90.))))
        .unwrap();
    // A tip inside it, 1 below its top side, which crosses the arrowhead
    // halfway along: the side runs across the shaft, not under it.
    let across = doc
        .add_entity(EntityType::Leader(leader((230., 59.), (240., 80.))))
        .unwrap();
    // A circle that touches the square's right side, met there by an arrow
    // that crosses the square: the side and the circle both pass the tip,
    // and a fill under the shaft does not make the side part of the callout.
    let mut touching = Circle::new();
    touching.center = V::new(270., 30., 0.);
    touching.radius = 10.;
    doc.add_entity(EntityType::Circle(touching)).unwrap();
    let crossing = doc
        .add_entity(EntityType::Leader(leader((260., 30.), (230., 30.))))
        .unwrap();
    for out in both(&doc) {
        let placed = records(&out);
        for h in [along, crossing] {
            let lead = find(&placed, "LEADER", &hex(h));
            assert!(lead.get("points_to").is_none(), "{lead}");
        }
        let to = &find(&placed, "LEADER", &hex(ahead))["points_to"][0];
        assert_eq!(to["handle"], hex(away), "{to}");
        for h in [into, across] {
            let to = &find(&placed, "LEADER", &hex(h))["points_to"][0];
            assert_eq!(to["handle"], hex(square), "{to}");
        }
    }
}

#[test]
fn a_text_without_a_known_place_stands_nowhere() {
    // A file can hold a place that is not a number, and such a text reads at
    // the origin. The writers here store 0 instead, so the drawing is read as
    // it stands, unwritten. An arrow ends there in one drawing and a leader
    // lands there in the other.
    for (tip, landing) in [((0., 0.), (20., 20.)), ((-20., -20.), (0., 0.))] {
        let mut doc = CadDocument::with_version(DxfVersion::AC1032);
        let mut lost = Text::new();
        lost.value = "LOST".into();
        lost.insertion_point = V::new(f64::NAN, f64::NAN, 0.);
        lost.height = 2.5;
        doc.add_entity(EntityType::Text(lost)).unwrap();
        let h = doc
            .add_entity(EntityType::Leader(leader(tip, landing)))
            .unwrap();
        let mut out = Builder::new(
            std::path::Path::new("lost"),
            Format::Dwg,
            &[],
            Default::default(),
        )
        .unwrap();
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
        read_document(&mut out, &doc, &stats, read).unwrap();
        let placed = records(&out);
        assert!(
            placed
                .iter()
                .any(|r| r["type"] == "TEXT" && r["text"] == "LOST"),
            "{placed:?}"
        );
        let lead = find(&placed, "LEADER", &hex(h));
        assert!(lead.get("points_to").is_none(), "{lead}");
        assert!(lead.get("text").is_none(), "{lead}");
    }
}
