//! Paragraph marks that Word does not show.
//!
//! A paragraph ends with a mark that holds its properties. When a tracked change
//! deletes the mark, or the mark is hidden and nothing else of the paragraph
//! shows, Word shows what is left of the paragraph at the start of the next one,
//! with the properties of that one. The shared reader keeps every paragraph, so
//! a list item that Word does not show would take a line and a number. Here such
//! paragraphs are joined to the next one in the document part. A drop cap, the large
//! first letter of a paragraph, stands in a paragraph of its own and is joined too:
//! nobody finds `Once` in `O` and `nce`.
use super::numbering::{Properties, is_on, next, reader, setting};
use super::package::{self, Edits};
use quick_xml::events::Event;
use std::ops::Range;

/// Elements that only mark a place. They may stand between paragraphs or in one.
const PLACES: [&str; 11] = [
    "bookmarkStart",
    "bookmarkEnd",
    "commentRangeStart",
    "commentRangeEnd",
    "moveFromRangeStart",
    "moveFromRangeEnd",
    "moveToRangeStart",
    "moveToRangeEnd",
    "permStart",
    "permEnd",
    "proofErr",
];

/// Paragraphs whose marks do not show, one after the other, and what joining
/// them to the next paragraph takes.
struct Chain {
    /// The start tag and properties of the first one.
    head: Range<usize>,
    /// The start tags and properties of the others, and the end tags of all.
    cuts: Vec<Range<usize>>,
    /// Each paragraph whole, with the empty paragraph that can stand in its place.
    whole: Vec<(Range<usize>, String)>,
    shown: bool,
    noted: bool,
}

struct Paragraph {
    start: usize,
    /// The start tag, and the properties if they come first.
    head: Range<usize>,
    settled: bool,
    removed: bool,
    hidden: bool,
    /// Some text or picture of the paragraph shows.
    shown: bool,
    /// It holds the mark of a comment that shows.
    noted: bool,
    /// The empty paragraph of the same name.
    blank: String,
    /// Paragraphs before it that it takes in.
    chain: Option<Chain>,
}

#[derive(Default)]
struct Open {
    paragraph: Option<Paragraph>,
    /// A chain that ended in this element and waits for the next paragraph.
    waiting: Option<Chain>,
}

/// The document part with the paragraphs that Word does not show joined to the
/// next, or `None` when there are none or the markup cannot be read. `hidden`
/// counts the stretches of hidden text.
pub(super) fn join(xml: &str, hidden: &mut usize) -> Option<String> {
    // Most documents have none of these elements; a word such as "model" is
    // none. The search takes a small part of the time that the pass takes.
    if !["vanish", "del", "moveFrom"]
        .iter()
        .any(|name| holds(xml, name))
        && memchr::memmem::find(xml.as_bytes(), b"dropCap").is_none()
    {
        return None;
    }
    let mut reader = reader(xml);
    let mut edits = Edits::new();
    let mut open: Vec<Open> = vec![Open::default()];
    let (mut hidden_run, mut deleted) = (false, 0usize);
    // Stretches of hidden text, and whether the text read last is one of them.
    let (mut concealed, mut stretch) = (0, false);
    loop {
        let start = reader.buffer_position() as usize;
        let Some(event) = next(&mut reader) else {
            break;
        };
        let end = reader.buffer_position() as usize;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let name = tag.local_name();
                let name = name.as_ref();
                let filled = matches!(event, Event::Start(_));
                let parent = open.last_mut()?;
                if let Some(paragraph) = &mut parent.paragraph
                    && !paragraph.settled
                {
                    paragraph.settled = true;
                    if name == "pPr" {
                        if filled {
                            let properties = Properties::read(&mut reader, "pPr");
                            paragraph.removed = properties.removed;
                            paragraph.hidden = properties.hidden;
                        }
                        paragraph.head.end = reader.buffer_position() as usize;
                        continue;
                    }
                }
                if !PLACES.contains(&name)
                    && let Some(chain) = parent.waiting.take()
                {
                    if name == "p" && filled {
                        let target = paragraph(tag.name().as_ref(), start, end, chain);
                        open.push(Open {
                            paragraph: Some(target),
                            waiting: None,
                        });
                        continue;
                    }
                    blank(&mut edits, chain);
                }
                match name {
                    "r" => hidden_run = false,
                    "p" => stretch = false,
                    "vanish" => hidden_run = is_on(setting(tag).as_deref()),
                    "t" if hidden_run && deleted == 0 => {
                        concealed += usize::from(!stretch);
                        stretch = true;
                    }
                    "t" | "drawing" | "pict" | "object" if !hidden_run && deleted == 0 => {
                        stretch = false;
                        if let Some(paragraph) = innermost(&mut open) {
                            paragraph.shown = true;
                        }
                    }
                    // The mark of a note is text. That of a comment only has a place.
                    "footnoteReference" | "endnoteReference" | "commentReference"
                        if !hidden_run && deleted == 0 =>
                    {
                        if let Some(paragraph) = innermost(&mut open) {
                            paragraph.shown |= name != "commentReference";
                            paragraph.noted |= name == "commentReference";
                        }
                    }
                    _ => {}
                }
                if filled {
                    deleted += usize::from(matches!(name, "del" | "moveFrom"));
                    let paragraph = (name == "p").then(|| Paragraph {
                        start,
                        head: start..end,
                        settled: false,
                        removed: false,
                        hidden: false,
                        shown: false,
                        noted: false,
                        blank: blank_of(tag.name().as_ref()),
                        chain: None,
                    });
                    open.push(Open {
                        paragraph,
                        waiting: None,
                    });
                }
            }
            Event::End(ref tag) => {
                let name = tag.local_name();
                deleted = deleted
                    .saturating_sub(usize::from(matches!(name.as_ref(), "del" | "moveFrom")));
                let closed = open.pop()?;
                if let Some(chain) = closed.waiting {
                    blank(&mut edits, chain);
                }
                let parent = open.last_mut()?;
                if let Some(paragraph) = closed.paragraph {
                    parent.waiting = ended(&mut edits, xml, paragraph, start..end);
                }
            }
            _ => {}
        }
    }
    // Markup that is not read to its end stays as it is.
    if open.len() != 1 || reader.buffer_position() as usize != xml.len() {
        return None;
    }
    if let Some(chain) = open.pop()?.waiting {
        blank(&mut edits, chain);
    }
    *hidden += concealed;
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}

/// The paragraph that the element read last stands in.
fn innermost(open: &mut [Open]) -> Option<&mut Paragraph> {
    open.iter_mut().rev().find_map(|o| o.paragraph.as_mut())
}

/// Whether `xml` can hold an element of this local name, in any namespace.
fn holds(xml: &str, name: &str) -> bool {
    let bytes = xml.as_bytes();
    memchr::memmem::find_iter(bytes, name).any(|at| {
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(at + name.len()).copied();
        matches!(before, Some(b'<' | b':'))
            && after.is_some_and(|b| b == b'/' || b == b'>' || b.is_ascii_whitespace())
    })
}

/// A paragraph that takes in the chain before it.
fn paragraph(name: &str, start: usize, end: usize, chain: Chain) -> Paragraph {
    Paragraph {
        start,
        head: start..end,
        settled: false,
        removed: false,
        hidden: false,
        shown: false,
        noted: false,
        blank: blank_of(name),
        chain: Some(chain),
    }
}

fn blank_of(name: &str) -> String {
    format!("<{name}/>")
}

/// A paragraph has ended with the end tag at `end`. A paragraph whose mark
/// does not show begins or continues a chain, which it returns. One that shows
/// ends the chain before it, which it takes in.
fn ended(
    edits: &mut Edits,
    xml: &str,
    mut paragraph: Paragraph,
    end: Range<usize>,
) -> Option<Chain> {
    let joins = paragraph.removed || (paragraph.hidden && !paragraph.shown);
    let whole = (
        paragraph.start..end.end,
        std::mem::take(&mut paragraph.blank),
    );
    match paragraph.chain.take() {
        Some(mut chain) if joins => {
            chain.cuts.extend([paragraph.head, end]);
            chain.whole.push(whole);
            chain.shown |= paragraph.shown;
            chain.noted |= paragraph.noted;
            Some(chain)
        }
        Some(chain) => {
            // The paragraph keeps its properties at the start of the first one.
            let head = xml.get(paragraph.head.clone())?.to_owned();
            edits.push((chain.head, head));
            edits.extend(chain.cuts.into_iter().map(|cut| (cut, String::new())));
            edits.push((paragraph.head, String::new()));
            None
        }
        None if joins => Some(Chain {
            head: paragraph.head,
            cuts: vec![end],
            whole: vec![whole],
            shown: paragraph.shown,
            noted: paragraph.noted,
        }),
        None => None,
    }
}

/// No paragraph follows the chain. If nothing of it shows, it leaves nothing.
fn blank(edits: &mut Edits, chain: Chain) {
    if !chain.shown && !chain.noted {
        edits.extend(chain.whole);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GONE: &str = r#"<w:rPr><w:del w:id="1"/></w:rPr>"#;

    fn p(properties: &str, text: &str) -> String {
        format!("<w:p><w:pPr>{properties}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    }

    #[test]
    fn paragraphs_without_mark_join_the_next() {
        let body = p(GONE, "one") + &p(GONE, "") + &p("<w:jc/>", "two") + &p("", "three");
        let joined = join(&body, &mut 0).unwrap();
        assert_eq!(
            joined,
            "<w:p><w:pPr><w:jc/></w:pPr><w:r><w:t>one</w:t></w:r><w:r><w:t></w:t></w:r>\
             <w:r><w:t>two</w:t></w:r></w:p>"
                .to_owned()
                + &p("", "three")
        );
    }

    #[test]
    fn hidden_marks_join_only_without_text_that_shows() {
        let hidden = "<w:rPr><w:vanish/></w:rPr>";
        let unseen = r#"<w:p><w:pPr><w:rPr><w:vanish/></w:rPr></w:pPr><w:r><w:rPr><w:vanish/></w:rPr><w:t>x</w:t></w:r></w:p>"#;
        assert_eq!(join(&(p(hidden, "run in") + &p("", "body")), &mut 0), None);
        let joined = join(&(unseen.to_owned() + &p("", "body")), &mut 0).unwrap();
        assert!(joined.starts_with("<w:p><w:pPr></w:pPr><w:r><w:rPr><w:vanish/>"));
        assert_eq!(joined.matches("<w:p>").count(), 1);
    }

    #[test]
    fn nothing_after_the_chain_leaves_an_empty_paragraph() {
        let deleted = r#"<w:p><w:pPr><w:rPr><w:del w:id="1"/></w:rPr></w:pPr><w:del><w:r><w:delText>x</w:delText></w:r></w:del></w:p>"#;
        let body = format!("<w:body>{}{deleted}<w:tbl/></w:body>", p("", "kept"));
        assert_eq!(
            join(&body, &mut 0).unwrap(),
            format!("<w:body>{}<w:p/><w:tbl/></w:body>", p("", "kept"))
        );
        // Text that shows stays where it is.
        let shown = format!("<w:body>{}<w:tbl/></w:body>", p(GONE, "kept"));
        assert_eq!(join(&shown, &mut 0), None);
    }

    #[test]
    fn only_elements_start_the_pass() {
        assert!(holds(r#"<w:del w:id="1">"#, "del"));
        assert!(holds("<del>", "del"));
        assert!(holds("<w:vanish/>", "vanish"));
        assert!(holds("<w:moveFrom\n w:id=\"2\">", "moveFrom"));
        for words in [
            "model",
            "<w:delText>",
            r#"w:rsidDel="00A1""#,
            "<w:moveFromRangeStart/>",
        ] {
            assert!(!holds(words, "del") && !holds(words, "moveFrom"), "{words}");
        }
        let body = format!("<w:body>{}</w:body>", p("", "a model of delivery"));
        assert_eq!(join(&body, &mut 0), None);
    }

    #[test]
    fn markup_that_does_not_end_is_left_alone() {
        assert_eq!(join(&(p(GONE, "one") + "<w:p><w:r><w:t>two"), &mut 0), None);
    }
}
