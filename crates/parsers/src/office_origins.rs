//! Map the Office reader's slide elements back to their drawing ids before
//! dropping the parsed shapes. Shape order is stable, even for equal labels.
//! A text box can give many paragraphs, or a whole list in one element.
//! Check the actual run sequence as well as the order. If the two views
//! disagree (e.g. a truncated diagram), don't attach speculative locations.
use office_oxide::{
    ir::{Element, InlineContent, List, Section},
    pptx::{AutoShape, GraphicContent, Shape, Slide, TextContent},
};
use std::collections::HashSet;

type Id = Option<u32>;

/// Walk the tree in drawing order. Shapes with a position are read first
/// in top-to-bottom, left-to-right order by the shared reader. Our earlier
/// slide pass has already removed the transforms that should not reorder it.
pub(super) fn ordered(shapes: &[Shape]) -> (Option<&AutoShape>, Vec<&Shape>) {
    let mut leaves = Vec::new();
    let mut title = None;
    let mut todo: Vec<_> = shapes.iter().rev().collect();
    while let Some(shape) = todo.pop() {
        let position = match shape {
            Shape::AutoShape(s) => {
                let role = s.placeholder.as_ref().and_then(|p| p.ph_type.as_deref());
                if matches!(role, Some("title" | "ctrTitle")) {
                    if title.is_none()
                        && s.text_body.as_ref().is_some_and(|body| {
                            body.paragraphs.len() > 1
                                || body.paragraphs.iter().flat_map(|p| &p.content).any(
                                    |c| match c {
                                        TextContent::Run(run) => !run.text.is_empty(),
                                        TextContent::Field(field) => !field.text.is_empty(),
                                        TextContent::LineBreak => true,
                                    },
                                )
                        })
                    {
                        title = Some(s);
                    }
                    continue;
                }
                &s.position
            }
            Shape::GraphicFrame(s) => &s.position,
            Shape::Picture(s) => &s.position,
            Shape::Connector(_) => continue,
            Shape::Group(g) => {
                todo.extend(g.children.iter().rev());
                continue;
            }
        };
        let place = position.as_ref().map(|p| (p.y, p.x));
        leaves.push((place, shape));
    }
    if leaves.iter().any(|(pos, _)| pos.is_some()) {
        leaves.sort_by_key(|(pos, _)| (pos.is_none(), *pos));
    }
    (title, leaves.into_iter().map(|(_, shape)| shape).collect())
}

fn list_text(list: &List, into: &mut String) -> Option<()> {
    for item in &list.items {
        for part in &item.content {
            prose(part, into)?;
        }
        if let Some(nested) = &item.nested {
            list_text(nested, into)?;
        }
    }
    Some(())
}

fn prose(block: &Element, into: &mut String) -> Option<()> {
    match block {
        Element::Paragraph(p) => {
            for item in &p.content {
                match item {
                    InlineContent::Text(t) => into.push_str(&t.text),
                    InlineContent::LineBreak => into.push('\n'),
                    _ => return None,
                }
            }
        }
        Element::List(list) => list_text(list, into)?,
        _ => return None,
    }
    Some(())
}

struct Reader<'a> {
    elements: &'a [&'a Element],
    ids: Vec<Id>,
    raw: String,
    text: String,
}

impl Reader<'_> {
    fn next(&self) -> Option<&Element> {
        self.elements.get(self.ids.len()).copied()
    }

    fn take(&mut self, id: u32) -> Option<()> {
        self.next()?;
        self.ids.push(Some(id));
        Some(())
    }

    fn read(&mut self, shape: &Shape) -> Option<()> {
        let id = match shape {
            Shape::AutoShape(s) => s.id,
            Shape::GraphicFrame(s) => s.id,
            Shape::Picture(s) => s.id,
            _ => return None,
        };
        self.raw.clear();
        match shape {
            Shape::AutoShape(s) => {
                if let Some(body) = &s.text_body {
                    for p in &body.paragraphs {
                        for item in &p.content {
                            match item {
                                TextContent::Run(run) => self.raw.push_str(&run.text),
                                TextContent::Field(field) => self.raw.push_str(&field.text),
                                TextContent::LineBreak => self.raw.push('\n'),
                            }
                        }
                    }
                }
                if self.raw.is_empty() {
                    if let Some(Element::Image(im)) = self.next()
                        && (s.alt_text.is_some() || s.hyperlink.is_some())
                        && s.alt_text == im.alt_text
                    {
                        self.take(id)?;
                    }
                    return Some(());
                }
            }
            Shape::GraphicFrame(s) => match &s.content {
                GraphicContent::Text(lines) => {
                    // The reader can omit an oversized shared diagram. Don't
                    // expand it again or assign a following shape to it.
                    for line in lines.iter() {
                        let Some(Element::Paragraph(p)) = self.next() else {
                            return None;
                        };
                        if !matches!(p.content.as_slice(), [InlineContent::Text(t)] if t.text == *line)
                        {
                            return None;
                        }
                        self.take(id)?;
                    }
                    return Some(());
                }
                GraphicContent::Table(_) if matches!(self.next(), Some(Element::Table(_))) => {
                    return self.take(id);
                }
                GraphicContent::OleObject(ole) if ole.preview_data.is_none() => return Some(()),
                GraphicContent::OleObject(_) if matches!(self.next(), Some(Element::Image(_))) => {
                    return self.take(id);
                }
                GraphicContent::Unknown => return Some(()),
                _ => return None,
            },
            Shape::Picture(s) => {
                if !matches!(self.next(), Some(Element::Image(im)) if im.alt_text == s.alt_text) {
                    return None;
                }
                return self.take(id);
            }
            _ => return None,
        }
        self.text.clear();
        while self.text.len() < self.raw.len() {
            prose(self.elements.get(self.ids.len())?, &mut self.text)?;
            self.take(id)?;
        }
        (self.raw == self.text).then_some(())
    }
}

/// Empty list items and spacing paragraphs occupy a place in the
/// intermediate document but the slide text writer takes no line for them.
fn spacer(element: &Element) -> bool {
    match element {
        Element::Paragraph(p) => p.content.is_empty(),
        Element::List(list) => list
            .items
            .iter()
            .all(|i| i.content.is_empty() && i.nested.is_none()),
        _ => false,
    }
}

pub(super) fn for_slide(slide: &Slide, section: &Section) -> Vec<Id> {
    if slide.hidden || slide.parse_error.is_some() {
        return vec![];
    }
    let (mut head, shapes) = ordered(&slide.shapes);
    let title = head.map(|shape| shape.id);
    // The lines below a title in its box became a box of their own, with its number and its name.
    let below = |head: &AutoShape, shape: &Shape| match shape {
        Shape::AutoShape(own) => (own.id, &own.name) == (head.id, &head.name),
        _ => false,
    };
    let mut flat = Vec::new();
    let mut ends = Vec::new();
    for part in &section.elements {
        match part {
            Element::Endnote(_) => continue,
            Element::TextBox(frame) => flat.extend(frame.content.iter()),
            _ => flat.push(part),
        }
        ends.push(flat.len());
    }
    let mut read = Reader {
        elements: &flat,
        ids: Vec::with_capacity(flat.len()),
        raw: String::new(),
        text: String::new(),
    };
    if matches!(read.next(), Some(Element::Heading(_))) {
        read.ids.push(title);
    }
    let mut seen = HashSet::new();
    let mut duplicate = HashSet::new();
    seen.extend(title);
    for shape in shapes {
        while read.next().is_some_and(spacer) {
            read.ids.push(None);
        }
        let start = read.ids.len();
        if read.read(shape).is_none() {
            return vec![];
        }
        if let Some(Some(id)) = read.ids.get(start)
            && !seen.insert(*id)
            && head.take_if(|head| below(head, shape)).is_none()
        {
            duplicate.insert(*id);
        }
    }
    while read.next().is_some_and(spacer) {
        read.ids.push(None);
    }
    if read.ids.len() != flat.len() {
        return vec![];
    }
    let mut from = 0;
    ends.into_iter()
        .map(|end| {
            let ids = &read.ids[from..end];
            from = end;
            let id = ids.iter().find_map(|v| *v)?;
            (id != 0 && !duplicate.contains(&id) && ids.iter().flatten().all(|&v| v == id))
                .then_some(id)
        })
        .collect()
}

/// A table in a shape with explicit, matching stops. Restrict this to
/// complete lines of plain text, without a missing or indented field.
pub(super) fn tabulated(slide: &Slide, section: &mut Section, ids: &mut Vec<Id>, limit: usize) {
    use office_oxide::ir::{Paragraph, Table, TableCell, TableRow};
    let tabs = |e: &Element| matches!(e,Element::Paragraph(p) if p.content.iter().any(|c|matches!(c,InlineContent::Text(t) if t.text.contains('\t'))));
    if ids.is_empty()
        || !section.elements.iter().any(|e| {
            tabs(e) || matches!(e,Element::TextBox(frame) if frame.content.iter().any(tabs))
        })
    {
        return;
    }
    let mut shapes = std::collections::HashMap::new();
    for shape in ordered(&slide.shapes).1 {
        let Shape::AutoShape(shape) = shape else {
            continue;
        };
        let Some(body) = &shape.text_body else {
            continue;
        };
        let Some(first) = body.paragraphs.first() else {
            continue;
        };
        let stops = &first.tab_stops;
        if body.paragraphs.len() >= 3
            && (1..=15).contains(&stops.len())
            && stops[0].position_emu > 0
            && stops
                .windows(2)
                .all(|w| w[0].position_emu < w[1].position_emu)
            && body.paragraphs.iter().all(|p| p.tab_stops == *stops)
        {
            shapes.insert(shape.id, (body.paragraphs.len(), stops.len() + 1));
        }
    }
    if shapes.is_empty() {
        return;
    }
    let mut left = limit;
    let mut start = 0;
    let mut tables = Vec::new();
    for group in ids.chunk_by(|a, b| a == b) {
        let at = start;
        start += group.len();
        let Some((rows, width)) = group[0].and_then(|id| shapes.get(&id)).copied() else {
            continue;
        };
        if rows.saturating_mul(width) > left {
            continue;
        }
        let Some(items) = section.elements.get(at..start) else {
            continue;
        };
        let items = match items {
            [Element::TextBox(frame)] => frame.content.as_slice(),
            _ => items,
        };
        if items.len() != rows {
            continue;
        }
        let row = |item: &Element| {
            let Element::Paragraph(p) = item else {
                return None;
            };
            let [InlineContent::Text(run)] = p.content.as_slice() else {
                return None;
            };
            let fields = run.text.split('\t');
            if fields.clone().count() != width || fields.clone().any(|s| s.trim().is_empty()) {
                return None;
            }
            let cells = fields
                .map(|text| {
                    let mut span = run.clone();
                    span.text = text.trim().to_owned();
                    let content = vec![InlineContent::Text(span)];
                    TableCell {
                        col_span: 1,
                        row_span: 1,
                        content: vec![Element::Paragraph(Paragraph {
                            content,
                            ..Default::default()
                        })],
                        ..Default::default()
                    }
                })
                .collect();
            Some(TableRow {
                cells,
                ..Default::default()
            })
        };
        if let Some(rows) = items.iter().map(row).collect::<Option<Vec<_>>>() {
            left -= rows.len() * width;
            tables.push((
                at..start,
                Element::Table(Table {
                    rows,
                    ..Default::default()
                }),
            ));
        }
    }
    for (range, table) in tables.into_iter().rev() {
        ids.drain(range.start + 1..range.end);
        section.elements.splice(range, [table]);
    }
}
