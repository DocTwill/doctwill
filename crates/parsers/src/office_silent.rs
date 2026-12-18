//! Slides without text, and Word documents whose body has none.
//! The headers and footers of a .doc file are read only then: its reader
//! cannot tell which of them a page shows.
use super::{render, text::Writer};
use crate::{
    services::Session,
    without_text::{Shows, WithoutText, silent},
};
use doctwill_core::{Builder, Result, Source};
use office_oxide::ir::{Element, HeaderFooter, Section};

/// What the text of the document leaves out.
#[derive(Default)]
pub(super) struct Silent {
    slides: WithoutText,
    hidden: Vec<usize>,
    margins: Vec<HeaderFooter>,
    pictures: bool,
}

impl Silent {
    /// Look at a section before its elements are written.
    pub(super) fn note(&mut self, section: &mut Section, number: usize, slides: bool) -> Shows {
        if section.hidden {
            self.hidden.push(number);
        }
        if !slides {
            let parts = [
                section.header.take(),
                section.first_page_header.take(),
                section.even_page_header.take(),
                section.footer.take(),
                section.first_page_footer.take(),
                section.even_page_footer.take(),
            ];
            for part in parts.into_iter().flatten() {
                if !self.margins.contains(&part) {
                    self.margins.push(part);
                }
            }
        }
        let pictures = pictures(&section.elements);
        self.pictures |= pictures;
        if pictures {
            Shows::Pictures
        } else if section.speaker_notes.is_some() {
            Shows::Notes
        } else {
            Shows::NoPicture
        }
    }

    pub(super) fn slide(&mut self, number: usize, shows: Shows) {
        self.slides.add(number, shows);
    }

    pub(super) fn report(
        self,
        out: &mut Builder,
        session: &mut Session,
        writer: &mut Writer,
        slides: bool,
    ) -> Result<()> {
        let ocr = !session.ocr();
        if slides {
            self.slides.report(out, "in", "slide", ocr);
            if silent(&out.doc.content) && !self.hidden.is_empty() {
                let n = self.hidden.len();
                out.warn(format!(
                    "{n} hidden slide{} not read.",
                    if n > 1 { "s were" } else { " was" }
                ));
            }
            return Ok(());
        }
        // The headers and footers of a Word document are read with its sections.
        let content = &out.doc.content;
        let body = out
            .doc
            .blocks
            .iter()
            .filter(|b| !matches!(b.source, Source::Header { .. } | Source::Footer { .. }))
            .all(|b| silent(content.get(b.start..b.end).unwrap_or_default()));
        if !body {
            return Ok(());
        }
        // A letterhead or a form can keep all of its text in the margins.
        for part in self.margins {
            for element in part.content {
                render(out, session, writer, element, Source::Document)?;
            }
        }
        if !silent(&out.doc.content) {
            out.warn("The body of the document has no text, only its headers and footers.".into());
        } else if self.pictures {
            let hint = if ocr { " OCR may be required." } else { "" };
            out.warn(format!("No text in the document: only pictures.{hint}"));
        }
        Ok(())
    }
}

// The tree can be deep, so it is walked with a list instead of recursion.
fn pictures(elements: &[Element]) -> bool {
    let mut open = vec![elements];
    while let Some(elements) = open.pop() {
        for element in elements {
            match element {
                Element::Image(_) => return true,
                Element::TextBox(frame) => open.push(&frame.content),
                Element::Table(table) => open.extend(
                    table
                        .rows
                        .iter()
                        .flat_map(|row| row.cells.iter().map(|cell| cell.content.as_slice())),
                ),
                Element::List(list) => open.extend(list.items.iter().map(|i| i.content.as_slice())),
                _ => (),
            }
        }
    }
    false
}
