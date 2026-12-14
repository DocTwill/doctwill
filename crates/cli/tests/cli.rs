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
