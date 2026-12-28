//! Which paragraphs of a Word file are headings.
//!
//! A heading stands before all text up to the next one, so a wrong one does more harm than a
//! missing one. Files give a style for headings to whole clauses, to the entries of lists and
//! bibliographies, and some to all of their text. Such paragraphs go back to the text here.
use super::{
    numbering::{CLOSE, OPEN, next, reader, setting, typed},
    package::{self, Edits},
};
use crate::{
    looks::{self, sentence_inside, stops},
    word_pictures::Styles,
};
use office_oxide::ir::{Element, Heading, InlineContent, Paragraph, Section, inline_to_text};
use quick_xml::events::Event;
use std::collections::HashMap;

/// A stated heading with more words than this is text. Titles of laws, of data and of questions in
/// a survey reach 40 words, and beyond that nothing but text was found.
const WORDS: usize = 40;
/// A stated heading with more words than this is text if it ends as a sentence does. Below it, one
/// in three with a stop at its end still is a title.
const SENTENCE: usize = 16;

/// Turn headings that are text by their length, their end or their place into paragraphs.
pub(super) fn correct(sections: &mut [Section]) {
    let mut heads = Vec::new();
    // How many headings each level has, and how many of them are text by themselves.
    let mut levels = HashMap::<u8, (usize, usize)>::new();
    for (s, section) in sections.iter().enumerate() {
        for (e, element) in section.elements.iter().enumerate() {
            if let Element::Heading(heading) = element
                && let Some(head) = Head::of(heading, (s, e), &section.elements[e + 1..])
            {
                let level = levels.entry(head.level).or_default();
                level.0 += 1;
                level.1 += usize::from(head.long);
                heads.push(head);
            }
        }
    }
    // A bullet makes an entry of a list, unless it adorns a title that stands alone.
    let twins = |at: usize| match heads.get(at..at + 2) {
        Some([a, b]) => a.bullet && b.bullet && (a.place.0, a.place.1 + 1) == b.place,
        _ => false,
    };
    let text = |&at: &usize| {
        let head = &heads[at];
        // A style that serves for text in one of three cases says little about the others.
        let (all, long) = levels[&head.level];
        let spoiled = long * 3 >= all && head.words > SENTENCE / 2 && head.stops && !head.kept;
        let entry = head.bullet && (head.stops || twins(at) || at > 0 && twins(at - 1));
        head.merely_text || head.long || spoiled || entry
    };
    for at in (0..heads.len()).filter(text) {
        let (s, e) = heads[at].place;
        let element = &mut sections[s].elements[e];
        if let Element::Heading(heading) = element {
            *element = Element::Paragraph(paragraph(std::mem::take(heading)));
        }
    }
}

/// Recurrent decimal section numbers, a bold name ending in a stop, then
/// a sentence. Only split simple text runs so fields and links stay intact.
pub(super) fn run_in(section: &Section) -> HashMap<usize, String> {
    let mut entries = Vec::new();
    for (i, item) in section.elements.iter().enumerate() {
        let Element::Paragraph(p) = item else {
            continue;
        };
        let [
            InlineContent::Text(n),
            InlineContent::Text(t),
            InlineContent::Text(b),
        ] = p.content.as_slice()
        else {
            continue;
        };
        if [n, t].iter().any(|span| {
            span.hyperlink.is_some() || span.strikethrough || span.vertical_align.is_some()
        }) || n.bold
            || !t.bold
            || b.bold
            || t.text.len() > 80
            || n.text.len() > 12
            || !n.text.ends_with(' ')
            || !t.text.ends_with('.')
            || !b.text.starts_with(' ')
        {
            continue;
        }
        let Some((major, minor)) = n.text.trim().split_once('.') else {
            continue;
        };
        let (Ok(major), Ok(minor)) = (major.parse::<u16>(), minor.parse::<u16>()) else {
            continue;
        };
        let body = b.text.trim();
        if !body.starts_with(char::is_uppercase)
            || body.split_whitespace().take(10).count() < 10
            || !t.text.starts_with(char::is_uppercase)
            || !t
                .text
                .trim_end_matches('.')
                .chars()
                .all(|c| c.is_alphabetic() || " -".contains(c))
        {
            continue;
        }
        entries.push((i, major, minor, n, t));
    }
    let mut out = HashMap::new();
    for group in entries.chunk_by(|a, b| a.1 == b.1 && a.2.checked_add(1) == Some(b.2)) {
        if group.len() >= 3 {
            for &(i, _, _, n, t) in group {
                out.insert(i, format!("## {}{}", n.text, t.text));
            }
        }
    }
    out
}

/// What a stated heading looks like.
struct Head {
    /// Its section, and which element of the section it is.
    place: (usize, usize),
    level: u8,
    words: usize,
    /// It ends as a sentence does.
    stops: bool,
    /// Its automatic mark is no number.
    bullet: bool,
    /// Capitals, or a number and text right below, speak for a title in spite of a stop.
    kept: bool,
    merely_text: bool,
    long: bool,
}

impl Head {
    fn of(heading: &Heading, place: (usize, usize), below: &[Element]) -> Option<Self> {
        let text = inline_to_text(&heading.content);
        let mark = text.trim_start().strip_prefix(OPEN);
        let mark = mark.and_then(|rest| Some(rest.split_once(CLOSE)?.0.trim()));
        let typed = typed(&text);
        let words = looks::count(&typed);
        if words == 0 {
            return None;
        }
        let stops = stops(&typed);
        let number = |mark: &str| mark.contains(char::is_alphanumeric);
        let numbered = mark.is_some_and(number) || numbered(&typed);
        let kept = capitals(&heading.content)
            || numbered
                && words <= SENTENCE * 3 / 2
                && !matches!(first(below), None | Some(Element::Heading(_)));
        let sentence = words > SENTENCE && (stops || sentence_inside(&typed));
        let merely_text = mark.is_none() && looks::page_number(&typed)
            || looks::paged(&typed)
            || looks::signature(&typed)
            || looks::person(&typed)
                && matches!(first(below), Some(Element::Paragraph(p))
                if looks::role(&inline_to_text(&p.content)));
        Some(Self {
            place,
            level: heading.level,
            words,
            stops,
            bullet: mark.is_some_and(|mark| !mark.is_empty() && !number(mark)),
            kept,
            merely_text,
            long: words > WORDS || sentence && !kept,
        })
    }
}

fn paragraph(heading: Heading) -> Paragraph {
    Paragraph {
        content: heading.content,
        frame_position: heading.frame_position,
        alignment: heading.alignment,
        indent_left_twips: heading.indent_left_twips,
        indent_right_twips: heading.indent_right_twips,
        first_line_indent_twips: heading.first_line_indent_twips,
        space_before_twips: heading.space_before_twips,
        space_after_twips: heading.space_after_twips,
        line_spacing: heading.line_spacing,
        background_color: heading.background_color,
        border: heading.border,
        tabs: heading.tabs,
        keep_with_next: heading.keep_with_next,
        keep_together: heading.keep_together,
        page_break_before: heading.page_break_before,
        ..Default::default()
    }
}

/// The first of `elements` that shows text or a table.
fn first(elements: &[Element]) -> Option<&Element> {
    elements.iter().find(|element| match element {
        Element::Paragraph(p) => !inline_to_text(&p.content).trim().is_empty(),
        Element::Heading(h) => !inline_to_text(&h.content).trim().is_empty(),
        Element::List(_) | Element::Table(_) => true,
        _ => false,
    })
}

/// Whether most letters are capitals, by themselves or by their look.
fn capitals(content: &[InlineContent]) -> bool {
    let (mut large, mut small) = (0, 0);
    for item in content {
        if let InlineContent::Text(span) = item {
            for c in span.text.chars() {
                large += usize::from(c.is_uppercase() || span.all_caps && c.is_lowercase());
                small += usize::from(c.is_lowercase() && !span.all_caps);
            }
        }
    }
    large * 2 > (large + small)
}

/// Whether a text begins with the typed number of a part, such as `2.3`, `IV.` or `7)`.
fn numbered(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default();
    let number = first.trim_end_matches(['.', ')']);
    let part = |part: &str| {
        !part.is_empty()
            && (part.bytes().all(|b| b.is_ascii_digit())
                || part.bytes().all(|b| b"IVXLC".contains(&b))
                || part.chars().all(char::is_uppercase) && part.chars().count() == 1)
    };
    (number.len() < first.len() || number.contains('.')) && number.split('.').all(part)
}

/// A part of a Word file in which each run that only the style of its paragraph hides says so
/// itself, or `None` if no style hides text there. The shared reader does not ask that style for
/// the runs of a heading, and showed them.
pub(super) fn conceal(xml: &str, styles: &Styles) -> Option<String> {
    if !styles.hide_in(xml) {
        return None;
    }
    let mut tags = reader(xml);
    let mut edits = Edits::new();
    // Whether the style of each open paragraph hides its text: a text box holds others.
    let mut open = Vec::new();
    // Where the content of a run begins, until it is known whether it has properties. Then where
    // those begin, until one of them says whether the run shows.
    let (mut run, mut silent) = (None, None);
    while let Some(event) = next(&mut tags) {
        let at = tags.buffer_position() as usize;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                let (name, filled) = (tag.local_name(), matches!(event, Event::Start(_)));
                let prefix = tag.name().0.strip_suffix(name.as_ref())?;
                let said = |styles: &Styles| styles.hides(setting(tag).as_deref());
                let own = name.as_ref() == "rPr";
                if let Some(start) = run.take() {
                    if own && filled {
                        silent = Some((at, format!("<{prefix}vanish/>")));
                    } else {
                        // An empty element for the properties gives way to one that says it.
                        let end = if own { at } else { start };
                        let text = format!("<{prefix}rPr><{prefix}vanish/></{prefix}rPr>");
                        edits.push((start..end, text));
                    }
                }
                match name.as_ref() {
                    "p" if filled => open.push(false),
                    "pStyle" => *open.last_mut()? = said(styles) == Some(true),
                    "r" if filled && open.last() == Some(&true) => run = Some(at),
                    "vanish" => silent = None,
                    "rStyle" if said(styles).is_some() => silent = None,
                    _ => {}
                }
            }
            Event::End(tag) => match tag.local_name().as_ref() {
                "p" => drop(open.pop()),
                "r" => run = None,
                "rPr" => edits.extend(silent.take().map(|(at, text)| (at..at, text))),
                _ => {}
            },
            _ => {}
        }
    }
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}
