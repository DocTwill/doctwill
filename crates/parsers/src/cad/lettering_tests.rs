//! Lettering in capitals: which words a drawing writes, when capitals are its
//! convention, and the index form of its lettering.
use super::*;
use crate::cad::assembly_tests::read;
use acadrust::{
    CadDocument, DxfWriter, EntityType, Vector3,
    entities::{MText, Text},
    types::DxfVersion,
};
use doctwill_core::{Builder, Format};

#[test]
fn words_in_capitals_are_written_in_lower_case() {
    assert_eq!(
        lowered("RETAINER GLAND, SEE DETAIL A"),
        "retainer gland, see detail A"
    );
    assert_eq!(lowered("DON'T CUT — NON-SHRINK"), "don't cut — non-shrink");
    // A word written otherwise marks something, also in a drawing in capitals.
    assert_eq!(lowered("Retainer GLAND McCOY"), "Retainer gland McCOY");
}

#[test]
fn a_token_with_a_digit_is_a_code_and_keeps_its_letters() {
    assert_eq!(
        lowered("VALVE P-101, VLV12A AND M8x40 BOLTS"),
        "valve P-101, VLV12A and M8x40 bolts"
    );
    // Without the rule for codes, their letters would go too.
    assert_ne!(lowered("P-101"), "p-101");
}

#[test]
fn a_text_without_letters_stays_as_it_is() {
    assert!(matches!(
        lowered("12.5 × 40 — 3/8\" Ø 25"),
        Cow::Borrowed(_)
    ));
    assert!(matches!(lowered("A B C-C"), Cow::Borrowed(_)));
}

#[test]
fn greek_and_cyrillic_capitals_are_words_too() {
    // The last sigma of a word is written ς.
    assert_eq!(lowered("ΚΑΤΟΨΗ ΟΡΟΦΗΣ"), "κατοψη οροφης");
    assert_eq!(lowered("ПЛАН ЭТАЖА"), "план этажа");
}

#[test]
fn latin_capitals_beside_chinese_are_lowered_and_the_chinese_stays() {
    assert_eq!(lowered("管道 PIPE 給水MAIN"), "管道 pipe 給水main");
    assert!(matches!(lowered("給水管道"), Cow::Borrowed(_)));
}

#[test]
fn only_the_words_that_the_drawing_writes_change() {
    // A row of a drawn table is lettering in each of its cells; codes keep their letters.
    assert_eq!(
        index_form("| ITEM | PART NO. | P-101 GASKET |", "TABLE"),
        "| item | part no. | P-101 gasket |"
    );
    let cases = [
        // The text that a dimension shows, not the words of the reader.
        (
            "Dimension 12\" OF BALLAST (measured 12)",
            "DIMENSION",
            "Dimension 12\" of ballast (measured 12)",
        ),
        ("Dimension 46.715617", "DIMENSION", "Dimension 46.715617"),
        // A block placement keeps its block name and tags.
        (
            "Block TITLE\nDRAWN = R. ROE\nSHEET = ONE OF TWO\nGOES ON",
            "INSERT",
            "Block TITLE\nDRAWN = R. roe\nSHEET = one of two\ngoes on",
        ),
        // So does an attribute, and a tag drawn alone writes no value.
        ("SIZE = FULL SCALE", "ATTRIB", "SIZE = full scale"),
        ("TITLE", "ATTDEF", "TITLE"),
        // A leader's text and the values of the block that it shows.
        (
            "SEE NOTE\nBlock BALLOON\nNUMBER = ITEM",
            "MULTILEADER",
            "see note\nBlock BALLOON\nNUMBER = item",
        ),
        ("PUMP ROOM\nMAIN HALL", "MTEXT", "pump room\nmain hall"),
        // A record states stored values; a picture is named by the reader.
        (
            r#"{"type":"TEXT","handle":"2A","text":"PUMP ROOM"}"#,
            "TEXT",
            r#"{"type":"TEXT","handle":"2A","text":"PUMP ROOM"}"#,
        ),
        ("IMAGE PLAN.JPG", "IMAGE", "IMAGE PLAN.JPG"),
        (
            "Tolerance position ⌖ | ⌀\nA B",
            "TOLERANCE",
            "Tolerance position ⌖ | ⌀\nA B",
        ),
    ];
    for (text, entity, form) in cases {
        assert_eq!(index_form(text, entity), form, "{entity}: {text}");
    }
}

#[test]
fn each_lowered_word_has_its_place_in_the_block() {
    // A passage that holds a piece of a block lowers the words of the piece by
    // these places: the tag of an attribute and a code keep their letters there.
    let text = "Block TITLE\nDRAWN BY = NORTH OFFICE P-101\nSHEET = ÄUSSERE WAND";
    let places = index_words(text, "INSERT");
    let words: Vec<&str> = places.iter().map(|r| &text[r.clone()]).collect();
    assert_eq!(words, ["NORTH", "OFFICE", "ÄUSSERE", "WAND"]);
    assert_eq!(
        index_form(text, "INSERT"),
        "Block TITLE\nDRAWN BY = north office P-101\nSHEET = äussere wand"
    );
    assert!(index_words("{\"kind\": \"TEXT\"}", "TEXT").is_empty());
    assert!(index_words("NORTH WALL", "LINE").is_empty());
}

#[test]
fn capitals_are_the_convention_where_most_written_words_have_them() {
    let mut all = Tally::default();
    all.block("PUMP ROOM", "TEXT");
    all.block("MAIN HALL", "MTEXT");
    assert!(all.capitals());
    // The words of the reader and codes are no words of the drawing.
    let mut written = Tally::default();
    written.block("Dimension BASIN WIDTH (measured 12)", "DIMENSION");
    written.block("Block Valve\nTag = P-101", "INSERT");
    assert_eq!(
        written,
        Tally {
            capitals: 2,
            cased: 2
        }
    );
    // Most of the words are enough: two of three, three of five. Half of them are not.
    let mut two = Tally::default();
    two.text("NORTH SOUTH west");
    assert!(two.capitals());
    let mut three = Tally::default();
    three.text("NORTH SOUTH EAST west wall");
    assert!(three.capitals());
    let mut half = Tally::default();
    half.text("NORTH SOUTH west wall");
    assert!(!half.capitals());
    // A drawing that writes no words has no convention.
    let mut none = Tally::default();
    none.block("Dimension 12.5", "DIMENSION");
    none.text("P-101 3/8\"");
    assert!(!none.capitals());
}

fn drawing(texts: &[&str]) -> Builder {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    for (k, value) in texts.iter().enumerate() {
        let at = Vector3::new(0., 10. * k as f64, 0.);
        let entity = if value.contains('\n') {
            let mut text = MText::with_value(value.replace('\n', "\\P"), at);
            text.height = 2.5;
            EntityType::MText(Box::new(text))
        } else {
            let mut text = Text::with_value(*value, at);
            text.height = 2.5;
            EntityType::Text(text)
        };
        doc.add_entity(entity).unwrap();
    }
    read(Format::Dxf, DxfWriter::new(&doc).write_to_vec().unwrap())
}

#[test]
fn a_drawing_lettered_in_capitals_says_so_and_a_mixed_one_does_not() {
    let field = |out: &Builder| out.doc.metadata.fields.get("cad_lettering").cloned();
    let capitals = drawing(&["PUMP ROOM", "MAIN HALL\nNO ENTRY", "Store"]);
    assert_eq!(field(&capitals), Some("capitals".into()));
    // The text keeps its capitals.
    assert!(capitals.doc.content.contains("PUMP ROOM"));
    let mixed = drawing(&["Pump room", "MAIN HALL", "Store and plant"]);
    assert_eq!(field(&mixed), None);
    let half = drawing(&["MAIN HALL", "Pump room"]);
    assert_eq!(field(&half), None);
    let codes = drawing(&["P-101", "VLV12A"]);
    assert_eq!(field(&codes), None);
}
