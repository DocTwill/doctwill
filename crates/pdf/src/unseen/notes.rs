//! What the annotations of a page draw over its content (ISO 32000-1, 12.5).
use super::shape::{corners, on, Area};
use super::{entry, matrix, number, parts, Dict, Drawn, Frame, Scope, State, Walk};
use crate::content::graphics_state::Matrix;
use crate::document::PdfDocument;
use crate::object::{Object, ObjectRef};
use crate::optional_content::decode_pdf_text_string;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// Kinds that mark text or stand beside it, and do not mean to hide it.
const MARKS: [&str; 9] = [
    "highlight",
    "underline",
    "squiggly",
    "strikeout",
    "caret",
    "text",
    "fileattachment",
    "link",
    "popup",
];

/// An annotation with text of its own.
pub(super) struct Note {
    /// Its place in the list of the page.
    pub index: usize,
    /// The frame of its appearance, if it has one.
    pub frame: Option<usize>,
    pub runs: Range<usize>,
    /// Whether it is hidden only if nothing of it shows. A list shows what was
    /// not chosen as well, and often not all of it.
    pub whole: bool,
    /// Whether it says what its appearance does not show.
    pub apart: bool,
}

/// An annotation that a viewer draws.
pub(super) struct Drawing {
    index: usize,
    kind: String,
    place: Area,
    note: Dict,
}

/// The annotations that a viewer draws over the content of a page.
pub(super) fn drawings(doc: &PdfDocument, page: &Object) -> Vec<Drawing> {
    let list = entry(doc, page, "Annots");
    let list = list.as_ref().and_then(Object::as_array);
    let read = |(index, note): (usize, &Object)| {
        let note = doc.resolve_object(note).ok()?;
        let note = note.as_dict()?;
        let kind = note.get("Subtype")?.as_name()?.to_ascii_lowercase();
        if MARKS.contains(&&kind[..]) || doc.annotation_is_hidden(note) {
            return None;
        }
        let &[a, b, c, d] = &parts(doc, note.get("Rect")?)?[..] else {
            return None;
        };
        Some(Drawing {
            index,
            kind,
            place: Area([a.min(c), b.min(d), a.max(c), b.max(d)]),
            note: note.clone(),
        })
    };
    let list = list.into_iter().flatten().enumerate();
    list.filter_map(read).collect()
}

impl Drawing {
    /// Its normal appearance (12.5.5).
    fn look(&self, doc: &PdfDocument) -> Option<(ObjectRef, Object)> {
        let looks = doc.resolve_object(self.note.get("AP")?).ok()?;
        let mut look = looks.as_dict()?.get("N")?.clone();
        if let Object::Dictionary(states) = doc.resolve_object(&look).ok()? {
            look = states.get(self.note.get("AS")?.as_name()?)?.clone();
        }
        let id = look.as_reference()?;
        Some((id, doc.load_object(id).ok()?))
    }

    /// Whether it has a text of which its appearance need not tell.
    fn says(&self, doc: &PdfDocument) -> bool {
        let some = |text: Object| match text {
            Object::String(text) => !text.trim_ascii().is_empty(),
            Object::Name(name) => name != "Off",
            Object::Array(list) => !list.is_empty(),
            _ => false,
        };
        if self.kind != "widget" {
            return self.note.get("Contents").cloned().is_some_and(some);
        }
        let value = |key| doc.resolve_inherited_field_object(&self.note, key);
        let caption = || entry(doc, self.note.get("MK")?, "CA");
        value("V").is_some_and(some) || value("I").is_some_and(some) || caption().is_some_and(some)
    }

    /// Whether its text says more than the strings of its appearance, which are the
    /// ones from `first` on. The value of a field is often written in another way
    /// than it is shown, and not read if the two differ.
    fn says_more(&self, walk: &Walk, first: usize) -> bool {
        let runs = &walk.runs[first..];
        if self.kind == "widget" {
            return runs.is_empty() && walk.doc.is_filled(&self.note);
        }
        let Some(Object::String(text)) = self.note.get("Contents") else {
            return false;
        };
        let text = decode_pdf_text_string(text);
        let glyphs = || walk.glyphs(runs).filter(|_| walk.may(text.len()));
        !text.trim().is_empty() && glyphs().is_none_or(|glyphs| glyphs.say_less_than(&text))
    }

    /// What a viewer fills for it if it has no appearance.
    fn filled(&self, doc: &PdfDocument) -> Option<String> {
        let colour = match &self.kind[..] {
            "widget" => entry(doc, self.note.get("MK")?, "BG")?,
            "freetext" => self.note.get("C")?.clone(),
            "square" | "circle" | "polygon" => self.note.get("IC")?.clone(),
            _ => return None,
        };
        let colour = parts(doc, &colour)?;
        let op = match colour.len() {
            1 => "g",
            3 => "rg",
            4 => "k",
            _ => return None,
        };
        let Area([x0, y0, x1, y1]) = self.place;
        let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let path = match &self.kind[..] {
            "circle" => {
                // How far the control points of a quarter lie from its ends.
                let (w, h) = ((x1 - x0) * 0.2761, (y1 - y0) * 0.2761);
                let quarters = [
                    [x1, y + h, x + w, y1, x, y1],
                    [x - w, y1, x0, y + h, x0, y],
                    [x0, y - h, x - w, y0, x, y0],
                    [x + w, y0, x1, y - h, x1, y],
                ];
                let quarters = quarters.map(|points| format!("{} c", words(&points)));
                format!("{x1} {y} m {}", quarters.join(" "))
            }
            "polygon" => {
                let corners = parts(doc, self.note.get("Vertices")?)?;
                let corners = corners.as_chunks::<2>().0.iter().enumerate();
                let sides = corners
                    .map(|(i, [x, y])| format!("{x} {y} {}", if i == 0 { "m" } else { "l" }));
                Vec::from_iter(sides).join(" ")
            }
            _ => format!("{x0} {y0} {} {} re", x1 - x0, y1 - y0),
        };
        Some(format!("{} {op} {path} f ", words(&colour)))
    }

    /// Letters over all its width, in the way that its text is set (12.7.3.3).
    fn letters(&self, doc: &PdfDocument) -> String {
        let style = match self.note.get("DA") {
            Some(Object::String(style)) => Some(String::from_utf8_lossy(style).into_owned()),
            _ => doc.resolve_inherited_da(&self.note),
        };
        let style = style.unwrap_or_default();
        let size = PdfDocument::parse_font_size_from_da(&style);
        let Area([x0, y0, x1, y1]) = self.place;
        let y = (y0 + y1) / 2.0 - size * 0.25;
        let places = [0.1, 0.3, 0.5, 0.7, 0.9].map(|part| x0 + (x1 - x0) * part);
        let letters = places.map(|x| format!("1 0 0 1 {x} {y} Tm (x) Tj "));
        format!("BT {style} /- {size} Tf {}ET", letters.concat())
    }
}

fn words(numbers: &[f32]) -> String {
    let words = numbers.iter().map(f32::to_string);
    Vec::from_iter(words).join(" ")
}

/// The matrix that fits an appearance into its place (12.5.5).
fn fit(doc: &PdfDocument, look: &Object, Area([x0, y0, x1, y1]): Area) -> Matrix {
    let own = matrix(doc, look).unwrap_or_default();
    let bounds = entry(doc, look, "BBox").and_then(|bounds| parts(doc, &bounds));
    if let Some(&[a, b, c, d]) = bounds.as_deref() {
        let bounds = corners(Area([a, b, c, d])).into_iter();
        let Area([u0, v0, u1, v1]) = Area::around(bounds.map(|corner| on(&own, corner)));
        let (a, d) = ((x1 - x0) / (u1 - u0), (y1 - y0) / (v1 - v0));
        if a.is_finite() && d.is_finite() {
            return Matrix {
                a,
                b: 0.0,
                c: 0.0,
                d,
                e: x0 - u0 * a,
                f: y0 - v0 * d,
            };
        }
    }
    Matrix::translation(x0, y0)
}

impl Walk<'_> {
    /// Draw annotations over the content of the page, the first one first.
    pub(super) fn annotate(&mut self, drawings: &[Drawing]) {
        let doc = self.doc;
        let mut stale = None;
        for drawing in drawings {
            self.last = None;
            let first = self.runs.len();
            let mut frame = None;
            let look = drawing.look(doc);
            let bare = look.is_none();
            if let Some((id, look)) = look {
                let mut state = State::new(self.page);
                state.matrix = fit(doc, &look, drawing.place);
                frame = Some(self.frames.len());
                self.form(id, &look, state, Drawn::Note(id), None, 0);
                frame = frame.filter(|frame| *frame < self.frames.len());
            }
            // The library reads these kinds only.
            let read = matches!(&drawing.kind[..], "widget" | "freetext" | "stamp");
            let field = doc.resolve_inherited_field_object(&drawing.note, "FT");
            let field = field.as_ref().and_then(Object::as_name);
            let mut made = String::new();
            if bare {
                made.extend(drawing.filled(doc));
            }
            // The mark of a button is a drawing.
            let text = read && (bare || field != Some("Btn"));
            // An appearance is shown as it is, unless a form asks for new ones.
            let mut made_anew =
                || drawing.kind == "widget" && *stale.get_or_insert_with(|| doc.looks_are_stale());
            let apart = text && !bare && drawing.says_more(self, first) && !made_anew();
            let lacks = text && !apart && self.runs.len() == first && drawing.says(doc);
            if lacks {
                made.push_str(&drawing.letters(doc));
            }
            if !made.is_empty() {
                self.make(made, drawing);
            }
            let runs = first..self.runs.len();
            if read && (apart || !runs.is_empty()) {
                self.notes.push(Note {
                    index: drawing.index,
                    frame,
                    runs,
                    whole: lacks || field == Some("Ch"),
                    apart,
                });
            } else {
                // Text that nobody reads needs no answer.
                for run in &mut self.runs[runs] {
                    (run.points, run.cut) = (None, None);
                    (run.layer, run.core) = (false, Area::NONE);
                }
            }
        }
    }

    /// Draw what a viewer makes up for an annotation.
    fn make(&mut self, content: String, drawing: &Drawing) {
        let mut state = State::new(self.page);
        let opacity = drawing.note.get("CA").and_then(number);
        state.fill_alpha = opacity.unwrap_or(1.0);
        self.frames.push(Frame {
            content: Arc::new(content.into_bytes()),
            scope: Rc::new(Scope::new(Object::Null, None)),
            drawn: Drawn::Made,
        });
        self.read(self.frames.len() - 1, state, 0);
    }
}
