//! Where no paragraph has an outline level of its own, the shared reader also takes lines for
//! headings by their letters alone: a short line that opens a section, and a line without small
//! letters. Forms, addresses, contents and the cells of typed tables have such lines too, far more
//! often than headings. They become paragraphs again, unless the file itself says that they are
//! headings, and `looks` tells which of them are by all that the page shows.
use super::{Slots, records::Props};
use office_oxide::{
    DocumentIR,
    ir::{Element, Paragraph, ParagraphAlignment, inline_to_text},
};
use std::slice::from_mut;

/// What the file says about a paragraph. The shared reader keeps nothing of it for a guess.
#[derive(Clone, Copy, Default)]
pub(super) struct Said {
    /// It is a heading or the title of the document.
    heading: bool,
    caption: bool,
    centred: bool,
}

impl Said {
    pub(super) fn of(props: &Props) -> Self {
        Self {
            heading: props.title || props.outline.is_some_and(|level| level < 9),
            caption: props.caption,
            centred: props.place == Some(1),
        }
    }
}

/// Make paragraphs of the guesses. `said` tells what the file says about each paragraph of the body
/// with text.
pub(super) fn correct(ir: &mut DocumentIR, said: impl FnOnce() -> Option<Vec<Said>>) {
    let mut guesses = Vec::new();
    for (s, section) in ir.sections.iter().enumerate() {
        let mut opens = true;
        for (e, element) in section.elements.iter().enumerate() {
            // Only the line that opens a section can be a guess in small letters.
            if let Element::Heading(heading) = element
                && heading.level <= 2
                && (opens && heading.level == 1
                    || !inline_to_text(&heading.content).contains(char::is_lowercase))
            {
                guesses.push((s, e));
            }
            opens &= matches!(element, Element::TextBox(_) | Element::Image(_));
        }
    }
    if guesses.is_empty() {
        return;
    }
    let mut said = said().unwrap_or_default();
    let (mut at, mut next) = (0, guesses.iter().peekable());
    let mut places = Vec::with_capacity(guesses.len());
    for (s, section) in ir.sections.iter_mut().enumerate() {
        for (e, element) in section.elements.iter_mut().enumerate() {
            if next.next_if(|guess| **guess == (s, e)).is_some() {
                places.push(at);
            }
            let mut slots = Slots::default();
            slots.visit(from_mut(element));
            at += slots.visible.len();
        }
    }
    // As with the numbers, a paragraph too many or too few would move all others.
    if said.len() != at {
        said.clear();
    }
    for ((s, e), at) in guesses.into_iter().zip(places) {
        let said = said.get(at).copied().unwrap_or_default();
        let element = &mut ir.sections[s].elements[e];
        if let Element::Heading(heading) = element
            && !said.heading
        {
            *element = Element::Paragraph(Paragraph {
                content: std::mem::take(&mut heading.content),
                style: said.caption.then(|| "Caption".into()),
                alignment: said.centred.then_some(ParagraphAlignment::Center),
                ..Default::default()
            });
        }
    }
}
