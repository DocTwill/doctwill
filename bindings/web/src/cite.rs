//! The place of a passage in words. `_place` in the Python package words the `cite` of
//! `convert(path, to="chunks")` in the same way, from the same evidence.
use serde_json::Value;

/// Where a passage stands: the name of its file, then the sheet and its cells, the page, the slide, the
/// macro, the layer, the lines, rows or items. `evidence` holds one entry for each part of the passage.
pub fn cite(name: &str, evidence: &[Value]) -> String {
    let mut words = vec![name.to_owned()];
    let is = |entry: &Value, kind: &str| entry["type"] == kind;
    let cad = |entry: &Value| is(entry, "cad") || entry.get("layout").is_some();
    let pages = numbers(evidence, "page", |_| true);
    let slides = numbers(evidence, "slide", |_| true);
    let sheets = texts(evidence, "sheet", |_| true);
    let placed = ["range", "cell", "row"]
        .iter()
        .any(|key| evidence.iter().any(|entry| !entry[*key].is_null()));
    if sheets.len() > 1 && !placed {
        // An overview of a workbook names its sheets and no cells.
        words.push(format!("sheets {}", first(&sheets, "…")));
    } else if let Some(sheet) = sheets.first() {
        words.push(sheet.clone());
        words.extend(on_sheet(sheet, evidence));
    } else if !pages.is_empty() {
        words.extend(span("page", &pages));
    } else if !slides.is_empty() {
        words.extend(span("slide", &slides));
    }
    let named = !(sheets.is_empty() && pages.is_empty() && slides.is_empty());
    let macros: Vec<&Value> = (evidence.iter())
        .filter(|entry| {
            entry["procedure"]
                .as_str()
                .is_some_and(|name| !name.is_empty())
        })
        .collect();
    if !macros.is_empty() {
        words.extend(program(&macros));
    } else if evidence.iter().any(cad) {
        words.extend(texts(evidence, "layout", |_| true).into_iter().next());
        for (word, key, more) in [("layer", "layer", ""), ("handle", "handle", "…")] {
            let names = texts(evidence, key, |_| true);
            words.extend(match names.len() {
                0 => None,
                1 => Some(format!("{word} {}", names[0])),
                _ => Some(format!("{word}s {}", first(&names, more))),
            });
        }
    } else if !named {
        let mut lines = numbers(evidence, "first", |_| true);
        lines.extend(numbers(evidence, "last", |_| true));
        let found = span("line", &lines)
            .or_else(|| span("row", &rows(evidence, |entry| is(entry, "row"))))
            .or_else(|| span("item", &numbers(evidence, "element", |e| is(e, "element"))));
        words.extend(found);
    }
    words.join(", ")
}

fn numbers(evidence: &[Value], key: &str, keep: impl Fn(&Value) -> bool) -> Vec<u64> {
    let kept = evidence.iter().filter(|entry| keep(entry));
    kept.filter_map(|entry| entry[key].as_u64()).collect()
}

/// The different texts of a key, in their order.
fn texts(evidence: &[Value], key: &str, keep: impl Fn(&Value) -> bool) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for text in (evidence.iter().filter(|entry| keep(entry))).filter_map(|e| e[key].as_str()) {
        if !found.iter().any(|known| known == text) {
            found.push(text.to_owned());
        }
    }
    found
}

/// The first and the last row of each entry.
fn rows(evidence: &[Value], keep: impl Fn(&Value) -> bool) -> Vec<u64> {
    let ends = (evidence.iter()).filter(|entry| !entry["row"].is_null() && keep(entry));
    ends.flat_map(|entry| [entry["row"].as_u64(), entry["last_row"].as_u64()])
        .flatten()
        .collect()
}

/// `page 3` or `pages 3-4`.
fn span(word: &str, numbers: &[u64]) -> Option<String> {
    let (low, high) = (numbers.iter().min()?, numbers.iter().max()?);
    Some(match low == high {
        true => format!("{word} {low}"),
        false => format!("{word}s {low}-{high}"),
    })
}

/// Three names at most, and a sign that there are more.
fn first(names: &[String], more: &str) -> String {
    let shown = names[..names.len().min(3)].join(", ");
    shown + if names.len() > 3 { more } else { "" }
}

/// The cells of the first sheet that a passage names, or else its rows.
fn on_sheet(sheet: &str, evidence: &[Value]) -> Option<String> {
    let here = |entry: &Value| entry["sheet"] == sheet;
    let mut cells = texts(evidence, "range", here);
    if cells.is_empty() {
        cells = texts(evidence, "cell", here);
    }
    if cells.is_empty() {
        return span("row", &rows(evidence, here));
    }
    // People are shown the cells of the passage, and not those of the titles above them.
    let own = texts(evidence, "range", |entry| {
        here(entry) && entry["role"] != "title"
    });
    let own = if own.is_empty() { cells } else { own };
    let more = if own.len() > 3 { "…" } else { "" };
    Some(own[..own.len().min(3)].join(",") + more)
}

/// The macros. Lines are counted in a module, so a passage of several procedures names no lines.
fn program(macros: &[&Value]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for entry in macros {
        let parts = [&entry["module"], &entry["procedure"]].map(|part| part.as_str());
        let name = parts.into_iter().flatten().filter(|part| !part.is_empty());
        let name = name.collect::<Vec<_>>().join(".");
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if names.len() > 1 {
        return vec![format!("macros {}", first(&names, "…"))];
    }
    let lines = macros.iter().filter_map(|entry| entry["lines"].as_array());
    let lines: Vec<u64> = lines.flatten().filter_map(Value::as_u64).collect();
    let mut words = vec![format!("macro {}", names[0])];
    words.extend(span("line", &lines));
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn places_are_worded_as_in_python() {
        let cases = [
            (json!([{"type": "page", "page": 3}]), "page 3"),
            (
                json!([{"type": "page", "page": 4}, {"type": "page", "page": 3}]),
                "pages 3-4",
            ),
            (json!([{"type": "slide", "slide": 7}]), "slide 7"),
            (
                json!([{"sheet": "Stock", "range": "A4:F7"}, {"sheet": "Stock", "range": "A1", "role": "title"}]),
                "Stock, A4:F7",
            ),
            (
                json!([{"sheet": "Stock", "cell": "F4", "range": "F4:F7"}]),
                "Stock, F4:F7",
            ),
            (
                json!([{"sheet": "Stock"}, {"sheet": "Order"}, {"module": "Purchasing"}]),
                "sheets Stock, Order",
            ),
            (
                json!([{"type": "sheet", "sheet": "Stock", "row": 4}, {"type": "sheet", "sheet": "Stock", "row": 7}]),
                "Stock, rows 4-7",
            ),
            (
                json!([{"type": "sheet", "sheet": "Stock", "row": null}]),
                "Stock",
            ),
            (
                json!([{"module": "Purchasing", "procedure": "AddLine", "lines": [11, 16]}]),
                "macro Purchasing.AddLine, lines 11-16",
            ),
            (
                json!([{"module": "A", "procedure": "B", "lines": [1, 2]}, {"procedure": "C", "lines": [1, 4]}]),
                "macros A.B, C",
            ),
            (
                json!([{"type": "lines", "first": 2, "last": 9}]),
                "lines 2-9",
            ),
            (json!([{"type": "row", "row": 2}]), "row 2"),
            (
                json!([{"type": "element", "element": 5}, {"type": "element", "element": 6}]),
                "items 5-6",
            ),
            (
                json!([{"type": "cad", "layout": "Model", "layer": "PIPES", "handle": "2A"}]),
                "Model, layer PIPES, handle 2A",
            ),
            (
                json!([
                    {"type": "cad", "layout": "Model", "layer": "A", "handle": "1"},
                    {"type": "cad", "layout": "Model", "layer": "B", "handle": "2"},
                    {"type": "cad", "layout": "Model", "layer": "B", "handle": "3"},
                    {"type": "cad", "layout": "Model", "layer": "B", "handle": "4"},
                ]),
                "Model, layers A, B, handles 1, 2, 3…",
            ),
        ];
        for (evidence, words) in &cases {
            let evidence = evidence.as_array().unwrap();
            assert_eq!(cite("a", evidence), format!("a, {words}"));
        }
        assert_eq!(cite("a.docx", &[json!({"type": "document"})]), "a.docx");
    }
}
