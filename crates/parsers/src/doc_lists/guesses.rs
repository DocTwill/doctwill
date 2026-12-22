//! Where no paragraph has an outline level of its own, the shared reader also takes lines for
//! headings by their look: a short line that opens a section, and a line without small letters.
//! Forms, addresses, contents and the cells of typed tables have such lines too, far more often
//! than headings. A guess stays where text follows that the line can name. The others are taken
//! back, unless the file itself says that they are headings.
use super::{super::heads, Slots, records::Props};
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

/// Make paragraphs of the guesses that no text follows. Only the first line of the document can be
/// its title, not that of each section. `said` tells what the file says about each paragraph of the
/// body with text.
pub(super) fn correct(ir: &mut DocumentIR, said: impl FnOnce() -> Option<Vec<Said>>) {
    let mut doubts = Vec::new();
    let mut begun = false;
    for (s, section) in ir.sections.iter().enumerate() {
        let mut opens = true;
        for (e, element) in section.elements.iter().enumerate() {
            if let Element::Heading(heading) = element
                && heading.level <= 2
            {
                let line = inline_to_text(&heading.content);
                let title = opens && heading.level == 1;
                if title || !line.contains(char::is_lowercase) {
                    let names = heads::names_text(&line, &section.elements[e + 1..]);
                    if !names || title && begun {
                        doubts.push((s, e, names));
                    }
                }
            }
            opens &= matches!(element, Element::TextBox(_) | Element::Image(_));
        }
        begun |= !opens;
    }
    if doubts.is_empty() {
        return;
    }
    let mut said = said().unwrap_or_default();
    let (mut at, mut next) = (0, doubts.iter().peekable());
    let mut places = Vec::with_capacity(doubts.len());
    for (s, section) in ir.sections.iter_mut().enumerate() {
        for (e, element) in section.elements.iter_mut().enumerate() {
            if next.next_if(|doubt| (doubt.0, doubt.1) == (s, e)).is_some() {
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
    for ((s, e, names), at) in doubts.into_iter().zip(places) {
        let said = said.get(at).copied().unwrap_or_default();
        let element = &mut ir.sections[s].elements[e];
        let Element::Heading(heading) = element else {
            continue;
        };
        if names && !said.heading {
            heading.level = 2;
        } else if !said.heading {
            *element = Element::Paragraph(Paragraph {
                content: std::mem::take(&mut heading.content),
                style: said.caption.then(|| "Caption".into()),
                alignment: said.centred.then_some(ParagraphAlignment::Center),
                ..Default::default()
            });
        }
    }
}
