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
fn csv_is_rectangular_and_does_not_lose_fields() {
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
fn limits_are_errors_not_partial_documents() {
    let mut loader = Loader::default();
    loader.options.limits.max_cells = 5;
    assert!(matches!(
        loader.load_bytes("x.csv", b"a,b\nc,d,e".to_vec()),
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
    assert!(doc.content.ends_with("1234567890123456789012345"));
    assert_eq!(doc.blocks[1].source, Source::Lines { first: 4, last: 4 });
    loader.options.strict_jsonl = true;
    assert!(loader.load_bytes("data.jsonl", input.to_vec()).is_err());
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
    assert!(doc.content.contains("**amount**: 30"));
}
