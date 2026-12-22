//! The bullets and automatic numbers of slides.
//!
//! The shared reader gives a whole list the kind of its first and shallowest
//! paragraph. Bullets under a numbered step became numbers, numbers under a
//! bullet became bullets, and `a)` or `iv.` became `1.`. It also ended a list
//! at an empty line, so that the count began again and the deeper lines after
//! it moved up. This pass counts as PowerPoint does and puts each number in
//! front of its paragraph, between the two noncharacters that the lists of
//! Word use too.
use super::{
    numbering::{CLOSE, OPEN, number},
    origins,
    package::{self, Edits},
};
use memchr::memmem;
use office_oxide::{
    ir::{Element, InlineContent, List, ListItem, Section, TextSpan},
    pptx::{
        AutoShape, BulletStyle, PptxDocument, Shape, Slide, TextBody, TextContent, TextParagraph,
    },
};
use roxmltree::Node;
use std::iter::Peekable;

const LEVELS: usize = 9;

/// What stands in front of a paragraph on a slide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark<'a> {
    Plain,
    Bullet,
    /// A scheme by its name in `ST_TextAutonumberScheme`, and the number it starts at.
    Number(&'a str, u32),
}

/// The counters of one text box, one for each level.
#[derive(Default)]
pub(crate) struct Counter<'a> {
    levels: [Option<(&'a str, u32, u32)>; LEVELS],
}

impl<'a> Counter<'a> {
    /// The label of the next paragraph, if it bears a number. A count goes on past deeper
    /// paragraphs. It ends at a shallower one, and at one of its own level with another mark.
    /// Call this only for paragraphs with text: an empty one shows no mark and ends no count.
    pub(crate) fn next(&mut self, level: usize, mark: Mark<'a>) -> Option<String> {
        let level = level.min(LEVELS - 1);
        self.levels[level + 1..].fill(None);
        let Mark::Number(scheme, start) = mark else {
            self.levels[level] = None;
            return None;
        };
        let n = match self.levels[level] {
            Some((same, from, last)) if (same, from) == (scheme, start) => last.saturating_add(1),
            _ => start,
        };
        self.levels[level] = Some((scheme, start, n));
        Some(label(n, scheme))
    }
}

/// A number as its scheme writes it, such as `c) ` or `(iv) `. A scheme without a rule here
/// keeps plain digits.
fn label(n: u32, scheme: &str) -> String {
    const FORMATS: [(&str, &str); 9] = [
        ("alphaLc", "lowerLetter"),
        ("alphaUc", "upperLetter"),
        ("romanLc", "lowerRoman"),
        ("romanUc", "upperRoman"),
        ("arabicDb", "decimalFullWidth"),
        ("circleNum", "decimalEnclosedCircle"),
        ("ea1JpnKor", "japaneseCounting"),
        ("ea1", "chineseCountingThousand"),
        ("arabic", "decimal"),
    ];
    let format = FORMATS.iter().find(|(name, _)| scheme.starts_with(name));
    let shown = number(n, format.map_or("decimal", |(_, format)| format));
    let end = match scheme {
        s if s.ends_with("ParenBoth") => return format!("({shown}) "),
        s if s.ends_with("ParenR") => ")",
        s if s.ends_with("DbPeriod") => "．",
        s if s.ends_with("Period") => ".",
        s if s.ends_with("Minus") => "-",
        _ => "",
    };
    format!("{shown}{end} ")
}

/// Put a label in front of a text.
pub(crate) fn put(content: &mut Vec<InlineContent>, label: &str) {
    let mark = TextSpan::plain(format!("{OPEN}{label}{CLOSE}"));
    content.insert(0, InlineContent::Text(mark));
}

/// Whether a piece of text is a label that `put` set.
pub(crate) fn is_label(span: &TextSpan) -> bool {
    span.text.starts_with(OPEN)
}

/// A list of items, each below the last shallower one before it.
pub(crate) fn list(items: Vec<(usize, ListItem)>) -> Option<Element> {
    let items = nest(&mut items.into_iter().peekable(), None);
    (!items.is_empty()).then(|| {
        Element::List(List {
            items,
            ..List::default()
        })
    })
}

fn mark(paragraph: &TextParagraph) -> Mark<'_> {
    match &paragraph.bullet {
        Some(BulletStyle::AutoNum { scheme, start_at }) => {
            Mark::Number(scheme, start_at.unwrap_or(1))
        }
        Some(BulletStyle::Char(_) | BulletStyle::Picture { .. }) => Mark::Bullet,
        Some(BulletStyle::None) | None => Mark::Plain,
    }
}

/// The paragraphs that the shared reader makes list items of.
fn listed(paragraph: &TextParagraph) -> bool {
    match &paragraph.bullet {
        Some(BulletStyle::None) => false,
        Some(_) => true,
        None => paragraph.level > 0,
    }
}

/// Whether a paragraph holds nothing at all, and whether nothing of it shows.
fn blank(paragraph: &TextParagraph) -> (bool, bool) {
    let mut texts = paragraph.content.iter().map(|part| match part {
        TextContent::Run(run) => run.text.as_str(),
        TextContent::Field(field) => field.text.as_str(),
        TextContent::LineBreak => "\n",
    });
    let empty = texts.clone().all(str::is_empty);
    (empty, texts.all(|text| text.trim().is_empty()))
}

/// Whether a condition holds for any shape with text, groups included.
fn any(shapes: &[Shape], holds: &impl Fn(&AutoShape, &TextBody) -> bool) -> bool {
    shapes.iter().any(|shape| match shape {
        Shape::AutoShape(shape) => shape.text_body.as_ref().is_some_and(|b| holds(shape, b)),
        Shape::Group(group) => any(&group.children, holds),
        _ => false,
    })
}

/// Whether the lists of a text are not as the shared reader gives them: it bears a number, or
/// a deeper line follows an empty one.
fn differs(_: &AutoShape, body: &TextBody) -> bool {
    let mut after = false;
    body.paragraphs.iter().any(|p| {
        let deeper = after && p.level > 0;
        after = blank(p).1;
        matches!(mark(p), Mark::Number(..)) || deeper && !after && listed(p)
    })
}

/// A paragraph that the shared reader made a list item of.
struct Line {
    level: usize,
    label: Option<String>,
    blank: bool,
    /// Only empty lines stand between this one and the item before it.
    goes_on: bool,
}

/// The list items of a slide, in the order in which the shared reader gives them.
fn lines(slide: &Slide) -> Vec<Line> {
    let mut found = Vec::new();
    for shape in origins::ordered(&slide.shapes).1 {
        let Shape::AutoShape(shape) = shape else {
            continue;
        };
        let mut counter = Counter::default();
        let mut goes_on = false;
        for p in shape.text_body.iter().flat_map(|body| &body.paragraphs) {
            let (empty, blank) = blank(p);
            let level = (p.level as usize).min(LEVELS - 1);
            let label = (!empty).then(|| counter.next(level, mark(p))).flatten();
            if listed(p) {
                found.push(Line {
                    level,
                    label,
                    blank,
                    goes_on,
                });
                goes_on = true;
            } else {
                goes_on &= blank;
            }
        }
    }
    found
}

fn flatten(list: &mut List, into: &mut Vec<ListItem>) {
    for mut item in std::mem::take(&mut list.items) {
        let nested = item.nested.take();
        into.push(item);
        if let Some(mut nested) = nested {
            flatten(&mut nested, into);
        }
    }
}

/// The items deeper than the one above, each with the still deeper ones that follow it.
fn nest<I: Iterator<Item = (usize, ListItem)>>(
    items: &mut Peekable<I>,
    above: Option<usize>,
) -> Vec<ListItem> {
    let mut list = Vec::new();
    while let Some((level, mut item)) = items.next_if(|(level, _)| above.is_none_or(|a| *level > a))
    {
        let deeper = nest(items, Some(level));
        item.nested = (!deeper.is_empty()).then(|| List {
            items: deeper,
            ..List::default()
        });
        list.push(item);
    }
    list
}

/// Give the lists of a slide the marks and the levels of its paragraphs.
pub(super) fn apply(slide: &Slide, section: &mut Section) {
    if !any(&slide.shapes, &differs) {
        return;
    }
    let mut lists = Vec::new();
    for element in &mut section.elements {
        match element {
            Element::List(list) => lists.push(list),
            Element::TextBox(frame) => {
                lists.extend(frame.content.iter_mut().filter_map(|part| match part {
                    Element::List(list) => Some(list),
                    _ => None,
                }));
            }
            _ => {}
        }
    }
    let lines = lines(slide);
    // Without one line for each item, the lists of the shared reader stay.
    if lists.iter().map(|list| count(list)).sum::<usize>() != lines.len() {
        return;
    }
    let mut lines = lines.into_iter();
    let mut whole: Vec<(&mut List, Vec<(usize, ListItem)>)> = Vec::new();
    for list in lists {
        let mut items = Vec::new();
        flatten(list, &mut items);
        let mut goes_on = false;
        let mut own = Vec::with_capacity(items.len());
        for (at, (mut item, line)) in items.into_iter().zip(&mut lines).enumerate() {
            goes_on |= at == 0 && line.goes_on;
            // An item without text shows nothing, so nothing hangs below it.
            if line.blank {
                continue;
            }
            if let Some(label) = &line.label
                && let Some(Element::Paragraph(p)) = item.content.first_mut()
            {
                put(&mut p.content, label);
            }
            own.push((line.level, item));
        }
        if own.is_empty() {
            continue;
        }
        // Each number stands in front of its own item now, so the writer must not count too.
        list.ordered = false;
        list.start_number = None;
        let top = |items: &[(usize, ListItem)]| items.iter().map(|(level, _)| *level).min();
        match whole.last_mut() {
            Some((_, before)) if goes_on && own.first().map(|(level, _)| *level) > top(before) => {
                before.append(&mut own);
            }
            _ => whole.push((list, own)),
        }
    }
    for (list, items) in whole {
        list.items = nest(&mut items.into_iter().peekable(), None);
    }
}

fn count(list: &List) -> usize {
    let nested = |item: &ListItem| item.nested.as_ref().map_or(0, count);
    list.items.iter().map(|item| 1 + nested(item)).sum()
}

/// Whether the body text of a slide may bear pictures as its bullets: the shared reader found
/// no word about bullets, and it does not see a picture in the style of a layout or master.
pub(super) fn undeclared(deck: &PptxDocument) -> bool {
    const APART: [&str; 6] = ["title", "ctrTitle", "dt", "ftr", "sldNum", "hdr"];
    let plain = |shape: &AutoShape, body: &TextBody| {
        let open = |p: &TextParagraph| p.bullet.is_none() && p.level == 0 && !blank(p).1;
        let kind = shape.placeholder.as_ref().map(|p| p.ph_type.as_deref());
        kind.is_some_and(|kind| !kind.is_some_and(|kind| APART.contains(&kind)))
            && body.paragraphs.iter().any(open)
    };
    (deck.slides.iter()).any(|slide| !slide.hidden && any(&slide.shapes, &plain))
}

/// Turn each picture bullet in the levels of a style into a dot, which the shared reader knows.
pub(super) fn dots(xml: &str) -> Option<String> {
    memmem::find(xml.as_bytes(), b"buBlip")?;
    let doc = crate::tree::parse(xml).ok()?;
    let mut edits = Edits::new();
    for node in doc.descendants() {
        let style = |level: Node<'_, '_>| level.tag_name().name().starts_with("lvl");
        if node.tag_name().name() == "buBlip" && node.parent_element().is_some_and(style) {
            let dot = format!("<{}buChar char=\"•\"/>", package::prefix(node));
            edits.push((node.range(), dot));
        }
    }
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_written_in_its_scheme() {
        for (scheme, shown) in [
            ("arabicPeriod", "4. "),
            ("arabicParenR", "4) "),
            ("arabicParenBoth", "(4) "),
            ("arabicPlain", "4 "),
            ("alphaLcParenR", "d) "),
            ("alphaUcPeriod", "D. "),
            ("romanLcParenBoth", "(iv) "),
            ("romanUcPeriod", "IV. "),
            ("circleNumDbPlain", "④ "),
            ("ea1ChtPeriod", "四. "),
            ("ea1JpnChsDbPeriod", "四． "),
            ("arabicDbPeriod", "４． "),
            ("arabic1Minus", "4- "),
            ("thaiNumParenR", "4) "),
        ] {
            assert_eq!(label(4, scheme), shown, "{scheme}");
        }
        assert_eq!(label(14, "ea1ChsPlain"), "十四 ");
    }

    #[test]
    fn a_count_goes_on_past_deeper_paragraphs_and_ends_at_its_own_level() {
        const N: Mark<'_> = Mark::Number("arabicPeriod", 1);
        const A: Mark<'_> = Mark::Number("alphaLcParenR", 1);
        let mut counter = Counter::default();
        for (level, mark, shown) in [
            (0, N, Some("1. ")),
            (1, A, Some("a) ")),
            (1, A, Some("b) ")),
            (0, N, Some("2. ")),
            (1, A, Some("a) ")),
            (1, Mark::Plain, None),
            (0, N, Some("3. ")),
            (0, Mark::Bullet, None),
            (0, N, Some("1. ")),
            (0, A, Some("a) ")),
            (0, N, Some("1. ")),
            (0, Mark::Number("arabicPeriod", 7), Some("7. ")),
            (0, Mark::Number("arabicPeriod", 7), Some("8. ")),
            (0, Mark::Plain, None),
            (0, N, Some("1. ")),
        ] {
            assert_eq!(counter.next(level, mark).as_deref(), shown);
        }
        // A level beyond the last one is the last one.
        assert_eq!(counter.next(99, N).as_deref(), Some("1. "));
    }
}
