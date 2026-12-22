//! The titles of slides. The shared reader gives a title as one plain text, in which nobody can see
//! what stands higher or lower: `10³` reads `103`.
use office_oxide::{
    ir::{Element, Heading, InlineContent, Section, TextSpan, VerticalAlign},
    pptx::{Shape, Slide, TextBody, TextContent},
};
use std::cmp::Ordering;

/// Give the title of a slide its raised and lowered text again.
pub(super) fn raise(slide: &Slide, section: &mut Section) {
    let Some(Element::Heading(Heading { content, .. })) = section.elements.first_mut() else {
        return;
    };
    let [InlineContent::Text(title)] = content.as_slice() else {
        return;
    };
    let spans = body(&slide.shapes).map(spans).unwrap_or_default();
    let raised = spans.iter().any(|span| span.vertical_align.is_some());
    // The title is that of another shape if the words differ.
    if raised && (spans.iter().map(|span| &*span.text)).collect::<String>() == title.text {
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

/// The text as the shared reader joins it for a title: a line for each paragraph.
fn spans(body: &TextBody) -> Vec<TextSpan> {
    let mut spans: Vec<TextSpan> = Vec::new();
    let mut push = |text: &str, align: Option<VerticalAlign>| match spans.last_mut() {
        Some(last) if last.vertical_align == align => last.text.push_str(text),
        _ => spans.push(TextSpan {
            vertical_align: align,
            ..TextSpan::plain(text)
        }),
    };
    for (n, paragraph) in body.paragraphs.iter().enumerate() {
        if n > 0 {
            push("\n", None);
        }
        for part in &paragraph.content {
            match part {
                TextContent::Run(run) => {
                    let align = match run.baseline.unwrap_or(0).cmp(&0) {
                        Ordering::Greater => Some(VerticalAlign::Superscript),
                        Ordering::Less => Some(VerticalAlign::Subscript),
                        Ordering::Equal => None,
                    };
                    push(&run.text, align);
                }
                TextContent::Field(field) => push(&field.text, None),
                TextContent::LineBreak => push("\n", None),
            }
        }
    }
    spans
}
