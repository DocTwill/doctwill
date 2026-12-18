//! The same drawing, with its first record, byte order mark or line endings damaged.
use super::{assembly_tests::read, *};
use std::path::Path;

fn drawing() -> Vec<u8> {
    let mut data = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n0\nENDSEC\n\
         0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n70\n3\n\
         0\nLAYER\n2\nNotes\n70\n0\n62\n4\n6\nContinuous\n\
         0\nLAYER\n2\nClosed\n70\n1\n62\n5\n6\nContinuous\n\
         0\nLAYER\n2\nOld\n70\n0\n62\n-7\n6\nContinuous\n\
         0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n\
         0\nBLOCK\n2\nPart\n70\n0\n10\n0\n20\n0\n0\nENDBLK\n0\nENDSEC\n\
         0\nSECTION\n2\nENTITIES\n",
    );
    for (handle, layer, invisible, text) in [
        ("31", "Notes", 0, "Valve"),
        ("32", "Closed", 0, "FrozenText"),
        ("33", "Old", 0, "SwitchedOff"),
        ("34", "Notes", 1, "InvisibleText"),
        ("35", "Notes", 0, ""),
        ("36", "Notes", 0, "出口"),
    ] {
        data += &format!(
            "0\nTEXT\n5\n{handle}\n8\n{layer}\n60\n{invisible}\n10\n12.0\n20\n{handle}.5\n40\n1.5\n1\n{text}\n"
        );
    }
    data += "0\nINSERT\n5\n37\n8\nNotes\n2\nPart\n66\n1\n10\n1.0\n20\n2.0\n\
             0\nATTRIB\n5\n38\n8\nNotes\n1\nPrivateValue\n2\nPrivateTag\n70\n1\n\
             0\nSEQEND\n0\nENDSEC\n0\nEOF\n";
    data.into_bytes()
}

fn check_hidden(content: &str) {
    for secret in [
        "FrozenText",
        "SwitchedOff",
        "InvisibleText",
        "PrivateValue",
        "PrivateTag",
    ] {
        assert!(!content.contains(secret), "{secret} in {content}");
    }
}

#[test]
fn repair_only_the_input_of_the_decoder() {
    let data = drawing();
    let original = read(Format::Dxf, data.clone());
    let text = &original.doc.content;
    assert!(text.contains("Valve") && text.contains("出口"), "{text}");
    check_hidden(text);
    assert!(
        !original.doc.metadata.fields.contains_key("incomplete"),
        "{:?}",
        original.doc.warnings
    );
    let mut mixed = Vec::new();
    for (i, line) in data.split_inclusive(|b| *b == b'\n').enumerate() {
        mixed.extend_from_slice(line.strip_suffix(b"\n").unwrap());
        mixed.extend_from_slice([b"\r".as_slice(), b"\n", b"\r\n"][i % 3]);
    }
    for (damaged, reason, partial) in [
        (mixed, "line endings", false),
        (
            data.iter()
                .map(|&c| if c == b'\n' { b'\r' } else { c })
                .collect(),
            "line endings",
            false,
        ),
        ([b"\xfe\xff".as_slice(), &data].concat(), "UTF-16", false),
        ([b"\xff\xfe".as_slice(), &data].concat(), "UTF-16", false),
        ([b"\"".as_slice(), &data].concat(), "prefix", true),
        ([b"garbage\n".as_slice(), &data].concat(), "prefix", true),
        (
            [b"999\ncomment\nx\nbad\n".as_slice(), &data].concat(),
            "prefix",
            true,
        ),
        (
            [b"\"999\ncomment\n".as_slice(), &data].concat(),
            "prefix",
            true,
        ),
    ] {
        let hash = doctwill_core::sha256(&damaged);
        let size = damaged.len();
        let got = read(Format::Dxf, damaged);
        assert_eq!(got.doc.metadata.sha256, hash);
        assert_eq!(got.doc.metadata.size_bytes, size);
        assert_eq!(&got.doc.content, text, "{reason}");
        assert_eq!(
            got.doc.cad.as_ref().unwrap()["partial"],
            partial,
            "{reason} {:?}",
            got.doc.warnings
        );
        assert_eq!(
            got.doc.metadata.fields.get("incomplete"),
            partial.then_some(&Value::Bool(true))
        );
        assert_eq!(got.doc.warnings.len(), original.doc.warnings.len() + 1);
        assert!(got.doc.warnings.iter().any(|w| w.contains(reason)));
    }
}

#[test]
fn repair_preserves_blank_values_and_rejects_non_drawings() {
    let plain = b"0\nSECTION\n2\nENTITIES\n0\nTEXT\n1\n\n0\nENDSEC\n0\nEOF\n";
    for data in [
        b"0\rSECTION\n2\r\nENTITIES\r0\nTEXT\r\n1\r\n0\nENDSEC\r0\nEOF\n".as_slice(),
        b"0\rSECTION\n2\r\nENTITIES\r0\nTEXT\r\n1\r\n\r\n0\nENDSEC\r0\nEOF\n",
        b"0\rSECTION\n2\r\nENTITIES\r0\nTEXT\r\n1\r\r0\nENDSEC\r0\nEOF\n",
    ] {
        assert_eq!(repair::prepare(data).unwrap().bytes, plain);
    }
    assert!(repair::prepare(plain).is_none());
    assert!(repair::prepare(b"\xff\xfe0\0\n\0S\0").is_none());
    assert!(repair::prepare(b"bad\n10\nSECTION\n0\nEOF\n").is_none());
    assert!(repair::prepare(b"bad\n0\nTEXT\n1\nNot a drawing\n").is_none());
}

#[test]
fn a_cut_drawing_never_shows_the_hidden_text() {
    let data = drawing();
    for tenth in 1..10 {
        let part = data[..data.len() * tenth / 10].to_vec();
        let mut out = Builder::new(
            Path::new("part.dxf"),
            Format::Dxf,
            &part,
            Default::default(),
        )
        .unwrap();
        if parse(&mut out, part, None).is_ok() {
            check_hidden(&out.doc.content);
            assert_eq!(out.doc.metadata.fields["incomplete"], true);
        }
    }
}

#[test]
fn a_cut_table_keeps_only_declared_and_decoded_names() {
    let data = b"0\nSECTION\n2\nTABLES\n\
        0\nTABLE\n2\nLTYPE\n0\nLTYPE\n2\nByLayer\n0\nLTYPE\n2\nDashed\n0\nENDTAB\n\
        0\nTABLE\n2\nLAYER\n0\nLAYER\n2\nRivers\n6\nDashed\n70\n0\n62\n3\n0\nENDTAB\n\
        0\nTABLE\n2\nSTYLE\n0\nSTYLE\n2\nRiverNote\n3\nsimplex\n0\nENDTAB\n\
        0\nTABLE\n2\nDIMSTYLE\n0\nDIMSTYLE\n2\nWidth\n0\nENDTAB\n\
        0\nTABLE\n2\nBLOCK_RECORD\n0\nBLOCK_RECORD\n2\nPier\n0\nENDTAB\n";
    let got = read(Format::Dxf, data.to_vec());
    let text = &got.doc.content;
    for value in [
        "Layer Rivers:",
        "LTYPE ByLayer",
        "STYLE RiverNote",
        "DIMSTYLE Width",
        "BLOCK_RECORD Pier",
    ] {
        assert!(text.contains(value), "{value}: {text}");
    }
    assert!(!text.contains("ByBlock") && !text.contains("Standard"));
    assert_eq!(got.doc.metadata.fields["incomplete"], true);
    let complete = read(
        Format::Dxf,
        [data.as_slice(), b"0\nENDSEC\n0\nEOF\n"].concat(),
    );
    assert!(!complete.doc.content.contains("DXF TABLES"));
}

#[test]
fn a_damaged_section_marker_keeps_layer_visibility_and_object_positions() {
    let normal = String::from_utf8(drawing()).unwrap();
    let damaged = normal.replace("0\nSECTION\n2\nENTITIES", "? 0\nSECTION\n2\nENTITIES");
    let got = read(Format::Dxf, damaged.into_bytes());
    let intact = read(Format::Dxf, normal.into_bytes());
    assert_eq!(got.doc.content, intact.doc.content);
    check_hidden(&got.doc.content);
    assert_eq!(
        got.doc.cad.as_ref().unwrap()["occurrences"],
        intact.doc.cad.as_ref().unwrap()["occurrences"]
    );
    assert_eq!(got.doc.metadata.fields["incomplete"], true);
    assert!(
        got.doc
            .warnings
            .iter()
            .any(|w| w.contains("damaged section marker"))
    );
    let broken = b"0\nSECTION\n2\nTABLES\n0\nENDSEC\n? 0\nTEXT\n1\nUnplaced\n0\nEOF\n";
    let result = repair::decode(broken, None).unwrap();
    assert!(repair::boundary(broken, &result.stats).is_none());
}

#[test]
fn a_cut_before_the_visibility_flag_does_not_publish_the_value() {
    for data in [
        String::from_utf8(drawing()).unwrap(),
        String::from_utf8(drawing()).unwrap().replace("5\n38\n", ""),
    ] {
        let start = data.find("PrivateValue").unwrap();
        for n in start..data.find("SEQEND").unwrap() {
            let got = read(Format::Dxf, data.as_bytes()[..n].to_vec());
            assert!(!got.doc.content.contains("Private"), "cut at {n}");
            assert!(got.doc.content.contains("Valve"));
        }
    }
    for kind in ["TEXT", "MTEXT", "ATTDEF"] {
        let data = format!("0\nSECTION\n2\nENTITIES\n0\n{kind}\n5\nA1\n8\n0\n1\nPrivate");
        let got = read(Format::Dxf, data.into_bytes());
        assert!(!got.doc.content.contains("Private"), "{kind}");
    }
    let header = "0\nSECTION\n2\nENTITIES\n0\nTEXT\n5\n41\n100\nAcDbEntity\n8\n0\n";
    for (flag, visible) in [("", true), ("60\n1\n", false)] {
        let data = format!("{header}{flag}100\nAcDbText\n1\nValve\n10\n2.1\n20\n3.");
        let got = read(Format::Dxf, data.into_bytes());
        assert_eq!(got.doc.content.contains("Valve"), visible);
    }
}
