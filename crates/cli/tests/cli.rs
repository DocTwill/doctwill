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
fn batch_reads_the_templates_and_flat_files_of_a_folder() {
    let flat = concat!(
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
        r#"xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" "#,
        r#"office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text>"#,
        "<text:p>Bolts</text:p></office:text></office:body></office:document>"
    );
    let folder = tempfile::tempdir().unwrap();
    // The content says what a file is, but the name says whether a folder gives it.
    for name in ["a.OTT", "b.bak", "c.fodt", "d.xlam"] {
        fs::write(folder.path().join(name), flat).unwrap();
    }
    let result = Command::new(env!("CARGO_BIN_EXE_doctwill"))
        .arg(folder.path())
        .args(["--format", "batch"])
        .output()
        .unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    let items: Vec<serde_json::Value> = stdout
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let names: Vec<_> = items.iter().map(|item| &item["path"]).collect();
    assert_eq!(names, ["a.OTT", "c.fodt", "d.xlam"]);
    assert!(items.iter().all(|i| i["document"]["content"] == "Bolts"));
}

#[test]
fn a_limit_is_told_with_the_option_that_takes_a_larger_one() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("parts.csv");
    fs::write(&file, "part,count\nA-7,300\nB-9,12\nC-4,8\n").unwrap();
    let run = |arguments: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_doctwill"))
            .arg(&file)
            .args(arguments)
            .output()
            .unwrap();
        (
            result.status.code(),
            String::from_utf8(result.stdout).unwrap(),
            String::from_utf8(result.stderr).unwrap(),
        )
    };
    let (code, _, said) = run(&["--max-input-bytes", "20"]);
    assert_eq!(code, Some(2));
    assert_eq!(
        said,
        "doctwill: exceeded max_input_bytes (20). Use --max-input-bytes to allow more.\n"
    );
    // A table ends at a row.
    for (option, limit) in [("--max-blocks", "3"), ("--max-cells", "6")] {
        let (code, out, said) = run(&[option, limit]);
        assert_eq!(code, Some(0), "{said}");
        assert!(out.contains("B-9") && !out.contains("C-4"), "{out}");
        assert!(said.contains("is reached"), "{said}");
    }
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

fn failed(command: &mut Command) -> String {
    let result = command.output().unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    String::from_utf8(result.stderr).unwrap()
}

#[test]
fn a_wrong_path_is_named_with_the_folder_it_was_looked_for_in() {
    let folder = tempfile::tempdir().unwrap();
    let here = folder.path().canonicalize().unwrap();
    for format in ["markdown", "json", "agent", "rows", "records", "batch"] {
        let text = failed(
            Command::new(env!("CARGO_BIN_EXE_doctwill"))
                .args(["reports/nope.csv", "--format", format])
                .current_dir(&here),
        );
        assert_eq!(
            text,
            format!(
                "doctwill: No such file in the current folder {}: reports/nope.csv\n",
                here.display()
            ),
            "{format}"
        );
    }
    let path = here.join("nope.pdf");
    let text = failed(Command::new(env!("CARGO_BIN_EXE_doctwill")).arg(&path));
    assert_eq!(
        text,
        format!("doctwill: No such file: {}\n", path.display())
    );
}

#[test]
fn a_folder_without_the_batch_format_says_what_to_use() {
    let folder = tempfile::tempdir().unwrap();
    for arguments in [&[][..], &["--to", "text"], &["--format", "rows"]] {
        let text = failed(
            Command::new(env!("CARGO_BIN_EXE_doctwill"))
                .arg(".")
                .args(arguments)
                .current_dir(folder.path()),
        );
        assert_eq!(
            text,
            "doctwill: . is a folder, not a file. Use --format batch (-f batch) to read every file in it.\n"
        );
    }
}

/// A picture with dark bars in rows, which the reader takes for lines of text.
fn bars() -> Vec<u8> {
    let (width, height) = (400usize, 160usize);
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let line = y % 40 > 12 && y % 40 < 30 && x > 20 && x < 380;
            let dark = line && (x / 4) % 2 == 0 && (x / 40) % 5 != 4;
            pixels.extend([if dark { 0 } else { 255 }; 3]);
        }
    }
    let size = 54 + pixels.len();
    let mut data = b"BM".to_vec();
    data.extend((size as u32).to_le_bytes());
    data.extend([0; 4]);
    data.extend(54u32.to_le_bytes());
    data.extend(40u32.to_le_bytes());
    data.extend((width as u32).to_le_bytes());
    data.extend((height as u32).to_le_bytes());
    data.extend([1, 0, 24, 0]);
    data.extend([0; 24]);
    data.extend(pixels);
    data
}

#[test]
fn a_missing_tesseract_is_not_called_a_wrong_option() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("scan.bmp");
    fs::write(&path, bars()).unwrap();
    let text = failed(
        Command::new(env!("CARGO_BIN_EXE_doctwill"))
            .arg(&path)
            .arg("--ocr")
            .env("PATH", folder.path()),
    );
    assert!(
        text.starts_with("doctwill: Tesseract is not installed: install it"),
        "{text}"
    );
}
