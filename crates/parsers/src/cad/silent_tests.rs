use super::{
    annotation_tests::{both, drawing, text},
    *,
};
use acadrust::Layer;

/// Whether a name or a text in a value has such a sign, told by a walk over all of it.
fn holds(value: &Value) -> bool {
    match value {
        Value::String(text) => silent::may_have(text),
        Value::Array(values) => values.iter().any(holds),
        Value::Object(fields) => {
            let mut fields = fields.iter();
            fields.any(|(name, value)| silent::may_have(name) || holds(value))
        }
        _ => false,
    }
}

/// The words in a text, in the name of its layer, and in a text on a layer that is frozen.
fn drawings(words: &str) -> [CadDocument; 3] {
    let plain = || text("Pump 12", "STANDARD");
    let named = |name: &str, frozen| {
        let mut layer = Layer::new(name);
        layer.flags.frozen = frozen;
        layer
    };
    let on = |mut entity: EntityType, layer: &str| {
        entity.common_mut().layer = layer.into();
        entity
    };
    let mut layered = drawing([]);
    layered.layers.add(named(words, false)).unwrap();
    layered.add_entity(on(plain(), words)).unwrap();
    let mut frozen = drawing([plain()]);
    frozen.layers.add(named("OFF", true)).unwrap();
    let hidden = text(words, "STANDARD");
    frozen.add_entity(on(hidden, "OFF")).unwrap();
    [drawing([text(words, "STANDARD")]), layered, frozen]
}

#[test]
fn signs_that_no_viewer_shows_leave_every_part_of_a_drawing() {
    for signs in [
        // Letters written in tags, and two signs for the form of a character that has none
        "\u{e0049}\u{e0067}",
        "\u{e0101}",
        "\u{fe0f}",
        // Switches that Unicode has withdrawn, marks around notes, a Mongolian sign
        "\u{206a}",
        "\u{206f}",
        "\u{fff9}",
        "\u{fffb}",
        "\u{180e}",
        // More joiners and the like than a row may have
        "\u{200b}\u{200c}\u{200d}\u{200b}",
        "\u{2060}\u{2061}\u{2062}\u{2064}",
        "\u{feff}\u{feff}\u{feff}\u{feff}",
        "\u{180b}\u{180c}\u{180d}\u{180f}",
        "\u{fff0}\u{fff0}\u{fff0}\u{fff8}",
    ] {
        let words = format!("Pump{signs} 7");
        assert_ne!(silent::cleared(&words), words);
        for doc in drawings(&words) {
            for mut out in both(&doc) {
                let format = out.doc.metadata.format;
                let cad = |out: &Builder| out.doc.cad.clone().unwrap();
                assert!(holds(&cad(&out)["native"]), "{format:?} {signs:?}");
                assert!(!out.doc.plain_model, "{format:?} {signs:?}");
                assert!(out.doc.clear() > 0, "{format:?} {signs:?}");
                let left = silent::clear(&cad(&out).to_string(), |_| ());
                assert_eq!(left, None, "{format:?} {signs:?}");
                assert!(!out.doc.content.contains(&words), "{format:?} {signs:?}");
            }
        }
    }
}

#[test]
fn a_model_without_such_signs_is_not_walked_again() {
    // The text is read with the sign that `\U+206A` stands for. The model keeps it as the file has it.
    for words in [
        "Pump 7",
        "Pumpe – Zürich “葛城市” … ﬁ ￥ ẹ",
        r"Pump\U+206A 7",
    ] {
        for mut out in both(&drawing([text(words, "STANDARD")])) {
            assert!(out.doc.plain_model, "{words}");
            let cad = out.doc.cad.as_mut().unwrap();
            assert!(!holds(&cad["native"]), "{words}");
            // Only a walk would find this one.
            let late = json!("\u{206a}");
            cad["native"]["late"] = late.clone();
            let model = cad["native"].clone();
            let signs = usize::from(words.contains(r"\U+206A"));
            assert_eq!(out.doc.clear() > 0, signs > 0, "{words}");
            let mut cad = out.doc.cad.take().unwrap();
            assert_eq!(cad["native"], model, "{words}");
            cad["native"].take();
            assert_eq!(silent::clear(&cad.to_string(), |_| ()), None, "{words}");
        }
    }
}

/// The reader looks at the pieces of a text between two characters that JSON escapes.
#[test]
fn the_reader_and_a_walk_tell_the_same_of_a_model() {
    for words in [
        "a\u{fe0f}",
        "\"\u{e0049}\"",
        "\\\u{200b}\\",
        "\u{2063}",
        "\u{2070}\u{fffc}\u{fe10}\u{1810}\u{200e}",
        "1\u{fe0f}\u{20e3}",
        "👩\u{200d}👧",
    ] {
        for out in both(&drawing([text(words, "STANDARD")])) {
            let cad = out.doc.cad.as_ref().unwrap();
            assert_eq!(out.doc.plain_model, !holds(&cad["native"]), "{words:?}");
        }
    }
}
