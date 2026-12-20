//! Synthetic packages only. None of the report's code or addresses may run.
use doctwill::{Error, Kind, Loader, Source, archive, label};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

fn package(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    for &(name, text) in parts {
        z.start_file(name, SimpleFileOptions::default()).unwrap();
        if matches!(name, "Version" | "Report/Layout" | "DataModelSchema") {
            for unit in text.encode_utf16() {
                z.write_all(&unit.to_le_bytes()).unwrap();
            }
        } else {
            z.write_all(text.as_bytes()).unwrap();
        }
    }
    z.finish().unwrap().into_inner()
}

const LAYOUT: &str = r#"{"sections":[
  {"displayName":"Later","ordinal":2,"visualContainers":[]},
  {"displayName":"Withheld page","ordinal":1,"config":"{\"visibility\":1}"},
  {"displayName":"Overview","config":"{}","visualContainers":[
    {"x":3,"y":25,"config":"{\"name\":\"plot\",\"singleVisual\":{\"visualType\":\"columnChart\",\"vcObjects\":{\"title\":[{\"properties\":{\"text\":{\"expr\":{\"Literal\":{\"Value\":\"'It''s summer'\"}}}}}]},\"projections\":{\"Category\":[{\"queryRef\":\"Sales.City\"}],\"Y\":[{\"queryRef\":\"Sum(Sales.Net)\"}]}}}"},
    {"x":0,"y":1,"config":"{\"name\":\"copy\",\"singleVisual\":{\"visualType\":\"textbox\",\"objects\":{\"general\":[{\"properties\":{\"paragraphs\":[{\"textRuns\":[{\"value\":\"First \"},{\"value\":\"line 一\"}]}]}}]}}}"},
    {"config":"{\"name\":\"group\",\"singleVisualGroup\":{},\"layouts\":[{\"position\":{},\"display\":{\"mode\":1}}]}"},
    {"config":"{\"name\":\"child\",\"parentGroupName\":\"group\",\"singleVisual\":{\"visualType\":\"Withheld visual\"}}"}
  ]}]}"#;

#[test]
fn the_layout_identifies_a_report_and_does_not_pretend_to_have_values() {
    let bytes = package(&[
        ("[Content_Types].xml", "<Types/>"),
        ("Version", "1.25"),
        ("Report/Layout", LAYOUT),
        ("DataModel", "Withheld binary"),
        ("SecurityBindings", "opaque"),
    ]);
    assert_eq!(archive(&bytes), None);
    let doc = Loader::default().load_bytes("renamed.zip", bytes).unwrap();
    assert_eq!(label(doc.metadata.format), "pbix");
    assert!(doc.content.contains("computed"));
    assert!(doc.content.contains("Stacked column chart"));
    assert!(doc.content.contains("Sum(Sales.Net)"));
    let positions =
        ["Overview", "First line 一", "It's summer", "Later"].map(|s| doc.content.find(s).unwrap());
    assert!(positions.windows(2).all(|p| p[0] < p[1]));
    assert!(!format!("{doc:?}").contains("Withheld"));
    assert_eq!(doc.metadata.fields["hidden_content"]["pages"], 1);
    assert!(doc.warnings.iter().any(|s| s.contains("binary")));
    assert!(doc.tables.is_empty());
    assert!(doc.blocks.iter().any(|b| {
        b.source == Source::Page { page: 1 } && doc.block_text(b).unwrap().contains("Sales.City")
    }));
}

const MODEL: &str = r#"{"compatibilityLevel":1567,"model":{
 "roles":[{"name":"Withheld role","members":[{"name":"Withheld user"}]}],
 "dataSources":[{"connectionString":"Server=reports.example;Database=Warehouse;Password=Withheld;Token=Withheld"}],
 "tables":[
   {"name":"Withheld table","isHidden":true,"columns":[{"name":"Withheld"}]},
   {"name":"City","columns":[{"name":"ID","dataType":"int64"}]},
   {"name":"Sales","columns":[{"name":"City"},{"name":"Net","dataType":"decimal"},{"name":"Withheld column","isHidden":true}],
    "measures":[{"name":"Withheld measure","isHidden":true},{"name":"Total","expression":["SUM("," Sales[Net])"]}],
    "partitions":[{"name":"Current","source":{"type":"m","expression":"File.Contents(\"orders.csv\")"}}]}],
 "relationships":[{"fromTable":"Sales","fromColumn":"City","toTable":"City","toColumn":"ID"},
                  {"fromTable":"Sales","fromColumn":"Withheld column","toTable":"City","toColumn":"ID"}],
 "expressions":[{"name":"Feed","kind":"m","expression":"Web.Contents(\"https://data.example/file?api_key=Withheld\")"}]
}}"#;

#[test]
fn template_dictionary_and_programs_have_separate_evidence() {
    let bytes = package(&[
        ("Version", "1.30"),
        ("Report/Layout", LAYOUT),
        ("DataModelSchema", MODEL),
    ]);
    let doc = Loader::default().load_bytes("input.pbix", bytes).unwrap();
    assert_eq!(label(doc.metadata.format), "pbit");
    for text in [
        "Total",
        "Sales[Net]",
        "decimal",
        "City.ID",
        "orders.csv",
        "reports.example",
    ] {
        assert!(doc.content.contains(text), "{text} in {}", doc.content);
    }
    assert!(!format!("{doc:?}").contains("Withheld"));
    assert!(doc.blocks.iter().any(|b| {
        b.kind == Kind::Code && doc.block_text(b).unwrap().contains("SUM(\n Sales[Net])")
    }));
}

#[test]
fn guard_the_whole_package_before_opening_a_part() {
    let loader = Loader::default();
    let marked = package(&[
        ("Version", "1.25"),
        ("Report/Layout", LAYOUT),
        (
            "docProps/custom.xml",
            r#"<Properties><property name="MSIP_Label_guid_Enabled"><value>true</value></property></Properties>"#,
        ),
    ]);
    let doc = loader.load_bytes("", marked).unwrap();
    assert_eq!(doc.metadata.fields["sensitivity_label"], "guid");
    assert!(doc.content.contains("Overview"));
    let encrypted = package(&[
        ("Version", "1.25"),
        ("Report/Layout", LAYOUT),
        ("EncryptedPackage", "encrypted"),
    ]);
    assert!(
        loader
            .load_bytes("", encrypted)
            .unwrap_err()
            .to_string()
            .contains("encrypted")
    );
    let bytes = package(&[("Version", "1.25"), ("Report/Layout", LAYOUT)]);
    let mut small = loader.clone();
    small.options.limits.max_archive_bytes = 64;
    assert!(matches!(
        small.load_bytes("", bytes.clone()),
        Err(Error::Limit("max_archive_bytes", _))
    ));
    small.options.limits = Default::default();
    small.options.limits.set_max_entries(1);
    assert!(matches!(
        small.load_bytes("", bytes),
        Err(Error::Limit(_, _))
    ));
    let near = package(&[("Version", "1.30"), ("Report/Notes", "anything")]);
    assert_eq!(archive(&near), Some("ZIP"));
    let deep = format!("{}0{}", "[".repeat(180), "]".repeat(180));
    let bad = package(&[("Version", "1.30"), ("Report/Layout", &deep)]);
    assert!(matches!(
        loader.load_bytes("", bad),
        Err(Error::Limit(_, _))
    ));
}

const ENTRY: &str = r#"{"version":"1.0","artifacts":[{"report":{"path":"North.Report"}}]}"#;
const DEFINITION: &str =
    r#"{"version":"4.0","datasetReference":{"byPath":{"path":"../North.SemanticModel"}}}"#;

#[test]
fn a_project_uses_saved_order_and_tmdl_with_multiline_measures() {
    let bytes = package(&[
        ("North.pbip", ENTRY),
        ("North.Report/definition.pbir", DEFINITION),
        (
            "North.Report/definition/pages/pages.json",
            r#"{"pageOrder":["z","hidden","a"]}"#,
        ),
        (
            "North.Report/definition/pages/a/page.json",
            r#"{"displayName":"Details"}"#,
        ),
        (
            "North.Report/definition/pages/hidden/page.json",
            r#"{"displayName":"Withheld","visibility":"HiddenInViewMode"}"#,
        ),
        (
            "North.Report/definition/pages/z/page.json",
            r#"{"displayName":"Summary"}"#,
        ),
        (
            "North.Report/definition/pages/z/visuals/1/visual.json",
            r#"{"visual":{"visualType":"card","query":{"queryState":{"Values":{"projections":[{"queryRef":"Revenue.Margin"}]}}}}}"#,
        ),
        (
            "North.Report/definition/pages/z/visuals/2/visual.json",
            r#"{"isHidden":true,"name":"group","visualGroup":{}}"#,
        ),
        (
            "North.Report/definition/pages/z/visuals/3/visual.json",
            r#"{"parentGroupName":"group","visual":{"visualType":"Withheld"}}"#,
        ),
        ("North.SemanticModel/definition/model.tmdl", "model Model\n"),
        (
            "North.SemanticModel/definition/tables/Revenue.tmdl",
            "table Revenue\n\
         \tcolumn 'Net sales'\n\t\tdataType: decimal\n\
         \tcolumn Withheld\n\t\tisHidden\n\
         \tmeasure Margin =\n\t\t\tSUM ( Revenue[Net sales] )\n\t\tformatString: 0%\n\
         \tmeasure 'Withheld measure' = 1\n\t\tisHidden\n\
         \tpartition Revenue = m\n\t\tsource =\n\t\t\tFile.Contents(\"ledger.csv\")\n",
        ),
        (
            "North.SemanticModel/definition/tables/Cost.tmdl",
            "table 'Cost data'\n\tcolumn Amount\n\t\tdataType: double\n",
        ),
        (
            "North.SemanticModel/definition/relationships.tmdl",
            "relationship id\n\tfromColumn: Revenue.'Net sales'\n\ttoColumn: 'Cost data'.Amount\n",
        ),
        (
            "North.SemanticModel/definition/roles/admin.tmdl",
            "role Withheld\n",
        ),
    ]);
    let doc = Loader::default().load_bytes("north.zip", bytes).unwrap();
    assert_eq!(label(doc.metadata.format), "pbip");
    assert!(doc.content.find("Summary").unwrap() < doc.content.find("Details").unwrap());
    for text in [
        "Revenue.Margin",
        "SUM ( Revenue[Net sales] )",
        "ledger.csv",
        "Revenue.Net sales → Cost data.Amount",
    ] {
        assert!(doc.content.contains(text), "{text} in {}", doc.content);
    }
    assert!(!format!("{doc:?}").contains("Withheld"));
}

#[test]
fn only_a_real_entry_path_can_read_its_own_siblings() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let entry = root.join("North.pbip");
    let report = root.join("North.Report");
    let model = root.join("North.SemanticModel");
    fs::create_dir(&report).unwrap();
    fs::create_dir(&model).unwrap();
    fs::write(&entry, ENTRY).unwrap();
    fs::write(report.join("definition.pbir"), DEFINITION).unwrap();
    fs::write(report.join("report.json"), LAYOUT).unwrap();
    fs::write(model.join("model.bim"), MODEL).unwrap();
    let loader = Loader::default();
    assert!(
        loader
            .load_bytes(&entry, ENTRY.as_bytes().to_vec())
            .is_err()
    );
    let doc = loader.load(&entry).unwrap();
    assert!(doc.content.contains("Overview"));
    assert!(doc.content.contains("Sales[Net]"));
    assert!(!format!("{doc:?}").contains("Withheld"));
    fs::write(
        report.join("report.json"),
        LAYOUT.replace("Overview", "Other"),
    )
    .unwrap();
    assert_ne!(
        loader.load(&entry).unwrap().metadata.sha256,
        doc.metadata.sha256
    );
    fs::write(&entry, ENTRY.replace("North.Report", "../North.Report")).unwrap();
    assert!(loader.load(&entry).is_err());
    #[cfg(unix)]
    {
        fs::write(&entry, ENTRY).unwrap();
        fs::rename(&model, root.join("unrelated")).unwrap();
        std::os::unix::fs::symlink(root.join("unrelated"), model).unwrap();
        assert!(loader.load(&entry).is_err());
    }
}

#[test]
fn split_pbir_preserves_default_button_text_and_qualified_fields() {
    let bytes = package(&[
        ("Version", "1.32"),
        ("Report/definition/report.json", "{}"),
        (
            "Report/definition/pages/pages.json",
            r#"{"pageOrder":["a"]}"#,
        ),
        (
            "Report/definition/pages/a/page.json",
            r#"{"displayName":"Retail"}"#,
        ),
        (
            "Report/definition/pages/a/visuals/v/visual.json",
            r#"{
           "visual":{"visualType":"card","query":{"queryState":{"Values":{"projections":[
              {"field":{"Measure":{"Expression":{"SourceRef":{"Entity":"Orders"}},"Property":"Margin"}}}
           ]}}}}}"#,
        ),
        (
            "Report/definition/pages/a/visuals/b/visual.json",
            r#"{
           "visual":{"visualType":"actionButton","objects":{"text":[{"properties":{"show":{"expr":{"Literal":{"Value":"true"}}}}},
             {"selector":{"id":"hover"},"properties":{"text":{"expr":{"Literal":{"Value":"'Withheld hover'"}}}}},
             {"selector":{"id":"default"},"properties":{"text":{"expr":{"Literal":{"Value":"'See details'"}}}}}]}}}"#,
        ),
        (
            "Report/definition/pages/a/visuals/b/mobile.json",
            "Withheld",
        ),
        (
            "Connections",
            r#"{"Connections":[{"ConnectionString":"Data Source=warehouse;Password=Withheld;User ID=Withheld"}]}"#,
        ),
    ]);
    let doc = Loader::default().load_bytes("sample", bytes).unwrap();
    assert!(doc.content.contains("See details"));
    assert!(doc.content.contains("Orders.Margin"));
    assert!(doc.content.contains("warehouse"));
    assert!(!format!("{doc:?}").contains("Withheld"));
}

#[test]
fn programs_do_not_publish_hidden_records_or_connection_secrets() {
    let data=br#"{"compatibilityLevel":1600,"model":{
        "tables":[{"name":"Accounts","columns":[{"name":"ID"},{"name":"Withheld","isHidden":true}],
        "partitions":[{"source":{"type":"m","expression":"Table.FromRecords({[ID=1, Withheld=2]})"}}]}],
        "expressions":[{"kind":"m","name":"ApiKey","expression":"\"Withheld\""},
        {"kind":"m","name":"GetData","expression":"Web.Contents(\"https://server\",[Headers=[Authorization=\"Withheld\"]])"}]
    }}"#;
    let doc = Loader::default()
        .load_bytes("model.bim", data.to_vec())
        .unwrap();
    assert!(doc.content.contains("Accounts"));
    assert!(doc.content.contains("Table.FromRecords"));
    assert!(!format!("{doc:?}").contains("Withheld"));
    assert!(!doc.warnings.is_empty());
}

#[test]
fn metadata_labels_are_separate_from_ambiguous_visibility() {
    let loader = Loader::default();
    let bytes = package(&[
        ("Report/Layout", LAYOUT),
        ("Version", "1.32"),
        ("Metadata", r#"{"SensitivityLabel":{"id":"Withheld"}}"#),
    ]);
    let doc = loader.load_bytes("book.pbix", bytes).unwrap();
    assert_eq!(doc.metadata.fields["sensitivity_label"], "Withheld");
    assert!(!doc.content.contains("Withheld"));
    let bytes = package(&[
        (
            "Report/Layout",
            r#"{"sections":[{"displayName":"Withheld","config":"broken"},{"displayName":"Public"}]}"#,
        ),
        ("Version", "1.20"),
    ]);
    let doc = loader.load_bytes("", bytes).unwrap();
    assert!(!format!("{doc:?}").contains("Withheld"));
    assert!(doc.content.contains("Public"));
    assert!(doc.metadata.fields["incomplete"] == true);
}

#[test]
fn location_markers_follow_original_page_positions_and_model_query_blocks() {
    let bytes = package(&[
        ("Version", "1.30"),
        ("Report/Layout", LAYOUT),
        ("DataModelSchema", MODEL),
    ]);
    let mut loader = Loader::default();
    loader.options.location_markers = true;
    let doc = loader.load_bytes("template.pbit", bytes).unwrap();
    assert!(doc.content.contains("<!-- page 1 -->"));
    assert!(!doc.content.contains("<!-- page 2 -->"));
    assert!(doc.content.contains("<!-- page 3 -->"));
    let model = &doc.metadata.fields["powerbi_model"];
    let at = model["queries"][0]["block"].as_u64().unwrap() as usize;
    assert!(
        doc.block_text(&doc.blocks[at])
            .unwrap()
            .contains("orders.csv")
    );
    assert_eq!(model["queries"][0]["language"], "m");
}

#[test]
fn raw_model_definitions_do_not_fall_back_to_a_text_dump() {
    let tmdl =
        "table Metrics\n\tmeasure Profit = SUM(Sales[Cost])\n\tcolumn Withheld\n\t\tisHidden\n";
    let doc = Loader::default()
        .load_bytes("model.bin", tmdl.as_bytes().to_vec())
        .unwrap();
    assert_eq!(label(doc.metadata.format), "tmdl");
    assert!(doc.content.contains("Measure Metrics[Profit]"));
    assert!(!doc.content.contains("Withheld"));
    let prose = "table header\nother ordinary details\n";
    let doc = Loader::default()
        .load_bytes("", prose.as_bytes().to_vec())
        .unwrap();
    assert_eq!(label(doc.metadata.format), "txt");
    let model = MODEL
        .replace("Sales", "Withheld")
        .replace("City", "Withheld");
    assert!(matches!(
        Loader::default().load_bytes("broken.bim", model.as_bytes()[..80].to_vec()),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn safe_partial_results_for_broken_supplementary_definitions() {
    let bytes = package(&[
        ("Version", "1.30"),
        ("Report/Layout", LAYOUT),
        ("DataModelSchema", MODEL),
        ("DataMashup", "truncated"),
    ]);
    let doc = Loader::default().load_bytes("", bytes).unwrap();
    assert!(doc.content.contains("Overview"));
    assert!(doc.content.contains("Sales[Net]"));
    assert!(doc.warnings.iter().any(|s| s.contains("mashup")));
}

#[test]
fn a_hidden_source_or_role_does_not_become_a_query_or_connection() {
    let bytes = br#"{"model":{
        "tables":[{"name":"Withheld","isHidden":true,"partitions":[{"source":{"dataSource":"a","query":"SELECT 1"}}]},
                  {"name":"Public","measures":[{"name":"Counter"}]}],
        "dataSources":[{"name":"a","connectionString":"Server=Withheld;Location=Withheld"}],
        "roles":[{"name":"Withheld","tablePermissions":[{"filterExpression":"Withheld"}]}]
    }}"#;
    let doc = Loader::default()
        .load_bytes("model.bim", bytes.to_vec())
        .unwrap();
    assert!(!format!("{doc:?}").contains("Withheld"));
    assert!(doc.content.contains("Counter"));
    assert!(doc.warnings.iter().any(|w| w.contains("formula")));
}

#[test]
fn preserve_report_when_the_model_folder_has_not_been_shared() {
    let dir = tempfile::tempdir().unwrap();
    let report = dir.path().join("North.Report");
    std::fs::create_dir(&report).unwrap();
    std::fs::write(report.join("definition.pbir"), DEFINITION).unwrap();
    std::fs::write(report.join("report.json"), LAYOUT).unwrap();
    let path = dir.path().join("North.pbip");
    std::fs::write(&path, ENTRY).unwrap();
    let doc = doctwill::load(path).unwrap();
    assert!(doc.content.contains("Overview"));
    assert!(doc.metadata.fields["incomplete"] == true);
    assert!(doc.warnings.iter().any(|w| w.contains("model")));
}

#[test]
fn a_sensitivity_label_in_a_nested_config_is_information() {
    let bytes = package(&[
        ("Version", "1.30"),
        (
            "Report/Layout",
            r#"{"sections":[{"config":{"sensitivityLabel":"protected"},"displayName":"Withheld"}]}"#,
        ),
    ]);
    let doc = Loader::default().load_bytes("report.pbix", bytes).unwrap();
    assert_eq!(doc.metadata.fields["sensitivity_label"], "protected");
    assert!(doc.content.contains("Withheld"));
}

#[test]
fn built_in_and_packaged_visual_names_have_a_literal_fallback() {
    let layout = r#"{"sections":[{"visualContainers":[
      {"config":{"singleVisual":{"visualType":"tableEx"}}},
      {"config":{"singleVisual":{"visualType":"pivotTable"}}},
      {"config":{"singleVisual":{"visualType":"PBI_CV_unique"}}},
      {"config":{"singleVisual":{"visualType":"custom_unknown"}}}
    ]}]}"#;
    let bytes = package(&[
        ("Version", "1.28"),
        ("Report/Layout", layout),
        (
            "Report/CustomVisuals/PBI_CV_unique/package.json",
            r#"{"visual":{"guid":"PBI_CV_unique","displayName":"Delivery window"}}"#,
        ),
    ]);
    let doc = Loader::default().load_bytes("", bytes).unwrap();
    for name in ["Table", "Matrix", "Delivery window", "custom_unknown"] {
        assert!(doc.content.contains(name), "{name}: {}", doc.content);
    }
    assert!(!doc.content.contains("PBI_CV_unique"));
}

#[test]
fn only_bare_decorations_share_one_line_per_page() {
    let layout = r#"{"sections":[{"visualContainers":[
      {"config":{"singleVisual":{"visualType":"image"}}},
      {"config":{"singleVisual":{"visualType":"basicShape"}}},
      {"config":{"singleVisual":{"visualType":"actionButton"}}},
      {"config":{"singleVisual":{"visualType":"image","vcObjects":{"title":[{"properties":{"text":"Company"}}]}}}},
      {"config":{"singleVisual":{"visualType":"shape","projections":{"Y":[{"queryRef":"T.Price"}]}}}},
      {"config":{"singleVisual":{"visualType":"actionButton","objects":{"text":[{"properties":{"text":"Next"}}]}}}},
      {"config":{"singleVisual":{"visualType":"shape","display":{"mode":"hidden"}}}}
    ]},{"visualContainers":[{"config":{"singleVisual":{"visualType":"shape"}}}]}]}"#;
    let bytes = package(&[("Version", "1.28"), ("Report/Layout", layout)]);
    let doc = Loader::default().load_bytes("", bytes).unwrap();
    assert_eq!(doc.metadata.fields["powerbi_visuals"], 7);
    for label in [
        "3 decorative visuals",
        "1 decorative visual",
        "Image — Company",
        "T.Price",
        "Next",
    ] {
        assert!(doc.content.contains(label), "{label}: {}", doc.content);
    }
    assert_eq!(doc.content.matches("Shape").count(), 1);
    assert_eq!(doc.content.matches("Button").count(), 1);
}

#[test]
fn shared_queries_need_a_visible_reference_or_parameter() {
    let data = br##"{"model":{
        "tables":[
          {"name":"Public","partitions":[
            {"source":{"type":"m","expression":["let Staging = 2, Other = \"PrivateFeed\" /* PrivateFeed */", "in #\"Sales feed\"(Staging) // PrivateFeed"]}},
            {"isHidden":true,"source":{"type":"m","expression":"PrivateFeed"}}
          ]},
          {"name":"Internal","isHidden":true,"partitions":[{"source":{"type":"m","expression":"PrivateFeed"}}]}
        ],
        "expressions":[
          {"kind":"m","name":"PrivateFeed","expression":"Sql.Database(\"Withheld\", \"hr\")"},
          {"kind":"m","name":"Staging","expression":"File.Contents(\"Withheld\")"},
          {"kind":"m","name":"Sales feed","expression":"(n) => Prices"},
          {"kind":"m","name":"Prices","expression":"if true then File.Contents(\"prices.csv\") else #\"Sales feed\"(0)"},
          {"kind":"m","name":"Region","expression":"\"Oslo\" meta [IsParameterQuery=true]"},
          {"kind":"m","name":"Feed","expression":"\"Withheld\""}
        ]}}"##;
    let doc = Loader::default()
        .load_bytes("m.bim", data.to_vec())
        .unwrap();
    assert!(!format!("{doc:?}").contains("Withheld"));
    for label in ["Query Sales feed", "Query Prices", "prices.csv", "Oslo"] {
        assert!(doc.content.contains(label), "{label}: {}", doc.content);
    }
    assert_eq!(doc.metadata.fields["powerbi_model"]["query_count"], 4);
}

#[test]
fn retain_the_report_without_following_a_non_sibling_model() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Project");
    let report = root.join("North.Report");
    let entry = root.join("North.pbip");
    let def = report.join("definition.pbir");
    let other = dir.path().join("North.SemanticModel");
    std::fs::create_dir_all(&report).unwrap();
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("model.bim"), MODEL).unwrap();
    std::fs::write(&entry, ENTRY).unwrap();
    std::fs::write(&def, DEFINITION.replace("../North", "../../North")).unwrap();
    std::fs::write(report.join("report.json"), LAYOUT).unwrap();
    for path in [entry, def] {
        let doc = doctwill::load(path).unwrap();
        assert!(doc.content.contains("Overview"));
        assert!(!doc.content.contains("Sales[Net]"));
        assert!(doc.metadata.fields["incomplete"] == true);
        assert!(doc.warnings.iter().any(|w| w.contains("sibling")));
    }
}

#[test]
fn model_descriptions_stay_with_their_visible_definitions() {
    let tmdl = "/// Regional orders\n/// Before tax\ntable Sales\n\
        \t/// Local currency\n\tcolumn Net\n\t\tdataType: decimal\n\
        \t/// Withheld\n\tcolumn Internal\n\t\tisHidden\n\
        \t/// Sum in local currency\n\tmeasure Total = SUM(Sales[Net])\n";
    let bim = r#"{"model":{"tables":[{"name":"Sales","description":["Regional orders","Before tax"],
        "columns":[{"name":"Net","description":"Local currency","dataType":"decimal"},
                   {"name":"Internal","description":"Withheld","isHidden":true}],
        "measures":[{"name":"Total","description":"Sum in local currency","expression":"SUM(Sales[Net])"}]}]}}"#;
    for (path, value) in [("model.bim", bim), ("Sales.tmdl", tmdl)] {
        let doc = Loader::default()
            .load_bytes(path, value.as_bytes().to_vec())
            .unwrap();
        let positions = [
            "## Sales",
            "Regional orders",
            "Before tax",
            "Column · Net",
            "Local currency",
            "Measure Sales[Total]",
            "Sum in local currency",
            "SUM(Sales[Net])",
        ]
        .map(|s| {
            doc.content
                .find(s)
                .unwrap_or_else(|| panic!("{s}: {}", doc.content))
        });
        assert!(positions.windows(2).all(|w| w[0] < w[1]));
        assert!(!format!("{doc:?}").contains("Withheld"));
    }
}
