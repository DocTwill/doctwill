//! The titles of slides. The shared reader gives a title as one plain text, in which nobody can see
//! what stands higher or lower, `10³` reads `103`, nor where a link leads.
use office_oxide::{
    ir::{Element, Heading, InlineContent, Section, TextSpan, VerticalAlign},
    pptx::{HyperlinkTarget, Shape, Slide, TextBody, TextContent, TextRun},
};
use std::cmp::Ordering;

/// How many bytes the addresses of all links in one title may have. Any number of its words can name the
/// same long one.
const ADDRESSES: usize = 1 << 13;

/// Give the title of a slide its raised and lowered text and its links again.
pub(super) fn raise(slide: &Slide, section: &mut Section) {
    let Some(Element::Heading(Heading { content, .. })) = section.elements.first_mut() else {
        return;
    };
    let [InlineContent::Text(title)] = content.as_slice() else {
        return;
    };
    let spans = body(&slide.shapes).map(spans).unwrap_or_default();
    let more = |span: &TextSpan| span.vertical_align.is_some() || span.hyperlink.is_some();
    // The title is that of another shape if the words differ.
    if spans.iter().any(more)
        && (spans.iter().map(|span| &*span.text)).collect::<String>() == title.text
    {
        *content = spans.into_iter().map(InlineContent::Text).collect();
    }
}

/// The text of the title of a slide. The other shapes that say that they are one were made plain
/// text before.
fn body(shapes: &[Shape]) -> Option<&TextBody> {
    shapes.iter().find_map(|shape| match shape {
        Shape::AutoShape(shape) => {
            let kind = shape.placeholder.as_ref()?.ph_type.as_deref();
            let title = matches!(kind, Some("title" | "ctrTitle"));
            shape.text_body.as_ref().filter(|_| title)
        }
        Shape::Group(group) => body(&group.children),
        _ => None,
    })
}

/// The text of a title, in pieces that look alike.
struct Spans {
    all: Vec<TextSpan>,
    /// How many bytes of addresses may follow.
    left: usize,
}

impl Spans {
    fn push(&mut self, text: &str, align: Option<VerticalAlign>, link: Option<&str>) {
        if let Some(last) = self.all.last_mut()
            && last.vertical_align == align
            && last.hyperlink.as_deref() == link
        {
            last.text.push_str(text);
            return;
        }
        let rest = self.left.checked_sub(link.map_or(0, str::len));
        self.left = rest.unwrap_or(self.left);
        self.all.push(TextSpan {
            vertical_align: align,
            hyperlink: link.filter(|_| rest.is_some()).map(str::to_owned),
            ..TextSpan::plain(text)
        });
    }

    /// A link can go on in the next line.
    fn end_line(&mut self) {
        match self.all.last_mut() {
            Some(last) if last.vertical_align.is_none() => last.text.push('\n'),
            _ => self.push("\n", None, None),
        }
    }
}

/// The text as the shared reader joins it for a title: a line for each paragraph.
fn spans(body: &TextBody) -> Vec<TextSpan> {
    let mut spans = Spans {
        all: Vec::new(),
        left: ADDRESSES,
    };
    for (n, paragraph) in body.paragraphs.iter().enumerate() {
        if n > 0 {
            spans.end_line();
        }
        for part in &paragraph.content {
            match part {
                TextContent::Run(run) => {
                    let align = match run.baseline.unwrap_or(0).cmp(&0) {
                        Ordering::Greater => Some(VerticalAlign::Superscript),
                        Ordering::Less => Some(VerticalAlign::Subscript),
                        Ordering::Equal => None,
                    };
                    spans.push(&run.text, align, link(run));
                }
                TextContent::Field(field) => spans.push(&field.text, None, None),
                TextContent::LineBreak => spans.end_line(),
            }
        }
    }
    spans.all
}

/// The address to which a run leads outside of the deck.
fn link(run: &TextRun) -> Option<&str> {
    match &run.hyperlink.as_ref()?.target {
        HyperlinkTarget::External(address) => Some(address),
        HyperlinkTarget::Internal(_) => None,
    }
}
