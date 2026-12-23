//! The feet of slides: the name of the deck, a date and the number of the slide.
//!
//! The file says which shapes these are. They stand on every slide and say nothing about it, so they
//! come behind its text and not within it. The number by which a slide is cited anyway, and the words
//! that the foot of an earlier slide has said, are named in the metadata. They stay in the text, which
//! holds what each slide shows, and passages leave them out.
use crate::pdf_furniture::page_number;
use doctwill_core::{Builder, Kind, Result, Source};
use office_oxide::ir::{Element, InlineContent, List};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    ops::Range,
};

/// What PowerPoint files call a date, a foot and a slide number.
const ROLES: [&str; 3] = ["dt", "ftr", NUMBER];
const NUMBER: &str = "sldNum";

/// The feet of a deck, slide after slide.
#[derive(Default)]
pub(crate) struct Feet {
    said: HashSet<String>,
    aside: Vec<Value>,
    /// The blocks named there.
    pub(crate) blocks: usize,
    /// The feet of this slide that are not written yet, by their place among its elements, which rises.
    next: VecDeque<(usize, String, bool)>,
}

impl Feet {
    /// Whether a foot says something that no foot before it has said. `numbered` says that it holds a
    /// field for the number of its slide.
    fn fresh(&mut self, slide: usize, line: &str, numbered: bool) -> bool {
        let own = slide.to_string();
        // The same words beside a number that counts on are the same foot.
        let plain = |word| if numbered && word == own { "\0" } else { word };
        let words: Vec<_> = line.split_whitespace().map(plain).collect();
        page_number(line) != Some(slide) && self.said.insert(words.join(" "))
    }

    /// Take note of a line from the foot of a slide that is now in these blocks.
    pub(crate) fn wrote(
        &mut self,
        slide: usize,
        place: &str,
        line: &str,
        numbered: bool,
        blocks: Range<usize>,
    ) {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if blocks.is_empty() || line.is_empty() || self.fresh(slide, &line, numbered) {
            return;
        }
        self.blocks += blocks.len();
        self.again(slide, place, &line, blocks);
    }

    /// Take note of words that an earlier slide has said.
    pub(crate) fn again(&mut self, slide: usize, place: &str, line: &str, blocks: Range<usize>) {
        self.aside.push(json!({
            "slide": slide, "place": place, "text": line,
            "start_block": blocks.start, "end_block": blocks.end,
        }));
    }

    /// Write a line from the foot of a slide.
    pub(crate) fn write(
        &mut self,
        out: &mut Builder,
        slide: usize,
        place: &str,
        text: &str,
    ) -> Result<()> {
        let start = out.doc.blocks.len();
        out.prose(text, Kind::Text, Source::Slide { slide }, None)?;
        self.wrote(slide, place, text, false, start..out.doc.blocks.len());
        Ok(())
    }

    /// Put the feet of a slide behind its other elements. `ids` holds the shape of each element, or
    /// nothing at all. [`Self::element`] is told next where each of them is written.
    pub(crate) fn part(&mut self, elements: &mut Vec<Element>, ids: Option<&mut Vec<Option<u32>>>) {
        self.next.clear();
        if !elements.iter().any(|element| role(element).is_some()) {
            return;
        }
        let mut none = Vec::new();
        let ids = ids.unwrap_or(&mut none);
        let told = ids.len() == elements.len();
        let (mut feet, mut shapes) = (Vec::new(), Vec::new());
        let mut at = 0;
        elements.retain_mut(|element| {
            let id = ids.get(at).copied().flatten();
            at += 1;
            let Some(role) = role(element) else {
                shapes.push(id);
                return true;
            };
            feet.push((std::mem::replace(element, Element::PageBreak), id, role));
            false
        });
        for (foot, id, role) in feet {
            let mut line = String::new();
            words(&foot, &mut line);
            self.next.push_back((elements.len(), line, role == NUMBER));
            elements.push(foot);
            shapes.push(id);
        }
        if told {
            *ids = shapes;
        }
    }

    /// The element at this place of a slide is now in these blocks.
    pub(crate) fn element(&mut self, slide: usize, at: usize, blocks: Range<usize>) {
        while let Some((place, line, numbered)) = self.next.pop_front() {
            if place > at {
                self.next.push_front((place, line, numbered));
                return;
            }
            if place == at {
                self.wrote(slide, "footer", &line, numbered, blocks.clone());
            }
        }
    }

    /// Name the lines that passages leave out.
    pub(crate) fn report(self, out: &mut Builder) {
        if !self.aside.is_empty() {
            out.field("page_furniture", self.aside);
        }
    }
}

/// The role of a foot, if all that an element holds belongs to one.
fn role(element: &Element) -> Option<&'static str> {
    match element {
        Element::Paragraph(p) => {
            let own = p.placeholder_role.as_deref()?;
            ROLES.into_iter().find(|role| *role == own)
        }
        Element::TextBox(frame) => common(&frame.content),
        Element::List(list) => listed(list),
        _ => None,
    }
}

fn common(elements: &[Element]) -> Option<&'static str> {
    let first = role(elements.first()?)?;
    let same = |element| role(element) == Some(first);
    elements[1..].iter().all(same).then_some(first)
}

fn listed(list: &List) -> Option<&'static str> {
    let first = common(&list.items.first()?.content)?;
    list.items
        .iter()
        .all(|item| {
            common(&item.content) == Some(first)
                && (item.nested.as_ref()).is_none_or(|nested| listed(nested) == Some(first))
        })
        .then_some(first)
}

/// The words of a foot, one line after the other.
fn words(element: &Element, into: &mut String) {
    match element {
        Element::Paragraph(p) => {
            for part in &p.content {
                match part {
                    InlineContent::Text(text) => into.push_str(&text.text),
                    _ => into.push(' '),
                }
            }
            into.push(' ');
        }
        Element::TextBox(frame) => frame.content.iter().for_each(|part| words(part, into)),
        Element::List(list) => written(list, into),
        _ => {}
    }
}

fn written(list: &List, into: &mut String) {
    for item in &list.items {
        item.content.iter().for_each(|part| words(part, into));
        if let Some(nested) = &item.nested {
            written(nested, into);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_oxide::ir::{Paragraph, TextSpan};

    fn line(text: &str, role: Option<&str>) -> Element {
        Element::Paragraph(Paragraph {
            content: vec![InlineContent::Text(TextSpan::plain(text))],
            placeholder_role: role.map(str::to_owned),
            ..Paragraph::default()
        })
    }

    fn texts(elements: &[Element]) -> Vec<String> {
        let text = |element| {
            let mut text = String::new();
            words(element, &mut text);
            text.trim().to_owned()
        };
        elements.iter().map(text).collect()
    }

    /// What stands behind the text of a slide, with whether passages leave it out.
    fn told(feet: &mut Feet, slide: usize, mut elements: Vec<Element>) -> Vec<(String, bool)> {
        feet.part(&mut elements, None);
        let mut told = Vec::new();
        for (at, text) in texts(&elements).into_iter().enumerate() {
            let before = feet.blocks;
            feet.element(slide, at, at..at + 1);
            told.push((text, feet.blocks > before));
        }
        told
    }

    #[test]
    fn feet_follow_the_text_and_later_copies_are_named() {
        let mut feet = Feet::default();
        let mut first = vec![
            line("1", Some("sldNum")),
            line("Annual meeting", Some("ftr")),
            line("Words", None),
            line("June 2024", Some("dt")),
            line("More words", Some("body")),
        ];
        let mut ids = vec![Some(4), Some(5), Some(2), Some(6), Some(3)];
        feet.part(&mut first, Some(&mut ids));
        let order = ["Words", "More words", "1", "Annual meeting", "June 2024"];
        assert_eq!(texts(&first), order);
        assert_eq!(ids, [Some(2), Some(3), Some(4), Some(5), Some(6)]);
        for at in 0..first.len() {
            feet.element(1, at, at + 7..at + 8);
        }
        let second = vec![
            line("Annual  meeting", Some("ftr")),
            line("July 2024", Some("dt")),
            line("Annual meeting", None),
            line("7", Some("sldNum")),
        ];
        // The deck counts from another number, so passages keep the number that the slide shows.
        let own = |text: &str, aside| (text.to_owned(), aside);
        assert_eq!(
            told(&mut feet, 2, second),
            [
                own("Annual meeting", false),
                own("Annual  meeting", true),
                own("July 2024", false),
                own("7", false)
            ]
        );
        assert_eq!(
            feet.aside,
            [
                json!({"slide": 1, "place": "footer", "text": "1", "start_block": 9, "end_block": 10}),
                json!({"slide": 2, "place": "footer", "text": "Annual meeting", "start_block": 1, "end_block": 2}),
            ]
        );
    }

    #[test]
    fn a_number_that_counts_on_does_not_make_a_new_foot() {
        let mut feet = Feet::default();
        for (slide, text, fresh) in [
            (3, "Seite 3", false),
            (3, "3 / 20", false),
            (3, "Jane Roe | 3", true),
            (4, "Jane Roe | 4", false),
            (5, "Jane Roe | 4", true),
            (6, "John Roe | 6", true),
        ] {
            assert_eq!(feet.fresh(slide, text, true), fresh, "{text}");
        }
        // Only a field says that a number counts the slides.
        assert!(feet.fresh(7, "Part 7", false));
        assert!(feet.fresh(8, "Part 8", false));
        assert!(!feet.fresh(9, "Part 8", false));
    }

    #[test]
    fn what_is_not_written_has_said_nothing() {
        let mut feet = Feet::default();
        feet.wrote(1, "footer", "Annual meeting", false, 4..4);
        feet.wrote(2, "footer", " ", false, 4..5);
        feet.wrote(2, "footer", "Annual meeting", false, 5..6);
        assert!(feet.aside.is_empty() && feet.blocks == 0);
        feet.wrote(3, "footer", "Annual  meeting", false, 8..10);
        assert_eq!((feet.aside.len(), feet.blocks), (1, 2));
    }
}
