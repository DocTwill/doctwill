//! Keep extraction diagnostics out of the document's own words.
//!
//! office_oxide adds a paragraph in place of an unreadable slide and a
//! second report at the end of the last section. The same information is
//! already in metadata.warnings. Use the parser's record of unreadable
//! parts and the exact trailing report, never a keyword in the user's text.
use office_oxide::{
    Document, DocumentIR,
    ir::{Element, InlineContent},
};

fn line(element: &Element) -> Option<&str> {
    let Element::Paragraph(p) = element else {
        return None;
    };
    let [InlineContent::Text(span)] = p.content.as_slice() else {
        return None;
    };
    Some(&span.text)
}

/// A deck that was read in runs of its slides has nothing of the kind.
pub(super) fn remove(document: &Document, ir: &mut DocumentIR) {
    if !ir.metadata.text_truncated && ir.metadata.warnings.is_empty() {
        return;
    }
    let (parts, more) = if let Some(word) = document.as_docx() {
        (word.unreadable_parts.len(), word.unreadable_parts_omitted)
    } else if let Some(deck) = document.as_pptx() {
        for (slide, section) in deck.slides.iter().zip(&mut ir.sections) {
            // The slide's position is retained. Its section has no
            // source elements when the slide failed to parse.
            if slide.parse_error.is_some() {
                section.elements.clear();
            }
        }
        (deck.unreadable_parts.len(), deck.unreadable_parts_omitted)
    } else if let Some(book) = document.as_xls() {
        if let Some(last) = ir.sections.last_mut() {
            let count = book.notices().len();
            if let Some(start) = last.elements.len().checked_sub(count)
                && last.elements[start..]
                    .iter()
                    .zip(book.notices())
                    .all(|(item, notice)| line(item) == Some(notice))
            {
                last.elements.truncate(start);
            }
        }
        return;
    } else {
        return;
    };
    let count = parts + usize::from(more > 0);
    if count == 0 {
        return;
    }
    let Some(last) = ir.sections.last_mut() else {
        return;
    };
    let Some(start) = last.elements.len().checked_sub(count) else {
        return;
    };
    let matches = last.elements[start..].iter().all(|item| {
        let Some(text) = line(item).and_then(|s| s.strip_prefix('[')?.strip_suffix(']')) else {
            return false;
        };
        ir.metadata.warnings.iter().any(|w| w == text)
    });
    if matches {
        last.elements.truncate(start);
    }
}
