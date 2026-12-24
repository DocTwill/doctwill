//! Passages of the macros of a workbook: what each procedure does, in the words of the reader. `ingest()`
//! of the Python package packs the same words.
use crate::{Shown, cite};
use doctwill::Document;
use serde_json::json;

/// One passage for each procedure that has words, or several where they are long.
pub(crate) fn passages(name: &str, doc: &Document, most: usize) -> Vec<Shown> {
    let flows = doc.metadata.fields.get("workflows");
    let procedures = flows.and_then(|flows| flows["procedures"].as_array());
    let mut shown = Vec::new();
    for procedure in procedures.into_iter().flatten() {
        let Some(words) = procedure["description"].as_str() else {
            continue;
        };
        let evidence = json!({
            "module": procedure["module"],
            "procedure": procedure["name"],
            "lines": [procedure["start_line"], procedure["end_line"]],
        });
        shown.extend(parts(words, most).into_iter().map(|text| Shown {
            cite: cite(name, std::slice::from_ref(&evidence)),
            kind: Some("program"),
            headings: Vec::new(),
            index_text: text.clone(),
            text,
            evidence: vec![evidence.clone()],
        }));
    }
    shown
}

/// The lines of a text in parts of at most so many characters. The first line names the macro, so each
/// part begins with it where there is room.
fn parts(words: &str, most: usize) -> Vec<String> {
    let long = |text: &str| text.chars().count();
    let head = words.lines().next().unwrap_or_default();
    let mut parts: Vec<String> = Vec::new();
    for line in words.lines() {
        let letters: Vec<char> = line.chars().collect();
        // A step that is longer than a passage is cut where the passage ends.
        for piece in letters.chunks(most.max(1)) {
            match parts.last_mut() {
                Some(part) if long(part) + 1 + piece.len() <= most => part.push('\n'),
                Some(_) if long(head) + 1 + piece.len() <= most => parts.push(format!("{head}\n")),
                _ => parts.push(String::new()),
            }
            let part = parts.last_mut().expect("there is one now");
            part.extend(piece);
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::parts;

    #[test]
    fn a_long_macro_is_cut_between_its_steps() {
        let words = "Macro A.B\n• reads A1\n• writes B1\n• ends";
        assert_eq!(parts(words, 100), [words]);
        let cut = [
            "Macro A.B\n• reads A1",
            "Macro A.B\n• writes B1",
            "Macro A.B\n• ends",
        ];
        assert_eq!(parts(words, 21), cut);
        // No room for the name beside a step.
        assert_eq!(
            parts("Macro A.B\n• writes B1", 11),
            ["Macro A.B", "• writes B1"]
        );
        for most in 1..40 {
            let parts = parts(words, most);
            assert!(parts.iter().all(|part| part.chars().count() <= most));
            let joined = parts.concat().replace(['\n', ' '], "");
            assert!(joined.contains("•ends"), "{most} {joined}");
        }
    }
}
