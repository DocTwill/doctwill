//! Spell presentation forms as letters for search: the Latin ligatures, and the
//! letters of Arabic and Hebrew in the shapes that a font draws. Do this after
//! layout: a glyph still has one width and one origin on the printed page.
use doctwill_core::Document;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

/// U+FB00..FB06, UnicodeData compatibility decompositions. The long s of
/// U+FB05 itself decomposes to s.
const LETTERS: [&str; 7] = ["ff", "fi", "fl", "ffi", "ffl", "st", "st"];

/// Whether a character is the shape of a letter or of some of them, not a sign of its
/// own as those of the rial and of the blessings behind a name, from U+FDFA on.
fn form(c: char) -> bool {
    matches!(c, 'ﬀ'..='ﬆ' | '\u{fb1d}'..='\u{fdf9}' | '\u{fe70}'..='\u{fefc}')
}

/// Whether a text can hold such a form. All of them begin with one byte, and few other
/// characters do.
fn contains(text: &str) -> bool {
    let bytes = text.as_bytes();
    memchr::memchr_iter(0xef, bytes).any(|at| {
        let next = bytes.get(at + 1);
        next.is_some_and(|b| matches!(b, 0xac..=0xb7 | 0xb9..=0xbb))
    })
}

fn spell(form: char, out: &mut String) {
    match form {
        'ﬀ'..='ﬆ' => out.push_str(LETTERS[form as usize - 'ﬀ' as usize]),
        // Fonts that draw the word for God without its first letter show that one before it.
        '\u{fdf2}' if out.ends_with('\u{627}') => out.push_str("\u{644}\u{644}\u{647}"),
        // A vowel sign alone stands on a blank or on the line that joins two letters.
        _ => out.extend(
            std::iter::once(form)
                .nfkc()
                .filter(|c| !matches!(c, ' ' | '\u{640}')),
        ),
    }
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
        } else if form(ch) {
            out.push_str(&text[start..at]);
            spell(ch, out);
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
        // Rebase block offsets in one pass, preserving markers and row separators.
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
    fn letters_of_arabic_and_hebrew_are_spelled_in_reading_order() {
        for (forms, letters) in [
            ("ﺷﻜﻮه", "شكوه"),
            ("ﻻ ﻵ", "لا لآ"),
            ("ﭘﮋوﻫﺶ ﮔﯿﺎه", "پژوهش گیاه"),
            ("ﷲ اﷲ", "الله الله"),
            ("ﺑ\u{fe77}", "ب\u{64e}"),
            ("ﺑ\u{fc60}", "ب\u{64e}\u{651}"),
            ("\u{fb2c}\u{fb4b}", "\u{5e9}\u{5bc}\u{5c1}\u{5d5}\u{5b9}"),
            ("ﷺ ﷼ ﴾ ﴿ ، （", "ﷺ ﷼ ﴾ ﴿ ، （"),
        ] {
            let mut text = forms.to_owned();
            expand(&mut text);
            assert_eq!(text, letters, "{forms}");
        }
    }

    #[test]
    fn links_keep_their_address() {
        let mut text = "[oﬃce](https://example.org/a(ﬁle%29) ﬂower".to_owned();
        expand(&mut text);
        assert_eq!(text, "[office](https://example.org/a(ﬁle%29) flower");
    }
}
