//! Spell Latin presentation ligatures as letters for search. Do this after
//! layout: a glyph still has one width and one origin on the printed page.
use doctwill_core::Document;
use serde_json::Value;

/// U+FB00..FB06, UnicodeData compatibility decompositions. The long s of
/// U+FB05 itself decomposes to s. No other compatibility forms are changed.
const LETTERS: [&str; 7] = ["ff", "fi", "fl", "ffi", "ffl", "st", "st"];

fn contains(text: &str) -> bool {
    memchr::memmem::find(text.as_bytes(), b"\xef\xac").is_some()
}

// Link labels are page text, but a URI supplied by an annotation must still
// point to the original target. Both PDF converters escape ')' and spaces
// in destinations. An opening '(' may be literal, as in many DOI links.
fn append(text: &str, out: &mut String) {
    let mut start = 0;
    let mut destination = false;
    for (at, ch) in text.char_indices() {
        if destination {
            destination = ch != ')' && !ch.is_whitespace();
        } else if ch == '(' && text[..at].ends_with(']') {
            destination = true;
        } else if matches!(ch, 'ﬀ'..='ﬆ') {
            out.push_str(&text[start..at]);
            out.push_str(LETTERS[ch as usize - 'ﬀ' as usize]);
            start = at + ch.len_utf8();
        }
    }
    out.push_str(&text[start..]);
}

pub(super) fn expand(text: &mut String) {
    if contains(text) {
        let mut spelled = String::with_capacity(text.len());
        append(text, &mut spelled);
        *text = spelled;
    }
}

pub(super) fn finish(doc: &mut Document) {
    if contains(&doc.content) {
        // None of the expansions increases the UTF-8 byte length. Rebase
        // block offsets in one pass, preserving markers and row separators.
        let mut content = String::with_capacity(doc.content.len());
        let mut cursor = 0;
        for block in &mut doc.blocks {
            content.push_str(&doc.content[cursor..block.start]);
            let text = &doc.content[block.start..block.end];
            cursor = block.end;
            block.start = content.len();
            if contains(text) {
                append(text, &mut content);
            } else {
                content.push_str(text);
            }
            block.end = content.len();
        }
        content.push_str(&doc.content[cursor..]);
        doc.content = content;
    }
    for table in &mut doc.tables {
        for header in &mut table.headers {
            expand(header);
        }
        for cell in table.cells.iter_mut().flatten() {
            expand(&mut cell.text);
        }
    }
    let fields = &mut doc.metadata.fields;
    if let Some(Value::Array(parts)) = fields.get_mut("table_parts") {
        for part in parts {
            for key in ["caption", "header", "first_rows", "last_rows"] {
                if let Some(Value::String(text)) = part.get_mut(key) {
                    expand(text);
                }
            }
        }
    }
    if let Some(Value::Array(figures)) = fields.get_mut("figure_text") {
        for figure in figures {
            if let Some(Value::Array(runs)) = figure.get_mut("runs") {
                for run in runs {
                    if let Some(Value::String(text)) = run.get_mut("text") {
                        expand(text);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_seven_letter_ligatures_change() {
        let mut text = "ﬀ ﬁ ﬂ ﬃ ﬄ ﬅ ﬆ Æ Œ ① ８ ² ⅲ א ﬇ ﬓ".to_owned();
        expand(&mut text);
        assert_eq!(text, "ff fi fl ffi ffl st st Æ Œ ① ８ ² ⅲ א ﬇ ﬓ");
    }

    #[test]
    fn links_keep_their_address() {
        let mut text = "[oﬃce](https://example.org/a(ﬁle%29) ﬂower".to_owned();
        expand(&mut text);
        assert_eq!(text, "[office](https://example.org/a(ﬁle%29) flower");
    }
}
