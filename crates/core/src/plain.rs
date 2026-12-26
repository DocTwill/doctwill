//! The text of a block as the file shows it.
//!
//! `Document.content` is Markdown: a backslash or a character reference keeps its reader from taking
//! text for markup. A model or a search is given text, and `R&amp;D` is not what the file says. Only a
//! writer knows which signs it added. One that escapes text says so with [`Builder::escaped`]. Text
//! that is copied as it stands, such as a page of a PDF or the lines of a mail, can hold the same signs
//! as its own words, and they stay.
use crate::{
    Builder, Document, Format, Kind, Result, Source,
    marks::{self, parts},
};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

/// Read one cell of a row written by DocTwill, returning its attributes,
/// escaped text and the rest of the row. A cell ends at its explicit end
/// tag, the next cell or the row end. Inline markup can include line
/// breaks and scripts, but a literal table tag in a value is escaped.
pub fn html_cell(row: &str) -> Option<(&str, &str, &str)> {
    let (tag, end) = if let Some(tag) = row.strip_prefix("<td") {
        (tag, "</td>")
    } else {
        (row.strip_prefix("<th")?, "</th>")
    };
    let (attributes, body) = tag.split_once('>')?;
    if !attributes.is_empty() && !attributes.starts_with(' ') {
        return None;
    }
    for (at, _) in body.match_indices('<') {
        let (text, after) = body.split_at(at);
        if let Some(rest) = after.strip_prefix(end) {
            return Some((attributes, text, rest));
        }
        if after.starts_with("<td") || after.starts_with("<th") || after.starts_with("</tr>") {
            return Some((attributes, text, after));
        }
    }
    None
}

/// A link in an HTML table emitted by this writer. Literal tags in a
/// cell are escaped. Only recognize the exact fixed attribute sequence.
#[doc(hidden)]
pub const ANCHOR: &str = "<a href=\"";
#[doc(hidden)]
pub const LABEL: &str = "\" rel=\"noopener noreferrer nofollow\">";
#[doc(hidden)]
pub fn html_link(text: &str) -> Option<(&str, String, &str, &str)> {
    let (before, rest) = text.split_once(ANCHOR)?;
    let (url, rest) = rest.split_once(LABEL)?;
    if url.contains(['"', '<', '>']) {
        return None;
    }
    let (label, after) = rest.split_once("</a>")?;
    let address = url
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    Some((before, address, label, after))
}

impl Builder {
    /// Says that the last block was written with the escapes of Markdown.
    pub fn escaped(&mut self) {
        let doc = &mut self.doc;
        let Some(text) = doc.blocks.last().and_then(|block| doc.block_text(block)) else {
            return;
        };
        if let Some(text) = unescape(text) {
            doc.unescaped.insert(doc.blocks.len() - 1, text);
        }
    }

    /// Writes the sign of a picture whose content the text does not have: `<!-- picture -->`, with what
    /// somebody wrote about it inside: `<!-- picture: … -->`. No page of the file shows that sentence, so
    /// it does not stand among its words. `shown` is what a passage gets of it, with its
    /// [marks](crate::marks), or nothing.
    pub fn picture(&mut self, description: &str, shown: &str, source: Source) -> Result<()> {
        let words = description.split_whitespace().collect::<Vec<_>>();
        // What would end the sign.
        let words = words
            .join(" ")
            .replace("-->", "-- >")
            .replace("--!>", "-- !>");
        let sign = match words.as_str() {
            "" => "<!-- picture -->".into(),
            words => format!("<!-- picture: {words} -->"),
        };
        self.block(&sign, Kind::Image, source, None)?;
        let plain = parts(shown).0.into_owned();
        self.doc.unescaped.insert(self.doc.blocks.len() - 1, plain);
        Ok(())
    }

    /// Writes the sign of a picture that the caller gets: `![a pump](img-3f9c2a81b04d.png)`. A passage
    /// has it as it stands, so that a model can name the picture and an application can show it.
    pub fn figure(&mut self, id: &str, description: &str, source: Source) -> Result<()> {
        self.prose(&sign(id, description), Kind::Image, source, None)?;
        let index = self.doc.blocks.len() - 1;
        if let Some(sign) = self.doc.block_text(&self.doc.blocks[index]) {
            let sign = sign.to_owned();
            self.doc.unescaped.entry(index).or_insert(sign);
        }
        Ok(())
    }

    /// Whether the text is nothing but signs of pictures that nobody described. Then none is left: a
    /// file without words has no text.
    pub fn unsign(&mut self) -> bool {
        let doc = &mut self.doc;
        let bare = |(at, block): (usize, &crate::Block)| {
            block.kind == Kind::Image && doc.unescaped.get(&at).is_some_and(String::is_empty)
        };
        if doc.blocks.is_empty() || !doc.blocks.iter().enumerate().all(bare) {
            return false;
        }
        let mut at = 0;
        let mut pieces = Vec::new();
        for block in std::mem::take(&mut doc.blocks) {
            pieces.push(doc.content.get(at..block.start).unwrap_or_default().trim());
            at = block.end;
        }
        pieces.push(doc.content.get(at..).unwrap_or_default().trim());
        pieces.retain(|piece| !piece.is_empty());
        doc.content = pieces.join("\n\n");
        doc.unescaped.clear();
        true
    }

    /// Drops the blocks from `count` on.
    pub fn truncate_blocks(&mut self, count: usize) {
        self.doc.blocks.truncate(count);
        self.doc.unescaped.split_off(&count);
    }
}

/// The sign of a picture that the caller gets, with its [marks](crate::marks): for a text that somebody
/// else writes, such as that of a cell.
pub fn sign(id: &str, description: &str) -> String {
    let words = description.split_whitespace().collect::<Vec<_>>().join(" ");
    marks::own("![") + &words + &marks::own(&format!("]({id}.png)"))
}

/// Whether an address is that in a [`sign`]: the file name under which a page finds the picture.
pub fn is_sign(address: &str) -> bool {
    address.strip_suffix(".png").is_some_and(is_picture)
}

/// Whether a name is the id of a picture: `img-` and twelve hexadecimal digits.
pub fn is_picture(id: &str) -> bool {
    let digit = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    let digits = id.strip_prefix("img-");
    digits.is_some_and(|digits| digits.len() == 12 && digits.bytes().all(digit))
}

/// The description in the sign of a picture, which is empty when nobody wrote one. `None` for any other
/// text.
pub fn described(sign: &str) -> Option<&str> {
    let inside = sign
        .trim()
        .strip_prefix("<!-- picture")?
        .strip_suffix("-->")?;
    let inside = inside.trim_end();
    if inside.is_empty() {
        Some(inside)
    } else {
        inside.strip_prefix(": ")
    }
}

impl Document {
    /// The text of a block without the escapes that only Markdown needs. Marks that say something
    /// stay: those of headings, lists, emphasis, links and code, and the bars of a table.
    pub fn plain_text(&self, index: usize) -> Option<Cow<'_, str>> {
        self.plain_range(index, index + 1)
    }

    /// The same for the blocks `[first, end)` of one table, or for one block.
    #[doc(hidden)]
    pub fn plain_range(&self, first: usize, end: usize) -> Option<Cow<'_, str>> {
        let block = self.blocks.get(first)?;
        if end == first + 1
            && let Some(text) = self.unescaped.get(&first)
        {
            return Some(text.into());
        }
        let last = self.blocks.get(end.checked_sub(1)?)?;
        let text = self.content.get(block.start..last.end)?;
        Some(match block.kind {
            Kind::TableHeader | Kind::TableRow => self.plain_rows(text),
            _ => text.into(),
        })
    }

    /// The blocks that passages leave out: the number that only says which slide this is, and the words of
    /// a foot that an earlier slide has said. `metadata["page_furniture"]` names them.
    #[doc(hidden)]
    pub fn aside(&self) -> HashSet<usize> {
        let lines = self.metadata.fields.get("page_furniture");
        let lines = lines.and_then(Value::as_array).into_iter().flatten();
        let place = |line: &Value, key: &str| usize::try_from(line.get(key)?.as_u64()?).ok();
        let blocks =
            lines.filter_map(|line| Some(place(line, "start_block")?..place(line, "end_block")?));
        blocks.flatten().take(self.blocks.len()).collect()
    }

    /// Table rows of this document as the file has them. Those of a Markdown file are the lines of
    /// their author, and each sign in them stays.
    #[doc(hidden)]
    pub fn plain_rows<'t>(&self, text: &'t str) -> Cow<'t, str> {
        match self.metadata.format {
            Format::Md => text.into(),
            _ => rows(text),
        }
    }
}

/// Table rows that DocTwill wrote in Markdown, each cell as the file has it. Two marks that say
/// something stay. A bar inside a cell keeps its backslash: without it the row would have one cell
/// more. `<br>` is a line break of the cell. Rows in HTML, and the lines around them, stay as they are.
fn rows(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match line.starts_with('|') {
            true => row(line, &mut out),
            false => out.push_str(line),
        }
    }
    match out == text {
        true => text.into(),
        false => out.into(),
    }
}

fn row(line: &str, out: &mut String) {
    let mut rest = line;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (from, to) = match rest.as_bytes().get(1) {
            Some(b'|') => (0, 2),
            Some(sign) if sign.is_ascii_punctuation() => (1, 2),
            _ => (0, 1),
        };
        out.push_str(&rest[from..to]);
        rest = &rest[to..];
    }
    out.push_str(rest);
}

/// `text` without the backslashes of Markdown, or None where it has none.
pub fn unescape(text: &str) -> Option<String> {
    let escapes = escapes(text);
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for at in &escapes {
        out.push_str(&text[from..*at]);
        from = at + 1;
    }
    out.push_str(&text[from..]);
    (!escapes.is_empty()).then_some(out)
}

/// Where the backslashes stand that Markdown needs in front of punctuation. In code a backslash is a
/// sign of its own.
fn escapes(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    if !text.contains('\\') {
        return found;
    }
    let escape = |at: usize| {
        bytes[at] == b'\\'
            && bytes
                .get(at + 1)
                .is_some_and(|next| next.is_ascii_punctuation())
    };
    if !(0..bytes.len()).any(escape) {
        return found;
    }
    let mut code = None;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if escape(at) => {
                let sign = bytes[at + 1];
                let first = at;
                while at < bytes.len() && escape(at) && bytes[at + 1] == sign {
                    at += 2;
                }
                // `**\*note**`: a star that touches a mark of stars would be taken for a part of it.
                let touches = first.checked_sub(1).map(|before| bytes[before]) == Some(sign)
                    || bytes.get(at) == Some(&sign);
                if !(touches && matches!(sign, b'*' | b'_' | b'~' | b'`')) {
                    found.extend((first..at).step_by(2));
                }
            }
            b'`' => {
                let ends = code.get_or_insert_with(|| spans(bytes));
                // Without a closing run of the same length, the signs are text.
                let length = bytes[at..].iter().take_while(|b| **b == b'`').count();
                at = ends.get(&at).copied().unwrap_or(at + length);
            }
            b']' if bytes.get(at + 1) == Some(&b'(') => {
                at += 2;
                while at < bytes.len() && !matches!(bytes[at], b' ' | b')') {
                    if escape(at) {
                        found.push(at);
                        at += 1;
                    }
                    at += 1;
                }
            }
            _ => at += 1,
        }
    }
    found
}

/// For each run of backticks that a later run of the same length closes, where that one ends.
fn spans(bytes: &[u8]) -> HashMap<usize, usize> {
    let mut runs = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let length = bytes[at..].iter().take_while(|b| **b == b'`').count();
        if length > 0 {
            runs.push((at, length));
        }
        at += length.max(1);
    }
    let (mut ends, mut next) = (HashMap::new(), HashMap::new());
    for (at, length) in runs.into_iter().rev() {
        if let Some(end) = next.insert(length, at + length) {
            ends.insert(at, end);
        }
    }
    ends
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Format, Limits, Source};
    use std::path::Path;

    fn plain(text: &str) -> String {
        unescape(text).unwrap_or_else(|| text.to_owned())
    }

    #[test]
    fn only_escapes_go_and_code_and_addresses_keep_their_backslashes() {
        for (markdown, text) in [
            (r"\<draft> \*v2\* \[a\]", "<draft> *v2* [a]"),
            // The writer escaped one backslash of `\\server` and left `\s`.
            (
                r"C:\temp and \\\server\share",
                r"C:\temp and \\server\share",
            ),
            (r"written \&amp; so", "written &amp; so"),
            (r"`a\*b` and ``c`\*`` \*", r"`a\*b` and ``c`\*`` *"),
            (
                r"one ` tick \* and ``` three \_",
                "one ` tick * and ``` three _",
            ),
            (r"\`no\* code\`", "`no* code`"),
            (
                r#"[a \[1\]](file:///c:\\_x\\_y?a\&amp;b "see \*") \_"#,
                r#"[a [1]](file:///c:\_x\_y?a&amp;b "see *") _"#,
            ),
            (r"end\", r"end\"),
            (r"line\ break", r"line\ break"),
            // A sign that touches a mark of its kind keeps its backslash.
            (r"**\*note** and \*", r"**\*note** and *"),
            (r"**400 mg\*\*** \*\*p", r"**400 mg\*\*** **p"),
            (r"~~\~5~~ \~6", r"~~\~5~~ ~6"),
            ("plain text", "plain text"),
        ] {
            assert_eq!(plain(markdown), text);
        }
    }

    #[test]
    fn rows_give_each_cell_as_the_file_has_it() {
        for (markdown, text) in [
            (r"| R&D \| x | 2\*3\*4 |", r"| R&D \| x | 2*3*4 |"),
            // What the file itself writes as `&amp;` and `\\` stays so.
            (r"| AT\&amp;T | \\\server |", r"| AT&amp;T | \\server |"),
            (r"| C:\new\ | `c` *x* |", r"| C:\new\ | `c` *x* |"),
            (r"| one<br>two < 3 | \<br> |", "| one<br>two < 3 | <br> |"),
            (
                "| a | b |\n| --- | --- |\n| \\<b> |  |",
                "| a | b |\n| --- | --- |\n| <b> |  |",
            ),
            (
                "<table>\n<tr><td>R&amp;D</td></tr>",
                "<table>\n<tr><td>R&amp;D</td></tr>",
            ),
        ] {
            assert_eq!(rows(markdown), text);
        }
    }

    #[test]
    fn many_runs_of_backticks_take_linear_time() {
        let text: String = (1..1_500).map(|n| "`".repeat(n) + r" \* ").collect();
        assert!(plain(&text).contains(" * "));
        let text = r"`\*".repeat(200_001);
        assert!(plain(&text).ends_with("`*"));
    }

    #[test]
    fn a_block_that_is_dropped_takes_its_text_with_it() {
        let mut out =
            Builder::new(Path::new("a.html"), Format::Html, b"", Limits::default()).unwrap();
        for text in [r"\*a", r"\*b"] {
            out.block(text, Kind::Text, Source::Document, None).unwrap();
            out.escaped();
        }
        assert_eq!(out.doc.plain_text(1).unwrap(), "*b");
        out.truncate_blocks(1);
        out.block(r"raw \*", Kind::Text, Source::Document, None)
            .unwrap();
        assert_eq!(out.doc.plain_text(0).unwrap(), "*a");
        assert_eq!(out.doc.plain_text(1).unwrap(), r"raw \*");
        assert_eq!(out.doc.plain_text(2), None);
    }
}
