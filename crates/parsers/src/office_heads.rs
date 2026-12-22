//! Which paragraphs of a Word file are headings.
//!
//! A heading stands before all text up to the next one, so a wrong one does more harm than a
//! missing one. Files give a style for headings to whole clauses, to the entries of lists and
//! bibliographies, and some to all of their text. Such paragraphs go back to the text here.
use super::{
    numbering::{CLOSE, OPEN, next, reader, setting, typed},
    package::{self, Edits},
};
use crate::word_pictures::Styles;
use office_oxide::ir::{Element, Heading, InlineContent, Paragraph, Section, inline_to_text};
use quick_xml::events::Event;
use std::collections::HashMap;

/// A stated heading with more words than this is text. Titles of laws, of data and of questions in
/// a survey reach 40 words, and beyond that nothing but text was found.
const WORDS: usize = 40;
/// A stated heading with more words than this is text if it ends as a sentence does. Below it, one
/// in three with a stop at its end still is a title.
const SENTENCE: usize = 16;
/// The letters of a text that a line above it can name, and of one that ends as a sentence does.
const TEXT: (usize, usize) = (80, 40);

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
        head.long || spoiled || entry
    };
    for at in (0..heads.len()).filter(text) {
        let (s, e) = heads[at].place;
        let element = &mut sections[s].elements[e];
        if let Element::Heading(heading) = element {
            *element = Element::Paragraph(paragraph(std::mem::take(heading)));
        }
    }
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
    long: bool,
}

impl Head {
    fn of(heading: &Heading, place: (usize, usize), below: &[Element]) -> Option<Self> {
        let text = inline_to_text(&heading.content);
        let mark = text.trim_start().strip_prefix(OPEN);
        let mark = mark.and_then(|rest| Some(rest.split_once(CLOSE)?.0.trim()));
        let typed = typed(&text);
        let words = words(&typed);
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
        let sentence = words > SENTENCE && (stops || goes_on(&typed));
        Some(Self {
            place,
            level: heading.level,
            words,
            stops,
            bullet: mark.is_some_and(|mark| !mark.is_empty() && !number(mark)),
            kept,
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

/// Whether a line without a style of its own names the text that stands `below` it. `NAME: value`,
/// lines of numbers and entries of contents do not, nor does a line above another short one.
pub(super) fn names_text(line: &str, below: &[Element]) -> bool {
    let letters = |text: &str| text.chars().filter(|c| c.is_alphabetic()).count();
    let digits = |text: &str| text.chars().filter(|c| c.is_numeric()).count();
    let value = line.split_once(':').map(|(_, value)| value);
    let section = line.trim_start().starts_with('§');
    let page = line.rsplit_once('\t').map(|(_, page)| page.trim());
    if stops(line)
        || page.is_some_and(|page| page.bytes().all(|b| b.is_ascii_digit()))
        || !section && (letters(line) < 4 || digits(line) > letters(line))
        || value.is_some_and(|value| value.contains(|c: char| c.is_numeric() || c == '_'))
    {
        return false;
    }
    let content = match first(below) {
        Some(Element::Paragraph(p)) => &p.content,
        Some(Element::List(list)) => {
            let first = list.items.first().and_then(|item| item.content.first());
            let Some(Element::Paragraph(p)) = first else {
                return false;
            };
            &p.content
        }
        _ => return false,
    };
    let text = typed(&inline_to_text(content));
    let shown = letters(&text);
    !capitals(content) && (shown >= TEXT.0 || shown >= TEXT.1 && stops(&text))
}

/// The words of a text. Scripts without spaces have about one in two letters.
fn words(text: &str) -> usize {
    let unspaced = |c: &char| {
        matches!(c, '\u{e00}'..='\u{eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}'
            | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
            | '\u{20000}'..='\u{3ffff}')
    };
    text.split_whitespace().count() + text.chars().filter(unspaced).count() / 2
}

/// Whether a text ends as a sentence or a part of one does.
fn stops(text: &str) -> bool {
    text.trim_end_matches(|c: char| c.is_whitespace() || ")]\"'”’»".contains(c))
        .ends_with(['.', ';', ':', ',', '。', '；', '：', '，', '،', '؛', '।'])
}

/// Whether a sentence ends inside a text: a word of four letters or more, a stop, and a beginning.
fn goes_on(text: &str) -> bool {
    text.match_indices(['.', '。']).any(|(at, stop)| {
        let rest = &text[at + stop.len()..];
        let begins = rest.trim_start().starts_with(|c: char| !c.is_lowercase());
        let word = text[..at].trim_end_matches([')', ']', '”', '"', '»']);
        let word = word.chars().rev().take(4).filter(|c| c.is_alphabetic());
        begins && (stop == "。" || rest.starts_with(char::is_whitespace) && word.count() == 4)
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
