//! How thick a font draws its letters.
//!
//! The fonts of a print job often have no real name and no weight: Distiller
//! and Ghostscript call them TT16o00 or TTFF5921B8t00. Their outlines still
//! show which of them are bold.
use super::cff_encoding::{cff_table, glyphs_without_subroutines};
use std::ops::Range;
use ttf_parser::{cff, glyf, loca, Face, GlyphId, OutlineBuilder, Tag};

/// How many glyphs are measured at most, and how many must have strokes. One
/// alone can be a bullet or a sign.
const MOST: usize = 24;
const LEAST: usize = 4;

/// How large they are at most, all together: the points of TrueType glyphs, and
/// the bytes of CFF ones. A letter has about 30 points, or 100 bytes.
const LARGEST: usize = 1 << 14;

/// The heights at which a glyph is cut, in parts of the em. A small letter is
/// about 0.5 high.
const HEIGHTS: [f32; 4] = [0.12, 0.2, 0.28, 0.36];

/// A piece of a cut with one of these widths is a stroke, and neither a slip of
/// the outline nor a filled area.
const STROKE: Range<f32> = 0.008..0.4;

/// Where an outline crosses each of the heights, and in which direction.
struct Cuts {
    heights: [f32; 4],
    at: [Vec<(f32, i32)>; 4],
    first: (f32, f32),
    pen: (f32, f32),
}

impl Cuts {
    fn new(em: f32) -> Self {
        Self {
            heights: HEIGHTS.map(|height| height * em),
            at: Default::default(),
            first: (0., 0.),
            pen: (0., 0.),
        }
    }

    /// Put the widths of the filled pieces into `widths`.
    fn pieces(&mut self, widths: &mut Vec<f32>) {
        for at in &mut self.at {
            at.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let (mut inside, mut from) = (0, 0.);
            for (x, direction) in at.drain(..) {
                if inside == 0 {
                    from = x;
                }
                inside += direction;
                if inside == 0 {
                    widths.push(x - from);
                }
            }
        }
    }

    /// Follow a curve in a few straight steps.
    fn curve(&mut self, steps: u8, point: impl Fn(f32) -> (f32, f32)) {
        for step in 1..=steps {
            let (x, y) = point(f32::from(step) / f32::from(steps));
            self.line_to(x, y);
        }
    }
}

impl OutlineBuilder for Cuts {
    fn move_to(&mut self, x: f32, y: f32) {
        self.first = (x, y);
        self.pen = self.first;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x0, y0) = self.pen;
        for (height, at) in self.heights.iter().zip(&mut self.at) {
            if (y0 <= *height) != (y <= *height) {
                let cross = x0 + (height - y0) * (x - x0) / (y - y0);
                at.push((cross, if y > y0 { 1 } else { -1 }));
            }
        }
        self.pen = (x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x0, y0) = self.pen;
        self.curve(4, |t| {
            let s = 1. - t;
            let on = |a, b, c| s * s * a + 2. * s * t * b + t * t * c;
            (on(x0, x1, x), on(y0, y1, y))
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x0, y0) = self.pen;
        self.curve(6, |t| {
            let s = 1. - t;
            let on = |a, b, c, d| {
                s * s * s * a + 3. * s * s * t * b + 3. * s * t * t * c + t * t * t * d
            };
            (on(x0, x1, x2, x), on(y0, y1, y2, y))
        });
    }

    fn close(&mut self) {
        let (x, y) = self.first;
        self.line_to(x, y);
    }
}

/// The glyphs that are measured. A glyph has no size if it is made of others.
fn chosen<T>(glyphs: impl Iterator<Item = T>, size: impl Fn(&T) -> Option<usize>) -> Vec<T> {
    let mut left = LARGEST;
    let fits = |glyph: &T| {
        let rest = size(glyph).and_then(|size| left.checked_sub(size));
        left = rest.unwrap_or(left);
        rest.is_some()
    };
    glyphs.filter(fits).take(MOST).collect()
}

/// The middle one of the widths of all strokes, in parts of the em.
fn middle(
    em: f32,
    glyphs: impl Iterator<Item = GlyphId>,
    outline: impl Fn(GlyphId, &mut Cuts),
) -> Option<f32> {
    let mut cuts = Cuts::new(em);
    let (mut strokes, mut widths, mut with) = (Vec::new(), Vec::new(), 0);
    for glyph in glyphs {
        outline(glyph, &mut cuts);
        cuts.pieces(&mut widths);
        let before = strokes.len();
        let parts = widths.drain(..).map(|width| width / em);
        strokes.extend(parts.filter(|width| STROKE.contains(width)));
        with += usize::from(strokes.len() > before);
    }
    if with < LEAST {
        return None;
    }
    let half = strokes.len() / 2;
    Some(*strokes.select_nth_unstable_by(half, f32::total_cmp).1)
}

/// Whether a CFF glyph is made of two others, as an accented letter can be: at
/// its end (14) it has four numbers more, which name them.
fn composed(glyph: &[u8]) -> bool {
    let (mut at, mut numbers, mut stems) = (0, 0, 0);
    while let Some(&byte) = glyph.get(at) {
        at += match byte {
            12 | 247..=254 => 2,
            28 => 3,
            255 => 5,
            _ => 1,
        };
        if matches!(byte, 28 | 32..) {
            numbers += 1;
            continue;
        }
        match byte {
            14 => return numbers > 3,
            // Stems have two numbers each, also right before a mask (19, 20),
            // which has a bit for each stem.
            1 | 3 | 18 | 19 | 20 | 23 => {
                stems += numbers / 2;
                if byte == 19 || byte == 20 {
                    at += usize::div_ceil(stems, 8);
                }
            }
            _ => {}
        }
        numbers = 0;
    }
    false
}

/// A CFF program that has these glyphs and nothing else.
fn program_of(glyphs: &[&[u8]]) -> Vec<u8> {
    let index = |items: &[&[u8]], out: &mut Vec<u8>| {
        out.extend((items.len() as u16).to_be_bytes());
        out.push(4);
        let mut end = 1;
        out.extend(u32::to_be_bytes(end));
        for item in items {
            end += item.len() as u32;
            out.extend(end.to_be_bytes());
        }
        items.iter().for_each(|item| out.extend(*item));
    };
    let mut out = vec![1, 0, 4, 4];
    index(&[b"A"], &mut out);
    // The glyphs (17) follow behind this DICT and two empty lists.
    let start = out.len() as i32 + 17 + 4;
    let [a, b, c, d] = start.to_be_bytes();
    index(&[&[29, a, b, c, d, 17]], &mut out);
    out.extend([0; 4]);
    index(glyphs, &mut out);
    out
}

/// The thickness of the strokes of a TrueType or CFF program.
///
/// A glyph can be made of others, and those of others again. A few bytes would
/// then keep us busy without end, so only glyphs with an outline of their own
/// are measured: they are simple ones in TrueType, and CFF programs without
/// subroutines, as nearly all of those without a name are. The library sees no
/// other glyph, however it reads a damaged program.
pub(super) fn thickness(program: &[u8]) -> Option<f32> {
    if let Some(data) = cff_table(program) {
        let glyphs = glyphs_without_subroutines(data)?.into_iter().skip(1);
        let glyphs = chosen(glyphs, |glyph| (!composed(glyph)).then_some(glyph.len()));
        let em = cff::Table::parse(data)?.matrix().sx.recip();
        let program = program_of(&glyphs);
        let table = cff::Table::parse(&program)?;
        let glyphs = (0..table.number_of_glyphs()).map(GlyphId);
        return middle(em, glyphs, |glyph, cuts| {
            let _ = table.outline(glyph, cuts); // What it drew until then counts.
        });
    }
    let face = Face::parse(program, 0).ok()?;
    let tables = face.tables();
    let table = |name| face.raw_face().table(Tag::from_bytes(name));
    let data = table(b"glyf")?;
    let format = tables.head.index_to_location_format;
    let loca = loca::Table::parse(tables.maxp.number_of_glyphs, format, table(b"loca")?)?;
    let glyf = glyf::Table::parse(loca, data)?;
    // The number of contours comes first. It is negative for a glyph that is
    // made of others. The last point of each contour follows the box.
    let points = |glyph: &GlyphId| {
        let glyph = data.get(loca.glyph_range(*glyph)?)?;
        let number = |at| Some(u16::from_be_bytes(*glyph.get(at..)?.first_chunk()?));
        let contours = number(0).filter(|n| (1..0x8000).contains(n))?;
        number(8 + 2 * usize::from(contours)).map(usize::from)
    };
    let glyphs = chosen((1..face.number_of_glyphs()).map(GlyphId), points);
    let em = face.units_per_em().into();
    middle(em, glyphs.into_iter(), |glyph, cuts| {
        glyf.outline(glyph, cuts);
    })
}
