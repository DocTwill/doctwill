//! Lettering in capitals, in the index text of a drawing.
//!
//! Lettering standards (ASME Y14.2, ISO 3098) make capitals the convention of
//! a drawing. Where most of the words that a drawing writes are in capitals,
//! its capitals mark nothing, and people who search for those words type them
//! in lower case: the index text of the drawing's lettering then writes them
//! in lower case. The text of the drawing and its evidence keep them. In a
//! drawing that mixes both, capitals mark something, and nothing changes.
//!
//! A token with a digit is a code (P-101, VLV12A, M8x40) and keeps its
//! letters. So do the names that the reader writes beside the drawing's own
//! words: the name of a placed block, the tag of an attribute, the kind of an
//! object, and every record, which states stored values.

use std::borrow::Cow;
use std::ops::Range;

/// Capitals are a drawing's convention when more than this share of the words
/// that it writes are in capitals: most of them. Where exactly half are, the
/// drawing mixes both.
pub const CONVENTION: f64 = 0.5;

/// The words that a drawing writes: those in capitals, and those with letters
/// of either case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub capitals: usize,
    pub cased: usize,
}

impl Tally {
    /// Count the words that a lettering block writes for an object of
    /// `entity`, as the reader words the block.
    pub fn block(&mut self, text: &str, entity: &str) {
        for range in own(text, entity) {
            self.text(&text[range]);
        }
    }

    /// Count the words of a text that the drawing writes whole, such as a
    /// cell of a table.
    pub fn text(&mut self, text: &str) {
        words(text, |_, capitals| {
            self.cased += 1;
            self.capitals += usize::from(capitals);
        });
    }

    /// Whether capitals are the convention of the drawing.
    pub fn capitals(&self) -> bool {
        self.cased > 0 && self.capitals as f64 > CONVENTION * self.cased as f64
    }
}

/// The index form of a lettering block of a drawing whose convention is
/// capitals: the words in capitals that the drawing writes, in lower case.
/// The block keeps its lines.
pub fn index_form<'a>(text: &'a str, entity: &str) -> Cow<'a, str> {
    lower(text, &index_words(text, entity))
}

/// The places of the words that the index form of a lettering block writes in
/// lower case, in order. A passage that holds only a piece of the block
/// lowers the words of that piece by their places, so that a word keeps the
/// place that it has in the whole block: a code cut in two stays a code, and
/// the tag of an attribute stays a tag.
pub fn index_words(text: &str, entity: &str) -> Vec<Range<usize>> {
    let mut found = vec![];
    for range in own(text, entity) {
        let at = range.start;
        words(&text[range], |word, capitals| {
            if capitals {
                found.push(at + word.start..at + word.end);
            }
        });
    }
    found
}

/// A text with its words in capitals in lower case, apart from the words of
/// codes.
pub fn lowered(text: &str) -> Cow<'_, str> {
    let mut found = vec![];
    words(text, |range, capitals| {
        if capitals {
            found.push(range);
        }
    });
    lower(text, &found)
}

/// A text with the words at `places` in lower case.
fn lower<'a>(text: &'a str, places: &[Range<usize>]) -> Cow<'a, str> {
    if places.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for range in places {
        out.push_str(&text[at..range.start]);
        // The whole word at once, so that a Greek sigma ends a word as ς.
        out.push_str(&text[range.clone()].to_lowercase());
        at = range.end;
    }
    out.push_str(&text[at..]);
    Cow::Owned(out)
}

/// Each word of a text outside codes, with whether it is written in
/// capitals. A word is a run of letters, with an apostrophe between two of
/// them, that has at least two letters of either case; a single capital is a
/// label (detail A, section B-B) and no word. A token, what stands between
/// two spaces, that holds a digit is a code.
fn words(text: &str, mut each: impl FnMut(Range<usize>, bool)) {
    let mut start = 0;
    for token in text.split(char::is_whitespace) {
        let offset = start;
        start += token.len()
            + text[start + token.len()..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
        if token.is_empty() || token.chars().any(char::is_numeric) {
            continue;
        }
        let chars: Vec<(usize, char)> = token.char_indices().collect();
        let mut i = 0;
        while i < chars.len() {
            if !chars[i].1.is_alphabetic() {
                i += 1;
                continue;
            }
            let first = i;
            let mut last = i;
            i += 1;
            while i < chars.len() {
                let c = chars[i].1;
                let joins = matches!(c, '\'' | '’')
                    && chars.get(i + 1).is_some_and(|(_, n)| n.is_alphabetic());
                if c.is_alphabetic() || joins {
                    last = i;
                    i += 1;
                } else {
                    break;
                }
            }
            let word = &chars[first..=last];
            let cased = word
                .iter()
                .filter(|(_, c)| c.is_uppercase() || c.is_lowercase())
                .count();
            if cased >= 2 {
                let capitals = word.iter().all(|(_, c)| !c.is_lowercase());
                let end = chars[last].0 + chars[last].1.len_utf8();
                each(offset + chars[first].0..offset + end, capitals);
            }
        }
    }
}

/// The stretches of a lettering block that the drawing writes, as the reader
/// words the block for an object of `entity`: the whole text of a text and of
/// a row of a table (`TABLE`, the cells and the pipes between them); the
/// text of a leader and the values of the block that it shows; the text that
/// a dimension shows; the value of an attribute after its tag; and the values
/// of the attributes of a block placement after the line that names its
/// block. A record, a tolerance, a picture, an underlay and every other
/// object whose line names it write nothing of the drawing's own.
fn own(text: &str, entity: &str) -> Vec<Range<usize>> {
    if record(text) {
        return vec![];
    }
    match entity {
        "TEXT" | "MTEXT" | "TABLE" => std::iter::once(0..text.len()).collect(),
        "MULTILEADER" | "INSERT" | "MINSERT" => content(text),
        "ATTRIB" | "ATTDEF" => attribute(text).into_iter().collect(),
        "DIMENSION" => dimension(text).into_iter().collect(),
        _ => vec![],
    }
}

/// A record line states stored values as a JSON object.
fn record(text: &str) -> bool {
    text.starts_with('{')
        && text.ends_with('}')
        && serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(text).is_ok()
}

/// What a dimension shows: "Dimension {shown} (measured {value})", or
/// "Dimension {value}" where it shows its measurement.
fn dimension(text: &str) -> Option<Range<usize>> {
    let start = "Dimension ".len();
    if !text.starts_with("Dimension ") {
        return None;
    }
    let end = match text.rfind(" (measured ") {
        Some(at) if text.ends_with(')') && at >= start => at,
        _ => text.len(),
    };
    Some(start..end)
}

/// The value of an attribute: "{tag} = {value}", where the value may go on
/// over further lines. A tag drawn alone, where no value is placed, writes no
/// value.
fn attribute(text: &str) -> Option<Range<usize>> {
    let at = text.find(" = ")?;
    (!text[..at].contains('\n')).then_some(at + 3..text.len())
}

/// Text, then the content of a block: the line "Block {name}" names the
/// block, and each line after it writes a value after its tag
/// ("{tag} = {value}") or a value without one.
fn content(text: &str) -> Vec<Range<usize>> {
    let mut out = vec![];
    let mut at = 0;
    let mut block = false;
    for line in text.split('\n') {
        if !block && line.starts_with("Block ") {
            block = true;
        } else if block {
            let from = line.find(" = ").map_or(0, |i| i + 3);
            out.push(at + from..at + line.len());
        } else {
            out.push(at..at + line.len());
        }
        at += line.len() + 1;
    }
    out
}

#[cfg(test)]
#[path = "lettering_tests.rs"]
mod tests;
