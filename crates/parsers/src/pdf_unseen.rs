//! Pages without the text that they hold but do not show.
//!
//! The PDF library follows the drawing of a page, finds the glyphs that
//! nobody sees and writes the content again without them. Put that in the
//! place of the page's own content before anything else reads it, so that the
//! text, the tables, the search passages and the pages drawn for OCR agree. A
//! form can show elsewhere what it hides here, so the page gets a copy of it
//! under a new name.
use super::{pdf_update::Update, services::Session};
use doctwill_core::{Builder, cancel, quietly};
use doctwill_pdf::{PdfDocument, ShownForm, ShownPage, object::Object};

/// Entries that describe the data of a stream as the file holds it.
const DATA: [&str; 7] = [
    "Filter",
    "DecodeParms",
    "DL",
    "Length",
    "F",
    "FFilter",
    "FDecodeParms",
];

/// What the pages of a document hold but do not show.
#[derive(Default)]
pub(super) struct Unseen {
    /// How many strings were left out.
    withheld: usize,
    /// Pages too large to tell which of their text shows.
    unclear: Vec<usize>,
    /// Pages that still hold their hidden text, because the file does not let
    /// them be written again.
    closed: Vec<usize>,
}

impl Unseen {
    /// Count and tell what is missing, and which pages must not be read.
    pub fn tell(
        self,
        out: &mut Builder,
        session: &mut Session,
        skipped: &mut Vec<(usize, &'static str)>,
    ) {
        super::visibility::left_out(out, "text", self.withheld);
        for index in self.unclear {
            session.incomplete = true;
            out.warn(format!(
                "Page {}: the drawing is too large to tell which text shows. Text that may be hidden was left out.",
                index + 1
            ));
        }
        let why = "its hidden text could not be left out";
        skipped.extend(self.closed.into_iter().map(|index| (index, why)));
        skipped.sort_unstable();
    }
}

/// The document without hidden text. With `steady`, other threads may read
/// its pages in any order.
pub(super) fn shown(pdf: PdfDocument, pages: usize, steady: bool) -> (PdfDocument, Unseen) {
    let read = |page| quietly(|| pdf.shown_page(page)).ok().flatten();
    let found = super::pdf_ahead::in_order(pages, steady, read, |read| {
        let pages = (0..pages).take_while(|_| cancel::check().is_ok());
        let found = pages.filter_map(|page| Some((page, read(page)?)));
        found.collect::<Vec<_>>()
    });
    if found.is_empty() {
        return (pdf, Unseen::default());
    }
    let numbers = found.iter().map(|(index, _)| *index).collect();
    let unclear = found.iter().filter(|(_, page)| page.unclear);
    let mut unseen = Unseen {
        withheld: found.iter().map(|(_, page)| page.withheld).sum(),
        unclear: unclear.map(|(index, _)| *index).collect(),
        closed: Vec::new(),
    };
    match replaced(&pdf, pages, found) {
        Some(copy) => (copy, unseen),
        None => {
            unseen.closed = numbers;
            (pdf, unseen)
        }
    }
}

fn replaced(
    pdf: &PdfDocument,
    pages: usize,
    found: Vec<(usize, ShownPage)>,
) -> Option<PdfDocument> {
    let mut update = Update::new(pdf)?;
    let tree = super::pdf_upright::page_tree(pdf).and_then(|id| pdf.load_object(id).ok());
    let count = tree.and_then(|tree| tree.as_dict()?.get("Count")?.as_integer());
    // The library does not believe a count above that of the objects, but the
    // update adds some.
    let ids = super::pdf_upright::page_ids(pdf, pages).filter(|_| count == Some(pages as i64));
    let ids = ids.or_else(|| super::pdf_budget::rebuild(&mut update, pages))?;
    for (index, shown) in found {
        let Object::Dictionary(mut page) = pdf.get_page(index).ok()? else {
            return None;
        };
        let content = update.add(&Object::Stream {
            dict: Default::default(),
            data: shown.content.into(),
        });
        page.insert("Contents".into(), Object::Reference(content));
        if !shown.forms.is_empty() {
            let resources = with(&mut update, shown.resources, shown.forms)?;
            page.insert("Resources".into(), resources);
        }
        update.replace(ids[index], &Object::Dictionary(page));
    }
    update.open(pages)
}

/// Resources that name some more forms.
fn with(update: &mut Update, resources: Object, forms: Vec<ShownForm>) -> Option<Object> {
    let Object::Dictionary(mut resources) = resources else {
        return None;
    };
    let Object::Dictionary(mut drawn) =
        update.pdf.resolve_object(resources.get("XObject")?).ok()?
    else {
        return None;
    };
    for form in forms {
        let Object::Stream { mut dict, .. } = update.pdf.load_object(form.source).ok()? else {
            return None;
        };
        for key in DATA {
            dict.remove(key);
        }
        if !form.forms.is_empty() {
            let resources = with(update, form.resources, form.forms)?;
            dict.insert("Resources".into(), resources);
        }
        let id = update.add(&Object::Stream {
            dict,
            data: form.content.into(),
        });
        drawn.insert(form.name, Object::Reference(id));
    }
    resources.insert("XObject".into(), Object::Dictionary(drawn));
    Some(Object::Dictionary(resources))
}
