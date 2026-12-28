//! Headings of Word files that no style names. The tree of a document becomes lines as a page shows
//! them, and the lines that `looks` takes for headings become headings of the tree.
use super::numbering::{CLOSE, OPEN};
use crate::looks::{self, Kind, Line, Run};
use foldhash::fast::RandomState;
use office_oxide::{
    docx::{BlockElement, DocxDocument, StyleSheet, UnderlineType},
    ir::{
        Element, Heading, InlineContent, List, ListItem, ParagraphAlignment, Section, TextSpan,
        UnderlineStyle, VerticalAlign,
    },
};
use std::{borrow::Cow, collections::HashMap, iter::Peekable, mem::take, vec::IntoIter};

/// The headings, with their places. A place is the number of a paragraph, table or picture among
/// all of them. Boxes beside the text have none.
type Found = Peekable<IntoIter<(usize, looks::Found)>>;

/// How the headings look that a style names. The tree of a document leaves that out.
#[derive(Default)]
pub(super) struct Styled {
    /// The size of text without a style, as the tree gives it.
    plain: u32,
    /// The look of each level. Of several styles for one, that of most paragraphs.
    levels: HashMap<u8, Own>,
    /// The look of a level that is missing here is not known.
    partial: bool,
    old: Old,
}

/// What the styles of an old file say. Its tree says how letters look by themselves, and gives no size
/// where that is all.
#[derive(Default)]
pub(super) struct Old {
    /// The size of text without a style
    pub usual: u32,
    /// The look of each level of headings
    pub levels: HashMap<u8, Own>,
    /// The other styles that are in use, by their names
    pub others: HashMap<String, Own, RandomState>,
}

/// How a style lets its paragraphs look.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Own {
    pub letters: Run,
    /// The tree of an old file does not say this. That of a new one does.
    pub centred: bool,
}

impl Styled {
    pub(super) fn of(doc: &DocxDocument, sections: &[Section]) -> Self {
        let head = |element: &Element| matches!(element, Element::Heading(_));
        let mut elements = sections.iter().flat_map(|section| &section.elements);
        let Some(sheet) = doc.styles.as_ref().filter(|_| elements.any(head)) else {
            return Self::default();
        };
        let mut uses = HashMap::<&str, usize, RandomState>::default();
        for block in &doc.body.elements {
            if let BlockElement::Paragraph(p) = block
                && let Some(style) = p.properties.as_ref().and_then(|p| p.style_id.as_deref())
            {
                *uses.entry(style).or_default() += 1;
            }
        }
        let mut most = HashMap::<u8, (usize, &str)>::new();
        for (style, uses) in uses {
            if let Some(level) = level_of(sheet, style) {
                let known = most.entry(level).or_default();
                *known = (*known).max((uses, style));
            }
        }
        let look = |style: Option<&str>| {
            let look = sheet.effective_run_properties(style, None);
            let line = |line| !matches!(line, None | Some(UnderlineType::None));
            let letters = Run {
                bold: look.bold == Some(true),
                italic: look.italic == Some(true),
                underlined: line(look.underline),
                capitals: look.caps == Some(true),
                size: look.font_size.map_or(0, |size| size.0),
                color: (look.color)
                    .and_then(|color| color.resolve_opt(doc.theme.as_ref()))
                    .map(|color| color.0),
                ..Run::default()
            };
            Own {
                letters,
                centred: false,
            }
        };
        let levels = most.into_iter();
        Self {
            plain: look(None).letters.size,
            levels: levels
                .map(|(level, (_, style))| (level, look(Some(style))))
                .collect(),
            ..Self::default()
        }
    }

    /// The looks of an old file, if its styles could be read.
    pub(super) fn old(old: Option<Old>) -> Self {
        let partial = old.is_none();
        let mut old = old.unwrap_or_default();
        Self {
            plain: 0,
            levels: take(&mut old.levels),
            partial,
            old,
        }
    }

    /// Whether a paragraph stands in the middle, with what it says itself.
    fn centred(style: Option<&Own>, own: Option<&ParagraphAlignment>) -> bool {
        match own {
            Some(own) => *own == ParagraphAlignment::Center,
            None => style.is_some_and(|style| style.centred),
        }
    }

    /// The look of a part of a paragraph, with what the part says itself.
    fn run(&self, style: Option<&Own>, own: Run) -> Run {
        let Some(Own { letters: style, .. }) = style else {
            let size = if own.size == 0 {
                self.old.usual
            } else {
                own.size
            };
            return Run { size, ..own };
        };
        Run {
            bold: own.bold || style.bold,
            italic: own.italic || style.italic,
            underlined: own.underlined || style.underlined,
            capitals: own.capitals || style.capitals,
            size: if own.size == self.plain {
                style.size
            } else {
                own.size
            },
            color: own.color.or(style.color),
            ..own
        }
    }
}

/// The level of the headings that a style is for.
fn level_of(sheet: &StyleSheet, style: &str) -> Option<u8> {
    let name = |name: &str| {
        let name = name.trim();
        let number = name.get(7..)?.trim().parse().ok()?;
        name[..7].eq_ignore_ascii_case("heading").then_some(number)
    };
    let level = sheet.resolve_outline_level(style).map(|level| level + 1);
    let level = level.or_else(|| name(style)).or_else(|| {
        let style = sheet.styles.get(style)?;
        name(style.name.as_deref()?)
    });
    // The tree has six levels.
    level.map(|level| level.min(6))
}

pub(super) fn find(sections: &mut [Section], styled: &Styled) {
    let count = sections.iter().map(|section| section.elements.len()).sum();
    let mut reader = Reader {
        lines: Vec::with_capacity(count),
        places: Vec::with_capacity(count),
        ..Default::default()
    };
    for element in sections.iter().flat_map(|section| &section.elements) {
        reader.read(element, None, styled);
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

/// A paper can set all its section names in the body type. Require at
/// least three distinct sections in publication order in one language.
pub(super) fn paper(section: &mut Section) {
    use office_oxide::ir::inline_to_text;
    const ORDER: &[&[&str]] = &[
        &[
            "abstract",
            "introduction",
            "materials and methods",
            "methods",
            "results",
            "discussion",
            "conclusions",
            "references",
        ],
        &[
            "zusammenfassung",
            "einleitung",
            "material und methoden",
            "methoden",
            "ergebnisse",
            "diskussion",
            "schlussfolgerungen",
            "literatur",
        ],
        &[
            "résumé",
            "introduction",
            "matériel et méthodes",
            "méthodes",
            "résultats",
            "discussion",
            "conclusions",
            "références",
        ],
        &[
            "resumen",
            "introducción",
            "materiales y métodos",
            "métodos",
            "resultados",
            "discusión",
            "conclusiones",
            "referencias",
        ],
    ];
    let mut found = vec![Vec::new(); ORDER.len()];
    for (i, pair) in section.elements.windows(2).enumerate() {
        let [Element::Paragraph(p), Element::Paragraph(next)] = pair else {
            continue;
        };
        if p.content.len() > 6
            || !p
                .content
                .iter()
                .all(|s| matches!(s,InlineContent::Text(t) if t.text.len()<=64))
        {
            continue;
        }
        let name = inline_to_text(&p.content).trim().to_lowercase();
        for (language, names) in ORDER.iter().enumerate() {
            if let Some(rank) = names.iter().position(|&s| s == name) {
                let body = inline_to_text(&next.content);
                if body.split_whitespace().take(10).count() >= 10 && body.ends_with(['.', '?', '!'])
                {
                    found[language].push((i, rank));
                }
            }
        }
    }
    for series in found {
        if series.len() >= 3 && series.windows(2).all(|w| w[0].1 < w[1].1) {
            for (i, _) in series {
                raise(&mut section.elements[i], 1);
            }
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
    fn read(&mut self, element: &'a Element, depth: Option<usize>, styled: &Styled) {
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
                return self.list(list, depth.map_or(0, |depth| depth + 1), styled);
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
                    line.title = true;
                }
                line.other = entry || is("caption") || is("table of figures");
                let style = styled.old.others.get(style);
                line.centred = Styled::centred(style, p.alignment.as_ref());
                fill(&mut line, &p.content, |run| styled.run(style, run));
            }
            Element::Heading(h) => {
                let style = styled.levels.get(&h.level);
                line.unsure = styled.partial && style.is_none();
                line.centred = Styled::centred(style, h.alignment.as_ref());
                fill(&mut line, &h.content, |run| styled.run(style, run));
            }
            _ => {}
        }
        if line.shows() {
            self.lines.push(line);
            self.places.push(self.place);
        }
        self.place += 1;
    }

    fn list(&mut self, list: &'a List, depth: usize, styled: &Styled) {
        for item in &list.items {
            for element in &item.content {
                self.read(element, Some(depth), styled);
            }
            if let Some(nested) = &item.nested {
                self.list(nested, depth + 1, styled);
            }
        }
    }
}

fn fill<'a>(line: &mut Line<'a>, content: &'a [InlineContent], look: impl Fn(Run) -> Run) {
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
        line.push(text, look(run(span)));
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
