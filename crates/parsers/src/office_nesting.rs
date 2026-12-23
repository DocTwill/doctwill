//! Keep the text of Word tables that are nested too deeply to stay tables.
//!
//! The Office reader recurses into nested tables and drops everything below
//! its own limit, so a document could lose most of its text. This pass runs
//! before it and keeps its own count instead of recursing. Below `DEPTH`
//! nested levels it removes the table markup and leaves the paragraphs in
//! place, so they are read in order as text of the innermost kept cell.
use super::xml::Tags;
use quick_xml::events::Event;

/// Levels of tables inside another table that are read as tables.
pub(super) const DEPTH: usize = 32;

/// Deepest table in `xml`. This runs on every document, so it only looks at
/// the bytes around the tag name.
fn deepest(xml: &str, misplaced: &mut bool) -> usize {
    let bytes = xml.as_bytes();
    let (mut level, mut most) = (0usize, 0);
    for at in memchr::memmem::find_iter(bytes, b"tbl") {
        if !matches!(
            bytes.get(at + 3),
            Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
        ) {
            continue;
        }
        // The name can have a prefix of any length that XML allows.
        let open = bytes[..at]
            .iter()
            .rposition(|b| !(b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.')));
        match open.map(|i| (i, bytes[i])) {
            Some((start, b'<')) => {
                // Ordinary tables follow the preceding paragraph or table,
                // or start their block container. Check other positions
                // with the XML reader before promoting a table.
                if !*misplaced {
                    *misplaced = possible_paragraph(&xml[..start]);
                }
                level += 1;
                most = most.max(level);
            }
            Some((i, b'/')) if i > 0 && bytes[i - 1] == b'<' => level = level.saturating_sub(1),
            _ => (),
        }
    }
    most
}

fn possible_paragraph(mut before: &str) -> bool {
    // Bookmarks and comments can stand on either side of the paragraph
    // mark. Look past them, stopping at the first structural tag.
    loop {
        before = before.trim_end();
        if let Some(comment) = before.strip_suffix("-->") {
            let Some((rest, _)) = comment.rsplit_once("<!--") else {
                return true;
            };
            before = rest;
            continue;
        }
        let Some((rest, previous)) = before.rsplit_once('<') else {
            return false;
        };
        let name = previous
            .split(['>', ' ', '\t', '\r', '\n'])
            .next()
            .unwrap_or_default();
        let local = name
            .trim_start_matches('/')
            .rsplit(':')
            .next()
            .unwrap_or_default();
        if matches!(
            local.trim_end_matches('/'),
            "bookmarkStart" | "bookmarkEnd" | "proofErr"
        ) {
            before = rest;
            continue;
        }
        return if name.starts_with('/') {
            !matches!(local, "p" | "tbl" | "tr")
        } else {
            !matches!(
                local,
                "body"
                    | "tc"
                    | "txbxContent"
                    | "hdr"
                    | "ftr"
                    | "footnote"
                    | "endnote"
                    | "comment"
                    | "p/"
            )
        };
    }
}

/// A candidate in a note or a margin, where tables are not flattened.
pub(super) fn candidate(xml: &str) -> bool {
    let mut possible = false;
    deepest(xml, &mut possible);
    possible
}

/// The document with the markup of too deep tables removed, and the number of
/// those tables. `None` if there are none, or if the XML is malformed, which
/// the Office reader then reports.
pub(super) fn flatten(xml: &str, misplaced: &mut bool) -> Option<(String, usize)> {
    if deepest(xml, misplaced) <= DEPTH + 1 {
        return None;
    }
    let mut reader = Tags::new(xml, true);
    let mut text = String::with_capacity(xml.len());
    let (mut level, mut count, mut copied) = (0usize, 0, 0);
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().ok()?;
        let deep = level > DEPTH + 1;
        let cut = match &event {
            Event::Eof => break,
            Event::Start(tag) => match tag.local_name().as_ref() {
                "tbl" => {
                    level += 1;
                    count += usize::from(level > DEPTH + 1);
                    level > DEPTH + 1
                }
                "tr" | "tc" => deep,
                "tblPr" | "tblPrEx" | "tblGrid" | "trPr" | "tcPr" if deep => {
                    reader.read_to_end(tag.name()).ok()?;
                    true
                }
                _ => false,
            },
            Event::End(tag) => match tag.local_name().as_ref() {
                "tbl" => {
                    level = level.saturating_sub(1);
                    deep
                }
                "tr" | "tc" => deep,
                _ => false,
            },
            Event::Empty(tag) => {
                deep && matches!(
                    tag.local_name().as_ref(),
                    "tbl" | "tr" | "tc" | "tblPr" | "tblPrEx" | "tblGrid" | "trPr" | "tcPr"
                )
            }
            _ => false,
        };
        if cut {
            text.push_str(&xml[copied..start]);
            copied = reader.buffer_position() as usize;
        }
    }
    text.push_str(&xml[copied..]);
    (count > 0).then_some((text, count))
}

#[cfg(test)]
mod tests {
    use super::DEPTH;

    fn deepest(xml: &str) -> usize {
        super::deepest(xml, &mut false)
    }

    fn flatten(xml: &str) -> Option<(String, usize)> {
        super::flatten(xml, &mut false)
    }

    fn tables(levels: usize) -> String {
        let mut xml = String::from("<w:document><w:body>");
        for n in 0..levels {
            xml += &format!(
                "<w:tbl><w:tblPr><w:tblW w:w=\"0\"/></w:tblPr><w:tblGrid><w:gridCol/></w:tblGrid>\
                 <w:tr w:rsidR=\"1\"><w:trPr/><w:tc><w:tcPr><w:vAlign/></w:tcPr>\
                 <w:p><w:r><w:t>level {n}</w:t></w:r></w:p>"
            );
        }
        xml += &"<w:p/></w:tc></w:tr></w:tbl>".repeat(levels);
        xml + "<w:p><w:r><w:t>after</w:t></w:r></w:p></w:body></w:document>"
    }

    #[test]
    fn deep_tables_become_paragraphs_of_the_last_kept_cell() {
        let (xml, count) = flatten(&tables(40)).unwrap();
        assert_eq!(count, 40 - DEPTH - 1);
        assert_eq!(deepest(&xml), DEPTH + 1);
        assert_eq!(xml.matches("<w:tc>").count(), DEPTH + 1);
        assert_eq!(xml.matches("<w:tblPr>").count(), DEPTH + 1);
        let at: Vec<_> = (0..40)
            .map(|n| xml.find(&format!(">level {n}<")).unwrap())
            .collect();
        assert!(at.is_sorted() && xml.find("after").unwrap() > at[39]);
        assert!(crate::tree::Document::parse(&xml.replace("w:", "")).is_ok());
    }

    #[test]
    fn ordinary_and_repeated_tables_are_left_alone() {
        assert_eq!(deepest(&tables(DEPTH + 1)), DEPTH + 1);
        assert!(flatten(&tables(DEPTH + 1)).is_none());
        // Many tables side by side are not deep, and other names are no tables.
        assert_eq!(deepest(&tables(3).repeat(50)), 3);
        let names = "<w:tblPr/><w:tblGrid></w:tblGrid><w:t>a tbl b/tbl> x</w:t><w:tbl/>";
        assert!(deepest(&names.repeat(60)) <= 60);
        assert!(flatten(&names.repeat(60)).is_none());
    }

    #[test]
    fn tables_following_marks_use_the_preceding_block() {
        for mark in [
            "<w:bookmarkEnd w:id='4'/>",
            "<!-- look <here> -->",
            "<w:proofErr/>",
        ] {
            assert!(!super::candidate(&format!("<w:body>{mark}<w:tbl>")));
            assert!(!super::candidate(&format!("<w:p></w:p>{mark}<w:tbl>")));
            assert!(super::candidate(&format!("<w:p><w:r/>{mark}<w:tbl>")));
        }
    }

    #[test]
    fn hostile_depth_takes_one_pass_and_broken_xml_is_left_to_the_reader() {
        let (xml, count) = flatten(&tables(200_000)).unwrap();
        assert_eq!(count, 200_000 - DEPTH - 1);
        assert!(xml.contains(">level 199999<"));
        let open = tables(50);
        assert!(flatten(&open[..open.len() / 2]).is_none_or(|(_, n)| n > 0));
        assert!(flatten(&open.replace("<w:trPr/>", "<w:trPr>")).is_none());
    }
}
