//! The glyphs and the thin rules of a page, in the order of its content.
use super::face::{family_of, Face, Form};
use crate::content::graphics_state::Matrix;
use crate::document::PdfDocument;
use crate::fonts::FontInfo;
use crate::object::Object;
use crate::unseen::scan::{matrix_of, name, numbers, one, Scan};
use crate::unseen::{Scope, Type};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// The most glyphs of a page that is read for formulas.
const MOST: usize = 60_000;

/// Left, bottom, right and top.
pub(super) type Box4 = [f32; 4];

pub(super) fn join(a: Box4, b: Box4) -> Box4 {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// A glyph that stands upright on the page.
pub(super) struct Glyph {
    pub face: usize,
    pub form: Rc<Form>,
    /// Where the pen is before it, and after it.
    pub x: f32,
    pub end: f32,
    pub y: f32,
    /// The size of its font on the page.
    pub size: f32,
    pub ink: Box4,
}

pub(super) struct Page {
    pub faces: Vec<Face>,
    pub glyphs: Vec<Glyph>,
    /// Thin horizontal lines.
    pub rules: Vec<Box4>,
    /// Whether a font for formulas has slanted letters here. Those of the text
    /// are words then, and variables otherwise.
    pub letters: bool,
}

#[derive(Clone)]
struct State {
    page: Matrix,
    text: Matrix,
    line: Matrix,
    leading: f32,
    mode: i32,
    kind: Type,
    /// The width of a line that is drawn.
    pen: f32,
}

impl State {
    fn next_line(&mut self, x: f32, y: f32) {
        self.line = Matrix::translation(x, y).multiply(&self.line);
        self.text = self.line;
    }
}

struct Walk {
    page: Page,
    known: HashMap<*const FontInfo, usize>,
}

impl PdfDocument {
    pub(super) fn formula_glyphs(&self, page: usize) -> Option<Page> {
        let resources = self.get_page_resources(page).unwrap_or(Object::Null);
        let scope = Rc::new(Scope::of(&resources, self));
        // Without a font for formulas no page is read twice.
        if !scope.any_font(self, |font| family_of(&font.base_font).is_some()) {
            return None;
        }
        let content = self.cached_page_content(page).ok()?;
        let mut walk = Walk {
            page: Page {
                letters: false,
                faces: Vec::new(),
                glyphs: Vec::new(),
                rules: Vec::new(),
            },
            known: HashMap::new(),
        };
        walk.read(self, &content, &scope);
        (walk.page.glyphs.len() < MOST).then_some(walk.page)
    }
}

/// Whether a matrix only moves and stretches, without turning. An upright font
/// may be slanted by it, as the Greek letters of some Times fonts are.
fn upright(m: &Matrix, slant: f32) -> bool {
    m.a > 0.0 && m.d > 0.0 && m.b.abs() < 0.001 * m.a && m.c.abs() < slant * m.d
}

impl Walk {
    fn read(&mut self, doc: &PdfDocument, data: &[u8], scope: &Rc<Scope>) {
        let mut state = State {
            page: Matrix::identity(),
            text: Matrix::identity(),
            line: Matrix::identity(),
            leading: 0.0,
            mode: 0,
            kind: Type::default(),
            pen: 1.0,
        };
        let mut saved: Vec<State> = Vec::new();
        let mut scan = Scan::new(data);
        let mut path: Option<usize> = None;
        while let Some((op, operands)) = scan.next() {
            if self.page.glyphs.len() >= MOST {
                return;
            }
            let args = &data[operands.clone()];
            let shown = &data[scan.shown..operands.end];
            match op {
                b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" => {
                    path.get_or_insert(operands.start);
                }
                b"q" => saved.push(state.clone()),
                b"Q" => state = saved.pop().unwrap_or(state),
                b"cm" => state.page = matrix_of(args).multiply(&state.page),
                b"n" => path = None,
                b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" => {
                    if let Some(start) = path.take() {
                        let line = matches!(op, b"S" | b"s");
                        self.rules(&data[start..operands.start], line, &state);
                    }
                }
                b"w" => state.pen = one(args).unwrap_or(state.pen),
                b"BT" => (state.text, state.line) = (Matrix::identity(), Matrix::identity()),
                b"Tf" => {
                    let name = name(args).unwrap_or_default();
                    state.kind.select(doc, scope, &name);
                    // Without a size, nothing shows.
                    state.kind.size = one(args).unwrap_or(0.0);
                }
                b"Tc" => state.kind.after = one(args).unwrap_or(0.0),
                b"Tw" => state.kind.word = one(args).unwrap_or(0.0),
                b"Tz" => state.kind.stretch = one(args).map_or(state.kind.stretch, |v| v / 100.0),
                b"TL" => state.leading = one(args).unwrap_or(0.0),
                b"Ts" => state.kind.rise = one(args).unwrap_or(0.0),
                b"Tr" => {
                    // Other numbers are no modes and change nothing.
                    let mode = one(args).unwrap_or(0.0) as i32;
                    if (0..=7).contains(&mode) {
                        state.mode = mode;
                    }
                }
                b"Td" | b"TD" => {
                    if let Some([x, y]) = numbers(args) {
                        if op == b"TD" {
                            state.leading = -y;
                        }
                        state.next_line(x, y);
                    }
                }
                b"Tm" => {
                    state.line = matrix_of(args);
                    state.text = state.line;
                }
                b"T*" => state.next_line(0.0, -state.leading),
                b"Tj" | b"TJ" => self.show(&mut state, shown),
                b"'" => {
                    state.next_line(0.0, -state.leading);
                    self.show(&mut state, shown);
                }
                b"\"" => {
                    if let Some([word, after]) = numbers(&data[operands.start..scan.shown]) {
                        (state.kind.word, state.kind.after) = (word, after);
                    }
                    state.next_line(0.0, -state.leading);
                    self.show(&mut state, shown);
                }
                _ => {}
            }
        }
    }

    /// The thin rules among the parts of a path.
    fn rules(&mut self, path: &[u8], line: bool, state: &State) {
        let mut scan = Scan::new(path);
        let (mut found, mut count) = (Vec::new(), 0);
        let mut from: Option<[f32; 2]> = None;
        while let Some((op, operands)) = scan.next() {
            let args = &path[operands];
            match op {
                b"re" => {
                    count += 1;
                    if let Some([x, y, w, h]) = numbers(args).filter(|_| !line) {
                        found.push([x.min(x + w), y.min(y + h), x.max(x + w), y.max(y + h)]);
                    }
                }
                b"m" => from = numbers(args),
                b"l" => {
                    count += 1;
                    let to: Option<[f32; 2]> = numbers(args);
                    if let (Some(a), Some(b), true) = (from, to, line) {
                        if a[1] == b[1] {
                            let half = state.pen / 2.0;
                            found.push([a[0].min(b[0]), a[1] - half, a[0].max(b[0]), a[1] + half]);
                        }
                    }
                    from = to;
                }
                b"h" => {}
                _ => count += 2,
            }
            if count > 400 {
                return;
            }
        }
        if !upright(&state.page, 0.001) {
            return;
        }
        for [x0, y0, x1, y1] in found {
            let low = state.page.transform_point(x0, y0);
            let high = state.page.transform_point(x1, y1);
            let area = [low.x, low.y, high.x, high.y];
            let (wide, high) = (area[2] - area[0], area[3] - area[1]);
            if wide > 1.5 && high < 2.5 && wide > 2.0 * high {
                self.page.rules.push(area);
            }
        }
    }

    fn show(&mut self, state: &mut State, operands: &[u8]) {
        let kind = &state.kind;
        let matrix = state.text.multiply(&state.page);
        let face = kind.font.as_ref().map(|font| {
            let faces = &mut self.page.faces;
            *self
                .known
                .entry(Arc::as_ptr(font.shared()))
                .or_insert_with(|| {
                    faces.push(Face::new(Arc::clone(font.shared())));
                    faces.len() - 1
                })
        });
        // Text that is not painted is no part of what a reader sees.
        let seen =
            upright(&matrix, 0.5) && kind.size > 0.0 && kind.stretch > 0.0 && !kind.vertical();
        let face = face.filter(|_| seen && !matches!(state.mode, 3 | 7));
        let page = &mut self.page;
        let end = kind.write(operands, |glyph| {
            let Some(face) = face else { return };
            let form = page.faces[face].form(glyph.value, glyph.code.len());
            let Some(ink) = form.ink else { return };
            let place = matrix.transform_point(glyph.pen, kind.rise);
            let (wide, high) = (kind.size * kind.stretch * matrix.a, kind.size * matrix.d);
            let lean = matrix.c.max(0.0) / matrix.d * high;
            page.glyphs.push(Glyph {
                face,
                form,
                x: place.x,
                end: place.x + glyph.width * matrix.a,
                y: place.y,
                size: high,
                ink: [
                    place.x + ink[0] * wide + lean * ink[1],
                    place.y + ink[1] * high,
                    place.x + ink[2] * wide + lean * ink[3],
                    place.y + ink[3] * high,
                ],
            });
        });
        state.text = Matrix::translation(end, 0.0).multiply(&state.text);
    }
}
