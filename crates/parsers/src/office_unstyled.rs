//! Headings of Word files that no style names. The tree of a document becomes lines as a page shows
//! them, and the lines that `looks` takes for headings become headings of the tree.
use super::numbering::{CLOSE, OPEN};
use crate::looks::{self, Kind, Line, Run};
use office_oxide::ir::{
    Element, Heading, InlineContent, List, ListItem, ParagraphAlignment, Section, TextSpan,
    UnderlineStyle, VerticalAlign,
};
use std::{borrow::Cow, iter::Peekable, mem::take, vec::IntoIter};

/// The headings, with their places. A place is the number of a paragraph, table or picture among
/// all of them. Boxes beside the text have none.
type Found = Peekable<IntoIter<(usize, looks::Found)>>;

pub(super) fn find(sections: &mut [Section]) {
    let count = sections.iter().map(|section| section.elements.len()).sum();
    let mut reader = Reader {
        lines: Vec::with_capacity(count),
        places: Vec::with_capacity(count),
        ..Default::default()
    };
    for element in sections.iter().flat_map(|section| &section.elements) {
        reader.read(element, None);
    }
    let found = looks::headings(reader.lines).into_iter();
    let found: Vec<_> = found
        .map(|found| (reader.places[found.line], found))
        .collect();
    let mut found = found.into_iter().peekable();
    let mut place = 0;
    for section in sections {
        // Most headings are paragraphs that only change their kind.
        let mut done = 0;
        for element in &mut section.elements {
            let end = place + places(element);
            if let Some((_, next)) = found.next_if(|(at, next)| {
                *at < end && !next.goes_on && matches!(element, Element::Paragraph(_))
            }) {
                raise(element, next.level);
            } else if found.peek().is_none_or(|(at, _)| *at < end) {
                break;
            }
            place = end;
            done += 1;
        }
        if found.peek().is_none() {
            break;
        }
        for mut element in section.elements.split_off(done) {
            let end = place + places(&element);
            let inside = found.peek().is_some_and(|(first, _)| *first < end);
            match &mut element {
                Element::List(list) if inside => {
                    divide(take(list), &mut place, &mut found, &mut section.elements);
                }
                _ => head(element, place, &mut found, &mut section.elements),
            }
            place = end;
        }
    }
}

/// Make a paragraph a heading.
pub(super) fn raise(element: &mut Element, level: u8) {
    if let Element::Paragraph(p) = element {
        *element = Element::Heading(Heading {
            level,
            content: take(&mut p.content),
            page_break_before: p.page_break_before,
            ..Default::default()
        });
    }
}

/// The lines of a tree.
#[derive(Default)]
struct Reader<'a> {
    lines: Vec<Line<'a>>,
    /// The place of each line, and the next one. What shows nothing is no line.
    places: Vec<usize>,
    place: usize,
    lists: usize,
}

impl<'a> Reader<'a> {
    /// `depth` is that of the list around the element.
    fn read(&mut self, element: &'a Element, depth: Option<usize>) {
        let mut line = Line::new(match element {
            Element::Paragraph(_) => match depth {
                Some(depth) => Kind::Entry(self.lists, depth),
                None => Kind::Paragraph,
            },
            Element::Heading(h) => Kind::Heading(h.level),
            Element::Table(_) => Kind::Table,
            Element::Image(_) => Kind::Picture,
            Element::List(list) => {
                self.lists += usize::from(depth.is_none());
                return self.list(list, depth.map_or(0, |depth| depth + 1));
            }
            _ => return,
        });
        match element {
            Element::Paragraph(p) => {
                let style = p.style.as_deref().unwrap_or_default();
                let is = |name: &str| style.eq_ignore_ascii_case(name);
                let entry = style
                    .get(..4)
                    .is_some_and(|s| s.eq_ignore_ascii_case("toc "));
                // Word keeps this style for the title of a document.
                if is("title") {
                    line.kind = Kind::Heading(1);
                }
                line.centred = p.alignment == Some(ParagraphAlignment::Center);
                line.other = entry || is("caption") || is("table of figures");
                fill(&mut line, &p.content);
            }
            Element::Heading(h) => fill(&mut line, &h.content),
            _ => {}
        }
        if line.shows() {
            self.lines.push(line);
            self.places.push(self.place);
        }
        self.place += 1;
    }

    fn list(&mut self, list: &'a List, depth: usize) {
        for item in &list.items {
            for element in &item.content {
                self.read(element, Some(depth));
            }
            if let Some(nested) = &item.nested {
                self.list(nested, depth + 1);
            }
        }
    }
}

fn fill<'a>(line: &mut Line<'a>, content: &'a [InlineContent]) {
    // The automatic number stands before the text. It can be cut into several spans.
    let (mut label, mut begins) = (None::<Cow<'_, str>>, true);
    for item in content {
        let span = match item {
            InlineContent::Text(span) => span,
            InlineContent::LineBreak => {
                line.push("\n", Run::default());
                continue;
            }
            _ => continue,
        };
        let mut text = span.text.as_str();
        let start = if begins { text.trim_start() } else { "" };
        if !start.is_empty() {
            begins = false;
            if let Some(rest) = start.strip_prefix(OPEN) {
                (label, text) = (Some(Cow::Borrowed("")), rest);
            }
        }
        if let Some(mut number) = label.take() {
            let (part, rest) = text.split_once(CLOSE).unzip();
            match number.is_empty() {
                true => number = Cow::Borrowed(part.unwrap_or(text)),
                false => number.to_mut().push_str(part.unwrap_or(text)),
            }
            let Some(rest) = rest else {
                label = Some(number);
                continue;
            };
            line.number = Some(number);
            text = rest;
        }
        line.push(text, run(span));
    }
}

fn run(span: &TextSpan) -> Run {
    Run {
        bold: span.bold,
        italic: span.italic,
        underlined: !matches!(span.underline, None | Some(UnderlineStyle::None)),
        link: span.hyperlink.is_some(),
        capitals: span.all_caps,
        raised: span.vertical_align == Some(VerticalAlign::Superscript),
        size: span.font_size_half_pt.unwrap_or(0),
        color: span.color,
    }
}

/// How many places an element has.
fn places(element: &Element) -> usize {
    match element {
        Element::Paragraph(_) | Element::Heading(_) | Element::Table(_) | Element::Image(_) => 1,
        Element::List(list) => list.items.iter().map(of_item).sum(),
        _ => 0,
    }
}

fn of_item(item: &ListItem) -> usize {
    let nested = item
        .nested
        .as_ref()
        .map_or(0, |list| list.items.iter().map(of_item).sum());
    item.content.iter().map(places).sum::<usize>() + nested
}

/// Put the element at `place` out, as a heading if it is one.
fn head(mut element: Element, place: usize, found: &mut Found, out: &mut Vec<Element>) {
    // A break has no place of its own, but the number of the next one.
    if let Element::Paragraph(p) = &mut element
        && let Some((_, next)) = found.next_if(|(at, _)| *at == place)
    {
        if next.goes_on && !p.page_break_before {
            let shown = out.iter().rposition(|element| !is_blank(element));
            if let Some(Element::Heading(above)) = shown.and_then(|at| out.get_mut(at)) {
                above.content.push(InlineContent::LineBreak);
                above.content.append(&mut p.content);
                out.truncate(shown.map_or(0, |at| at + 1));
                return;
            }
        }
        raise(&mut element, next.level);
    }
    out.push(element);
}

/// Whether an element is an empty line.
fn is_blank(element: &Element) -> bool {
    let empty = |item: &InlineContent| matches!(item, InlineContent::Text(span) if span.text.trim().is_empty());
    matches!(element, Element::Paragraph(p) if !p.page_break_before && p.content.iter().all(empty))
}

/// Take the entries that are headings out of a list. What stands before, between and after them
/// stays a list each, with its numbers.
fn divide(mut list: List, place: &mut usize, found: &mut Found, out: &mut Vec<Element>) {
    let items = take(&mut list.items);
    let (total, first) = (items.len(), list.start_number.unwrap_or(1));
    let mut rest = Vec::new();
    let mut close = |rest: &mut Vec<ListItem>, end: usize, out: &mut Vec<Element>| {
        if !rest.is_empty() {
            let begin = (end - rest.len()) as u32;
            if begin > 0 && list.ordered {
                list.start_number = Some(first.saturating_add(begin));
            }
            out.push(Element::List(List {
                items: take(rest),
                ..list.clone()
            }));
        }
    };
    for (n, mut item) in items.into_iter().enumerate() {
        let end = *place + of_item(&item);
        let inside = |found: &mut Found| found.peek().is_some_and(|(at, _)| *at < end);
        if !inside(found) {
            *place = end;
            rest.push(item);
            continue;
        }
        let nested = item.nested.take();
        if found.peek().is_some_and(|(at, _)| at == place) {
            close(&mut rest, n, out);
            for element in item.content {
                let own = places(&element);
                head(element, *place, found, out);
                *place += own;
            }
        } else {
            *place += item.content.iter().map(places).sum::<usize>();
            rest.push(item);
            close(&mut rest, n + 1, out);
        }
        // Nothing but the first line of an entry becomes a heading.
        while found.next_if(|(at, _)| *at < *place).is_some() {}
        match nested {
            Some(nested) if inside(found) => divide(nested, place, found, out),
            Some(nested) => out.push(Element::List(nested)),
            None => {}
        }
        *place = end;
    }
    close(&mut rest, total, out);
}
