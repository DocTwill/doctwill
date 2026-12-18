//! Text boxes anchored in list items. office_oxide reads a paragraph of a list
//! as the text of a list item and leaves out everything else it holds, while
//! the text boxes of an ordinary paragraph follow it as blocks of their own: a
//! text box anchored in a bulleted or numbered paragraph was lost without a
//! word. The drawing that holds a text box (`w:txbxContent`, ECMA-376
//! 17.17.1.1) is moved here from such a paragraph into a paragraph of its own
//! right after it, where it is read as the text box of any other paragraph.
//! Paragraphs that end a section or whose mark is hidden or deleted, and hidden
//! runs, keep their drawings, so no section, hidden text or tracked change moves.
use super::numbering::{Listed, Properties, next, reader};
use super::package::{Edits, splice};
use quick_xml::events::Event;
use std::ops::Range;

/// The outermost paragraph being read and the drawings of its runs that hold
/// a text box.
#[derive(Default)]
struct Paragraph {
    listed: bool,
    kept: bool,
    /// Elements open inside the paragraph.
    depth: usize,
    /// A run that is a direct child of the paragraph is open.
    run: bool,
    /// The open run is hidden: its drawings stay hidden where they are.
    hidden: bool,
    /// The child of a run being read: where it begins and whether a text box
    /// was found in it.
    child: Option<(usize, bool)>,
    boxes: Vec<Range<usize>>,
}

/// The document with each text box of a list item after its paragraph, or
/// `None` when nothing moves.
pub(super) fn lift(xml: &str, sheet: &str) -> Option<String> {
    memchr::memmem::find(xml.as_bytes(), b"txbxContent")?;
    let listed = Listed::new(sheet, xml);
    let mut tags = reader(xml);
    let mut edits = Edits::new();
    let mut open: Option<Paragraph> = None;
    loop {
        let before = tags.buffer_position() as usize;
        let Some(event) = next(&mut tags) else {
            break;
        };
        let paragraph = match (&event, &mut open) {
            (Event::Start(tag), None) => {
                if tag.name().as_ref() == "w:p" {
                    open = Some(Paragraph::default());
                }
                continue;
            }
            (_, None) => continue,
            (_, Some(paragraph)) => paragraph,
        };
        match event {
            Event::Start(tag) => {
                let name = tag.name();
                if paragraph.depth == 0 && name.as_ref() == "w:pPr" {
                    let properties = Properties::read(&mut tags, "pPr");
                    let end = tags.buffer_position() as usize;
                    let ends_section = xml
                        .get(before..end)
                        .is_none_or(|text| text.contains("sectPr"));
                    paragraph.listed = listed.holds(&properties);
                    paragraph.kept = properties.hidden || properties.removed || ends_section;
                    continue;
                }
                match paragraph.depth {
                    0 => {
                        paragraph.run = name.as_ref() == "w:r";
                        paragraph.hidden = false;
                    }
                    1 if paragraph.run && name.as_ref() == "w:rPr" => {
                        paragraph.hidden = Properties::read(&mut tags, "rPr").hidden;
                        continue;
                    }
                    1 if paragraph.run => paragraph.child = Some((before, false)),
                    _ => {}
                }
                if name.as_ref() == "w:txbxContent"
                    && let Some((_, found)) = &mut paragraph.child
                {
                    *found = true;
                }
                paragraph.depth += 1;
            }
            Event::End(_) => {
                let end = tags.buffer_position() as usize;
                if paragraph.depth == 0 {
                    // The end of the paragraph.
                    let paragraph = open.take().unwrap_or_default();
                    if paragraph.listed && !paragraph.kept && !paragraph.boxes.is_empty() {
                        let mut moved = String::from("<w:p><w:r>");
                        for range in paragraph.boxes {
                            moved.push_str(&xml[range.clone()]);
                            edits.push((range, String::new()));
                        }
                        moved.push_str("</w:r></w:p>");
                        edits.push((end..end, moved));
                    }
                    continue;
                }
                paragraph.depth -= 1;
                // Only a direct child of a run that is a direct child of the
                // paragraph moves, so the run and its properties stay.
                if paragraph.depth == 1
                    && let Some((start, true)) = paragraph.child.take()
                    && !paragraph.hidden
                {
                    paragraph.boxes.push(start..end);
                }
                if paragraph.depth == 0 {
                    paragraph.run = false;
                }
            }
            _ => {}
        }
    }
    // Damaged markup stays with the regular reader.
    if edits.is_empty() || (tags.buffer_position() as usize) < xml.len() {
        return None;
    }
    Some(splice(xml, edits))
}
