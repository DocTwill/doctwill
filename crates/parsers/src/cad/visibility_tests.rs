//! What a drawing hides stays hidden in every statement of its text, and
//! what a view shows is counted where it is shown.
use super::{assembly_tests::add_block, assembly_tests::read, *};
use acadrust::{
    DwgWriter, DxfWriter, Handle, Layer,
    entities::{AttributeDefinition, Line, LwPolyline, Text, Viewport},
    types::DxfVersion,
};
use std::collections::BTreeMap;

fn both(doc: &CadDocument) -> [Builder; 2] {
    [
        (Format::Dxf, DxfWriter::new(doc).write_to_vec().unwrap()),
        (Format::Dwg, DwgWriter::write_to_vec(doc).unwrap()),
    ]
    .map(|(format, data)| read(format, data))
}

fn layered(mut e: EntityType, layer: &str, owner: Option<Handle>) -> EntityType {
    e.common_mut().layer = layer.into();
    if let Some(owner) = owner {
        e.common_mut().owner_handle = owner;
    }
    e
}

fn text(value: &str, x: f64) -> EntityType {
    let mut t = Text::with_value(value, V::new(x, 0., 0.));
    t.height = 2.5;
    EntityType::Text(t)
}

fn line(a: (f64, f64), b: (f64, f64)) -> EntityType {
    EntityType::Line(Line::from_points(
        V::new(a.0, a.1, 0.),
        V::new(b.0, b.1, 0.),
    ))
}

fn rectangle(w: f64, h: f64) -> EntityType {
    let mut p = LwPolyline::new();
    for (x, y) in [(0., 0.), (w, 0.), (w, h), (0., h)] {
        p.add_point(acadrust::types::Vector2::new(x, y));
    }
    p.is_closed = true;
    EntityType::LwPolyline(p)
}

fn insert(name: &str, layer: &str, owner: Option<Handle>) -> EntityType {
    layered(EntityType::Insert(Insert::new(name, V::ZERO)), layer, owner)
}

/// A drawing with the layers OFF (off), FROZEN (frozen) and PLAIN.
fn layers() -> CadDocument {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    for (name, off, frozen) in [
        ("OFF", true, false),
        ("FROZEN", false, true),
        ("PLAIN", false, false),
    ] {
        let mut layer = Layer::new(name);
        layer.flags.off = off;
        layer.flags.frozen = frozen;
        doc.layers.add(layer).unwrap();
    }
    doc
}

/// One shown text, and each kind of hiding: the object's own flag, a layer
/// that is off, a frozen layer and an invisible attribute definition.
fn fill(doc: &mut CadDocument, owner: Option<Handle>, tag: &str) {
    let add = |doc: &mut CadDocument, e: EntityType| {
        doc.add_entity(e).unwrap();
    };
    add(doc, layered(text(&format!("SEEN{tag}"), 0.), "0", owner));
    let mut flagged = layered(text(&format!("FLAGGED{tag}"), 10.), "0", owner);
    flagged.common_mut().invisible = true;
    add(doc, flagged);
    add(
        doc,
        layered(text(&format!("SWITCHED{tag}"), 20.), "OFF", owner),
    );
    add(
        doc,
        layered(text(&format!("THAWLESS{tag}"), 30.), "FROZEN", owner),
    );
    let mut attribute = AttributeDefinition::new(
        format!("COST{tag}"),
        format!("ASKED{tag}"),
        format!("PRICE{tag}"),
    );
    attribute.flags.invisible = true;
    add(
        doc,
        layered(EntityType::AttributeDefinition(attribute), "0", owner),
    );
    // A frozen outline is neither a closed shape nor part of a size.
    add(doc, layered(rectangle(7., 3.), "FROZEN", owner));
    add(doc, layered(line((0., 0.), (2., 1.)), "0", owner));
}

const HIDDEN: [&str; 6] = ["FLAGGED", "SWITCHED", "THAWLESS", "COST", "ASKED", "PRICE"];

fn assert_hidden(content: &str, tags: &[&str]) {
    for tag in tags {
        for word in HIDDEN {
            let word = format!("{word}{tag}");
            assert!(!content.contains(&word), "{word} is read out:\n{content}");
        }
    }
}

#[test]
fn hidden_objects_are_read_nowhere_at_the_top_inside_blocks_or_nested() {
    let mut doc = layers();
    let part = add_block(&mut doc, "PART", 0);
    fill(&mut doc, Some(part), "P");
    // NEST places PART; SHELL is placed only on a layer that is off, and
    // places CORE, which nothing else places.
    let nest = add_block(&mut doc, "NEST", 0);
    doc.add_entity(insert("PART", "0", Some(nest))).unwrap();
    let shell = add_block(&mut doc, "SHELL", 0);
    doc.add_entity(layered(text("SHELLTEXT", 0.), "0", Some(shell)))
        .unwrap();
    doc.add_entity(insert("CORE", "0", Some(shell))).unwrap();
    let core = add_block(&mut doc, "CORE", 0);
    doc.add_entity(layered(text("CORETEXT", 0.), "0", Some(core)))
        .unwrap();
    // A placement on a frozen layer hides a block that is shown elsewhere.
    doc.add_entity(insert("PART", "FROZEN", None)).unwrap();
    doc.add_entity(insert("PART", "PLAIN", None)).unwrap();
    doc.add_entity(insert("NEST", "PLAIN", None)).unwrap();
    doc.add_entity(insert("SHELL", "OFF", None)).unwrap();
    fill(&mut doc, None, "T");
    for out in both(&doc) {
        let content = &out.doc.content;
        assert_hidden(content, &["P", "T"]);
        for word in ["SHELLTEXT", "CORETEXT"] {
            assert!(!content.contains(word), "{word} is read out:\n{content}");
        }
        assert!(content.contains("SEENP") && content.contains("SEENT"));
        // Top level: two placements and two objects of `fill` are shown.
        // Inside: PART twice (a text and a line each) and NEST's placement.
        assert!(
            content.contains(
                "Objects: 9 placed, 4 of them top-level and shown, 5 inside blocks; 7 top-level objects hidden."
            ),
            "{content}"
        );
        assert!(
            content.contains("Block PART: size 2 × 1; 2 placements, top-level Model: 1; 7 objects stored directly, 5 of them hidden; shown: LINE 1, TEXT 1; base point"),
            "{content}"
        );
        assert!(!content.contains("closed shapes"), "{content}");
        assert!(!content.contains("attribute tags"), "{content}");
        assert!(
            content.contains(
                "Block SHELL: placed only where it is hidden; 2 objects stored directly, none shown;"
            ),
            "{content}"
        );
        assert!(
            content.contains(
                "Block CORE: placed only where it is hidden; 1 objects stored directly, none shown;"
            ),
            "{content}"
        );
        // The native objects keep everything.
        let cad = out.doc.cad.as_ref().unwrap().to_string();
        assert!(cad.contains("FLAGGEDP") && cad.contains("SHELLTEXT"));
    }
}

#[test]
fn a_drawing_that_places_nothing_has_an_overview_and_shows_no_hidden_member() {
    let mut doc = layers();
    let library = add_block(&mut doc, "LIBRARY", 0);
    fill(&mut doc, Some(library), "L");
    let mut tag = AttributeDefinition::new("REVISION".into(), String::new(), "A".into());
    tag.common.owner_handle = library;
    doc.add_entity(EntityType::AttributeDefinition(tag))
        .unwrap();
    doc.add_entity(layered(text("%%uSCALE 1:50", 0.), "0", Some(library)))
        .unwrap();
    for out in both(&doc) {
        let content = &out.doc.content;
        assert_hidden(content, &["L"]);
        assert!(content.contains("Layouts: "), "{content}");
        assert!(content.contains("Model (model space, 0 top-level objects)"));
        assert!(
            content.contains("Block LIBRARY: size 2 × 1; 0 placements; 9 objects stored directly, 5 of them hidden; shown: TEXT 2, ATTDEF 1, LINE 1; base point"),
            "{content}"
        );
        assert!(content.contains("attribute tags REVISION."), "{content}");
        assert!(content.contains(r#""shown":"SCALE 1:50""#), "{content}");
        assert!(out.doc.warnings.is_empty(), "{:?}", out.doc.warnings);
    }
}

fn port(id: i16, centre: f64, layer: &str) -> Viewport {
    let mut view = Viewport::new();
    view.id = id;
    (view.width, view.height, view.view_height) = (7.5, 9., 216.);
    view.view_center = V::new(centre, 0., 0.);
    view.common.layer = layer.into();
    view
}

#[test]
fn each_view_counts_what_it_shows_and_a_hidden_border_still_shows_the_model() {
    let mut doc = layers();
    doc.add_entity(text("NEAR", 0.)).unwrap();
    doc.add_entity(text("FAR", 1000.)).unwrap();
    // Viewport 1 is the sheet itself; the writers number viewports in order.
    let views = [
        (1, 0., "0"),
        (2, 0., "0"),
        (3, 0., "0"),
        (4, 1000., "OFF"),
        (5, 2000., "FROZEN"),
    ];
    for (id, centre, layer) in views {
        let view = EntityType::Viewport(Box::new(port(id, centre, layer)));
        doc.add_paper_space_entity(view).unwrap();
    }
    let mut sizeless = Viewport::new();
    sizeless.id = 6;
    (sizeless.width, sizeless.height, sizeless.view_height) = (0., 0., 0.);
    doc.add_paper_space_entity(EntityType::Viewport(Box::new(sizeless)))
        .unwrap();
    for out in both(&doc) {
        let content = &out.doc.content;
        let view = |id: i16| {
            let at = content.find(&format!("View {id} (handle ")).unwrap();
            content[at..].lines().next().unwrap().to_owned()
        };
        assert!(
            view(2).ends_with("and 1 model texts in that area."),
            "{}",
            view(2)
        );
        assert!(
            view(3).ends_with("and 1 model texts in that area, read on view 2 of this sheet."),
            "{}",
            view(3)
        );
        assert!(
            view(4).contains("7.5 × 9, its border hidden; it shows model x 910 to 1090")
                && view(4).ends_with("and 1 model texts in that area."),
            "{}",
            view(4)
        );
        assert!(view(5).contains("its border hidden; it shows model x 1910 to 2090"));
        assert!(
            view(6).ends_with(
                "centre (0, 0) on the sheet, 0 × 0; the model area it shows is not stated because the view has no size."
            ),
            "{}",
            view(6)
        );
        assert!(!content.contains("scale 0"), "{content}");
        // Both texts are read on the sheet; none is left outside the views.
        assert!(!content.contains("outside the views"), "{content}");
        assert_eq!(content.matches("\nFAR\n").count(), 1, "{content}");
    }
}

/// A sheet with its own viewport 1, which shows the sheet itself.
fn sheet() -> CadDocument {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    doc.add_paper_space_entity(EntityType::Viewport(Box::new(port(1, 0., "0"))))
        .unwrap();
    doc
}

/// A view of the model `half` units around `x` each way, as drawn by `port`.
fn wide(id: i16, x: f64, half: f64) -> EntityType {
    let mut view = port(id, x, "0");
    view.view_height = half * 2.;
    view.width = view.height * half / view.view_height * 2.;
    EntityType::Viewport(Box::new(view))
}

#[test]
fn a_view_whose_texts_are_read_in_many_places_counts_them_without_naming_them() {
    // Each text is read in the small view that shows it first; the wide view
    // last shows them all.
    for (small, named) in [(18, false), (16, true)] {
        let mut doc = sheet();
        for k in 0..small {
            let x = 1000. * f64::from(k);
            doc.add_entity(text(&format!("PIER {k}"), x)).unwrap();
            doc.add_paper_space_entity(wide(k as i16 + 2, x, 90.))
                .unwrap();
        }
        doc.add_paper_space_entity(wide(small as i16 + 2, 9000., 20_000.))
            .unwrap();
        let out = read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap());
        let content = &out.doc.content;
        let at = content
            .find(&format!("View {} (handle ", small + 2))
            .unwrap();
        let line = content[at..].lines().next().unwrap();
        assert!(
            line.contains(&format!("and {small} model texts in that area")),
            "{line}"
        );
        assert_eq!(
            line.ends_with(", all of them read on more than 16 other views and sheets."),
            !named,
            "{line}"
        );
        assert_eq!(line.contains("view 2 of this sheet"), named, "{line}");
        assert!(out.doc.warnings.is_empty(), "{:?}", out.doc.warnings);
    }
}

#[test]
fn searches_over_many_views_stop_at_their_budget_and_say_what_is_not_stated() {
    // 4,500 views and 4,500 texts: counting what every view shows takes more
    // tests than a drawing may spend.
    const N: usize = 4_500;
    for seen in [true, false] {
        let mut doc = sheet();
        for k in 0..N {
            let mut t = Text::with_value(
                format!("T{k}"),
                V::new((k % 100) as f64, (k / 100) as f64, 0.),
            );
            t.height = 0.5;
            doc.add_entity(EntityType::Text(t)).unwrap();
        }
        let centre = if seen { 50. } else { 9_000. };
        for k in 0..N {
            doc.add_paper_space_entity(wide(k as i16 + 2, centre, 200.))
                .unwrap();
        }
        let out = read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap());
        let content = &out.doc.content;
        let warning = out
            .doc
            .warnings
            .iter()
            .find(|w| w.starts_with("Searches over the views of this drawing stop at"))
            .unwrap_or_else(|| panic!("{:?}", out.doc.warnings));
        assert!(
            warning.contains("the model texts that each view shows are not counted"),
            "{warning}"
        );
        // No view states a count it did not finish.
        let views = content.lines().filter(|l| l.starts_with("View "));
        assert!(
            views
                .clone()
                .all(|l| !l.contains(" model texts in that area")
                    || l.ends_with("; the model texts in that area are not counted.")),
            "{content}"
        );
        assert_eq!(views.count(), N, "{content}");
        if seen {
            assert!(content.contains("; the model texts in that area are not counted."));
            // Every text is read through the first view that shows it.
            assert!(!warning.contains("read in model space"), "{warning}");
            assert!(!content.contains("## Model space texts"), "{content}");
        } else {
            // A view that shows no text is not counted either, and the texts
            // the views were not searched for are not said to lie outside them.
            assert!(
                warning.contains("model texts are read in model space"),
                "{warning}"
            );
            assert!(!content.contains("outside the views"), "{content}");
        }
        assert!(content.contains("T4499"), "{content}");
    }
}

#[test]
fn a_block_placed_very_often_inside_blocks_keeps_the_members_of_its_first_placements() {
    for (placed, kept) in [(1_030usize, 1_024usize), (1_024, 1_024)] {
        let mut doc = CadDocument::with_version(DxfVersion::AC1032);
        let mark = add_block(&mut doc, "MARK", 0);
        doc.add_entity(layered(text("M", 0.), "0", Some(mark)))
            .unwrap();
        let outer = add_block(&mut doc, "OUTER", 0);
        for k in 0..placed {
            let at = V::new(10. * k as f64, 0., 0.);
            let inner = EntityType::Insert(Insert::new("MARK", at));
            doc.add_entity(layered(inner, "0", Some(outer))).unwrap();
        }
        doc.add_entity(EntityType::Insert(Insert::new("OUTER", V::ZERO)))
            .unwrap();
        let out = read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap());
        let content = &out.doc.content;
        // The counts stay whole.
        assert!(
            content.contains(&format!(
                "Objects: {} placed, 1 of them top-level and shown, {} inside blocks;",
                1 + 2 * placed,
                2 * placed
            )),
            "{content}"
        );
        // The members of the first placements are kept, those of the others
        // only counted.
        let cad = out.doc.cad.as_ref().unwrap();
        let texts = cad["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["kind"] == "TEXT")
            .count();
        assert_eq!(texts, kept);
        let warned = out
            .doc
            .warnings
            .iter()
            .any(|w| w.starts_with("Blocks placed more than 1024 times inside other blocks"));
        assert_eq!(warned, placed > kept, "{:?}", out.doc.warnings);
        if placed > kept {
            assert!(
                out.doc.warnings.iter().any(|w| w.ends_with(&format!(
                    "the members of {} further placements are counted, not kept: MARK",
                    placed - kept
                ))),
                "{:?}",
                out.doc.warnings
            );
        }
    }
}

#[test]
fn a_symbol_placed_thousands_of_times_at_the_top_keeps_every_member_and_tag() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let valve = add_block(&mut doc, "VALVE", 0);
    doc.add_entity(layered(text("V", 0.), "0", Some(valve)))
        .unwrap();
    let mut tag = AttributeDefinition::new("TAG".into(), "Tag?".into(), String::new());
    tag.common.owner_handle = valve;
    doc.add_entity(EntityType::AttributeDefinition(tag))
        .unwrap();
    for k in 0..3_000 {
        let at = V::new(10. * f64::from(k % 60), 10. * f64::from(k / 60), 0.);
        let mut insert = Insert::new("VALVE", at);
        let mut value = acadrust::entities::AttributeEntity::simple("TAG", format!("T-{k:04}"));
        value.common.handle = doc.allocate_handle();
        insert.attributes.push(value);
        doc.add_entity(EntityType::Insert(insert)).unwrap();
    }
    let out = read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap());
    let content = &out.doc.content;
    for k in 0..3_000 {
        assert!(content.contains(&format!("T-{k:04}")), "T-{k:04}");
    }
    let cad = out.doc.cad.as_ref().unwrap();
    let texts = cad["occurrences"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["kind"] == "TEXT")
        .count();
    assert_eq!(texts, 3_000);
    assert!(out.doc.warnings.is_empty(), "{:?}", out.doc.warnings);
    assert!(!out.doc.metadata.fields.contains_key("incomplete"));
}

/// A DXF of two sheets with a view each, and a text in model space.
fn two_sheets() -> Vec<u8> {
    let mut doc = sheet();
    doc.add_entity(text("PIER", 0.)).unwrap();
    let view = |id, x| EntityType::Viewport(Box::new(port(id, x, "0")));
    doc.add_paper_space_entity(view(2, 0.)).unwrap();
    // A new layout comes with the viewport of the sheet itself.
    doc.add_layout("Layout2").unwrap();
    doc.add_entity_to_layout(view(2, 1000.), "Layout2").unwrap();
    DxfWriter::new(&doc).write_to_vec().unwrap()
}

/// The DXF with the head of its table of block records taken out, so that the
/// records stand on their own. The records of model space and the first sheet
/// are numbered anew, as a program that numbers its own records would write
/// them.
fn headless(dxf: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(dxf);
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let handle_code = |c: &str| {
        c.parse::<u16>()
            .is_ok_and(|c| matches!(c, 5 | 105 | 320..=369 | 390..=399 | 1005))
    };
    let mut renumbered = HashMap::new();
    let pairs = lines.len() / 2;
    for k in 0..pairs {
        if lines[2 * k].trim() != "0" || lines[2 * k + 1].trim() != "BLOCK_RECORD" {
            continue;
        }
        let entry = (k + 1..pairs).take_while(|&j| lines[2 * j].trim() != "0");
        let value = |code: &str| {
            entry
                .clone()
                .find(|&j| lines[2 * j].trim() == code)
                .map(|j| lines[2 * j + 1].trim().to_owned())
        };
        if let (Some(id), Some(name)) = (value("5"), value("2"))
            && matches!(name.as_str(), "*Model_Space" | "*Paper_Space")
        {
            let new = format!("AAAA{}", renumbered.len());
            renumbered.insert(id, new);
        }
    }
    assert_eq!(renumbered.len(), 2, "{renumbered:?}");
    for k in 0..lines.len() / 2 {
        if handle_code(lines[2 * k].trim())
            && let Some(new) = renumbered.get(lines[2 * k + 1].trim())
        {
            lines[2 * k + 1] = new.clone();
        }
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let pair = |k: usize| (lines[2 * k].trim(), lines[2 * k + 1].trim());
    let pairs = lines.len() / 2;
    let start = (0..pairs - 1)
        .find(|&k| pair(k) == ("0", "TABLE") && pair(k + 1) == ("2", "BLOCK_RECORD"))
        .unwrap();
    let end = (start..pairs)
        .find(|&k| pair(k) == ("0", "BLOCK_RECORD"))
        .unwrap();
    let mut out = lines[..2 * start].to_vec();
    out.extend(&lines[2 * end..]);
    out.join("\n").into_bytes()
}

/// Each viewport's handle and the layout it is read on.
fn viewports(out: &Builder) -> BTreeMap<String, String> {
    let cad = out.doc.cad.as_ref().unwrap();
    cad["occurrences"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["kind"] == "VIEWPORT")
        .map(|o| (o["handle"].to_string(), o["layout"].to_string()))
        .collect()
}

#[test]
fn objects_are_placed_by_the_owners_the_file_names() {
    let dxf = two_sheets();
    let normal = read(Format::Dxf, dxf.clone());
    let placed = viewports(&normal);
    assert_eq!(placed.len(), 4, "{placed:?}");
    assert!(placed.values().any(|l| l == "\"Layout2\""), "{placed:?}");
    assert!(normal.doc.warnings.is_empty(), "{:?}", normal.doc.warnings);
    let overview = |out: &Builder| {
        let content = &out.doc.content;
        let at = content.find("Layouts: ").unwrap();
        content[at..].lines().next().unwrap().to_owned()
    };
    // The records stand without the head of their table: the reader makes
    // records of its own, and the file still says where each object is.
    let rebuilt = read(Format::Dxf, headless(&dxf));
    assert_eq!(viewports(&rebuilt), placed);
    assert_eq!(overview(&rebuilt), overview(&normal));
    assert!(
        rebuilt
            .doc
            .warnings
            .iter()
            .any(|w| w.ends_with("read as the file binds them.")),
        "{:?}",
        rebuilt.doc.warnings
    );
}

#[test]
fn a_viewport_that_is_switched_off_shows_nothing() {
    let mut v = port(2, 0., "0");
    v.dxf_status = Some(0);
    let view = compose::View::new(&v, "Layout1", "A".into()).unwrap();
    assert_eq!(view.limitation, Some("the view is switched off"));
    assert!(view.window.is_none());
    v.dxf_status = Some(2);
    assert!(
        compose::View::new(&v, "Layout1", "A".into())
            .unwrap()
            .window
            .is_some()
    );
}

#[test]
fn an_array_places_its_block_once_in_each_cell() {
    let mut doc = layers();
    let post = add_block(&mut doc, "POST", 0);
    doc.add_entity(layered(line((0., 0.), (1., 0.)), "0", Some(post)))
        .unwrap();
    let mut array = Insert::new("POST", V::ZERO);
    (array.row_count, array.column_count) = (5, 5);
    (array.row_spacing, array.column_spacing) = (10., 10.);
    doc.add_entity(EntityType::Insert(array)).unwrap();
    for out in both(&doc) {
        let content = &out.doc.content;
        assert!(
            content.contains(
                "Objects: 26 placed, 1 of them top-level and shown, 25 inside blocks; 0 top-level objects hidden."
            ),
            "{content}"
        );
        assert!(
            content.contains("Blocks: 1 definitions, 25 placements by 1 insert."),
            "{content}"
        );
        assert!(
            content.contains("Block POST: size 1 × 0; 25 placements by 1 insert, top-level Model: 25 by 1 insert;"),
            "{content}"
        );
        assert!(content.contains("Layout Model block placements: POST: 25 by 1 insert."));
    }
}

#[test]
fn the_author_is_metadata_and_not_text() {
    let mut doc = layers();
    doc.add_entity(text("PLAN", 0.)).unwrap();
    doc.summary_info.author = "A. DRAFTER".into();
    doc.summary_info.subject = "PUMPS".into();
    for out in both(&doc) {
        assert!(
            !out.doc.content.contains("A. DRAFTER"),
            "{}",
            out.doc.content
        );
        assert!(out.doc.content.contains("Properties: subject PUMPS."));
        assert_eq!(
            out.doc.metadata.fields["properties"]["author"],
            "A. DRAFTER"
        );
    }
}
