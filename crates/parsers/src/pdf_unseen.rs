//! Pages without the text that they hold but do not show, and with that of
//! pictures of letters that the tags tell.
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
    pdf_upright::{Look, Looks, PageIds},
    services::Session,
};
use doctwill_core::{Builder, cancel, quietly};
use doctwill_pdf::{
    PdfDocument, ShownForm, ShownPage, TOLD_FONT,
    object::{Object, ObjectRef},
};
use std::collections::HashMap;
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
    /// How many strings were left out, and the pages that hold them.
    withheld: usize,
    pub pages: Vec<usize>,
    /// Pages too large to tell which of their text shows.
    unclear: Vec<usize>,
    /// Pages whose font outlines could only be checked in part.
    unchecked_glyphs: Vec<usize>,
    /// Pages that still hold their hidden text, because the file does not let
    /// them be written again.
    closed: Vec<usize>,
    /// Pages with words that show as pictures and were not read, although the tags
    /// tell a text for them.
    untold: Vec<usize>,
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
        for index in self.unchecked_glyphs {
            session.incomplete = true;
            out.warn(format!(
                "Page {}: too many distinct glyphs. Some text was read without checking its glyph outlines for hidden text.",
                index + 1
            ));
        }
        for index in self.unclear {
            session.incomplete = true;
            out.warn(format!(
                "Page {}: the drawing is too large to tell which text shows. Text that may be hidden was left out.",
                index + 1
            ));
        }
        if !self.untold.is_empty() {
            let plural = if self.untold.len() > 1 { "s" } else { "" };
            let pages: Vec<_> = self.untold.iter().map(|index| index + 1).collect();
            out.warn(format!(
                "Words drawn as pictures on page{plural} {} were not read. OCR may be required.",
                super::without_text::ranges(&pages)
            ));
        }
        let why = "its hidden text could not be left out";
        skipped.extend(self.closed.into_iter().map(|index| (index, why)));
        skipped.sort_unstable();
    }
}

/// The document with the text that its pages show. With `steady`, other threads
/// may read its pages in any order. They look for turned text at once then,
/// which serves as long as the document stays as it is. With `masked`, words that
/// only the masks of pictures draw are read from the text layer below them.
pub(super) fn shown(
    pdf: PdfDocument,
    pages: usize,
    steady: bool,
    masked: bool,
) -> (PdfDocument, Unseen, Vec<Look>) {
    let mut seen = Vec::new();
    let update = steady.then(|| Update::new(&pdf)).flatten();
    let (looks, changed) = (update.as_ref().map(Looks::of), AtomicBool::new(false));
    let read = |page| {
        let shown = quietly(|| pdf.shown_page(page, masked)).ok().flatten();
        changed.fetch_or(shown.as_ref().is_some_and(ShownPage::is_new), Relaxed);
        let looks = looks.as_ref().filter(|_| !changed.load(Relaxed));
        (shown, looks.map(|looks| looks.page(page)))
    };
    let mut unseen = Unseen::default();
    let (mut found, mut torn) = (Vec::new(), false);
    // A page is written before the next one is looked at, so that no more of
    // them are held than are read ahead.
    let copies = super::pdf_ahead::in_order(pages, steady, read, |read| {
        let mut copies = None;
        for page in (0..pages).take_while(|_| cancel::check().is_ok()) {
            let (shown, look) = read(page);
            seen.extend(look);
            let Some(shown) = shown else {
                continue;
            };
            if shown.unchecked_glyphs {
                unseen.unchecked_glyphs.push(page);
            }
            if !shown.is_new() {
                unseen.untold.extend(shown.untold.then_some(page));
                continue;
            }
            let (hides, untold) = (shown.hides, shown.untold);
            found.push((page, hides));
            torn |= shown.torn;
            unseen.withheld += shown.withheld;
            unseen.pages.extend((shown.withheld > 0).then_some(page));
            unseen.unclear.extend(shown.unclear.then_some(page));
            let copies: &mut Option<_> = copies.get_or_insert_with(|| Copies::of(&pdf, pages));
            let written = copies.as_mut().and_then(|all| all.page(page, shown));
            let fails = written.is_none();
            unseen.closed.extend((fails && hides).then_some(page));
            let untold = untold || fails && !hides;
            unseen.untold.extend(untold.then_some(page));
        }
        copies.flatten()
    });
    drop(looks);
    drop(update);
    if found.is_empty() {
        return (pdf, unseen, seen);
    }
    let copy = copies.and_then(|copies| match copies.font {
        // The first document can know the fonts of a page, and this one is not among them.
        Some(_) => copies.update.open_fonts(pages),
        None => copies.update.open_pages(pages),
    });
    match copy {
        Some(copy) => {
            if torn {
                copy.note_incomplete_operands();
            }
            (copy, unseen, Vec::new())
        }
        None => {
            let pages = |hides| found.iter().filter(move |page| page.1 == hides);
            unseen.closed = pages(true).map(|page| page.0).collect();
            unseen.untold.extend(pages(false).map(|page| page.0));
            unseen.untold.sort_unstable();
            unseen.untold.dedup();
            (pdf, unseen, Vec::new())
        }
    }
}

/// Forms by their names in what draws them.
type Drawn = Vec<(String, ObjectRef)>;

/// Pages that are written again.
struct Copies<'a> {
    update: Update<'a>,
    ids: PageIds<'a>,
    /// The forms that were written, with those that they leave to the list of
    /// what draws them.
    forms: HashMap<String, (ObjectRef, Drawn)>,
    /// The font for the text of pictures.
    font: Option<ObjectRef>,
}

impl<'a> Copies<'a> {
    fn of(pdf: &'a PdfDocument, pages: usize) -> Option<Self> {
        let mut update = Update::new(pdf)?;
        let tree = super::pdf_upright::page_tree(pdf).and_then(|id| pdf.load_object(id).ok());
        let count = tree.and_then(|tree| tree.as_dict()?.get("Count")?.as_integer());
        // The library does not believe a count above that of the objects, but the
        // update adds some.
        let ids = super::pdf_upright::page_ids(pdf, pages).filter(|_| count == Some(pages as i64));
        let ids =
            ids.or_else(|| super::pdf_budget::rebuild(&mut update, pages).map(PageIds::Complete))?;
        Some(Self {
            update,
            ids,
            forms: HashMap::new(),
            font: None,
        })
    }

    /// None if the page cannot be written.
    fn page(&mut self, index: usize, shown: ShownPage) -> Option<()> {
        if self.update.is_full() {
            return None;
        }
        let pdf = self.update.pdf;
        let Object::Dictionary(mut page) = pdf.get_page(index).ok()? else {
            return None;
        };
        self.update.set_apart(&mut page, "Resources");
        let mut drawn = Drawn::new();
        for form in shown.forms {
            self.form(form, &mut drawn)?;
        }
        if !drawn.is_empty() {
            self.update.let_draw(&mut page, drawn)?;
        }
        if let Some(name) = shown.told {
            let update = &mut self.update;
            let font = *self.font.get_or_insert_with(|| told_font(update));
            update.let_use(&mut page, "Font", vec![(name, font)])?;
        }
        if !shown.notes.is_empty() {
            let notes = pdf.resolve_object(page.get("Annots")?).ok()?;
            let notes = self.stamped(notes, shown.notes)?;
            page.insert("Annots".into(), notes);
        }
        page.insert("Contents".into(), self.update.content(shown.content));
        self.update
            .replace(self.ids.get(index)?, &Object::Dictionary(page));
        Some(())
    }

    /// Write a form that a page or another form draws. Without resources of its
    /// own it uses those of what draws it, and lists there what it draws.
    fn form(&mut self, form: ShownForm, around: &mut Drawn) -> Option<ObjectRef> {
        if let Some((id, left)) = self.forms.get(&form.name) {
            around.extend_from_slice(left);
            around.push((form.name, *id));
            return Some(*id);
        }
        let pdf = self.update.pdf;
        let Object::Stream { mut dict, .. } = pdf.load_object(form.source).ok()? else {
            return None;
        };
        for key in DATA {
            dict.remove(key);
        }
        let mut drawn = Drawn::new();
        for inner in form.forms {
            self.form(inner, &mut drawn)?;
        }
        let own = dict.get("Resources").map(|own| pdf.held(own).is_ok());
        if own == Some(true) && !drawn.is_empty() {
            self.update
                .let_draw(&mut dict, std::mem::take(&mut drawn))?;
        }
        let id = self.update.add(&Object::Stream {
            dict,
            data: form.content.into(),
        });
        around.extend_from_slice(&drawn);
        around.push((form.name.clone(), id));
        self.forms.insert(form.name, (id, drawn));
        Some(id)
    }

    /// The annotations of a page with stamps in the place of some. Without an
    /// appearance nothing is left of one.
    fn stamped(
        &mut self,
        notes: Object,
        changed: Vec<(usize, Option<ShownForm>)>,
    ) -> Option<Object> {
        let Object::Array(mut notes) = notes else {
            return None;
        };
        for (index, look) in changed.into_iter().rev() {
            let note = self.update.pdf.resolve_object(notes.get(index)?).ok()?;
            let Some(look) = look else {
                notes.remove(index);
                continue;
            };
            let look = Object::Reference(self.form(look, &mut Drawn::new())?);
            let kept = ["Rect", "F", "OC"].into_iter();
            let kept = kept.filter_map(|key| Some((key, note.as_dict()?.get(key)?.clone())));
            let own = [
                ("Type", Object::Name("Annot".into())),
                ("Subtype", Object::Name("Stamp".into())),
                ("AP", Object::Dictionary([("N".into(), look)].into())),
            ];
            let stamp = kept.chain(own).map(|(key, value)| (key.into(), value));
            let stamp = self.update.add(&Object::Dictionary(stamp.collect()));
            notes[index] = Object::Reference(stamp);
        }
        Some(Object::Array(notes))
    }
}

/// The font of a text layer over pictures: each code is the character's own.
fn told_font(update: &mut Update) -> ObjectRef {
    let name = |name: &str| Object::Name(name.into());
    let dict = |entries: Vec<(&str, Object)>| {
        let entries = entries.into_iter();
        Object::Dictionary(entries.map(|(key, value)| (key.into(), value)).collect())
    };
    let glyphs = dict(vec![
        ("Type", name("Font")),
        ("Subtype", name("CIDFontType2")),
        ("BaseFont", name(TOLD_FONT)),
        (
            "CIDSystemInfo",
            dict(vec![
                ("Registry", Object::String(b"Adobe".into())),
                ("Ordering", Object::String(b"Identity".into())),
                ("Supplement", Object::Integer(0)),
            ]),
        ),
        ("DW", Object::Integer(500)),
        // Both kinds of blank.
        (
            "W",
            Object::Array([32, 32, 250, 160, 160, 250].map(Object::Integer).into()),
        ),
    ]);
    let glyphs = update.add(&glyphs);
    update.add(&dict(vec![
        ("Type", name("Font")),
        ("Subtype", name("Type0")),
        ("BaseFont", name(TOLD_FONT)),
        ("Encoding", name("Identity-H")),
        (
            "DescendantFonts",
            Object::Array(vec![Object::Reference(glyphs)]),
        ),
        ("ToUnicode", name("Identity-H")),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf_update::sample;

    #[test]
    fn what_pages_have_in_common_is_written_once() {
        let page = |more: &str| {
            let gray = "0.5 g ".repeat(2000);
            let text = |text: &str| format!("BT /F 9 Tf 20 300 Td ({text}) Tj ET ");
            let content = gray + &text("shown") + "1 g " + &text("hidden") + "0 g " + more;
            ("/Resources 5 0 R".to_owned(), content)
        };
        let form = page("").1;
        let objects = [
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
            sample::stream("/Subtype/Form/BBox[0 0 600 800]/Resources 5 0 R", &form),
            "<</Font<</F 3 0 R>>/XObject<</X 4 0 R>>>>".to_owned(),
        ];
        let written = |pages: usize| {
            let pdf = sample::pages(&vec![page("1 0 0 1 0 -50 cm /X Do"); pages], &objects);
            let before = pdf.source_bytes.len();
            let (copy, unseen, _) = shown(pdf, pages, true, true);
            assert_eq!((unseen.withheld, unseen.closed.len()), (2 * pages, 0));
            for page in 0..pages {
                let spans = copy.extract_spans(page).unwrap();
                let texts: Vec<_> = spans.iter().map(|span| &span.text[..]).collect();
                assert_eq!(texts, ["shown", "shown"], "{page}");
            }
            copy.source_bytes.len() - before
        };
        // The content of the page and that of the form, and a few entries for
        // each page.
        let one = written(1);
        assert!(one > 24_000, "{one}");
        assert!(written(30) < one + 30 * 300);
    }
}
