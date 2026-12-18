//! Rows of DocTwill's own merged-table markup.
use doctwill::{Loader, passages};

#[test]
fn a_control_character_in_a_merged_table_does_not_lose_every_passage() {
    let html = "<table><tr><th colspan=2>A</th></tr>\
                <tr><td>&#7;x</td><td>1\u{b}2</td></tr></table><p>End</p>";
    let doc = Loader::default()
        .load_bytes("a.html", html.as_bytes().to_vec())
        .unwrap();
    let all = passages(&doc, 400, 400, 0).unwrap();
    assert!(all.iter().any(|p| p.text.contains("|  x | 1 2 |")));
    assert!(all.iter().any(|p| p.text.contains("End")));
}
