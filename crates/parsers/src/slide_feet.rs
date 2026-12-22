//! The feet of slides: the name of the deck, a date and the number of the slide.
//!
//! The file says which shapes these are. They stand on every slide and say nothing about it, so they
//! come behind its text and not within it. The number by which a slide is cited anyway, and the words
//! that the foot of an earlier slide has said, leave the text and are kept as data, as the running
//! lines of printed pages are.
use crate::pdf_furniture::page_number;
use office_oxide::ir::{Element, InlineContent, List};
use serde_json::{Value, json};
use std::collections::HashSet;

/// What PowerPoint files call a date, a foot and a slide number.
const ROLES: [&str; 3] = ["dt", "ftr", NUMBER];
const NUMBER: &str = "sldNum";

/// The feet of a deck, slide after slide.
#[derive(Default)]
pub(crate) struct Feet {
    said: HashSet<String>,
    aside: Vec<Value>,
}

impl Feet {
    /// Whether a line from the foot of a slide stays in the text. Any other is kept as data.
    pub(crate) fn keeps(&mut self, slide: usize, place: &str, line: &str) -> bool {
        self.line(slide, place, line, false)
    }

    /// `numbered` says that the line holds a field for the number of its slide.
    fn line(&mut self, slide: usize, place: &str, line: &str, numbered: bool) -> bool {
        let own = slide.to_string();
        let mut words: Vec<&str> = line.split_whitespace().collect();
        if words.is_empty() {
            return false;
        }
        let text = words.join(" ");
        if page_number(&text) != Some(slide) {
            // The same words beside a number that counts on are the same foot.
            if numbered {
                words
                    .iter_mut()
                    .filter(|word| **word == own)
                    .for_each(|word| *word = "\0");
            }
            if self.said.insert(words.join(" ")) {
                return true;
            }
        }
        self.aside
            .push(json!({"slide": slide, "place": place, "text": text}));
        false
    }

    /// Put the feet of a slide behind its other elements, without the lines that leave the text. `ids`
    /// holds the shape of each element, or nothing at all.
    pub(crate) fn part(
        &mut self,
        slide: usize,
        elements: &mut Vec<Element>,
        ids: Option<&mut Vec<Option<u32>>>,
    ) {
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
            let mut line = String::new();
            words(element, &mut line);
            if self.line(slide, "footer", &line, role == NUMBER) {
                feet.push((std::mem::replace(element, Element::PageBreak), id));
            }
            false
        });
        for (foot, id) in feet {
            elements.push(foot);
            shapes.push(id);
        }
        if told {
            *ids = shapes;
        }
    }

    pub(crate) fn into_values(self) -> Vec<Value> {
        self.aside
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

    #[test]
    fn feet_follow_the_text_and_are_said_once() {
        let mut feet = Feet::default();
        let mut first = vec![
            line("1", Some("sldNum")),
            line("Annual meeting", Some("ftr")),
            line("Words", None),
            line("June 2024", Some("dt")),
            line("More words", Some("body")),
        ];
        let mut ids = vec![Some(4), Some(5), Some(2), Some(6), Some(3)];
        feet.part(1, &mut first, Some(&mut ids));
        assert_eq!(
            texts(&first),
            ["Words", "More words", "Annual meeting", "June 2024"]
        );
        assert_eq!(ids, [Some(2), Some(3), Some(5), Some(6)]);
        let mut second = vec![
            line("Annual  meeting", Some("ftr")),
            line("July 2024", Some("dt")),
            line("Annual meeting", None),
            line("7", Some("sldNum")),
        ];
        feet.part(2, &mut second, None);
        // The deck counts from another number, so the number that the slide shows stays with it.
        assert_eq!(texts(&second), ["Annual meeting", "July 2024", "7"]);
        assert_eq!(
            feet.into_values(),
            [
                json!({"slide": 1, "place": "footer", "text": "1"}),
                json!({"slide": 2, "place": "footer", "text": "Annual meeting"}),
            ]
        );
    }

    #[test]
    fn a_number_that_counts_on_does_not_make_a_new_foot() {
        let mut feet = Feet::default();
        for (slide, text, kept) in [
            (3, "Seite 3", false),
            (3, "3 / 20", false),
            (3, "Jane Roe | 3", true),
            (4, "Jane Roe | 4", false),
            (5, "Jane Roe | 4", true),
            (6, "John Roe | 6", true),
        ] {
            assert_eq!(feet.line(slide, "footer", text, true), kept, "{text}");
        }
        // Only a field says that a number counts the slides.
        assert!(feet.keeps(7, "footer", "Part 7"));
        assert!(feet.keeps(8, "footer", "Part 8"));
        assert!(!feet.keeps(9, "footer", "Part 8"));
    }
}
