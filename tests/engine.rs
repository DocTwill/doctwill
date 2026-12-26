use doctwill::{Error, Format, Kind, Loader, Source, chunks};
use std::{fs, path::Path};

#[test]
fn citations_are_byte_offsets_and_chunks_are_unicode_safe() {
    let doc = Loader::default()
        .load_bytes(
            "a.MARKDOWN",
            "# 報表\n🦀台北\n~~~\n# code\n~~~\n".as_bytes().to_vec(),
        )
        .unwrap();
    assert_eq!(doc.metadata.format, Format::Md);
    assert_eq!(doc.metadata.fields["header_count"], 1);
    assert_eq!(doc.blocks[3].kind, Kind::Code);
    assert_eq!(doc.block_text(&doc.blocks[1]), Some("🦀台北"));
    let chunks = chunks(&doc, 2).unwrap();
    for chunk in chunks {
        assert!(chunk.text.chars().count() <= 2);
        assert_eq!(chunk.text, &doc.content[chunk.start..chunk.end]);
        assert_eq!(chunk.heading, Some("# 報表"));
    }
}
#[test]
fn csv_tracks_the_widest_record_without_inventing_fields() {
    let doc = Loader::default()
        .load_bytes(
            "a.csv",
            b"id;msg\r\n001;\"a;b\r\nnext\"\r\n2;A|B;extra".to_vec(),
        )
        .unwrap();
    assert!(doc.content.contains("001 | a;b<br>next"));
    assert!(doc.content.contains("A\\|B | extra"));
    assert_eq!(doc.metadata.fields["column_count"], 3);
    assert_eq!(doc.blocks[2].source, Source::Row { row: 3 });
}

#[test]
fn csv_honors_and_strips_excel_sep_directive_lines() {
    let doc = Loader::default()
        .load_bytes("export.csv", b"sep=;\r\nCode;Qty\r\n007;42\r\n".to_vec())
        .unwrap();
    assert_eq!(doc.content, "| Code | Qty |\n| --- | --- |\n| 007 | 42 |");
    assert_eq!(doc.metadata.fields["delimiter"], ";");
    assert_eq!(doc.metadata.fields["row_count"], 2);

    let quoted = Loader::default()
        .load_bytes(
            "quoted.csv",
            b"\xef\xbb\xbf\"sep=:\"\nKey:Val\nA:B\n".to_vec(),
        )
        .unwrap();
    assert_eq!(quoted.content, "| Key | Val |\n| --- | --- |\n| A | B |");
    assert_eq!(quoted.metadata.fields["delimiter"], ":");
    assert_eq!(quoted.metadata.fields["row_count"], 2);

    // Streaming rows() honors sep= too.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stream.csv");
    fs::write(&path, "SEP=|\nItem|Count\nBolt|9\n").unwrap();
    let rows = Loader::default()
        .rows(path)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(rows, vec![vec!["Item", "Count"], vec!["Bolt", "9"]]);
}

#[test]
fn tsv_does_not_consume_quotes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("quoted.tsv");
    fs::write(&path, "a\tb\n1\t\"inch\n2\tend").unwrap();
    let rows = Loader::default()
        .rows(path)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1][1], "\"inch");
}

#[test]
fn a_table_ends_at_a_limit_and_other_texts_are_refused() {
    let mut loader = Loader::default();
    loader.options.limits.max_cells = 5;
    let doc = loader.load_bytes("x.csv", b"a,b\nc,d,e".to_vec()).unwrap();
    assert_eq!(doc.tables[0].columns, 3);
    let doc = loader.load_bytes("x.csv", b"a,b,\nc,d,e".to_vec()).unwrap();
    assert_eq!(doc.metadata.fields["incomplete"], true);
    assert_eq!(
        doc.warnings,
        ["Left out the rows from row 2 on: max_cells (5) is reached."]
    );
    assert!(matches!(
        loader.load_bytes("x.csv", b"a,b,c,d,e,f".to_vec()),
        Err(Error::Limit("max_cells", 5))
    ));
    loader.options.limits.max_output_bytes = 4;
    assert!(matches!(
        loader.load_bytes("a.txt", b"ABC".to_vec()),
        Err(Error::Limit("max_output_bytes", 4))
    ));
    loader.options.limits.max_input_bytes = 1;
    assert!(matches!(
        loader.load_bytes("x.md", vec![0; 2]),
        Err(Error::Limit("max_input_bytes", 1))
    ));
}

#[test]
fn jsonl_isolates_malformed_records() {
    let input = b"\n{\"data\":true}\ninvalid\n1234567890123456789012345\n";
    let mut loader = Loader::default();
    let doc = loader.load_bytes("data.ndjson", input.to_vec()).unwrap();
    assert_eq!(doc.metadata.fields["record_count"], 2);
    assert!(doc.warnings[0].contains("line 3"));
    let last = "1234567890123456789012345";
    assert_eq!(doc.block_text(&doc.blocks[2]), Some(last));
    assert_eq!(doc.blocks[2].kind, Kind::Record);
    assert!(doc.content.ends_with(&format!("```json\n{last}\n```")));
    assert_eq!(doc.metadata.fields["incomplete"], true);
    assert_eq!(doc.block_text(&doc.blocks[1]), Some("invalid"));
    assert_eq!(doc.blocks[1].kind, Kind::Text);
    assert_eq!(doc.blocks[2].source, Source::Lines { first: 4, last: 4 });
    loader.options.strict_jsonl = true;
    assert!(loader.load_bytes("data.jsonl", input.to_vec()).is_err());
}

#[test]
fn jsonl_decodes_unicode_escapes_without_altering_numbers_or_syntax() {
    let input = concat!(
        r#"{"title":"\u65e5\u672c\u8a9e \u20ac10 \uD83D\uDE80","literal":"\\u65e5","quote":"\u0022\u005c\u000a","big":1234567890123456789012345,"exact":1.00000000000000001}"#,
        "\n",
        "{broken\n",
        r#"{"city":"Caf\u00e9"}"#,
        "\n",
    );
    let mut loader = Loader::default();
    let doc = loader
        .load_bytes("events.jsonl", input.as_bytes().to_vec())
        .unwrap();
    let first = doc.block_text(&doc.blocks[0]).unwrap();
    assert!(first.contains("日本語 €10 🚀"), "{first}");
    assert!(first.contains(r#""literal":"\\u65e5""#), "{first}");
    assert!(first.contains(r#""quote":"\u0022\u005c\u000a""#), "{first}");
    assert!(first.contains("1234567890123456789012345"), "{first}");
    assert!(first.contains("1.00000000000000001"), "{first}");
    // Emitted line stays valid strict JSON.
    loader.options.strict_jsonl = true;
    assert!(
        loader
            .load_bytes("roundtrip.jsonl", first.as_bytes().to_vec())
            .is_ok()
    );
    assert_eq!(doc.block_text(&doc.blocks[2]), Some(r#"{"city":"Café"}"#));
}

#[test]
fn directory_concurrency_keeps_order_and_isolates_failures() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    fs::create_dir(path.join("a")).unwrap();
    fs::write(path.join("b.json"), "{").unwrap();
    fs::write(path.join("a/first.txt"), "one").unwrap();
    fs::write(path.join("z.LOG"), "three").unwrap();
    fs::write(path.join("other.bin"), "skip").unwrap();
    for workers in [1, 3] {
        let items = Loader::default()
            .batch(path, workers)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            items.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(),
            ["a/first.txt", "b.json", "z.LOG"]
        );
        assert!(items[1].result.is_err());
        assert_eq!(items[2].result.as_ref().unwrap().content, "three");
    }
}
#[test]
fn detects_supported_extensions() {
    for ext in "txt text log markdown md json jsonl ndjson csv tsv pdf doc docx ppt pps pptx xls xlsx xlsm odt ods odp xml html htm rtf".split_whitespace() {
        Format::detect(Path::new(&format!("a.{ext}"))).unwrap();
    }
    assert!(Format::detect(Path::new("no_suffix")).is_err());
}

#[test]
fn html_and_xml_content() {
    let loader = Loader::default();
    let doc = loader
        .load_bytes(
            "x.htm",
            b"<script>ignore()</script><h1>Hello</h1><p>A &amp; B</p>".to_vec(),
        )
        .unwrap();
    assert!(doc.content.contains("# Hello"));
    assert!(!doc.content.contains("ignore"));
    let doc = loader
        .load_bytes("x.xml", b"<doc><amount>30</amount></doc>".to_vec())
        .unwrap();
    assert_eq!(doc.metadata.fields["root_tag"], "doc");
    assert_eq!(doc.content, "**/doc**  \namount: 30");
}

#[test]
fn worksheet_xml_preserves_rich_text_formula_and_sparse_coordinates() {
    let xml=br#"<worksheet><sheetData><row r="12" hidden="1"><c r="C12" s="2"><f>SUM(A1:A9)</f><v>98.25</v></c><c r="A12" t="inlineStr"><is><r><t>Oak &amp; </t></r><rPh><t>omit</t></rPh><r><t>Pine</t></r></is></c></row></sheetData><mergeCells><mergeCell ref="A1:B1"/></mergeCells></worksheet>"#;
    let mut reader = doctwill::Worksheet::new(&xml[..], 12, 256);
    let (row, hidden, cells) = reader.next_row().unwrap().unwrap();
    assert_eq!(row, 12);
    assert!(hidden);
    assert_eq!(cells[0].3.as_deref(), Some("Oak & Pine"));
    assert_eq!(cells[1].0, 3);
    assert_eq!(cells[1].4.as_deref(), Some("SUM(A1:A9)"));
    assert_eq!(cells[1].3.as_deref(), Some("98.25"));
    assert!(reader.next_row().unwrap().is_none());
    assert_eq!(reader.notes[0].1["ref"], "A1:B1");
}

#[test]
fn worksheet_rejects_a_truncated_row_and_enforces_value_limits() {
    let xml = b"<worksheet><sheetData><row><c><v>12345</v></c>";
    let mut reader = doctwill::Worksheet::new(&xml[..], 5, 3);
    assert!(matches!(
        reader.next_row(),
        Err(Error::Limit("max_value_bytes", 3))
    ));
    let mut reader = doctwill::Worksheet::new(&xml[..], 5, 20);
    assert!(matches!(reader.next_row(), Err(Error::Invalid(_))));
}

#[test]
fn native_passages_stop_at_section_boundaries() {
    let doc = Loader::default()
        .load_bytes(
            "sample.md",
            b"# Root\n## East\nFirst item\nSecond item\n## West\nOther".to_vec(),
        )
        .unwrap();
    let results = doctwill::passages(&doc, 14, 80, 3).unwrap();
    let first = results.iter().find(|p| p.text.contains("First")).unwrap();
    assert_eq!(first.headings, ["Root", "East"]);
    assert!(first.document.contains("Second item"));
    assert!(!first.document.contains("Other"));
}

#[test]
fn persistent_cache_is_bound_to_content_and_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut loader = Loader::default();
    loader.services.cache_dir = Some(dir.path().to_owned());
    let load =
        |loader: &Loader, bytes: &[u8]| loader.load_bytes("a.csv", bytes.to_owned()).unwrap();
    let a = load(&loader, b"a,b\n1,2");
    assert!(!a.metadata.fields.contains_key("cache_hit"));
    assert_eq!(
        load(&loader, b"a,b\n1,2").metadata.fields["cache_hit"],
        true
    );
    let changed = load(&loader, b"a,b\n1,3");
    assert_ne!(a.metadata.sha256, changed.metadata.sha256);
    loader.options.delimiter = Some(b';');
    assert_eq!(
        load(&loader, b"a,b\n1,2").metadata.fields["column_count"],
        1
    );
}

#[test]
fn quoted_export_headers_retain_values_and_reject_ambiguous_repairs() {
    let read = |s: &str| Loader::default().load_bytes("export.xml", s.as_bytes().to_vec());
    let doc=read(r#"<?xml version="1.0"?><rows><row><"地區>東區</"地區><price">12 &amp; "tax"</price"></row></rows>"#).unwrap();
    assert!(doc.content.contains("row/地區: 東區"));
    assert!(doc.content.contains("12 & \"tax\""));
    assert_eq!(doc.metadata.fields["xml_repaired_elements"], 2);
    assert!(!doc.warnings.is_empty());
    for bad in [
        r#"<r><"a>1</a></r>"#,
        r#"<r><"a>1</"a><a>2</a></r>"#,
        r#"<r><"a>1</"b></r>"#,
        r#"<!DOCTYPE r [<!ENTITY a "x">]><r><"x>&a;</"x></r>"#,
        r#"<r><"a>1</"a><bad></r>"#,
    ] {
        assert!(read(bad).is_err());
    }
}

#[test]
fn legacy_dxf_subset_preserves_coordinates_and_signals_incompleteness() {
    let loader = Loader::default();
    let source = b"EXTENTS,1\n0,100,0,100\nLINE,2\n1,2,4,6\nTEXT,2\n2,3,1,0\nPump Station\n";
    let doc = loader.load_bytes("library.dxf", source.to_vec()).unwrap();
    let cad = doc.cad.unwrap();
    assert_eq!(cad["partial"], true);
    assert_eq!(doc.metadata.fields["incomplete"], true);
    assert!(doc.content.contains("Pump Station"));
    assert_eq!(cad["occurrences"][0]["world"]["length"], 5.0);
    for bad in [
        "EXTENTS,1\nLINE,2\n3,4,5",
        "EXTENTS,1\nPOINT,1\nNaN,0",
        "EXTENTS,1\nBLOCK,1\n0,1\nB\nLINE,2\n0,0,1,1\n",
    ] {
        assert!(
            loader
                .load_bytes("truncated.dxf", bad.as_bytes().to_vec())
                .is_err()
        );
    }
}
