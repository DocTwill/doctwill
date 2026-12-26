//! Windows metafiles. Records are slices of the original file, never calls
//! to GDI. The EMF and WMF readers share the same device context.
mod arcs;
mod bitmap;
mod emf;
mod plus;
mod sight;
mod text;
mod widths;
mod wmf;
mod words;
pub(crate) use words::Words;

use super::{Page, Stand, le16, le32, vector};
use doctwill_core::{Error, Limits, Result, invalid};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use text::Font;
use tiny_skia::{
    Color, FillRule, Mask, Paint, Path, PathBuilder, Pixmap, Point, Rect, Stroke, Transform,
};

/// Internal limit on the work of rasterizing a metafile. Its text records
/// can still be read without allocating or painting another canvas.
pub(super) const DRAWING_WORK: &str = "metafile drawing work";

fn short() -> Error {
    invalid("invalid or truncated metafile record")
}
#[derive(Clone, Copy)]
struct Record<'a>(&'a [u8]);

impl<'a> Record<'a> {
    fn slice(self, at: usize, len: usize) -> Result<&'a [u8]> {
        self.0
            .get(at..)
            .and_then(|b| b.get(..len))
            .ok_or_else(short)
    }
    fn word(self, at: usize) -> Result<u16> {
        le16(self.0, at).ok_or_else(short)
    }
    fn dword(self, at: usize) -> Result<u32> {
        le32(self.0, at).ok_or_else(short)
    }
    fn small(self, at: usize) -> Result<f32> {
        Ok(f32::from(self.word(at)? as i16))
    }
    fn long(self, at: usize) -> Result<f32> {
        Ok((self.dword(at)? as i32) as f32)
    }
    fn float(self, at: usize) -> Result<f32> {
        let v = f32::from_bits(self.dword(at)?);
        v.is_finite().then_some(v).ok_or_else(short)
    }
    fn pair(self, at: usize) -> Result<Point> {
        Ok(Point::from_xy(self.long(at)?, self.long(at + 4)?))
    }
    fn point(self, at: usize) -> Result<Point> {
        Ok(Point::from_xy(self.small(at)?, self.small(at + 2)?))
    }
    fn reverse(self, at: usize) -> Result<Point> {
        Ok(Point::from_xy(self.small(at + 2)?, self.small(at)?))
    }
    fn matrix(self, at: usize) -> Result<Transform> {
        Ok(Transform::from_row(
            self.float(at)?,
            self.float(at + 4)?,
            self.float(at + 8)?,
            self.float(at + 12)?,
            self.float(at + 16)?,
            self.float(at + 20)?,
        ))
    }
    fn color(self, at: usize) -> Result<Color> {
        let p = self.slice(at, 4)?;
        Ok(Color::from_rgba8(p[0], p[1], p[2], 255))
    }
}

fn bounds(p: Point, q: Point) -> Result<Rect> {
    Rect::from_ltrb(p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y)).ok_or_else(short)
}

#[derive(Clone)]
struct Pen {
    color: Color,
    width: f32,
    style: u32,
}
impl Pen {
    fn solid(color: Color) -> Self {
        Self {
            color,
            width: 1.,
            style: 0,
        }
    }
}

#[derive(Clone)]
enum Object {
    Pen(Pen),
    Brush(Option<Color>),
    Pattern(Arc<image::RgbImage>),
    Font(Arc<Font>),
    Palette,
    Region,
}

#[derive(Clone)]
struct State {
    pen: Pen,
    fill: Option<Color>,
    pattern: Option<Arc<image::RgbImage>>,
    origin: Point,
    mix: u32,
    clockwise: bool,
    miter: f32,
    font: Arc<Font>,
    ink: Color,
    paper: Color,
    opaque: bool,
    /// A record says whether text paints its background.
    told: bool,
    align: u32,
    world: Transform,
    window: Point,
    viewport: Point,
    win_size: Point,
    view_size: Point,
    mode: u32,
    current: Point,
    rule: FillRule,
    clip: Option<Arc<Mask>>,
    /// What the clip surely shows, and the meta region, while the words are gathered.
    shows: sight::Sight,
    meta: sight::Sight,
}

impl Default for State {
    fn default() -> Self {
        Self {
            pen: Pen::solid(Color::BLACK),
            fill: Some(Color::WHITE),
            pattern: None,
            origin: Point::zero(),
            mix: 13,
            clockwise: false,
            miter: 10.,
            font: Arc::new(Font::default()),
            ink: Color::BLACK,
            paper: Color::WHITE,
            opaque: true,
            told: false,
            align: 0,
            world: Transform::identity(),
            window: Point::zero(),
            viewport: Point::zero(),
            win_size: Point::from_xy(1., 1.),
            view_size: Point::from_xy(1., 1.),
            mode: 1,
            current: Point::zero(),
            rule: FillRule::EvenOdd,
            clip: None,
            shows: sight::Sight::default(),
            meta: sight::Sight::default(),
        }
    }
}

impl State {
    fn transform(&self, units: f32) -> Result<Transform> {
        let (mut x, mut y) = match self.mode {
            1 => (1., 1.),
            2..=6 => {
                let n = match self.mode {
                    2 => 254.,
                    3 => 2540.,
                    4 => 100.,
                    5 => 1000.,
                    _ => 1440.,
                };
                (units / n, -units / n)
            }
            7 | 8 => (
                self.view_size.x / self.win_size.x,
                self.view_size.y / self.win_size.y,
            ),
            _ => return Err(short()),
        };
        if self.mode == 7 {
            let s = x.abs().min(y.abs());
            x = s.copysign(x);
            y = s.copysign(y);
        }
        let t = self
            .world
            .post_translate(-self.window.x, -self.window.y)
            .post_scale(x, y)
            .post_translate(self.viewport.x, self.viewport.y);
        if !t.is_valid() {
            return Err(invalid("invalid metafile transform"));
        }
        Ok(t)
    }
}

/// A sequence of text runs often restores the same clip for every
/// record. Reuse one intersection only while the parent really matches.
struct Intersection {
    rect: Rect,
    transform: Transform,
    parent: Option<std::sync::Weak<Mask>>,
    mask: Arc<Mask>,
}

struct Drawing<'a> {
    name: &'static str,
    limits: &'a Limits,
    dc: State,
    stack: Vec<State>,
    objects: HashMap<u32, Object>,
    vacant: BTreeSet<u32>,
    units: f32,
    device: Transform,
    canvas: Option<Pixmap>,
    line: f32,
    skipped: BTreeMap<u32, usize>,
    fonts: usize,
    letters: usize,
    glyph_face: Option<fontdb::ID>,
    last_glyph: Option<(fontdb::ID, char, fontdb::ID)>,
    probes: usize,
    marks: usize,
    budget: u64,
    segments: usize,
    pen_scale: f32,
    pattern_pixels: u64,
    intersection: Option<Intersection>,
    last_region: Option<(Vec<u8>, FillRule, Arc<Mask>)>,
    path: Option<PathBuilder>,
    /// The runs of text and what may hide them, when the words of the drawing are wanted.
    scene: Option<sight::Scene>,
    /// Runs that do not say which characters they draw.
    unread: usize,
    /// The size of the drawing in its pixels.
    frame: Point,
    /// Something may not show, and nobody can tell what: a crop, or a clip that cannot be read.
    doubt: bool,
    /// A clip does not simply hold the whole drawing, and whether one cuts off a part of what a brush fills.
    clipped: bool,
    cuts: bool,
    /// The shapes that a brush fills.
    filled: usize,
    /// The width of the widest line, in pixels, while the words are gathered.
    widest: f32,
    /// Lines from this width on are followed too, because they can hide letters.
    broad: Option<f32>,
}

impl<'a> Drawing<'a> {
    fn new(name: &'static str, units: f32, device: Transform, limits: &'a Limits) -> Self {
        Self {
            name,
            limits,
            dc: State::default(),
            stack: Vec::new(),
            objects: HashMap::new(),
            vacant: BTreeSet::new(),
            units,
            device,
            canvas: None,
            line: f32::INFINITY,
            skipped: BTreeMap::new(),
            fonts: 0,
            letters: 0,
            glyph_face: None,
            last_glyph: None,
            probes: 256,
            marks: 0,
            budget: vector::budget(limits),
            segments: 0,
            pen_scale: 1.,
            pattern_pixels: limits.max_pixels,
            intersection: None,
            last_region: None,
            path: None,
            scene: None,
            unread: 0,
            frame: Point::zero(),
            doubt: false,
            clipped: false,
            cuts: false,
            filled: 0,
            widest: 0.,
            broad: None,
        }
    }
    fn begin(&mut self, size: Point, dpi: Option<u32>) -> Result<()> {
        let (canvas, t) = vector::canvas(size.x, size.y, self.line, dpi, self.limits)?;
        self.pen_scale = t.get_scale().0.max(1.);
        self.canvas = Some(canvas);
        self.device = self.device.post_concat(t);
        self.stack.clear();
        self.objects.clear();
        self.vacant.clear();
        self.dc = State::default();
        self.skipped.clear();
        self.fonts = 0;
        self.marks = 0;
        self.path = None;
        Ok(())
    }
    fn finish(self) -> Result<Page> {
        let mut warnings = Vec::new();
        if !self.skipped.is_empty() {
            let count = self.skipped.values().sum::<usize>();
            let types = self
                .skipped
                .iter()
                .take(12)
                .map(|(k, n)| format!("{k:#x} × {n}"))
                .collect::<Vec<_>>()
                .join(", ");
            warnings.push(format!(
                "Incomplete {} drawing. Omitted {count} records ({types}).",
                self.name
            ));
        }
        if self.fonts != 0 {
            warnings.push(format!("{} font or glyph unavailable on this machine in {} text runs. Text may be missing or use a substitute.",self.name,self.fonts));
        }
        if self.marks == 0 && !warnings.is_empty() {
            return Err(invalid(warnings.join(" ")));
        }
        vector::finish(self.canvas.ok_or_else(short)?, warnings)
    }
    fn miss(&mut self, k: u32) {
        *self.skipped.entry(k).or_default() += 1;
    }
    fn charge(&mut self, amount: u64) -> Result<()> {
        self.budget = self
            .budget
            .checked_sub(amount)
            .ok_or_else(|| Error::Limit(DRAWING_WORK, vector::budget(self.limits) as usize))?;
        Ok(())
    }
    fn geometry(&mut self, n: usize) -> Result<()> {
        if self.canvas.is_none() {
            return Ok(());
        }
        self.segments = self.segments.saturating_add(n);
        if self.segments > self.limits.max_blocks.min(65536) {
            return Err(invalid("metafile segment limit exceeded"));
        }
        self.charge((n as u64).saturating_mul(64))
    }
    fn path_cost(&mut self, path: &Path, t: Transform) -> Result<Rect> {
        let rect = path.bounds().transform(t).ok_or_else(short)?;
        if [rect.left(), rect.right(), rect.top(), rect.bottom()]
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 16_777_216.)
        {
            return Err(invalid("metafile coordinates outside drawing range"));
        }
        let canvas = self.canvas.as_ref().ok_or_else(short)?;
        let dims = (canvas.width(), canvas.height());
        self.charge(
            vector::edge_cost(path, t, dims)
                .saturating_add(256)
                .saturating_mul(vector::tiles(dims.0, dims.1)),
        )?;
        Ok(rect)
    }
    fn matrix(&self) -> Result<Transform> {
        let ts = self.dc.transform(self.units)?.post_concat(self.device);
        if !ts.is_valid() {
            return Err(short());
        }
        Ok(ts)
    }
    fn save(&mut self) -> Result<()> {
        if self.stack.len() >= self.limits.max_entries.min(256) {
            return Err(Error::Limit("max_entries", self.limits.max_entries));
        }
        self.stack.push(self.dc.clone());
        Ok(())
    }
    fn restore(&mut self, index: i32) -> Result<()> {
        let n = if index < 0 {
            self.stack.len().checked_sub(index.unsigned_abs() as usize)
        } else {
            (index as usize).checked_sub(1)
        }
        .ok_or_else(short)?;
        self.dc = self.stack.get(n).ok_or_else(short)?.clone();
        self.stack.truncate(n);
        Ok(())
    }
    fn insert(&mut self, id: u32, object: Object) -> Result<()> {
        if self.objects.len() >= self.limits.max_entries {
            return Err(Error::Limit("max_entries", self.limits.max_entries));
        }
        self.objects.insert(id, object);
        Ok(())
    }
    fn select(&mut self, id: u32, k: u32) {
        if id & 0x80000000 != 0 {
            if id & 0x7fffffff <= 5 {
                self.dc.pattern = None;
            }
            match id & 0x7fffffff {
                n @ 0..=4 => {
                    let v = [255, 192, 128, 64, 0][n as usize];
                    self.dc.fill = Some(Color::from_rgba8(v, v, v, 255));
                }
                5 => self.dc.fill = None,
                6 => self.dc.pen = Pen::solid(Color::WHITE),
                7 => self.dc.pen = Pen::solid(Color::BLACK),
                8 => self.dc.pen.style = 5,
                10..=14 | 16 | 17 => self.dc.font = Arc::new(Font::default()),
                15 => (),
                _ => self.miss(k),
            }
        } else {
            match self.objects.get(&id) {
                Some(Object::Brush(c)) => {
                    self.dc.fill = *c;
                    self.dc.pattern = None;
                }
                Some(Object::Pattern(p)) => {
                    self.dc.pattern = Some(Arc::clone(p));
                    self.dc.fill = None;
                }
                Some(Object::Pen(p)) => self.dc.pen = p.clone(),
                Some(Object::Font(f)) => self.dc.font = Arc::clone(f),
                Some(Object::Palette | Object::Region) => (),
                None => self.miss(k),
            }
        }
    }
    fn brush(&mut self, k: u32, style: u32, color: Color) -> Object {
        if style > 1 {
            self.miss(k);
            if self.scene.is_some() {
                return Self::pattern();
            }
        }
        Object::Brush((style == 0).then_some(color))
    }
    /// A brush whose colours are not looked at.
    fn pattern() -> Object {
        Object::Pattern(Arc::new(image::RgbImage::new(1, 1)))
    }
    /// The path that takes what is drawn now. Between its end and its use, lines are drawn at
    /// once, which only the words of a drawing need to know.
    fn open_path(&mut self) -> Option<&mut PathBuilder> {
        let open = self.scene.is_none() || self.tracing();
        self.path.as_mut().filter(|_| open)
    }
    fn move_to(&mut self, point: Point) {
        if let Some(path) = self.open_path() {
            path.move_to(point.x, point.y);
        }
        self.dc.current = point;
    }
    fn line_to(&mut self, point: Point) -> Result<()> {
        let from = self.dc.current;
        self.dc.current = point;
        if let Some(path) = self.open_path() {
            if path.is_empty() {
                path.move_to(from.x, from.y);
            }
            path.line_to(point.x, point.y);
        } else if self.canvas.is_none() && self.broad.is_none() {
            self.drawn();
        } else {
            let mut path = PathBuilder::new();
            path.move_to(from.x, from.y);
            path.line_to(point.x, point.y);
            if let Some(path) = path.finish() {
                self.shape(path, false, true)?;
            }
        }
        Ok(())
    }
    fn shape(&mut self, path: Path, fill: bool, stroke: bool) -> Result<()> {
        if self.canvas.is_none() {
            if let Some(active) = self.open_path() {
                active.push_path(&path);
            } else if stroke {
                self.stroked(&path);
            }
            return Ok(());
        }
        self.geometry(path.len())?;
        if let Some(active) = &mut self.path {
            active.push_path(&path);
            return Ok(());
        }
        let t = self.matrix()?;
        if fill {
            self.fill_path(&path, t, self.dc.mix)?;
        }
        let pen = self.dc.pen.clone();
        if stroke && pen.style & 15 != 5 {
            let mut style = Stroke {
                // A cosmetic GDI pen always covers at least one reference
                // device pixel, including under a shrinking map transform.
                width: pen
                    .width
                    .abs()
                    .max(self.pen_scale / t.get_scale().0.max(1e-6)),
                miter_limit: self.dc.miter,
                ..Stroke::default()
            };
            let dashes = match pen.style & 15 {
                1 => vec![3., 1.],
                2 => vec![1., 1.],
                3 => vec![3., 1., 1., 1.],
                4 => vec![3., 1., 1., 1., 1., 1.],
                _ => Vec::new(),
            };
            if !dashes.is_empty() {
                let repeats = vector::length(&path, Transform::identity()) / style.width.max(1.);
                if !repeats.is_finite() || repeats > 100_000. {
                    return Err(invalid("metafile dash limit exceeded"));
                }
                // Dashing creates many stroke segments even on a line
                // whose unexpanded bounding box has zero area.
                self.charge((repeats.ceil() as u64).saturating_mul(32))?;

                style.dash = tiny_skia::StrokeDash::new(
                    dashes
                        .into_iter()
                        .map(|v| v * style.width.max(1.))
                        .collect(),
                    0.,
                );
            }
            let scale = tiny_skia::PathStroker::compute_resolution_scale(&t);
            if self.dc.mix == 13 && style.width * scale <= 1. {
                // Preserve the renderer's subpixel hairline coverage.
                self.paint(&path, t, pen.color, Some(&style))?;
            } else {
                self.path_cost(&path, t)?;
                self.charge(vector::pen_cost(&path, style.width * scale))?;
                let dashed;
                let line = if let Some(dash) = style.dash.take() {
                    let Some(parts) = path.dash(&dash, scale) else {
                        // A series may contain only a MoveTo followed
                        // by LineTo at the same position. No dash is left.
                        return Ok(());
                    };
                    dashed = parts;
                    &dashed
                } else {
                    &path
                };
                if let Some(outline) = line.stroke(&style, scale) {
                    if self.dc.mix == 13 {
                        // A stroke is the winding fill of its outline,
                        // independent of the polygon fill mode.
                        let rule = self.dc.rule;
                        self.dc.rule = FillRule::Winding;
                        let painted = self.paint(&outline, t, pen.color, None);
                        self.dc.rule = rule;
                        painted?;
                    } else {
                        self.combine(&outline, t, self.dc.mix, Some(pen.color))?;
                    }
                }
            }
        }
        Ok(())
    }
    fn paint(
        &mut self,
        path: &Path,
        t: Transform,
        color: Color,
        stroke: Option<&Stroke>,
    ) -> Result<()> {
        if self.canvas.is_none() {
            if stroke.is_none() {
                self.painted_path(path, t, color);
            }
            return Ok(());
        }
        let rect = self.path_cost(path, t)?;
        let canvas = self.canvas.as_ref().ok_or_else(short)?;
        let (sx, sy) = t.get_scale();
        let pen = stroke.map_or(0., |p| p.width * sx.max(sy));
        let width = (rect.width() + pen).min(canvas.width() as f32);
        let height = (rect.height() + pen).min(canvas.height() as f32);
        let tiles = vector::tiles(canvas.width(), canvas.height());
        self.charge((((width + 1.) * (height + 1.)) as u64).saturating_mul(tiles))?;
        let canvas = self.canvas.as_mut().ok_or_else(short)?;
        let mut paint = Paint::default();
        paint.set_color(color);
        let mask = self.dc.clip.as_deref();
        if let Some(style) = stroke {
            canvas.stroke_path(path, &paint, style, t, mask);
        } else {
            canvas.fill_path(path, &paint, self.dc.rule, t, mask);
        }
        self.marks += 1;
        Ok(())
    }
    fn intersect_rect(&mut self, rect: Rect, t: Transform, k: u32) -> Result<()> {
        if self.canvas.is_none() {
            return Ok(());
        }
        if let Some(last) = &self.intersection
            && last.rect == rect
            && last.transform == t
        {
            let same = match (&self.dc.clip, &last.parent) {
                (None, None) => true,
                (Some(now), parent) => {
                    Arc::ptr_eq(now, &last.mask)
                        || parent
                            .as_ref()
                            .is_some_and(|p| std::ptr::eq(p.as_ptr(), Arc::as_ptr(now)))
                }
                _ => false,
            };
            if same {
                self.dc.clip = Some(Arc::clone(&last.mask));
                return Ok(());
            }
        }
        let parent = self.dc.clip.as_ref().map(Arc::downgrade);
        self.intersection = None;
        self.clip(&PathBuilder::from_rect(rect), t, 1, k)?;
        if let Some(mask) = &self.dc.clip {
            self.intersection = Some(Intersection {
                rect,
                transform: t,
                parent,
                mask: Arc::clone(mask),
            });
        }
        Ok(())
    }
    fn clip(&mut self, path: &Path, t: Transform, mode: u32, k: u32) -> Result<()> {
        let Some(map) = &self.canvas else {
            return Ok(());
        };
        let (w, h) = (map.width(), map.height());
        let area = u64::from(w) * u64::from(h);
        self.path_cost(path, t)?;
        self.charge(area)?;
        // Each saved state can retain one full-size clip mask. Bound their
        // combined size independently of the record and nesting limits.
        let mut active = std::collections::HashSet::new();
        if let Some(last) = &self.intersection {
            active.insert(Arc::as_ptr(&last.mask));
        }
        if let Some((_, _, mask)) = &self.last_region {
            active.insert(Arc::as_ptr(mask));
        }
        for state in &self.stack {
            if let Some(mask) = &state.clip {
                active.insert(Arc::as_ptr(mask));
            }
        }
        if area.saturating_mul(active.len() as u64) > self.limits.max_media_bytes as u64 {
            return Err(invalid("too many saved clip masks"));
        }
        let mut next = Mask::new(w, h).ok_or_else(short)?;
        next.fill_path(path, self.dc.rule, true, t);
        if mode == 4 {
            next.invert();
        }
        if let Some(old) = self.dc.clip.as_ref()
            && mode != 5
        {
            for (a, b) in next.data_mut().iter_mut().zip(old.data()) {
                *a = match mode {
                    1 | 4 => (*a).min(*b),
                    2 => (*a).max(*b),
                    3 => a.abs_diff(*b),
                    _ => return Err(short()),
                };
            }
        } else if !matches!(mode, 1 | 4 | 5) {
            self.miss(k);
        }
        self.dc.clip = Some(Arc::new(next));
        Ok(())
    }
}

pub(super) fn render(
    bytes: &[u8],
    limits: &Limits,
    dpi: Option<u32>,
    enhanced: bool,
) -> Result<Page> {
    if enhanced {
        emf::render(bytes, limits, dpi)
    } else {
        wmf::render(bytes, limits, dpi)
    }
}

/// What a metafile says in its own words.
pub(crate) enum Drawn<'a> {
    /// The PDF that a Mac version of Office keeps beside the drawing commands. It
    /// holds the text that the commands draw as outlines. The records' own words
    /// stand in for a PDF that cannot be read.
    Pdf(&'a [u8], Words),
    Records(Words),
}

/// The text of a metafile without painting it: the PDF it carries, or the lines
/// of its text records.
pub(super) fn words<'a>(
    bytes: &'a [u8],
    limits: &Limits,
    enhanced: bool,
    stand: Stand,
) -> Result<Drawn<'a>> {
    if enhanced {
        emf::words(bytes, limits, stand)
    } else {
        wmf::words(bytes, limits, stand).map(Drawn::Records)
    }
}

/// The words of a drawing from one walk over its records, or from a second one that follows its
/// lines too, where one of them is wide enough to hide a letter.
fn gathered<'a>(walk: impl Fn(Option<f32>) -> (Drawing<'a>, Result<()>)) -> Result<Words> {
    let (mut drawing, mut walked) = walk(None);
    if let Some(broad) = drawing.hiding() {
        (drawing, walked) = walk(Some(broad));
    }
    drawing.words(walked)
}

/// Letters of the runs of one drawing that are kept for its words.
const MAX_LETTERS: usize = 1 << 16;

/// A colour to six bits a channel.
fn level(c: Color) -> [u8; 3] {
    let six = |v: f32| (v.clamp(0., 1.) * 63.).round() as u8;
    [six(c.red()), six(c.green()), six(c.blue())]
}

/// Two colours that a reader cannot tell apart.
fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1)
}

impl Drawing<'_> {
    /// Whether a clip to `rect` holds the whole drawing.
    fn covers(&self, rect: Option<Rect>, t: Option<Transform>) -> bool {
        let (Some(rect), Some(t)) = (rect, t) else {
            return false;
        };
        if t.kx != 0. || t.ky != 0. {
            return false;
        }
        let mut a = Point::from_xy(rect.left(), rect.top());
        let mut b = Point::from_xy(rect.right(), rect.bottom());
        t.map_point(&mut a);
        t.map_point(&mut b);
        // A pixel is much of a drawing that is only a few pixels large.
        let near = |size: f32| (1. + 0.01 * size).min(0.05 * size);
        let (sx, sy) = (near(self.frame.x), near(self.frame.y));
        a.x.min(b.x) <= sx
            && a.y.min(b.y) <= sy
            && a.x.max(b.x) >= self.frame.x - sx
            && a.y.max(b.y) >= self.frame.y - sy
    }
    /// Gather the runs of text while the records are walked once. A crop is a clip that no
    /// record takes back. It is measured on the `frame` of the drawing, so without one it may
    /// hide any part.
    fn gather(&mut self, size: Point, stand: Stand, frame: bool) {
        self.frame = size;
        let mut shown = size;
        if let Some([left, top, right, bottom]) = stand.crop {
            self.doubt = true;
            let part = [
                left * size.x,
                top * size.y,
                (1. - right) * size.x,
                (1. - bottom) * size.y,
            ];
            let some = frame && part[0] < part[2] && part[1] < part[3];
            self.dc.meta = sight::Sight::only(some.then_some((part, true)));
            // Subtract the covered boxes from the permanent clip. A
            // change to the drawing's own clip cannot undo these masks.
            for &[left, top, right, bottom] in stand.covers {
                let area = [left * size.x, top * size.y, right * size.x, bottom * size.y];
                self.dc.meta =
                    self.dc
                        .meta
                        .combined(4, sight::Sight::default(), Some((area, true)));
            }
            shown = Point::from_xy(part[2] - part[0], part[3] - part[1]);
        }
        self.scene = Some(sight::Scene::new(shown, stand.dark));
    }
    /// The words that the walk gathered. A record that could not be read ends
    /// the drawing there, and the words before it are kept.
    fn words(mut self, walked: Result<()>) -> Result<Words> {
        let cut = match walked {
            Ok(()) => false,
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {
                return Err(Error::Io(error));
            }
            Err(_) => true,
        };
        let scene = self.scene.take().unwrap_or_default();
        let (pieces, hidden, whole) = scene.settle(self.budget);
        // An equation without one of its runs is another one, and so is a number without a sign.
        let whole = whole && self.unread == 0 && !cut;
        let fits = match whole {
            true => words::fits(&pieces),
            false => Vec::new(),
        };
        Ok(Words {
            fits,
            lines: words::lines(pieces, whole),
            unread: self.unread,
            cut,
            hidden,
            doubt: self.doubt || self.cuts,
            clipped: self.clipped,
            filled: self.filled,
        })
    }
    /// A run of text and where it stands, when the words are gathered. It counts only when it
    /// says which characters it draws and starts on the drawing; what else may hide it is
    /// looked at once the whole drawing is known.
    fn keep(&mut self, text: &text::Text<'_>, letters: String, unread: bool) -> Result<()> {
        if self.scene.is_none() {
            return Ok(());
        }
        let font = Arc::clone(&self.dc.font);
        if let Some(area) = text.area
            && text.flags & 2 != 0
        {
            self.backed(area)?;
        }
        let height = if font.height == 0. {
            12.
        } else {
            font.height.abs()
        };
        let stored: Option<f32> =
            (!text.advances.is_empty()).then(|| text.advances.iter().map(|a| a.x).sum());
        // Without the advances of its letters, a wide letter is as wide as it is high.
        let advance = stored.unwrap_or_else(|| {
            letters
                .chars()
                .map(|c| {
                    if c as u32 >= 0x2E80 {
                        height
                    } else {
                        0.55 * height
                    }
                })
                .sum()
        });
        let anchor = if self.dc.align & 1 != 0 {
            let from = self.dc.current;
            let t = self.matrix().unwrap_or_default();
            let end = text.end(Point::from_xy(advance, 0.), font.angle, t);
            self.dc.current = Point::from_xy(from.x + end.x, from.y + end.y);
            from
        } else {
            text.at
        };
        self.unread += usize::from(unread);
        // Such a run still covers what stood there before.
        let blank = unread || letters.trim().is_empty();
        if blank && !self.dc.opaque {
            return Ok(());
        }
        if !blank {
            self.letters = self.letters.saturating_add(letters.len());
            if self.letters > MAX_LETTERS {
                return Err(invalid(
                    "metafile text exceeds the letters kept for its words",
                ));
            }
        }
        if let Some(area) = text.area
            && text.flags & 4 != 0
            && (area.width() < 1. || area.height() < 1.)
        {
            return Ok(());
        }
        let t = match self.matrix() {
            Err(_) if blank => return Ok(()),
            t => t?,
        };
        let (angle, scale) = text.stands(font.angle, t);
        let turn = Transform::from_rotate(angle).post_concat(scale);
        if turn.sx * turn.sy - turn.kx * turn.ky < 0. {
            self.unplaced(letters);
            return Ok(());
        }
        let measure = |dx: f32, dy: f32| {
            let mut v = Point::from_xy(dx, dy);
            Transform::from_row(turn.sx, turn.ky, turn.kx, turn.sy, 0., 0.).map_point(&mut v);
            v
        };
        let run = measure(advance, 0.);
        let length = run.x.hypot(run.y);
        let up = measure(0., height);
        let size = up.x.hypot(up.y);
        if !(length.is_finite() && size.is_finite()) || size == 0. {
            return Ok(());
        }
        let along = if length > 0. {
            Point::from_xy(run.x / length, run.y / length)
        } else {
            let unit = measure(1., 0.);
            let n = unit.x.hypot(unit.y).max(f32::MIN_POSITIVE);
            Point::from_xy(unit.x / n, unit.y / n)
        };
        let mut at = anchor;
        t.map_point(&mut at);
        // Across the baseline, towards the foot of the letters.
        let down = Point::from_xy(-along.y, along.x);
        let align = self.dc.align;
        let lower = match align & 24 {
            24 => 0.,
            8 => -0.2 * size,
            _ => 0.8 * size,
        };
        let body = |length: f32| {
            let shift = match align & 6 {
                2 => -length,
                6 => -length / 2.,
                _ => 0.,
            };
            sight::Body {
                start: Point::from_xy(
                    at.x + along.x * shift + down.x * lower,
                    at.y + along.y * shift + down.y * lower,
                ),
                along,
                down,
                length,
                size,
            }
        };
        let known = body(length);
        let below = self.ground(known, stored.is_some());
        if blank {
            return Ok(());
        }
        let start = known.start;
        let edge = size;
        if start.x < -edge
            || start.y < -edge
            || start.x > self.frame.x + edge
            || start.y > self.frame.y + edge
        {
            return Ok(());
        }
        let reach = match stored {
            Some(_) => known,
            None => body(length * font.widest(letters.trim_end()) * height / advance),
        };
        // The rectangle of the record itself. Where the widths of the letters are not stored,
        // only letters that would not even fit when narrow are surely cut.
        let fits = text.flags & 4 == 0
            || text.area.is_none_or(|area| {
                let narrow = if stored.is_some() { 1. } else { 0.8 };
                self.fits(area, t, body(length * narrow))
            });
        let piece = |letters: &str, body: sight::Body| words::Piece {
            text: letters.to_owned(),
            start: body.start,
            along,
            length: body.length,
            height: size,
            exact: stored.is_some(),
        };
        // Of a run that is cut, the words that stand inside still show. A run that is read from
        // right to left does not say which those are.
        let backwards = text.flags & 0x80 != 0 || align & 0x100 != 0;
        let (parts, rest) = if backwards || fits && self.clear(reach) {
            Default::default()
        } else {
            let area = text.area.filter(|_| text.flags & 4 != 0);
            let within = |body| area.is_none_or(|area| self.fits(area, t, body));
            self.uncut(&letters, &text.advances, known, within)
        };
        if parts.is_empty() {
            self.lettered(piece(&letters, known), reach, fits, below);
            return Ok(());
        }
        for (part, body) in parts {
            self.lettered(piece(&letters[part], body), body, true, below);
        }
        self.concealed(rest);
        Ok(())
    }
}
