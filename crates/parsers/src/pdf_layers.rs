//! Pictures in optional content that is off when the file opens (ISO 32000-1,
//! 8.11): drawn inside a marked-content sequence of such a group (`/OC ...
//! BDC`), or an image or form whose own `/OC` names one. They do not show.
//!
//! The handles of the pictures of a page do not say where they come from, so
//! the page is walked again as `page_image_handles` walks it: the same
//! operators, the same resources, the same forms. When the two walks do not
//! agree, nothing is known and every picture stays.
use super::pdf_update::Update;
use doctwill_pdf::{
    PdfDocument,
    content::{Operator, parse_content_stream_images_only},
    extractors::images::PdfImageHandle,
    object::{Held, Object, ObjectRef},
    optional_content::{
        annotation_is_excluded, compute_default_off_ocgs, resolve_and_check_ocg_excluded,
    },
};
use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
};

/// The optional content of a document, read once.
pub(crate) struct Layers<'p> {
    pdf: &'p PdfDocument,
    /// The groups that are off when the file opens.
    off: OnceCell<HashSet<String>>,
    /// A reused picture only needs a single check for truncated JPEG data.
    checked: HashMap<ObjectRef, bool>,
    /// A missing object in a complete file represents null (ISO 32000-1,
    /// 7.3.10). When the index was lost, the drawing may have been cut.
    rebuilt: bool,
}

impl<'p> Layers<'p> {
    pub(crate) fn new(pdf: &'p PdfDocument, rebuilt: bool) -> Self {
        Self {
            pdf,
            off: OnceCell::new(),
            checked: HashMap::new(),
            rebuilt,
        }
    }

    /// Check only pages about to supply pixels. A resource that is merely
    /// listed, or painted only in a hidden layer, cannot spoil those pixels.
    pub(crate) fn omission(&mut self, page: usize) -> Option<&'static str> {
        if self.rebuilt
            && let Some(owner) = self.pdf.page(page).ok()
            && let Some(entry) = owner.as_dict()?.get("Contents")
            && !matches!(entry, Object::Null)
        {
            let missing = match self.pdf.held(entry).ok().as_deref() {
                Some(Object::Stream { .. }) => false,
                Some(Object::Array(parts)) => parts.iter().any(|part| {
                    !matches!(part, Object::Null)
                        && !matches!(
                            self.pdf.held(part).ok().as_deref(),
                            Some(Object::Stream { .. })
                        )
                }),
                _ => true,
            };
            if missing {
                return Some("A referenced page content stream is missing or is not a stream.");
            }
        }
        let data = self.pdf.cached_page_content(page).ok()?;
        if ![b"Do", b"BI"]
            .iter()
            .any(|s| memchr::memmem::find(&data, *s).is_some())
        {
            return None;
        }
        let off = self.off.get_or_init(|| compute_default_off_ocgs(self.pdf));
        let mut walk = Walk::new(self.pdf, off);
        walk.checking = Some(&mut self.checked);
        walk.rebuilt = self.rebuilt;
        walk.page(page, &data)?;
        walk.omitted
    }

    /// For each of `handles`, the pictures of page `page` in paint order,
    /// whether optional content that is off hides it. `None` when no group is
    /// off, or when the walk cannot be matched to the handles.
    pub(crate) fn hidden(&self, page: usize, handles: &[PdfImageHandle<'_>]) -> Option<Vec<bool>> {
        if handles.is_empty() {
            return None;
        }
        let pdf = self.pdf;
        let off = self.off.get_or_init(|| compute_default_off_ocgs(pdf));
        if off.is_empty() {
            return None;
        }
        let data = pdf.cached_page_content(page).ok()?;
        let mut walk = Walk::new(pdf, off);
        walk.page(page, &data)?;
        let agree = !walk.unsure
            && walk.found.len() == handles.len()
            && walk
                .found
                .iter()
                .zip(handles)
                .all(|(&(width, height, _), h)| (width, height) == (h.width, h.height));
        agree.then(|| walk.found.into_iter().map(|(_, _, gone)| gone).collect())
    }
}

struct Walk<'p> {
    pdf: &'p PdfDocument,
    off: &'p HashSet<String>,
    checking: Option<&'p mut HashMap<ObjectRef, bool>>,
    rebuilt: bool,
    omitted: Option<&'static str>,
    /// Decodes the streams of forms, also of an encrypted file.
    streams: Option<Option<Update<'p>>>,
    /// The forms being walked, to stop at one that draws itself.
    forms: Vec<ObjectRef>,
    /// Each picture with its width, its height and whether it is hidden.
    found: Vec<(u32, u32, bool)>,
    /// A sequence of content that is off was never closed: what follows it
    /// is not known to be hidden.
    unsure: bool,
}

/// A whole number that may be written elsewhere in the file.
fn number(pdf: &PdfDocument, value: Option<&Object>) -> Option<u32> {
    let value = value?;
    let n = match value.as_reference() {
        Some(r) => pdf.load_object(r).ok()?.as_integer()?,
        None => value.as_integer()?,
    };
    u32::try_from(n).ok().filter(|n| *n > 0)
}

impl<'p> Walk<'p> {
    fn new(pdf: &'p PdfDocument, off: &'p HashSet<String>) -> Self {
        Self {
            pdf,
            off,
            checking: None,
            rebuilt: false,
            omitted: None,
            streams: None,
            forms: Vec::new(),
            found: Vec::new(),
            unsure: false,
        }
    }

    fn page(&mut self, page: usize, data: &[u8]) -> Option<()> {
        let operators = parse_content_stream_images_only(data).ok()?;
        let resources = self.pdf.get_page_resources(page).ok();
        self.operators(operators, resources.as_ref(), false);
        Some(())
    }

    fn operators(&mut self, operators: Vec<Operator>, resources: Option<&Object>, hidden: bool) {
        // Many forms can share one list of thousands of others.
        let pdf = self.pdf;
        let list = resources
            .and_then(Object::as_dict)
            .and_then(|r| r.get("XObject"))
            .and_then(|x| pdf.held(x).ok());
        let xobjects = list.as_ref().and_then(|x| x.as_dict());
        // Whether each open marked-content sequence, or one around it, hides
        // what it holds.
        let mut marks: Vec<bool> = Vec::new();
        for operator in operators {
            if self.omitted.is_some() {
                return;
            }
            let off = marks.last() == Some(&true);
            let shut = hidden || off;
            match operator {
                Operator::BeginMarkedContentDict { tag, properties } => {
                    let own = tag == "OC"
                        && resolve_and_check_ocg_excluded(
                            &properties,
                            resources,
                            Some(self.pdf),
                            self.off,
                        );
                    marks.push(off || own);
                }
                Operator::BeginMarkedContent { .. } => marks.push(off),
                Operator::EndMarkedContent => {
                    marks.pop();
                }
                Operator::Do { name } => {
                    if self.checking.is_some() && shut {
                        continue;
                    }
                    if let Some(xobjects) = xobjects {
                        self.draw(&name, xobjects, resources, shut);
                    }
                }
                Operator::InlineImage { dict, data } => {
                    if self.checking.is_some() {
                        if !shut && doctwill_pdf::decoders::jpeg_ends_early(&data) {
                            self.omitted = Some(super::media::EARLY_JPEG);
                        }
                        continue;
                    }
                    let size = |long: &str, short: &str| {
                        let value = dict.get(long).or_else(|| dict.get(short))?.as_integer()?;
                        u32::try_from(value).ok().filter(|n| *n > 0)
                    };
                    if let (Some(width), Some(height)) = (size("Width", "W"), size("Height", "H")) {
                        self.found.push((width, height, shut));
                    }
                }
                _ => {}
            }
        }
        self.unsure |= marks.last() == Some(&true);
    }

    fn draw(
        &mut self,
        name: &str,
        xobjects: &HashMap<String, Object>,
        resources: Option<&Object>,
        shut: bool,
    ) {
        let Some(entry) = xobjects.get(name) else {
            return;
        };
        let reference = entry.as_reference();
        let object = self.pdf.held(entry).ok();
        if self.rebuilt && !matches!(object.as_deref(), Some(Object::Stream { .. })) {
            self.omitted = Some("A referenced image or form is missing or is not a stream.");
            return;
        }
        let Some(object) = object else {
            return;
        };
        let Some(dict) = object.as_dict() else {
            return;
        };
        let gone = shut
            || dict
                .get("OC")
                .is_some_and(|oc| annotation_is_excluded(oc, self.pdf, self.off));
        if self.checking.is_some() && gone {
            return;
        }
        match dict.get("Subtype").and_then(Object::as_name) {
            Some("Image") if self.checking.is_some() => {
                if let Some(id) = reference
                    && let Some(checked) = &mut self.checking
                    && *checked.entry(id).or_insert_with(|| {
                        let streams = self.streams.get_or_insert_with(|| Update::new(self.pdf));
                        streams
                            .as_ref()
                            .is_some_and(|s| super::pdf_budget::short_jpeg(s, id, &object))
                    })
                {
                    self.omitted = Some(super::media::EARLY_JPEG);
                }
            }
            Some("Image") if reference.is_some() => {
                let width = number(self.pdf, dict.get("Width"));
                let height = number(self.pdf, dict.get("Height"));
                if let (Some(width), Some(height)) = (width, height) {
                    self.found.push((width, height, gone));
                }
            }
            Some("Form") => {
                if let (Some(reference), Some(parent)) = (reference, resources) {
                    self.form(reference, dict, parent, gone);
                }
            }
            _ => {}
        }
    }

    fn form(
        &mut self,
        reference: ObjectRef,
        dict: &HashMap<String, Object>,
        parent: &Object,
        hidden: bool,
    ) {
        if self.forms.contains(&reference) || self.forms.len() >= 100 {
            return;
        }
        // A form without resources of its own uses those of what draws it.
        let pdf = self.pdf;
        let own = dict.get("Resources").map(|own| pdf.held(own));
        let Ok(resources) = own.unwrap_or(Ok(Held::Here(parent))) else {
            return;
        };
        let streams = self.streams.get_or_insert_with(|| Update::new(pdf));
        let Some(data) = streams.as_ref().and_then(|s| s.stream(reference)) else {
            return;
        };
        let Ok(operators) = parse_content_stream_images_only(&data) else {
            return;
        };
        self.forms.push(reference);
        self.operators(operators, Some(&resources), hidden);
        self.forms.pop();
    }
}
