//! Where no paragraph has an outline level of its own, the shared reader also takes lines for
//! headings by their letters alone: a short line that opens a section, and a line without small
//! letters. Forms, addresses, contents and the cells of typed tables have such lines too, far more
//! often than headings. They become paragraphs again, unless the file itself says that they are
//! headings, and `looks` tells which of them are by all that the page shows. Of files before Word
//! 97 that reader knows no styles. The headings that they state are made here.
use super::{super::unstyled, Slots, heads::Looks, records::Props};
use office_oxide::{
    DocumentIR,
    ir::{Element, Paragraph, ParagraphAlignment, inline_to_text},
};
use std::slice::from_mut;

/// What the file says about a paragraph. The shared reader keeps nothing of it for a guess.
#[derive(Clone, Copy, Default)]
pub(super) struct Said {
    /// The level of a heading. The title of the document has the first one.
    level: Option<u8>,
    caption: bool,
    style: Option<u16>,
    centred: bool,
    mark: u32,
    /// It is the first line of its paragraph.
    first: bool,
}

impl Said {
    pub(super) fn of(props: &Props, first: bool) -> Self {
        let level = props.outline.filter(|level| *level < 9);
        Self {
            level: level.map(|level| level + 1).or(props.title.then_some(1)),
            caption: props.caption,
            style: props.style,
            centred: props.place == Some(1),
            mark: props.mark,
            first,
        }
    }
}

/// Make paragraphs of the guesses. `said` tells what the file says about each paragraph of the body
/// with text, and `unread` that the shared reader knows nothing of it. Paragraphs that do not look as
/// their style says get the name of their own look.
pub(super) fn correct(
    ir: &mut DocumentIR,
    unread: bool,
    looks: &Looks,
    said: impl FnOnce() -> Option<Vec<Said>>,
) {
    let mut doubts = Vec::new();
    for (s, section) in ir.sections.iter().enumerate() {
        let mut opens = true;
        for (e, element) in section.elements.iter().enumerate() {
            let doubt = match element {
                // Only the line that opens a section can be a guess in small letters.
                Element::Heading(heading) => {
                    heading.level <= 2
                        && (opens && heading.level == 1
                            || !inline_to_text(&heading.content).contains(char::is_lowercase))
                }
                Element::Paragraph(_) => unread,
                _ => false,
            };
            if doubt {
                doubts.push((s, e));
            }
            opens &= matches!(element, Element::TextBox(_) | Element::Image(_));
        }
    }
    if doubts.is_empty() && !looks.differ() {
        return;
    }
    let mut said = said().unwrap_or_default();
    let (mut at, mut next) = (0, doubts.iter().peekable());
    // The number of each of them among the paragraphs with text, if it has any.
    let mut places = Vec::with_capacity(doubts.len());
    for (s, section) in ir.sections.iter_mut().enumerate() {
        for (e, element) in section.elements.iter_mut().enumerate() {
            let mut slots = Slots::default();
            slots.visit(from_mut(element));
            let own = slots.visible.len();
            if next.next_if(|doubt| **doubt == (s, e)).is_some() {
                places.push((own > 0).then_some(at));
            }
            at += own;
        }
    }
    // The shared reader makes a paragraph of each line where a file before Word 97 has no table.
    if said.len() != at {
        said.retain(|said| said.first);
    }
    // As with the numbers, a paragraph too many or too few would move all others.
    if said.len() != at {
        said.clear();
    }
    for ((s, e), at) in doubts.into_iter().zip(places) {
        let said = at.and_then(|at| said.get(at)).copied().unwrap_or_default();
        let element = &mut ir.sections[s].elements[e];
        if let Element::Heading(heading) = element {
            if let Some(level) = said.level {
                heading.level = level;
                continue;
            }
            *element = Element::Paragraph(Paragraph {
                content: std::mem::take(&mut heading.content),
                ..Default::default()
            });
        }
        if let Some(level) = said.level {
            unstyled::raise(element, level);
        } else if let Element::Paragraph(paragraph) = element {
            let name = said
                .style
                .and_then(|style| looks.names.get(&style))
                .cloned();
            let name = name.filter(|name| !name.is_empty());
            paragraph.style = if said.caption {
                Some("Caption".into())
            } else {
                name
            };
            paragraph.alignment = said.centred.then_some(ParagraphAlignment::Center);
        }
    }
    if !looks.differ() {
        return;
    }
    let mut slots = Slots::default();
    for section in &mut ir.sections {
        slots.visit(&mut section.elements);
    }
    for (slot, said) in slots.visible.into_iter().zip(&said) {
        if let Some(style) = slot.style
            && let Some((name, own)) = looks.own(said.mark)
            && style.as_deref().unwrap_or_default() == name
        {
            *style = Some(own);
        }
    }
}
