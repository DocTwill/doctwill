//! Pages without the text that they hold but do not show.
//!
//! The PDF library follows the drawing of a page, finds the glyphs that
//! nobody sees and writes the content again without them. Put that in the
//! place of the page's own content before anything else reads it, so that the
//! text, the tables, the search passages and the pages drawn for OCR agree. A
//! form can show elsewhere what it hides here, so the page gets a copy of it
//! under a new name.
//!
//! The text of a field or a note stands in its entries and once more in its
//! appearance. If a part of the appearance is hidden, a stamp that looks the
//! same takes its place. It has no text but that of its appearance.
use super::{
    pdf_update::Update,
    pdf_upright::{Look, Looks},
    services::Session,
};
use doctwill_core::{Builder, cancel, quietly};
use doctwill_pdf::{
    PdfDocument, ShownForm, ShownPage,
    object::{Object, ObjectRef},
};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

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
/// its pages in any order. They look for turned text at once then, which
/// serves as long as the document stays as it is.
pub(super) fn shown(
    pdf: PdfDocument,
    pages: usize,
    steady: bool,
) -> (PdfDocument, Unseen, Vec<Look>) {
    let mut seen = Vec::new();
    let update = steady.then(|| Update::new(&pdf)).flatten();
    let (looks, changed) = (update.as_ref().map(Looks::of), AtomicBool::new(false));
    let read = |page| {
        let shown = quietly(|| pdf.shown_page(page)).ok().flatten();
        changed.fetch_or(shown.is_some(), Relaxed);
        let looks = looks.as_ref().filter(|_| !changed.load(Relaxed));
        (shown, looks.map(|looks| looks.page(page)))
    };
    let found = super::pdf_ahead::in_order(pages, steady, read, |read| {
        let pages = (0..pages).take_while(|_| cancel::check().is_ok());
        let found = pages.filter_map(|page| {
            let (shown, look) = read(page);
            seen.extend(look);
            Some((page, shown?))
        });
        found.collect::<Vec<_>>()
    });
    drop(looks);
    drop(update);
    if found.is_empty() {
        return (pdf, Unseen::default(), seen);
    }
    let numbers = found.iter().map(|(index, _)| *index).collect();
    let unclear = found.iter().filter(|(_, page)| page.unclear);
    let mut unseen = Unseen {
        withheld: found.iter().map(|(_, page)| page.withheld).sum(),
        unclear: unclear.map(|(index, _)| *index).collect(),
        closed: Vec::new(),
    };
    match replaced(&pdf, pages, found) {
        Some(copy) => (copy, unseen, Vec::new()),
        None => {
            unseen.closed = numbers;
            (pdf, unseen, Vec::new())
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
        if !shown.notes.is_empty() {
            let notes = pdf.resolve_object(page.get("Annots")?).ok()?;
            let notes = stamped(&mut update, notes, shown.notes)?;
            page.insert("Annots".into(), notes);
        }
        update.replace(ids[index], &Object::Dictionary(page));
    }
    update.open_pages(pages)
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
    for mut form in forms {
        let name = std::mem::take(&mut form.name);
        drawn.insert(name, Object::Reference(written(update, form)?));
    }
    resources.insert("XObject".into(), Object::Dictionary(drawn));
    Some(Object::Dictionary(resources))
}

fn written(update: &mut Update, form: ShownForm) -> Option<ObjectRef> {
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
    Some(update.add(&Object::Stream {
        dict,
        data: form.content.into(),
    }))
}

/// The annotations of a page with stamps in the place of some. Without an
/// appearance nothing is left of one.
fn stamped(
    update: &mut Update,
    notes: Object,
    changed: Vec<(usize, Option<ShownForm>)>,
) -> Option<Object> {
    let Object::Array(mut notes) = notes else {
        return None;
    };
    for (index, look) in changed.into_iter().rev() {
        let note = update.pdf.resolve_object(notes.get(index)?).ok()?;
        let Some(look) = look else {
            notes.remove(index);
            continue;
        };
        let look = Object::Reference(written(update, look)?);
        let kept = ["Rect", "F", "OC"].into_iter();
        let kept = kept.filter_map(|key| Some((key, note.as_dict()?.get(key)?.clone())));
        let own = [
            ("Type", Object::Name("Annot".into())),
            ("Subtype", Object::Name("Stamp".into())),
            ("AP", Object::Dictionary([("N".into(), look)].into())),
        ];
        let stamp = kept.chain(own).map(|(key, value)| (key.into(), value));
        let stamp = update.add(&Object::Dictionary(stamp.collect()));
        notes[index] = Object::Reference(stamp);
    }
    Some(Object::Array(notes))
}
