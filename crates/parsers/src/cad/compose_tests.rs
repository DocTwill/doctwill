//! A drawing read the way a person meets it: each view under its name, long
//! numbered notes whole and in order.
use super::{
    assembly_tests::{add_block, read, reading},
    *,
};
use acadrust::{
    DxfWriter,
    entities::{Line, MText, Text, Viewport},
    types::DxfVersion,
};

fn text_at(value: &str, x: f64, y: f64, height: f64) -> EntityType {
    let mut text = Text::with_value(value, V::new(x, y, 0.));
    text.height = height;
    EntityType::Text(text)
}

fn line(a: (f64, f64), b: (f64, f64)) -> EntityType {
    EntityType::Line(Line::from_points(
        V::new(a.0, a.1, 0.),
        V::new(b.0, b.1, 0.),
    ))
}

fn notes(value: &str) -> EntityType {
    let mut text = MText::with_value(value, V::ZERO);
    text.height = 2.5;
    EntityType::MText(Box::new(text))
}

fn compose(entities: Vec<EntityType>) -> Builder {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    for entity in entities {
        doc.add_entity(entity).unwrap();
    }
    read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap())
}

/// Two drawn views with labels and a larger title under each, in a border.
fn views(gap: f64) -> Vec<EntityType> {
    let mut drawn = vec![];
    let views = [
        (0., "SECTION A-A", ["ROCK", "SOIL"]),
        (100. + gap, "PLAN VIEW", ["INLET", "CURB"]),
    ];
    for (x, title, labels) in views {
        drawn.push(line((x, 20.), (x + 100., 20.)));
        drawn.push(line((x, 20.), (x + 100., 60.)));
        drawn.push(text_at(labels[0], x + 10., 64., 2.5));
        drawn.push(text_at(labels[1], x + 60., 24., 2.5));
        drawn.push(text_at(title, x + 30., 10., 5.));
    }
    let right = 220. + gap;
    let corners = [(-20., -20.), (right, -20.), (right, 120.), (-20., 120.)];
    for k in 0..4 {
        drawn.push(line(corners[k], corners[(k + 1) % 4]));
    }
    drawn
}

#[test]
fn a_view_is_read_under_its_name() {
    let content = compose(views(200.)).doc.content;
    let section = content.find("## Model space: SECTION A-A\n").unwrap();
    let plan = content.find("## Model space: PLAN VIEW\n").unwrap();
    let at = |label: &str| content.find(&format!("\n{label}\n")).unwrap();
    assert!(section < at("ROCK") && at("ROCK") < at("SOIL") && at("SOIL") < plan);
    assert!(plan < at("INLET") && at("INLET") < at("CURB"));
    // Views closer than three text heights are one area, named by neither
    // title alone: both titles are equally tall.
    let content = compose(views(5.)).doc.content;
    assert!(!content.contains("## Model space: SECTION A-A"));
    assert!(content.contains("## Model space texts"));
}

#[test]
fn a_text_as_tall_as_the_rest_names_nothing() {
    let drawn = vec![
        line((0., 20.), (100., 60.)),
        text_at("ROCK", 10., 64., 2.5),
        text_at("SOIL", 60., 24., 2.5),
        text_at("SECTION B-B", 30., 12., 2.5),
    ];
    let content = compose(drawn).doc.content;
    assert!(content.contains("## Model space texts\n"), "{content}");
}

#[test]
fn long_numbered_notes_are_split_whole_and_in_order() {
    let body = "Keep the basin free of debris and inspect it after each storm. ".repeat(4);
    let list: Vec<String> = (1..=9).map(|n| format!("{n}. {}", body.trim())).collect();
    let out = compose(vec![notes(&format!(
        "GENERAL NOTES:\\P{}",
        list.join("\\P")
    ))]);
    let content = &out.doc.content;
    let head = content.find("## Model space: GENERAL NOTES\n").unwrap();
    let first = content.find("### GENERAL NOTES, notes 1–3\n").unwrap();
    let second = content.find("### GENERAL NOTES, notes 4–6\n").unwrap();
    let third = content.find("### GENERAL NOTES, notes 7–9\n").unwrap();
    assert!(head < first && first < second && second < third);
    // Every note is one text, whole, and the notes keep their order.
    assert_eq!(reading(&out), list);
    // A short list stays with the texts of its area, each note a line.
    let out = compose(vec![notes("NOTES:\\P1. Rock 3/4 in.\\P2. Liner 30 mil")]);
    assert_eq!(
        reading(&out),
        ["NOTES:", "1. Rock 3/4 in.", "2. Liner 30 mil"]
    );
    assert!(out.doc.content.contains("## Model space texts\n"));
    // Without a head line the notes are named as notes.
    let out = compose(vec![notes(&list.join("\\P"))]);
    let content = &out.doc.content;
    assert!(content.contains("## Model space: Notes\n"), "{content}");
    assert!(content.contains("### Notes 1–3\n"), "{content}");
}

/// A view on a sheet, 100 × 100 at `centre`, showing the model around `model` at full size.
fn view(id: i16, centre: f64, model: f64) -> EntityType {
    let mut view = Viewport::new();
    view.id = id;
    (view.width, view.height, view.view_height) = (100., 100., 100.);
    view.center = V::new(centre, 0., 0.);
    view.view_center = V::new(model, 0., 0.);
    EntityType::Viewport(Box::new(view))
}

#[test]
fn each_view_on_a_sheet_is_read_as_its_own_area() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    for (x, title, labels) in [
        (0., "PLAN VIEW", ["INLET", "CURB"]),
        (1000., "SECTION A-A", ["ROCK", "SOIL"]),
    ] {
        doc.add_entity(text_at(title, x - 20., -40., 5.)).unwrap();
        doc.add_entity(text_at(labels[0], x - 30., 30., 2.5))
            .unwrap();
        doc.add_entity(text_at(labels[1], x + 10., 0., 2.5))
            .unwrap();
    }
    // The views touch: no empty band parts them on the sheet.
    for entity in [view(2, 0., 0.), view(3, 100., 1000.)] {
        doc.add_paper_space_entity(entity).unwrap();
    }
    let content = read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap())
        .doc
        .content;
    let plan = content
        .find("## Sheet Layout1: PLAN VIEW\n")
        .unwrap_or_else(|| panic!("{content}"));
    let section = content.find("## Sheet Layout1: SECTION A-A\n").unwrap();
    let at = |label: &str| content.find(&format!("\n{label}\n")).unwrap();
    assert!(
        plan < at("INLET") && at("CURB") < section && section < at("ROCK"),
        "{content}"
    );
    // One view alone is not named: the sheet heading says where its texts are.
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    doc.add_entity(text_at("PLAN VIEW", -20., -40., 5.))
        .unwrap();
    doc.add_entity(text_at("INLET", -30., 30., 2.5)).unwrap();
    doc.add_paper_space_entity(view(2, 0., 0.)).unwrap();
    let content = read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap())
        .doc
        .content;
    assert!(
        !content.contains("## Sheet Layout1: PLAN VIEW"),
        "{content}"
    );
}

#[test]
fn hostile_drawings_stay_bounded() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    // Blocks in blocks, 80 deep, each drawing one line.
    let mut parent = None;
    for k in 0..80 {
        let id = add_block(&mut doc, &format!("B{k}"), 0);
        if let Some(owner) = parent {
            let mut child = Insert::new(format!("B{k}"), V::new(1., 0., 0.));
            child.common.owner_handle = owner;
            doc.add_entity(EntityType::Insert(child)).unwrap();
        }
        let mut drawn = Line::from_points(V::ZERO, V::new(1., 1., 0.));
        drawn.common.owner_handle = id;
        doc.add_entity(EntityType::Line(drawn)).unwrap();
        parent = Some(id);
    }
    doc.add_entity(EntityType::Insert(Insert::new("B0", V::ZERO)))
        .unwrap();
    // An array of 10,000 × 10,000 placements.
    let mut grid = Insert::new("B79", V::ZERO);
    (grid.row_count, grid.column_count) = (10_000, 10_000);
    (grid.row_spacing, grid.column_spacing) = (1., 1.);
    doc.add_entity(EntityType::Insert(grid)).unwrap();
    // Texts on one place, and objects at the end of the range of numbers.
    for k in 0..2_000 {
        doc.add_entity(text_at(&format!("T{k}"), 5., 5., 2.5))
            .unwrap();
    }
    for v in [1e300, -1e300, f64::MAX] {
        doc.add_entity(line((v, v), (-v, v))).unwrap();
        doc.add_entity(text_at("FAR", v, v, 2.5)).unwrap();
    }
    for k in 0..20_000 {
        doc.add_entity(line((k as f64, 0.), (k as f64, 1.)))
            .unwrap();
    }
    let out = read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap());
    let warnings = out.doc.warnings.join("\n");
    assert!(
        warnings.contains("Recursive or excessively deep block"),
        "{warnings}"
    );
    assert!(
        warnings.contains("10000 × 10000 placements is recorded once"),
        "{warnings}"
    );
    let content = &out.doc.content;
    assert!(content.contains("## Model space"));
    // Every stacked text is read once, in the order of the file.
    let texts = reading(&out);
    let stacked: Vec<&String> = texts.iter().filter(|t| t.starts_with('T')).collect();
    assert_eq!(stacked.len(), 2_000);
    assert_eq!(stacked[0], "T0");
    // No size is stated for a block nested past the depth that is measured.
    assert!(!content.contains("Block B0: size"), "{content}");
    assert!(content.contains("Block B79: size 1 × 1;"), "{content}");
}

#[test]
fn objects_past_the_bound_are_counted_not_kept() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    for k in 0..OBJECTS + 10 {
        let x = k as f64;
        doc.add_entity(line((x, 0.), (x, 2.))).unwrap();
    }
    doc.add_entity(text_at("LAST TEXT", 0., 5., 2.5)).unwrap();
    let out = read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap());
    let warnings = out.doc.warnings.join("\n");
    assert!(
        warnings.contains("11 objects past the first 100000 are counted, not listed"),
        "{warnings}"
    );
    let content = &out.doc.content;
    // The counts and lengths hold every object.
    let all = OBJECTS + 11;
    assert!(
        content.contains(&format!("Objects: {all} placed")),
        "{content}"
    );
    let total = 2 * (OBJECTS + 10);
    assert!(
        content.contains(&format!("total length {total}")),
        "{content}"
    );
    let cad = out.doc.cad.as_ref().unwrap();
    assert_eq!(cad["occurrences"].as_array().unwrap().len(), OBJECTS);
    assert!(cad["native"].is_null());
    assert_eq!(cad["partial"], true);
}

/// A sheet border of 200 × 100 with a parts list of 3 × 3 places, ruled by
/// lines, in its upper right corner and a circle in the drawing.
pub(super) fn parts_list() -> Vec<EntityType> {
    let mut drawn = vec![
        line((0., 0.), (200., 0.)),
        line((200., 0.), (200., 100.)),
        line((200., 100.), (0., 100.)),
        line((0., 100.), (0., 0.)),
    ];
    for k in 0..4 {
        let y = 100. - 8. * k as f64;
        drawn.push(line((140., y), (200., y)));
    }
    for x in [140., 155., 185.] {
        drawn.push(line((x, 100.), (x, 76.)));
    }
    let rows = [
        ["ITEM", "PART", "QTY"],
        ["1", "FLANGE", "2"],
        ["2", "GASKET", "4"],
    ];
    for (r, row) in rows.iter().enumerate() {
        let y = 100. - 8. * r as f64 - 6.;
        for (x, value) in [141., 156., 186.].iter().zip(row) {
            drawn.push(text_at(value, *x, y, 2.5));
        }
    }
    drawn.push(EntityType::Circle(
        acadrust::entities::Circle::from_center_radius(V::new(50., 50., 0.), 20.),
    ));
    drawn.push(text_at("PUMP DETAIL", 30., 20., 2.5));
    drawn
}

#[test]
fn a_list_ruled_with_lines_is_read_as_a_table() {
    let out = compose(parts_list());
    let content = &out.doc.content;
    assert!(
        content.contains("Table drawn with lines: 3 rows, 3 columns."),
        "{content}"
    );
    assert_eq!(out.doc.tables.len(), 1, "{content}");
    let table = serde_json::to_value(&out.doc.tables[0]).unwrap();
    assert_eq!(table["rows"], 3, "{table}");
    assert_eq!(table["columns"], 3, "{table}");
    for cell in ["ITEM", "FLANGE", "GASKET"] {
        assert!(content.contains(&format!("| {cell} ")), "{content}");
    }
    // The texts of the list are read in the table, not again on their own.
    assert!(!content.lines().any(|l| l.trim() == "FLANGE"), "{content}");
    assert!(content.contains("PUMP DETAIL"));
    // Each text leads to its table and cell.
    let cad = out.doc.cad.as_ref().unwrap();
    let flange = cad["occurrences"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| {
            o["world"]["position"]
                .as_array()
                .is_some_and(|p| p[0] == 156. && p[1] == 86.)
        })
        .unwrap();
    assert_eq!(flange["table_index"], 0);
    assert_eq!(flange["table_cells"], json!([[2, 2]]));
}

#[test]
fn places_that_each_hold_a_drawing_are_no_table() {
    // Rooms rather than a list: something is drawn in every place.
    let mut drawn = parts_list();
    for x in [147., 170., 192.] {
        for y in [96., 88., 80.] {
            drawn.push(EntityType::Circle(
                acadrust::entities::Circle::from_center_radius(V::new(x, y, 0.), 1.),
            ));
        }
    }
    let out = compose(drawn);
    let content = &out.doc.content;
    assert!(!content.contains("Table drawn with lines"), "{content}");
    assert!(out.doc.tables.is_empty());
    assert!(content.lines().any(|l| l.trim() == "FLANGE"), "{content}");
}

#[test]
fn the_short_fields_of_the_title_block_name_the_drawing() {
    // A title block of two rows: the title over both columns, then the
    // number and the revision; a note outside it.
    let mut drawn = vec![
        line((100., 0.), (160., 0.)),
        line((100., 10.), (160., 10.)),
        line((100., 25.), (160., 25.)),
        line((100., 0.), (100., 25.)),
        line((160., 0.), (160., 25.)),
        line((130., 0.), (130., 10.)),
    ];
    drawn.push(text_at("PUMP HOUSE", 105., 15., 5.));
    drawn.push(text_at("DWG NO: P-101", 101., 4., 2.));
    drawn.push(text_at("REV: 2", 131., 4., 2.));
    drawn.push(text_at("SEE NOTE 4 FOR THE PIPE BEDDING", 0., 60., 2.));
    let out = compose(drawn);
    let content = &out.doc.content;
    // The largest texts first, then the fields of the title block.
    let title = content.lines().next().unwrap();
    assert_eq!(
        title,
        "# PUMP HOUSE · SEE NOTE 4 FOR THE PIPE BEDDING · DWG NO: P-101 · REV: 2"
    );
}

#[test]
fn a_column_of_values_in_one_ruled_row_is_read_line_by_line() {
    // A conversion table: a ruled header, then one ruled row whose places
    // hold a value on each line, as drawn without rules between them.
    let mut drawn = vec![
        line((0., 0.), (40., 0.)),
        line((0., 30.), (40., 30.)),
        line((0., 36.), (40., 36.)),
        line((0., 0.), (0., 36.)),
        line((20., 0.), (20., 36.)),
        line((40., 0.), (40., 36.)),
    ];
    drawn.push(text_at("mm", 2., 32., 2.));
    drawn.push(text_at("inch", 22., 32., 2.));
    for (k, (mm, inch)) in [("0.05", ".002"), ("0.09", ".003"), ("0.13", ".005")]
        .iter()
        .enumerate()
    {
        let y = 25. - 8. * k as f64;
        drawn.push(text_at(mm, 2., y, 2.));
        drawn.push(text_at(inch, 22., y, 2.));
    }
    drawn.push(EntityType::Circle(
        acadrust::entities::Circle::from_center_radius(V::new(100., 100., 0.), 30.),
    ));
    let out = compose(drawn);
    assert_eq!(out.doc.tables.len(), 1, "{}", out.doc.content);
    let table = serde_json::to_value(&out.doc.tables[0]).unwrap();
    assert_eq!(table["rows"], 4, "{table}");
    assert_eq!(table["columns"], 2, "{table}");
    let content = &out.doc.content;
    assert!(content.contains("| 0.09 | .003 |"), "{content}");
    assert!(!content.contains("Merged"), "{content}");
}
