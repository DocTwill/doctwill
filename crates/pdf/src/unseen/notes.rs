//! What the annotations of a page draw over its content (ISO 32000-1, 12.5).
use super::scan::Scan;
use super::shape::{corners, on, outline, Area};
use super::{
    entry, matrix, number, parts, stands_out, Dict, Drawn, Frame, Ink, Mark, Paint, Source, State,
    Walk, PIXELS,
};
use crate::content::graphics_state::Matrix;
use crate::document::PdfDocument;
use crate::extractors::forms::MAX_LOOKS;
use crate::object::{Object, ObjectRef};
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

/// The strokes of a frame with round corners.
const FRAME: usize = 9;
/// Those of a line with an arrow from the frame to what the note is about, and of a line under the
/// text. The letters of a word have more.
const ARROW: usize = 6;
/// The width of a line around a field, at most.
const LINE: f32 = 2.5;
/// Comparisons for one note, and bytes of what it draws.
const NOTE: usize = 1 << 23;

impl PdfDocument {
    /// The normal appearance of an annotation, or that of its state (12.5.5).
    pub(crate) fn look_of(&self, note: &Dict) -> Option<(ObjectRef, Object)> {
        // Thousands of notes can share one list of thousands of states.
        let looks = self.held(note.get("AP")?).ok()?;
        let look = looks.as_dict()?.get("N")?;
        let found = self.held(look).ok()?;
        match &*found {
            Object::Dictionary(states) => {
                let id = states.get(note.get("AS")?.as_name()?)?.as_reference()?;
                Some((id, self.load_object(id).ok()?))
            }
            one => Some((look.as_reference()?, one.clone())),
        }
    }

    /// Whether the appearance of an annotation shows something at its place that can be words, though
    /// no letters: a picture, or more strokes than a frame has. Reads no more than about `most` bytes,
    /// and takes away from it what it has read.
    pub(crate) fn draws_words(&self, note: &Dict, place: [f32; 4], most: &mut usize) -> bool {
        let words = |seen: &[(Area, usize)]| {
            let strokes = seen.iter().map(|(_, strokes)| strokes);
            strokes.sum::<usize>() > ARROW
        };
        self.draws(note, place, most, words)
    }

    /// The same for a field, where few strokes can be a value too. Its ground and its frame are none, nor
    /// are the sides of the frame and the lines between its cells, drawn one by one.
    pub(crate) fn draws_value(&self, field: &Dict, place: [f32; 4], most: &mut usize) -> bool {
        let [left, low, right, top] = place;
        let line = |[x0, y0, x1, y1]: [f32; 4]| {
            let (wide, high) = (x1 - x0, y1 - y0);
            high < LINE && 2.0 * wide > right - left || wide < LINE && 1.2 * high > top - low
        };
        self.draws(field, place, most, |seen| {
            seen.iter().any(|(area, _)| !line(area.0))
        })
    }

    /// Whether the strokes of an appearance that can be seen are such ones, or it shows a picture.
    fn draws(
        &self,
        note: &Dict,
        place: [f32; 4],
        most: &mut usize,
        are: impl Fn(&[(Area, usize)]) -> bool,
    ) -> bool {
        let Some((id, look)) = self.look_of(note).filter(|_| *most > 0) else {
            return false;
        };
        let place = Area(place);
        let mut walk = Walk::new(self, place, 1.0);
        walk.strokes = Some(Vec::new());
        walk.patience = NOTE.into();
        let mut state = State::new(place);
        state.matrix = fit(self, &look, place);
        walk.form(id, &look, state, Drawn::Note(id), None, 0);
        let read = walk.frames.iter().map(|frame| frame.content.len());
        *most = most.saturating_sub(read.sum());
        walk.may(0) && (walk.strokes.as_deref().is_some_and(are) || walk.shows_picture())
    }
}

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

/// Whether a paint lies over all of an area.
pub(super) fn lies_over(paint: &Paint, Area([x0, y0, x1, y1]): Area) -> bool {
    let (x, y) = (((x1 - x0) / 4.0).min(0.1), ((y1 - y0) / 4.0).min(0.1));
    let inner = Area([x0 + x, y0 + y, x1 - x, y1 - y]);
    corners(inner).into_iter().all(|point| paint.holds(point))
}

impl Walk<'_> {
    /// The place of a path and the number of its strokes, if they stand out from what lies under them
    /// and are no frame.
    pub(super) fn strokes_seen(
        &self,
        path: &[u8],
        marks: &[Mark],
        state: &State,
    ) -> Option<(Area, usize)> {
        let points = outline(path, &state.matrix).into_iter().flatten();
        let area = Area::around(points).common(&state.clip.area);
        let area = area.common(&self.page);
        let (Area([x0, y0, x1, y1]), Area([left, low, right, top])) = (area, self.page);
        let (wide, high) = (x1 - x0, y1 - y0);
        // Nobody can read what is smaller.
        if !(wide >= 0.0 && high >= 0.0 && wide.max(high) >= 1.0 && self.may(path.len())) {
            return None;
        }
        let mut steps = Scan::new(path);
        let steps = std::iter::from_fn(|| steps.next());
        let strokes = steps.filter(|(op, _)| matches!(*op, b"l" | b"c" | b"v" | b"y" | b"re"));
        let strokes = strokes.count();
        if strokes <= FRAME && 2.0 * wide > right - left && 2.0 * high > top - low {
            return None;
        }
        let ground = self.ground(&Area([x0 - 0.1, y0 - 0.1, x1 + 0.1, y1 + 0.1]));
        let under = ground.colour([(x0 + x1) / 2.0, (y0 + y1) / 2.0]);
        let shows = |mark: &Mark| {
            let mark = state.mix(*mark);
            let stands_out = |under| stands_out(mark, under);
            mark.0 != Ink::Nothing && mark.1 > 0.0 && under.is_none_or(stands_out)
        };
        marks.iter().any(shows).then_some((area, strokes))
    }

    /// Forget the strokes that a paint covers.
    pub(super) fn hide_strokes(&mut self, paint: &Paint) {
        let count = self.strokes.as_ref().map_or(0, Vec::len);
        // The small paints of a drawing cover no word.
        if count == 0 || paint.area.size() * 20.0 < self.page.size() {
            return;
        }
        if self.may(count * (4 + paint.points())) {
            let strokes = self.strokes.iter_mut();
            strokes.for_each(|strokes| strokes.retain(|(area, _)| !lies_over(paint, *area)));
        }
    }

    /// Whether a picture that can show letters is left uncovered.
    fn shows_picture(&self) -> bool {
        let pictures = self.paints.iter().enumerate().rev();
        let pictures =
            pictures.filter_map(|(at, paint)| Some((at, paint, paint.picture.as_ref()?)));
        let mut pictures = pictures.filter(|(.., picture)| picture.source != Source::Mask);
        pictures.by_ref().take(8).any(|(at, paint, picture)| {
            let covered = |over: &Paint| over.opaque().is_some() && lies_over(over, paint.area);
            let large = |[wide, high]: [f32; 2]| wide.min(high) >= PIXELS;
            self.pixels(picture.source).count.is_none_or(large)
                && self.may(self.paints[at..].iter().map(Paint::points).sum())
                && !self.paints[at + 1..].iter().any(covered)
        })
    }

    /// Draw annotations over the content of the page, the first one first.
    pub(super) fn annotate(&mut self, drawings: &[Drawing]) {
        let doc = self.doc;
        let (mut stale, mut looks) = (None, MAX_LOOKS);
        for drawing in drawings {
            self.last = None;
            let first = self.runs.len();
            let mut frame = None;
            let look = doc.look_of(&drawing.note);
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
            let empty = text && self.runs.len() == first;
            // A field shows its appearance, whatever its value is, unless the form
            // asks for new ones. A value can be drawn as lines. The reader of
            // notes looks at theirs.
            let apart = empty
                && !bare
                && drawing.kind == "widget"
                && doc.is_filled(&drawing.note)
                && !*stale.get_or_insert_with(|| doc.looks_are_stale())
                && !doc.draws_value(&drawing.note, drawing.place.0, &mut looks);
            let lacks = empty && !apart && drawing.says(doc);
            if lacks {
                made.push_str(&drawing.letters(doc));
            }
            if !made.is_empty() {
                // The colours of a word that is drawn are not those of the text beside it. Whether
                // there is one at all is asked when the note is read.
                self.make(made, drawing, !bare && drawing.kind != "widget");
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

    /// Draw what a viewer makes up for an annotation, or letters where it draws a word in colours of
    /// its own.
    fn make(&mut self, content: String, drawing: &Drawing, drawn: bool) {
        let mut state = State::new(self.page);
        state.mixed = drawn;
        let opacity = drawing.note.get("CA").and_then(number);
        state.fill_alpha = opacity.unwrap_or(1.0);
        self.frames.push(Frame {
            content: Arc::new(content.into_bytes()),
            scope: Rc::default(),
            drawn: Drawn::Made,
        });
        self.read(self.frames.len() - 1, state, 0);
    }
}
