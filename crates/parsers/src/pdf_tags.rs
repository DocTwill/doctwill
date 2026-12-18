//! Pages whose tags hide some of their text.
//!
//! The structure tree of a tagged page can state a replacement for a part of
//! its text. The library prints that instead, also where it is a mere stand-in
//! such as "[math]" for a formula. Read such a page by the places of its text,
//! from a copy without the tree.
use super::pdf_update::Update;
use doctwill_pdf::{
    PdfDocument,
    layout::TextSpan,
    object::{Object, ObjectRef},
};
use std::cell::OnceCell;
use std::collections::HashMap;

const TREE: &str = "StructTreeRoot";
/// Larger pages are kept as they are.
const MAX_TEXT: usize = 64_000;
const MAX_SPANS: usize = 5_000;

/// How much more often spans have each letter or digit than a text has it.
struct Balance(HashMap<char, isize>);

impl Balance {
    fn of<'a>(spans: impl Iterator<Item = &'a TextSpan>, text: &str) -> Self {
        let mut counts = HashMap::new();
        let spans = spans.flat_map(|span| span.text.chars()).map(|c| (c, 1));
        for (c, n) in spans.chain(text.chars().map(|c| (c, -1))) {
            if c.is_alphanumeric() {
                *counts.entry(c).or_default() += n;
            }
        }
        Self(counts)
    }

    /// Characters that the text lacks.
    fn lost(&self) -> isize {
        self.0.values().map(|count| *count.max(&0)).sum()
    }

    /// Characters that only the text has.
    fn added(&self) -> isize {
        self.0.values().map(|count| -count.min(&0)).sum()
    }
}

/// All but headers and footers.
fn body(spans: &[TextSpan]) -> impl Iterator<Item = &TextSpan> {
    spans.iter().filter(|span| span.artifact_type.is_none())
}

/// The same document without tags, made when a page first needs it.
pub(super) struct Untagged<'a> {
    pdf: &'a PdfDocument,
    pages: usize,
    /// The catalog of a tagged document.
    root: Option<ObjectRef>,
    copy: OnceCell<Option<PdfDocument>>,
}

impl<'a> Untagged<'a> {
    pub fn of(pdf: &'a PdfDocument, pages: usize) -> Self {
        let root = pdf.trailer().as_dict().and_then(|v| v.get("Root"));
        let tagged = |id: &ObjectRef| {
            let root = pdf.load_object(*id).ok();
            root.is_some_and(|root| root.as_dict().is_some_and(|v| v.contains_key(TREE)))
        };
        Self {
            pdf,
            pages,
            root: root.and_then(Object::as_reference).filter(tagged),
            copy: OnceCell::new(),
        }
    }

    /// Whether the document has tags at all.
    pub fn has_tags(&self) -> bool {
        self.root.is_some()
    }

    fn document(&self, id: ObjectRef) -> Option<&PdfDocument> {
        let copy = || {
            let mut root = self.pdf.load_object(id).ok()?.as_dict()?.clone();
            root.remove(TREE);
            root.remove("MarkInfo");
            let mut update = Update::new(self.pdf)?;
            update.replace(id, &Object::Dictionary(root));
            let mut copy = update.open(self.pages)?;
            // Only the catalog's structure entries differ. Use the original
            // page positions to avoid scanning the entire copy for headers.
            copy.reuse_running_headers_from(self.pdf);
            Some(copy)
        };
        self.copy.get_or_init(copy).as_ref()
    }

    /// A version of a page with the text that its tags hide.
    pub fn complete(
        &self,
        page: usize,
        spans: &[TextSpan],
        text: &str,
        before: &str,
    ) -> Option<String> {
        let root = self.root?;
        if spans.len() > MAX_SPANS || text.len() > MAX_TEXT || before.len() > MAX_TEXT {
            return None;
        }
        let body = || body(spans);
        let total = Balance::of(body(), "").lost();
        let notable = |lost: &isize| *lost >= 4 && lost * 100 >= total;
        let mut balance = Balance::of(body(), text);
        Some(balance.lost()).filter(notable)?;
        let replaced = Balance::of(spans.iter(), text).added();
        // A paragraph that goes on here may stand on the page before as a whole.
        if page > 0 {
            let mut previous = self.pdf.extract_spans(page - 1).ok()?;
            super::pdf_points::mend(self.pdf, page - 1, &mut previous);
            for (c, count) in Balance::of(previous.iter(), before).0 {
                balance.0.entry(c).and_modify(|lost| *lost += count.min(0));
            }
        }
        let lost = Some(balance.lost()).filter(notable)?;
        // The correction of a text is about as long as the text.
        if replaced * 2 > lost {
            return None;
        }
        let document = self.document(root)?;
        let other = document.body_text(page).ok()?;
        let other = super::pdf_points::text(document, page, other);
        let complete = Balance::of(body(), &other).lost() * 2 < lost
            && super::pdf_evidence::keeps_words(text, &other);
        complete.then_some(other)
    }
}
