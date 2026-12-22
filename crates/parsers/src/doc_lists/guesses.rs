//! Where no paragraph has an outline level of its own, the shared reader also takes lines for
//! headings by their look: a short line that opens a section, and a line without small letters.
use super::Slots;
use office_oxide::{
    DocumentIR,
    ir::{Element, InlineContent, Paragraph},
};
use std::slice::from_mut;

fn text(content: &[InlineContent]) -> String {
    let spans = content.iter().filter_map(|item| match item {
        InlineContent::Text(span) => Some(span.text.as_str()),
        _ => None,
    });
    spans.collect()
}

/// A date, a sum or the number of an equation has no letter. A line of a table of contents ends
/// with a tab and the number of a page.
fn like_a_heading(line: &str) -> bool {
    let page = line.trim_end().rsplit_once('\t').map(|(_, page)| page);
    line.contains(|c: char| c.is_alphabetic() || c == '§')
        && page.is_none_or(|page| !page.bytes().all(|b| b.is_ascii_digit()))
}

/// Takes the guesses back that are no headings. A title opens the document, not each section.
/// `stated` tells for each paragraph of the body with text whether the file calls it a heading.
pub(super) fn correct(ir: &mut DocumentIR, stated: impl FnOnce() -> Option<Vec<bool>>) {
    let mut doubts = Vec::new();
    let mut later = false;
    for (s, section) in ir.sections.iter().enumerate() {
        for (e, element) in section.elements.iter().enumerate() {
            if let Element::Heading(heading) = element
                && (later && e == 0 && heading.level == 1
                    || heading.level <= 2 && !like_a_heading(&text(&heading.content)))
            {
                doubts.push((s, e));
            }
        }
        later |= !section.elements.is_empty();
    }
    if doubts.is_empty() {
        return;
    }
    let Some(stated) = stated() else {
        return;
    };
    let (mut at, mut next) = (0, doubts.iter().copied().peekable());
    let mut guesses = Vec::new();
    for (s, section) in ir.sections.iter_mut().enumerate() {
        for (e, element) in section.elements.iter_mut().enumerate() {
            if next.next_if_eq(&(s, e)).is_some() && stated.get(at) != Some(&true) {
                guesses.push((s, e));
            }
            let mut slots = Slots::default();
            slots.visit(from_mut(element));
            at += slots.visible.len();
        }
    }
    // As with the numbers, a paragraph too many or too few would move all others.
    if !stated.is_empty() && stated.len() != at {
        return;
    }
    for (s, e) in guesses {
        let element = &mut ir.sections[s].elements[e];
        let Element::Heading(heading) = element else {
            continue;
        };
        let line = text(&heading.content);
        let mut letters = line.chars().filter(|c| c.is_alphabetic());
        if like_a_heading(&line) && letters.all(char::is_uppercase) {
            heading.level = 2;
        } else {
            *element = Element::Paragraph(Paragraph {
                content: std::mem::take(&mut heading.content),
                ..Default::default()
            });
        }
    }
}
