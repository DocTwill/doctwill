// Added by DocTwill to pdf_oxide 0.3.78.
//! Where the ink of a glyph ends above and below, which mark stands over it, and
//! how many holes it has.
//!
//! A glyph can call others, and those others again. Two bytes can stand for 256
//! points, and a thousand fonts can share one program. A few bytes would then keep
//! us busy without end, so the work has a limit for one font and for all of them.
use super::cff_encoding::{CffOutlines, Index};
use super::font_dict::FontInfo;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use ttf_parser::{glyf, hmtx, loca, Face, GlyphId, OutlineBuilder, RawFace, Tag};

/// Steps of drawing for all glyphs of a font. A letter has about 40 of them.
const STEPS: u32 = 1 << 18;

/// The steps that a glyph takes before it is drawn.
pub(super) const LOOK: usize = 32;

/// The steps for all fonts of a document. A whole font of Windows takes 100,000, a
/// second or two are enough for the first number. A long file has more fonts, whose
/// programs lie in it, and a program takes about one step for each of its bytes.
#[derive(Clone, Debug)]
pub(crate) struct Allowance(Arc<AtomicU64>);

impl Allowance {
    pub fn new(file_size: usize) -> Self {
        Self(Arc::new(AtomicU64::new((1 << 26) + 4 * file_size as u64)))
    }

    /// Take some steps. `None` if there are not so many left. Then none are.
    pub(super) fn take(&self, steps: usize) -> Option<()> {
        let less = |left: u64| Some(left.saturating_sub(steps as u64));
        let left = self.0.fetch_update(Relaxed, Relaxed, less).ok()?;
        (left > steps as u64).then_some(())
    }
}

/// The deepest nesting of subroutines (Technical Note 5177, appendix B).
const DEEPEST: u8 = 10;

/// The most numbers that a step of drawing has (the same appendix).
const NUMBERS: usize = 48;

/// Closed lines of a glyph that are told apart. A letter with its accent has at
/// most five.
const LINES: usize = 12;

/// The most points of a glyph whose path is asked for. A Chinese letter with
/// many strokes has some hundreds.
const POINTS: usize = 4096;

/// The points of the closed lines of a glyph, line by line.
pub(crate) type Outline = Vec<Vec<[f32; 2]>>;

/// The ink of a glyph, in the units of its font.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ink {
    pub low: f32,
    pub high: f32,
    /// How wide it is, in heights of its own.
    pub slim: f32,
    pub mark: Option<Mark>,
    pub lines: Option<Lines>,
}

/// The closed lines of a glyph, and its two ends. All lengths are in widths of
/// the glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Lines {
    /// The lines around ink, and those around a hole in it.
    pub pieces: usize,
    pub holes: usize,
    /// The widths of the upper and of the lower end.
    pub top: f32,
    pub foot: f32,
    /// How far the middle of both ends lies to the right of the middle of all.
    pub side: f32,
}

/// The topmost part of a glyph, if a gap parts it from the rest: the accent of a
/// letter or the dot of an i. All lengths are in heights of the mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mark {
    /// Whether there is nothing below it.
    pub is_alone: bool,
    /// The pieces that stand side by side.
    pub pieces: u8,
    pub width: f32,
    /// The widths of its upper and of its lower end.
    pub top: f32,
    pub foot: f32,
    /// How far the middle of the upper end lies to the right of the lower one.
    pub lean: f32,
}

/// One of the two ends of a line: its height, and from where to where it goes.
#[derive(Clone, Copy)]
struct End {
    y: f32,
    left: f32,
    right: f32,
}

impl End {
    /// See a point. `up` is 1 for the upper end and -1 for the lower one.
    fn see(&mut self, x: f32, y: f32, up: f32, grain: f32) {
        let ahead = up * (y - self.y);
        if ahead > grain {
            *self = Self {
                y,
                left: x,
                right: x,
            };
        } else if ahead >= -grain {
            self.left = self.left.min(x);
            self.right = self.right.max(x);
            if ahead > 0. {
                self.y = y;
            }
        }
    }

    fn join(&mut self, other: Self, up: f32, grain: f32) {
        self.see(other.left, other.y, up, grain);
        self.see(other.right, other.y, up, grain);
    }

    fn middle(&self) -> f32 {
        (self.left + self.right) / 2.
    }
}

/// A closed line.
#[derive(Clone, Copy)]
struct Line {
    left: f32,
    right: f32,
    low: End,
    high: End,
    first: (f32, f32),
    last: (f32, f32),
    /// Twice the area inside, below 0 if the line runs to the right.
    area: f32,
}

impl Line {
    fn new(x: f32, y: f32) -> Self {
        let end = End {
            y,
            left: x,
            right: x,
        };
        Self {
            left: x,
            right: x,
            low: end,
            high: end,
            first: (x, y),
            last: (x, y),
            area: 0.,
        }
    }

    fn see(&mut self, x: f32, y: f32, grain: f32) {
        let from = |(a, b): (f32, f32)| (a - self.first.0, b - self.first.1);
        let (before, now) = (from(self.last), from((x, y)));
        self.area += before.0 * now.1 - now.0 * before.1;
        self.last = (x, y);
        self.left = self.left.min(x);
        self.right = self.right.max(x);
        self.low.see(x, y, -1., grain);
        self.high.see(x, y, 1., grain);
    }

    fn join(&mut self, other: &Self, grain: f32) {
        self.left = self.left.min(other.left);
        self.right = self.right.max(other.right);
        self.low.join(other.low, -1., grain);
        self.high.join(other.high, 1., grain);
    }
}

/// The lines of a glyph, with the pen.
struct Drawing {
    /// Differences in height that do not count.
    grain: f32,
    /// Where the drawing is put.
    from: (f32, f32),
    pen: (f32, f32),
    lines: Vec<Line>,
    /// Whether the next step begins a line.
    is_up: bool,
    /// Whether there are more lines than are told apart.
    is_full: bool,
    /// All points of the lines, if somebody asks for them.
    path: Option<Path>,
}

/// The points of closed lines in em, and whether a line begins there.
pub(super) type Path = Vec<(f32, f32, bool)>;

impl Drawing {
    fn new(em: f32) -> Self {
        Self {
            grain: em / 100.,
            from: (0., 0.),
            pen: (0., 0.),
            lines: Vec::new(),
            is_up: true,
            is_full: false,
            path: None,
        }
    }

    /// One that keeps its points.
    fn with_path(em: f32) -> Self {
        Self {
            path: Some(Vec::new()),
            ..Self::new(em)
        }
    }

    fn lift(&mut self, x: f32, y: f32) {
        self.pen = (x, y);
        self.is_up = true;
    }

    fn see(&mut self, (x, y): (f32, f32)) {
        let (x, y) = (x + self.from.0, y + self.from.1);
        let begins = std::mem::take(&mut self.is_up);
        if let Some(path) = &mut self.path {
            path.push((x, y, begins));
        }
        if begins && self.lines.len() < LINES {
            self.lines.push(Line::new(x, y));
        } else if let Some(line) = self.lines.last_mut() {
            line.see(x, y, self.grain);
        }
    }

    fn line(&mut self, x: f32, y: f32) {
        self.is_full |= self.is_up && self.lines.len() == LINES;
        self.see(self.pen);
        self.see((x, y));
        self.pen = (x, y);
    }

    /// Follow a curve in a few steps. Its control points lie outside of it.
    fn curve(&mut self, at: impl Fn(f32) -> (f32, f32)) {
        self.is_full |= self.is_up && self.lines.len() == LINES;
        for step in 0..=4u8 {
            self.see(at(f32::from(step) / 4.));
        }
        self.pen = at(1.);
    }

    fn cubic(&mut self, a: (f32, f32), b: (f32, f32), end: (f32, f32)) {
        let pen = self.pen;
        self.curve(|t| {
            let s = 1. - t;
            let of = |p0: f32, p1: f32, p2: f32, p3: f32| {
                s * s * s * p0 + 3. * s * s * t * p1 + 3. * s * t * t * p2 + t * t * t * p3
            };
            (of(pen.0, a.0, b.0, end.0), of(pen.1, a.1, b.1, end.1))
        });
    }

    fn ink(&self) -> Option<Ink> {
        let (first, others) = self.lines.split_first()?;
        let mut all = *first;
        others.iter().for_each(|line| all.join(line, self.grain));
        let (low, high) = (all.low.y, all.high.y);
        let width = all.right - all.left;
        (low < high).then(|| Ink {
            low,
            high,
            slim: width / (high - low),
            mark: self.mark(),
            lines: (!self.is_full && width > 0.).then(|| {
                let holes = self.holes();
                let middle = (all.high.middle() + all.low.middle()) / 2.;
                Lines {
                    pieces: self.lines.len() - holes,
                    holes,
                    top: (all.high.right - all.high.left) / width,
                    foot: (all.low.right - all.low.left) / width,
                    side: (middle - (all.left + all.right) / 2.) / width,
                }
            }),
        })
    }

    /// The lines that run against the largest one. A hole is drawn like that in
    /// all formats of fonts.
    fn holes(&self) -> usize {
        let areas = self.lines.iter().map(|line| line.area);
        let largest = areas.clone().max_by(|a, b| a.abs().total_cmp(&b.abs()));
        areas
            .filter(|area| area * largest.unwrap_or(0.) < 0.)
            .count()
    }

    /// What stands above the highest gap, or all if there is none.
    fn mark(&self) -> Option<Mark> {
        if self.is_full {
            return None;
        }
        let mut lines = self.lines.clone();
        lines.sort_by(|a, b| b.low.y.total_cmp(&a.low.y));
        let is_gap = |at: &usize| {
            let (above, below) = lines.split_at(*at);
            let floor = above.iter().map(|line| line.low.y).min_by(f32::total_cmp);
            let roof = below.iter().map(|line| line.high.y).max_by(f32::total_cmp);
            floor
                .zip(roof)
                .is_some_and(|(floor, roof)| roof < floor + self.grain)
        };
        let gap = (1..lines.len()).find(is_gap);
        let mut above = lines[..gap.unwrap_or(lines.len())].to_vec();
        above.sort_by(|a, b| a.left.total_cmp(&b.left));
        let (first, others) = above.split_first()?;
        let mut all = *first;
        let mut pieces = 1;
        for line in others {
            pieces += u8::from(line.left > all.right - self.grain);
            all.join(line, self.grain);
        }
        let height = all.high.y - all.low.y;
        (height > 0.).then(|| Mark {
            is_alone: gap.is_none(),
            pieces,
            width: (all.right - all.left) / height,
            top: (all.high.right - all.high.left) / height,
            foot: (all.low.right - all.low.left) / height,
            lean: (all.high.middle() - all.low.middle()) / height,
        })
    }
}

impl OutlineBuilder for Drawing {
    fn move_to(&mut self, x: f32, y: f32) {
        self.lift(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let pen = self.pen;
        self.curve(|t| {
            let s = 1. - t;
            let of = |p0: f32, p1: f32, p2: f32| s * s * p0 + 2. * s * t * p1 + t * t * p2;
            (of(pen.0, x1, x), of(pen.1, y1, y))
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.cubic((x1, y1), (x2, y2), (x, y));
    }

    fn close(&mut self) {}
}

/// The outlines of an embedded font program.
pub(super) struct Outlines<'a> {
    program: Program<'a>,
    /// The steps that are left for this font, and for all of them.
    steps: u32,
    allowance: &'a Allowance,
}

enum Program<'a> {
    TrueType(TrueType<'a>),
    Cff(CffOutlines<'a>),
}

struct TrueType<'a> {
    glyphs: glyf::Table<'a>,
    places: loca::Table<'a>,
    data: &'a [u8],
    widths: Option<hmtx::Table<'a>>,
    em: f32,
}

impl<'a> Outlines<'a> {
    pub fn of(font: &'a FontInfo) -> Option<Self> {
        Some(Self {
            program: Program::of(font)?,
            steps: STEPS,
            allowance: &font.glyph_steps,
        })
    }

    /// How many glyphs the program has.
    pub fn count(&self) -> u16 {
        match &self.program {
            Program::TrueType(font) => font.places.len().saturating_sub(1),
            Program::Cff(outlines) => outlines.glyphs.len().try_into().unwrap_or(u16::MAX),
        }
    }

    /// The width that the program gives a glyph, in thousandths of the em. A CFF
    /// program hides it in the drawing.
    pub fn width(&self, glyph: u16) -> Option<f32> {
        let Program::TrueType(font) = &self.program else {
            return None;
        };
        let width = font.widths.as_ref()?.advance(GlyphId(glyph))?;
        Some(f32::from(width) * 1000. / font.em)
    }

    /// The ink of a glyph. `None` if it has none or cannot be read.
    pub fn ink(&mut self, glyph: u16) -> Option<Ink> {
        self.allowance.take(1)?;
        let before = self.steps;
        let ink = match &self.program {
            Program::TrueType(font) => {
                font.bytes(GlyphId(glyph))?;
                font.ink(GlyphId(glyph), &mut self.steps)
            }
            Program::Cff(outlines) => {
                let drawn = draw_cff(outlines, glyph, Drawing::new(1000.), &mut self.steps);
                drawn.and_then(|drawing| drawing.ink())
            }
        };
        self.allowance.take((before - self.steps) as usize + LOOK)?;
        ink
    }

    /// The closed lines of a glyph. `None` if it has none or cannot be read.
    pub fn path(&mut self, glyph: u16) -> Option<Path> {
        self.allowance.take(1)?;
        let before = self.steps;
        let (em, drawn) = match &self.program {
            Program::TrueType(font) => {
                let mut drawing = Drawing::with_path(font.em);
                let is_whole = *font.bytes(GlyphId(glyph))?.first()? < 0x80;
                let drawn = if is_whole {
                    font.draw(GlyphId(glyph), &mut drawing, &mut self.steps)
                } else {
                    font.draw_parts(GlyphId(glyph), &mut drawing, &mut self.steps, 2)
                };
                (font.em, drawn.map(|()| drawing))
            }
            Program::Cff(outlines) => {
                let drawing = Drawing::with_path(1000.);
                let drawn = draw_cff(outlines, glyph, drawing, &mut self.steps);
                (1000., drawn)
            }
        };
        self.allowance.take((before - self.steps) as usize + LOOK)?;
        let path = drawn?.path.filter(|path| !path.is_empty())?;
        let in_em = |(x, y, begins)| (x / em, y / em, begins);
        Some(path.into_iter().map(in_em).collect())
    }
}

/// Follow the program of a CFF glyph.
fn draw_cff(
    outlines: &CffOutlines,
    glyph: u16,
    drawing: Drawing,
    steps: &mut u32,
) -> Option<Drawing> {
    let mut charstring = Charstring {
        outlines,
        local: outlines.local(glyph),
        steps,
        numbers: Vec::new(),
        stems: 0,
        drawing,
    };
    charstring.run(outlines.glyphs.get(usize::from(glyph))?, 0)?;
    Some(charstring.drawing)
}

impl<'a> Program<'a> {
    fn of(font: &'a FontInfo) -> Option<Self> {
        let program = font.embedded_font_data.as_deref()?;
        if let Some(outlines) = CffOutlines::new(program, &font.known_ink.sound) {
            return Some(Self::Cff(outlines));
        }
        let face = Face::parse(program, 0).ok()?;
        let raw = RawFace::parse(program, 0).ok()?;
        let table = |name| raw.table(Tag::from_bytes(name));
        let tables = face.tables();
        let (format, count) = (
            tables.head.index_to_location_format,
            tables.maxp.number_of_glyphs,
        );
        Some(Self::TrueType(TrueType {
            glyphs: tables.glyf?,
            places: loca::Table::parse(count, format, table(b"loca")?)?,
            data: table(b"glyf")?,
            widths: tables.hmtx,
            em: tables.head.units_per_em.into(),
        }))
    }

    /// Draw one glyph. The caller counts how often it asks.
    fn draw(&self, glyph: u16, new: impl Fn(f32) -> Drawing) -> Option<Drawing> {
        let mut steps = STEPS;
        let font = match self {
            Self::TrueType(font) => font,
            Self::Cff(outlines) => return draw_cff(outlines, glyph, new(1000.), &mut steps),
        };
        let (glyph, mut drawing) = (GlyphId(glyph), new(font.em));
        match *font.bytes(glyph)?.first()? {
            0..0x80 => font.draw(glyph, &mut drawing, &mut steps)?,
            _ => font.draw_parts(glyph, &mut drawing, &mut steps, 2)?,
        }
        Some(drawing)
    }
}

/// The closed lines that a glyph of an embedded program draws, in the units of its font.
/// `None` if they cannot be read, or are more than those of a letter.
pub(super) fn outline(font: &FontInfo, glyph: u16) -> Option<Outline> {
    let path = Program::of(font)?.draw(glyph, Drawing::with_path)?.path;
    let path = path.filter(|path| path.len() < POINTS)?;
    let lines = path.chunk_by(|_, &(_, _, begins)| !begins);
    let points = |line: &[(f32, f32, bool)]| line.iter().map(|&(x, y, _)| [x, y]).collect();
    Some(lines.map(points).collect())
}

/// The width and the height of what a glyph of an embedded program draws, in the units of
/// its font. `None` if it cannot be read.
pub(super) fn size(font: &FontInfo, glyph: u16) -> Option<[f32; 2]> {
    let program = Program::of(font)?;
    if let Program::TrueType(font) = &program {
        let glyph = GlyphId(glyph);
        if *font.bytes(glyph)?.first()? >= 0x80 {
            let around = font.glyphs.bbox(glyph)?;
            let side = |low: i16, high: i16| f32::from(high) - f32::from(low);
            let wide = side(around.x_min, around.x_max);
            return Some([wide, side(around.y_min, around.y_max)]);
        }
    }
    let mut lines = program.draw(glyph, Drawing::new)?.lines.into_iter();
    let Some(mut all) = lines.next() else {
        return Some([0., 0.]);
    };
    lines.for_each(|line| all.join(&line, 0.));
    Some([all.right - all.left, all.high.y - all.low.y])
}

/// How many points a glyph has that is not made of others (OpenType 1.9, "Simple
/// glyph description"): the last points of its lines are listed after the header.
fn points(glyph: &[u8]) -> Option<usize> {
    let number = |at: usize| {
        let (pair, _) = glyph.get(at..)?.split_first_chunk()?;
        Some(usize::from(u16::from_be_bytes(*pair)))
    };
    let lines = number(0)?;
    Some(1 + number(10 + 2 * lines.checked_sub(1)?)?)
}

impl TrueType<'_> {
    fn bytes(&self, glyph: GlyphId) -> Option<&[u8]> {
        self.data.get(self.places.glyph_range(glyph)?)
    }

    fn ink(&self, glyph: GlyphId, steps: &mut u32) -> Option<Ink> {
        let mut drawing = Drawing::new(self.em);
        // The number of lines comes first. It is negative for a glyph that is
        // made of others.
        if *self.bytes(glyph)?.first()? < 0x80 {
            self.draw(glyph, &mut drawing, steps)?;
            return drawing.ink();
        }
        // The header tells the edges without a walk through the others.
        let around = self.glyphs.bbox(glyph)?;
        let (low, high) = (around.y_min.into(), around.y_max.into());
        let width = f32::from(around.x_max) - f32::from(around.x_min);
        let drawn = self.draw_parts(glyph, &mut drawing, steps, 2);
        let drawn = drawn.and_then(|()| drawing.ink());
        (low < high).then(|| Ink {
            low,
            high,
            slim: width / (high - low),
            mark: drawn.and_then(|ink| ink.mark),
            lines: drawn.and_then(|ink| ink.lines),
        })
    }

    /// Draw a glyph that is not made of others.
    fn draw(&self, glyph: GlyphId, drawing: &mut Drawing, steps: &mut u32) -> Option<()> {
        let bytes = self.bytes(glyph)?;
        // A point can take less than a byte, for one flag can stand for many.
        let size = points(bytes)?.max(bytes.len());
        *steps = steps.checked_sub(size.try_into().ok()?)?;
        self.glyphs.outline(glyph, drawing).map(|_| ())
    }

    /// Draw a glyph that is made of others, such as a letter and its accent
    /// (OpenType 1.9, "Composite glyph description").
    fn draw_parts(
        &self,
        glyph: GlyphId,
        drawing: &mut Drawing,
        steps: &mut u32,
        depth: u8,
    ) -> Option<()> {
        const WORDS: u16 = 1;
        const PLACES: u16 = 2;
        const MORE: u16 = 0x20;
        const SCALES: u16 = 0x8 | 0x40 | 0x80;
        const MOST: usize = 4;
        let mut parts = [(GlyphId(0), 0., 0.); MOST];
        let mut count = 0;
        let mut rest = self.bytes(glyph)?.get(10..)?;
        loop {
            let (&[a, b, c, d], after) = rest.split_first_chunk()?;
            let flags = u16::from_be_bytes([a, b]);
            let (x, y, after) = if flags & WORDS != 0 {
                let (&[a, b, c, d], after) = after.split_first_chunk()?;
                let of = |a, b| f32::from(i16::from_be_bytes([a, b]));
                (of(a, b), of(c, d), after)
            } else {
                let (&[a, b], after) = after.split_first_chunk()?;
                (f32::from(a as i8), f32::from(b as i8), after)
            };
            // A part that is turned or stretched is rare.
            if flags & PLACES == 0 || flags & SCALES != 0 {
                return None;
            }
            *parts.get_mut(count)? = (GlyphId(u16::from_be_bytes([c, d])), x, y);
            count += 1;
            rest = after;
            if flags & MORE == 0 {
                break;
            }
        }
        let from = drawing.from;
        for &(glyph, x, y) in &parts[..count] {
            drawing.from = (from.0 + x, from.1 + y);
            if *self.bytes(glyph)?.first()? < 0x80 {
                self.draw(glyph, drawing, steps)?;
            } else {
                // Two dots are made of one.
                let depth = depth.checked_sub(1)?;
                *steps = steps.checked_sub(1)?;
                self.draw_parts(glyph, drawing, steps, depth)?;
            }
        }
        Some(())
    }
}

/// A glyph of a CFF program (Technical Note 5177).
struct Charstring<'a, 'b> {
    outlines: &'b CffOutlines<'a>,
    local: Option<Index<'a>>,
    steps: &'b mut u32,
    numbers: Vec<f32>,
    stems: usize,
    drawing: Drawing,
}

impl Charstring<'_, '_> {
    /// Whether the glyph ended. `None` if it cannot be read, or not in the
    /// steps that are left.
    fn run(&mut self, code: &[u8], depth: u8) -> Option<bool> {
        let mut at = 0;
        while let Some(&byte) = code.get(at) {
            *self.steps = self.steps.checked_sub(1)?;
            at += 1;
            let next = |place: usize| code.get(at + place).copied().map(f32::from);
            let (number, used) = match byte {
                28 => {
                    let bytes = code.get(at..at + 2)?.try_into().ok()?;
                    (f32::from(i16::from_be_bytes(bytes)), 2)
                }
                32..=246 => (f32::from(byte) - 139., 0),
                247..=250 => ((f32::from(byte) - 247.) * 256. + next(0)? + 108., 1),
                251..=254 => ((251. - f32::from(byte)) * 256. - next(0)? - 108., 1),
                255 => {
                    let bytes = code.get(at..at + 4)?.try_into().ok()?;
                    (i32::from_be_bytes(bytes) as f32 / 65536., 4)
                }
                _ => {
                    match byte {
                        // Stems, and the bits that switch them on and off.
                        1 | 3 | 18 | 23 => self.count_stems(),
                        19 | 20 => {
                            self.count_stems();
                            at += self.stems.div_ceil(8);
                        }
                        10 | 29 => {
                            let list = match byte {
                                10 => self.local,
                                _ => Some(self.outlines.global),
                            };
                            let bias = match list.map_or(0, |list| list.len()) {
                                0..1240 => 107,
                                1240..33900 => 1131,
                                _ => 32768,
                            };
                            let index = self.numbers.pop()? as i32 + bias;
                            let inner = list?.get(usize::try_from(index).ok()?)?;
                            if depth == DEEPEST {
                                return None;
                            }
                            if self.run(inner, depth + 1)? {
                                return Some(true);
                            }
                        }
                        11 => return Some(false),
                        14 => return Some(true),
                        12 => {
                            self.flex(*code.get(at)?)?;
                            at += 1;
                        }
                        _ => self.draw(byte)?,
                    }
                    continue;
                }
            };
            if self.numbers.len() == NUMBERS {
                return None;
            }
            self.numbers.push(number);
            at += used;
        }
        Some(false)
    }

    fn count_stems(&mut self) {
        self.stems += self.numbers.len() / 2;
        self.numbers.clear();
    }

    fn lift(&mut self, x: f32, y: f32) {
        let (a, b) = self.drawing.pen;
        self.drawing.lift(a + x, b + y);
    }

    fn line(&mut self, x: f32, y: f32) {
        let (a, b) = self.drawing.pen;
        self.drawing.line(a + x, b + y);
    }

    /// Three steps to the right and up: to the two control points and the end.
    fn curve(&mut self, steps: [f32; 6]) {
        let [x1, y1, x2, y2, x3, y3] = steps;
        let pen = self.drawing.pen;
        let a = (pen.0 + x1, pen.1 + y1);
        let b = (a.0 + x2, a.1 + y2);
        self.drawing.cubic(a, b, (b.0 + x3, b.1 + y3));
    }

    /// The operators that move and draw. Their numbers are steps to the right
    /// and up, and those that are 0 by the name of the operator are left out.
    fn draw(&mut self, operator: u8) -> Option<()> {
        let numbers = std::mem::take(&mut self.numbers);
        let all = numbers.as_slice();
        match operator {
            21 => {
                let &[.., x, y] = all else { return None };
                self.lift(x, y);
            }
            22 => self.lift(*all.last()?, 0.),
            4 => self.lift(0., *all.last()?),
            5 => all.as_chunks().0.iter().for_each(|&[x, y]| self.line(x, y)),
            6 | 7 => {
                for (place, &step) in all.iter().enumerate() {
                    match (place % 2 == 1) == (operator == 6) {
                        true => self.line(0., step),
                        false => self.line(step, 0.),
                    }
                }
            }
            8 | 24 => {
                let (curves, rest) = all.as_chunks();
                curves.iter().for_each(|steps| self.curve(*steps));
                if operator == 24 {
                    let &[x, y] = rest else { return None };
                    self.line(x, y);
                }
            }
            25 => {
                let (lines, curve) = all.split_last_chunk()?;
                lines
                    .as_chunks()
                    .0
                    .iter()
                    .for_each(|&[x, y]| self.line(x, y));
                self.curve(*curve);
            }
            26 | 27 => {
                let (first, all) = all.split_at(all.len() % 4);
                let mut first = first.first().copied().unwrap_or(0.);
                for &[a, b, c, d] in all.as_chunks().0 {
                    let other = std::mem::take(&mut first);
                    self.curve(match operator {
                        26 => [other, a, b, c, 0., d],
                        _ => [a, other, b, c, d, 0.],
                    });
                }
            }
            30 | 31 => {
                let count = all.len() / 4;
                for (place, &[a, b, c, d]) in all.as_chunks().0.iter().enumerate() {
                    // The last curve can end in any direction.
                    let last = if place + 1 == count {
                        all.get(4 * count)
                    } else {
                        None
                    };
                    let last = last.copied().unwrap_or(0.);
                    let upright = (place % 2 == 0) == (operator == 30);
                    self.curve(match upright {
                        true => [0., a, b, c, d, last],
                        false => [a, 0., b, c, last, d],
                    });
                }
            }
            _ => return None,
        }
        self.numbers = numbers;
        self.numbers.clear();
        Some(())
    }

    /// The operators of two bytes that draw. The others calculate, which no
    /// writer of fonts uses.
    fn flex(&mut self, operator: u8) -> Option<()> {
        let all = std::mem::take(&mut self.numbers);
        let all = all.as_slice();
        let (first, second) = match (operator, all) {
            (34, &[a, b, c, d, e, f, g, ..]) => ([a, 0., b, c, d, 0.], [e, 0., f, -c, g, 0.]),
            (35, _) => (*all.first_chunk()?, *all.get(6..)?.first_chunk()?),
            (36, &[a, b, c, d, e, f, g, h, i, ..]) => {
                ([a, b, c, d, e, 0.], [f, 0., g, h, i, -(b + d + h)])
            }
            (37, _) => {
                let steps: &[f32; 11] = all.first_chunk()?;
                let sum = |from: usize| steps[from..10].iter().step_by(2).sum::<f32>();
                let (right, up, last) = (sum(0), sum(1), steps[10]);
                let (x, y) = match right.abs() > up.abs() {
                    true => (last, -up),
                    false => (-right, last),
                };
                let [a, b, c, d, e, f, g, h, i, j, _] = *steps;
                ([a, b, c, d, e, f], [g, h, i, j, x, y])
            }
            _ => return None,
        };
        self.curve(first);
        self.curve(second);
        Some(())
    }
}
