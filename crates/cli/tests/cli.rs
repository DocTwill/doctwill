use std::fs;
use std::process::Command;

#[test]
fn batch_output_is_json_lines_even_when_one_member_fails() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("a.txt"), "Accepted").unwrap();
    fs::write(folder.path().join("b.json"), "{").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_doctwill"))
        .arg(folder.path())
        .args(["--format", "batch", "--workers", "2"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    let stdout = String::from_utf8(result.stdout).unwrap();
    let items: Vec<serde_json::Value> = stdout
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["document"]["content"], "Accepted");
    assert_eq!(items[1]["path"], "b.json");
    assert!(items[1]["error"].is_string());
}

#[test]
fn batch_reads_a_folder_of_more_files_than_max_entries() {
    // max_entries bounds the members of an archive. A folder the caller
    // names is not one: every file in it is read.
    let folder = tempfile::tempdir().unwrap();
    for n in 0..4200 {
        fs::write(
            folder.path().join(format!("n{n:05}.txt")),
            format!("note {n}"),
        )
        .unwrap();
    }
    let result = Command::new(env!("CARGO_BIN_EXE_doctwill"))
        .arg(folder.path())
        .args(["--format", "batch", "--workers", "4"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(0), "{stderr}");
    let stdout = String::from_utf8(result.stdout).unwrap();
    let items: Vec<serde_json::Value> = stdout
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(items.len(), 4200);
    for (n, item) in items.iter().enumerate() {
        assert_eq!(item["path"], format!("n{n:05}.txt"));
        assert_eq!(item["document"]["content"], format!("note {n}"));
    }
}

#[test]
fn to_writes_every_text_output_whatever_the_file_is_named() {
    let folder = tempfile::tempdir().unwrap();
    // Markdown under a PDF name: the content decides and the warning says so.
    let path = folder.path().join("plant.pdf");
    fs::write(
        &path,
        "# Costs\n\n| Item | Cost |\n| --- | --- |\n| Pump | 1,200 |\n",
    )
    .unwrap();
    let run = |to: &str| {
        let result = Command::new(env!("CARGO_BIN_EXE_doctwill"))
            .arg(&path)
            .args(["--to", to])
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(0),
            "{to}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert!(
            stderr.contains("plant.pdf is Markdown, not PDF"),
            "{stderr}"
        );
        String::from_utf8(result.stdout).unwrap()
    };
    assert!(run("md").starts_with("# Costs"));
    assert!(run("text").contains("Pump\t1,200"));
    let xml = run("xml");
    assert!(
        xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<document"),
        "{xml}"
    );
    assert!(
        xml.contains("<heading level=\"1\">Costs</heading>"),
        "{xml}"
    );
    assert!(
        xml.contains("<row header=\"true\"><cell column=\"1\">Item</cell>"),
        "{xml}"
    );
    assert!(run("html").contains("<th>Item</th>"));
    let json: serde_json::Value = serde_json::from_str(&run("json")).unwrap();
    assert_eq!(json["metadata"]["format"], "md");
    let wrong = Command::new(env!("CARGO_BIN_EXE_doctwill"))
        .arg(&path)
        .args(["--to", "yaml"])
        .output()
        .unwrap();
    assert_eq!(wrong.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("markdown, text, html, xml or json"));
}
