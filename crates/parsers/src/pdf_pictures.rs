//! Paint state needed to read a PDF picture independently of its page.
//! Only inspect the page when OCR asks for a picture that needs this state.
use super::super::pdf_update::Update;
use doctwill_pdf::{
    PdfDocument,
    content::{Matrix, Operator, parse_content_stream},
    decoders::{FlateDecoder, StreamDecoder},
    extractors::images::PdfImageHandle,
    geometry::Rect,
    object::{Object, ObjectRef},
    optional_content::{
        annotation_is_excluded, compute_default_off_ocgs, resolve_and_check_ocg_excluded,
    },
};
use std::collections::{HashSet, VecDeque};

type Color = [u8; 3];

// ISO 32000-1 §§8.3, 8.9.5.1. Pixel rows run down, PDF y runs up.
// The first column thus points to (a,-b) on the screen. Its nearest
// quarter turn determines the direction of the first row. A negative
// determinant reverses the other axis. Preserve samples without resampling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Direction(u8);

impl Direction {
    pub(super) fn of(m: Matrix, page: i32) -> Self {
        let (a, b, c, d) = (
            f64::from(m.a),
            f64::from(m.b),
            f64::from(m.c),
            f64::from(m.d),
        );
        let quarter = ((-b).atan2(a) / std::f64::consts::FRAC_PI_2).round() as i32;
        let turns = (quarter + page / 90).rem_euclid(4) as u8;
        Self(turns + if a * d < b * c { 4 } else { 0 })
    }

    pub(super) fn apply(self, mut im: image::DynamicImage) -> image::DynamicImage {
        use image::metadata::Orientation::*;
        im.apply_orientation(match self.0 {
            1 => Rotate90,
            2 => Rotate180,
            3 => Rotate270,
            4 => FlipVertical,
            5 => Rotate90FlipH,
            6 => FlipHorizontal,
            7 => Rotate270FlipH,
            _ => NoTransforms,
        });
        im
    }
}

pub(super) fn direction(pic: &PdfImageHandle<'_>, page: i32, undo: Matrix) -> Direction {
    Direction::of(pic.placement().multiply(&undo), page)
}

// A repeated XObject only needs its first reading. Keep the index, never
// the raster. Distinct images have independent pixel limits, so a long
// report cannot exhaust a shared pixel allowance and lose its final pages.
#[derive(Default)]
pub(super) struct Work {
    variants: std::collections::HashMap<ObjectRef, Vec<Paint>>,
    pub(super) refused: HashSet<ObjectRef>,
    // Remember a failed drawing by ordered references, never by its pixels.
    pub(super) split_groups: HashSet<String>,
    clipped: HashSet<ObjectRef>,
    extra_pixels: u64,
    enlarged: std::collections::HashMap<ObjectRef, u64>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Paint {
    pub(super) ground: Option<Color>,
    ink: Color,
    opacity: u8,
    soft_mask: bool,
}

impl Work {
    // The first decode of an object is the ordinary cost of one picture.
    // Charge only additional windows, after reading reuse. One document
    // can spend 32 full decoder-sized rasters on extra views in total.
    pub(super) fn allow_crop(&mut self, h: &PdfImageHandle<'_>, w: u32, rows: u32) -> bool {
        let Some(id) = h.object_ref() else {
            return true;
        };
        if self.clipped.insert(id) {
            return true;
        }
        let n = u64::from(w) * u64::from(rows);
        if self.extra_pixels.saturating_add(n) > EXTRA_PIXELS {
            return false;
        }
        self.extra_pixels += n;
        true
    }

    // Plain XObjects can be repeated thousands of times, too. A named
    // resource colour space can have a different definition in another
    // form, so only reuse when the image determines its own colours.
    pub(super) fn plain_key(pic: &PdfImageHandle<'_>, direction: Direction) -> Option<String> {
        let id = pic.object_ref()?;
        pic.self_colored()
            .then(|| format!("pdf:plain:{id}:{}", direction.0))
    }

    // A large mask can make thousands of tiny, distinct images cost the
    // full mask size each. Charge only the extra pixels on reuse of that
    // particular stream. Eight full decoder-sized enlargements are the
    // safety allowance. Same-size masks never consume it.
    pub(super) fn enlarge(&mut self, id: Option<ObjectRef>, base: u64, area: u64) -> bool {
        let Some(id) = id.filter(|_| area > base) else {
            return true;
        };
        let used = self.enlarged.entry(id).or_default();
        *used = used.saturating_add(area - base);
        *used <= 8 * 32_000_000
    }

    pub(super) fn key(&mut self, id: ObjectRef, p: &mut Paint, direction: Direction) -> String {
        let variants = self.variants.entry(id).or_default();
        // At most four distinct inks and grounds plus the paper fallback
        // per object at fixed opacity. Four full RGBA rasters already
        // account for 512 MB of cumulative work at the decoder ceiling.
        // Never promote zero alpha or discard a mask to obtain a cache hit.
        let slot = if let Some(n) = variants.iter().position(|v| v == p) {
            n
        } else if variants.len() < 4 {
            variants.push(*p);
            variants.len() - 1
        } else {
            p.ground = None;
            p.ink = [0; 3];
            // Preserve invisibility and quantize nonzero alpha only for
            // the fallback. This also bounds repeated changes of opacity.
            p.opacity = match p.opacity {
                0 => 0,
                1..=63 => 1,
                64..=191 => 128,
                _ => 255,
            };
            4 + usize::from(p.opacity) * 2 + usize::from(p.soft_mask)
        };
        format!("pdf:{id}:{slot}:{}", direction.0)
    }
}

#[derive(Clone, Copy)]
struct State {
    matrix: Matrix,
    fill: Option<Color>,
    channels: Option<usize>,
    opaque: bool,
    opacity: u8,
    soft_mask: bool,
    clip: Option<Rect>,
    complex_clip: bool,
    solid_alpha: bool,
}

impl State {
    fn ink(&mut self, values: &[f32]) {
        self.channels = Some(values.len());
        self.fill = color(values);
    }

    fn rectangle(&self, x: f32, y: f32, w: f32, h: f32) -> Option<Rect> {
        let m = self.matrix;
        if !(m.b == 0. && m.c == 0. || m.a == 0. && m.d == 0.) {
            return None;
        }
        let a = m.transform_point(x, y);
        let b = m.transform_point(x + w, y + h);
        [a.x, a.y, b.x, b.y]
            .iter()
            .all(|v| v.is_finite())
            .then(|| Rect::from_points(a.x, a.y, b.x, b.y))
    }

    // Keep the last known rectangular bound through an unmeasurable
    // intersection. It remains an upper bound but cannot prove coverage.
    fn intersect(&mut self, rectangle: Option<Rect>) {
        if let Some(r) = rectangle {
            self.clip = self
                .clip
                .and_then(|c| c.intersection(&r))
                .filter(|c| c.width > 0. && c.height > 0.);
        } else {
            self.complex_clip = true;
        }
    }
}

// Only the three process colour spaces are determined by their components.
// A Separation tint, an index, or a pattern name does not describe a grey.
fn channels(pdf: &PdfDocument, spaces: Option<&Object>, name: &str) -> Option<usize> {
    let process = |n: &str| match n {
        "DeviceGray" | "CalGray" => Some(1),
        "DeviceRGB" | "CalRGB" => Some(3),
        "DeviceCMYK" => Some(4),
        _ => None,
    };
    if let Some(n) = process(name) {
        return Some(n);
    }
    let cs = pdf.resolve_object(spaces?.as_dict()?.get(name)?).ok()?;
    if let Some(n) = cs.as_name() {
        return process(n);
    }
    let array = cs.as_array()?;
    let n = array.first()?.as_name()?;
    if n != "ICCBased" {
        return process(n);
    }
    let profile = pdf.resolve_object(array.get(1)?).ok()?;
    let count = profile.as_dict()?.get("N")?.as_integer()?;
    matches!(count, 1 | 3 | 4).then_some(count as usize)
}

// A Bezier segment lies within the convex hull of its control points.
// The hull's bounds suffice to forget ground that this path may cover.
#[derive(Default)]
struct Path {
    bounds: Option<Rect>,
    rectangle: bool,
    unknown: bool,
}

impl Path {
    fn point(&mut self, m: Matrix, x: f32, y: f32) {
        self.rectangle = false;
        let p = m.transform_point(x, y);
        self.unknown |= !(p.x.is_finite() && p.y.is_finite());
        let dot = Rect::new(p.x, p.y, 0., 0.);
        self.bounds = Some(self.bounds.map_or(dot, |b| b.union(&dot)));
    }

    fn add_rect(&mut self, s: State, x: f32, y: f32, w: f32, h: f32) {
        let only = self.bounds.is_none() && s.rectangle(x, y, w, h).is_some();
        for (a, b) in [(x, y), (x + w, y), (x + w, y + h), (x, y + h)] {
            self.point(s.matrix, a, b);
        }
        self.rectangle = only && !self.unknown;
    }
}

fn component(v: f32) -> u8 {
    (255. * v.clamp(0., 1.)).round() as u8
}

fn color(values: &[f32]) -> Option<Color> {
    match values {
        [g] => Some([component(*g); 3]),
        [r, g, b] => Some([*r, *g, *b].map(component)),
        [c, m, y, k] => {
            doctwill_pdf::extractors::images::cmyk_to_rgb(&[*c, *m, *y, *k].map(component))
                .try_into()
                .ok()
        }
        _ => None,
    }
}

fn numbers<const N: usize>(object: &Object) -> Option<[f32; N]> {
    let array = object.as_array()?;
    if array.len() != N {
        return None;
    }
    let mut result = [0.; N];
    for (v, o) in result.iter_mut().zip(array) {
        *v = o.as_real().or_else(|| o.as_integer().map(|i| i as f64))? as f32;
        if !v.is_finite() {
            return None;
        }
    }
    Some(result)
}

#[derive(Default)]
pub(super) struct Page {
    placements: Vec<Placement>,
    bounds: Option<Rect>,
}

struct Placement {
    id: Option<ObjectRef>,
    ground: Option<Color>,
    state: State,
    hidden: bool,
    covered: bool,
}

/// Visible part of the original grid, before page rotation. For an oblique
/// image a rectangular page clip need not give a rectangular sample window.
/// Leave such a picture whole unless the two bounds are disjoint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Window {
    Hidden,
    Whole,
    Part([f64; 4]),
}

const EXTRA_PIXELS: u64 = 32 * 32_000_000;

impl Window {
    fn contains(self, other: Self) -> bool {
        match (self, other) {
            (Self::Whole, _) | (_, Self::Hidden) => true,
            (Self::Part([x, y, r, b]), Self::Part([u, v, s, t])) => {
                x <= u && y <= v && s <= r && t <= b
            }
            _ => false,
        }
    }

    fn of(h: &PdfImageHandle<'_>, clip: Rect) -> Self {
        let Some(r) = clip.intersection(&h.bbox) else {
            return Self::Hidden;
        };
        if clip.contains_rect(&h.bbox) {
            return Self::Whole;
        }
        let m = h.placement();
        let axis = |from: f32, to: f32, start: f32, length: f32| {
            let pos =
                |x: f32| ((f64::from(x) - f64::from(start)) / f64::from(length)).clamp(0., 1.);
            let (a, b) = (pos(from), pos(to));
            (a.min(b), a.max(b))
        };
        let ((x, right), (y, top)) = if m.b == 0. && m.c == 0. && m.a != 0. && m.d != 0. {
            (
                axis(r.left(), r.right(), m.e, m.a),
                axis(r.top(), r.bottom(), m.f, m.d),
            )
        } else if m.a == 0. && m.d == 0. && m.b != 0. && m.c != 0. {
            (
                axis(r.top(), r.bottom(), m.f, m.b),
                axis(r.left(), r.right(), m.e, m.c),
            )
        } else {
            return Self::Whole;
        };
        if x < right && y < top {
            Self::Part([x, 1. - top, right, 1. - y])
        } else {
            Self::Whole
        }
    }

    pub(super) fn key(self, key: String) -> String {
        match self {
            Self::Part(f) => format!("{key}:crop:{:?}", f.map(f64::to_bits)),
            _ => key,
        }
    }

    // Keep each sample with a non-empty intersection. Compute on the
    // decoded grid, since JPEG or mask dimensions may differ from Width.
    fn pixels(self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let Self::Part([x, y, r, b]) = self else {
            return (0, 0, w, h);
        };
        let axis = |a: f64, b: f64, n: u32| {
            let i = (a * f64::from(n)).floor() as u32;
            let end = (b * f64::from(n)).ceil() as u32;
            (i, end - i)
        };
        let (x, w) = axis(x, r, w);
        let (y, h) = axis(y, b, h);
        (x, y, w, h)
    }

    fn crop(self, image: image::DynamicImage) -> image::DynamicImage {
        let (x, y, w, h) = self.pixels(image.width(), image.height());
        if w == image.width() && h == image.height() {
            image
        } else {
            image.crop_imm(x, y, w, h)
        }
    }

    // The OCR gate measures the shorter side after orientation. A thin
    // visible strip can fall below it when its margins disappear. Keep
    // the stored dimensions in that case, replacing every hidden pixel.
    pub(super) fn picture(
        self,
        image: image::DynamicImage,
        turn: Direction,
    ) -> image::DynamicImage {
        let (width, height) = (image.width(), image.height());
        let (x, y, w, h) = self.pixels(width, height);
        let eligible = |w: u32, h: u32| {
            let (w, h) = if turn.0 & 1 == 0 { (w, h) } else { (h, w) };
            w >= 48 && h >= 20 && u64::from(w) * u64::from(h) >= 4096
        };
        if eligible(w, h) || !eligible(width, height) || w == 0 || h == 0 {
            return turn.apply(self.crop(image));
        }
        let mut image = image.into_rgb8();
        // As in the OCR gate, estimate the paper by its most common grey.
        // Keep an actual colour at that level from the visible samples.
        let mut levels = [(0u32, image::Rgb([255; 3])); 256];
        for row in image.rows().skip(y as usize).take(h as usize) {
            for pixel in row.skip(x as usize).take(w as usize) {
                let [r, g, b] = pixel.0.map(u32::from);
                let level = (299 * r + 587 * g + 114 * b) / 1000;
                let entry = &mut levels[level as usize];
                entry.0 += 1;
                entry.1 = *pixel;
            }
        }
        let paper = levels.iter().max_by_key(|p| p.0).unwrap().1;
        for (i, j, p) in image.enumerate_pixels_mut() {
            if i < x || i >= x + w || j < y || j >= y + h {
                *p = paper;
            }
        }
        turn.apply(image.into())
    }
}

// A page may show thousands of nested portions of the same scan. Before
// spending the extra decode allowance, find whether one of the actual
// placements contains every other visible sample in this orientation.
// Never synthesize their bounding box: its gaps could be hidden.
#[derive(Default)]
pub(super) struct Reuse {
    windows: std::collections::HashMap<(ObjectRef, u8), Window>,
}

impl Reuse {
    pub(super) fn plan(page: &Page, pics: &[PdfImageHandle<'_>], work: &Work) -> Self {
        let mut extra = work.extra_pixels;
        let mut result = Self::default();
        for h in pics {
            let Some(id) = h.object_ref() else { continue };
            let window = page.window(h);
            if h.has_mask() || window == Window::Hidden {
                continue;
            }
            let k = (id, Direction::of(h.placement(), 0).0);
            if let Some(previous) = result.windows.get_mut(&k) {
                if window != *previous {
                    extra = extra.saturating_add(u64::from(h.width) * u64::from(h.height));
                    if window.contains(*previous) {
                        *previous = window;
                    }
                }
            } else {
                result.windows.insert(k, window);
            }
        }
        if extra <= EXTRA_PIXELS {
            return Self::default();
        }
        for h in pics {
            let Some(id) = h.object_ref() else { continue };
            let k = (id, Direction::of(h.placement(), 0).0);
            if let Some(&w) = result.windows.get(&k)
                && (!w.contains(page.window(h)) || !h.self_colored())
            {
                result.windows.remove(&k);
            }
        }
        result
    }

    pub(super) fn window(&self, h: &PdfImageHandle<'_>, actual: Window) -> Window {
        let Some(id) = h.object_ref() else {
            return actual;
        };
        self.windows
            .get(&(id, Direction::of(h.placement(), 0).0))
            .copied()
            .unwrap_or(actual)
    }
}

impl Page {
    pub(super) fn window(&self, h: &PdfImageHandle<'_>) -> Window {
        let Some(p) = self
            .placements
            .get(h.paint_order)
            .filter(|p| p.id == h.object_ref() && p.state.matrix == h.placement())
        else {
            return self.bounds.map_or(Window::Whole, |r| Window::of(h, r));
        };
        if p.covered || (h.has_mask() && (p.hidden || p.state.opacity == 0)) {
            return Window::Hidden;
        }
        p.state.clip.map_or(Window::Hidden, |r| Window::of(h, r))
    }

    pub(super) fn read(pdf: &PdfDocument, page: usize) -> Self {
        let mut result = Self::default();
        let Ok(bytes) = pdf.cached_page_content(page) else {
            return result;
        };
        let Ok(resources) = pdf.get_page_resources(page) else {
            return result;
        };
        let Ok((x, y, r, t)) = pdf.get_page_visible_box(page) else {
            return result;
        };
        result.bounds = Some(Rect::from_points(x, y, r, t));
        let mut walk = Walk {
            pdf,
            off: compute_default_off_ocgs(pdf),
            streams: None,
            forms: Vec::new(),
            paper: VecDeque::new(),
            remaining: 64 << 20,
            draws: 4096,
            cover_checks: 1 << 20,
            page: &mut result,
        };
        let initial = State {
            matrix: Matrix::identity(),
            fill: Some([0; 3]),
            channels: Some(1),
            opaque: true,
            opacity: 255,
            soft_mask: false,
            clip: Some(Rect::from_points(x, y, r, t)),
            complex_clip: false,
            solid_alpha: true,
        };
        // A broken neighbour or the end of the inspection budget cannot
        // invalidate earlier paint. Unmatched handles use an unknown ground.
        let _ = walk.draw(&bytes, &resources, initial, false);
        result
    }

    pub(super) fn colors(&self, h: &PdfImageHandle<'_>) -> Option<Paint> {
        let placement = self
            .placements
            .get(h.paint_order)
            .filter(|p| p.id == h.object_ref());
        if placement.is_some_and(|p| p.hidden || p.state.opacity == 0) {
            return None;
        }
        // Optional-content filtering already ran on the handles. A later
        // failure to establish the colour must not expose unmasked samples.
        // Use the PDF's initial black paint and unknown paper in that case.
        let ink = placement.and_then(|p| p.state.fill);
        Some(Paint {
            ground: placement.and_then(|p| if ink.is_some() { p.ground } else { None }),
            ink: ink.unwrap_or([0; 3]),
            opacity: placement.map_or(255, |p| p.state.opacity),
            soft_mask: placement.is_some_and(|p| p.state.soft_mask),
        })
    }

    #[cfg(test)]
    fn paint(
        &self,
        h: &PdfImageHandle<'_>,
        pixels: u64,
        bytes: usize,
    ) -> Result<Option<image::DynamicImage>, String> {
        self.colors(h)
            .map(|c| c.paint(h, pixels, bytes))
            .transpose()
    }
}

impl Paint {
    pub(super) fn paint(
        &self,
        h: &PdfImageHandle<'_>,
        pixels: u64,
        bytes: usize,
    ) -> Result<image::DynamicImage, String> {
        h.painted(
            self.ground,
            Some(self.ink),
            self.opacity,
            self.soft_mask,
            pixels,
            bytes,
        )
        .map_err(|e| e.to_string())
    }
}

struct Walk<'a, 'b> {
    pdf: &'a PdfDocument,
    off: HashSet<String>,
    streams: Option<Update<'a>>,
    forms: Vec<ObjectRef>,
    // Bounded history keeps lookup linear even on pages with many rectangles.
    // Eviction can only turn a known ground into an unknown one.
    paper: VecDeque<(Rect, Option<Color>)>,
    remaining: usize,
    draws: usize,
    cover_checks: usize,
    page: &'b mut Page,
}

impl Walk<'_, '_> {
    // Only a later opaque page rectangle covering a whole placement
    // qualifies. An enclosing group can change opacity, blend or soft mask
    // after a form has finished, so a form's own fills do not qualify.
    fn cover(&mut self, rect: Rect) {
        if !self.forms.is_empty() {
            return;
        }
        for p in self.page.placements.iter_mut().rev() {
            if self.cover_checks == 0 {
                break;
            }
            self.cover_checks -= 1;
            if !p.covered
                && p.state
                    .rectangle(0., 0., 1., 1.)
                    .is_some_and(|r| rect.contains_rect(&r))
            {
                p.covered = true;
            }
        }
    }

    fn forget(&mut self, area: Option<Rect>) {
        if let Some(rect) = area {
            self.remember(rect, None);
        } else {
            self.paper.clear();
        }
    }
    fn remember(&mut self, rect: Rect, fill: Option<Color>) {
        if self.paper.len() == 64 {
            self.paper.pop_front();
        }
        self.paper.push_back((rect, fill));
    }

    fn image(&mut self, id: Option<ObjectRef>, s: State, hidden: bool) {
        let rect = s.rectangle(0., 0., 1., 1.);
        let paper = rect.and_then(|area| {
            self.paper
                .iter()
                .rev()
                .find(|(r, _)| r.intersects(&area))
                .and_then(|(r, c)| if r.contains_rect(&area) { *c } else { None })
        });
        self.page.placements.push(Placement {
            id,
            ground: paper,
            state: s,
            hidden,
            covered: false,
        });
        if !hidden {
            let mut footprint = Path::default();
            footprint.add_rect(s, 0., 0., 1., 1.);
            self.forget(footprint.bounds.filter(|_| !footprint.unknown));
        }
    }

    fn draw(&mut self, bytes: &[u8], resources: &Object, mut s: State, hidden: bool) -> Option<()> {
        use Operator::*;
        // A page can repeat a tiny form exponentially. Charge each invocation
        // and bound operator storage before building even the first vector.
        // Every operator contains at least one letter or quote. This upper
        // bound includes operands, which can only make us give up earlier.
        let potential = bytes
            .iter()
            .filter(|b| b.is_ascii_alphabetic() || matches!(b, b'\'' | b'"'))
            .take(131073)
            .count();
        if potential > 131072 || bytes.len() > 4 << 20 {
            return None;
        }
        self.remaining = self
            .remaining
            .checked_sub(bytes.len() + potential * std::mem::size_of::<Operator>())?;
        let resource = |name: &str| {
            resources
                .as_dict()?
                .get(name)
                .and_then(|o| self.pdf.resolve_object(o).ok())
        };
        let objects = resource("XObject");
        let states = resource("ExtGState");
        let spaces = resource("ColorSpace");
        let mut stack = Vec::new();
        let mut marks = Vec::new();
        let mut path = Path::default();
        let mut clipping = false;
        for op in parse_content_stream(bytes).ok()? {
            let shut = hidden || marks.last() == Some(&true);
            match op {
                BeginMarkedContentDict { tag, properties } => marks.push(
                    shut || (tag == "OC"
                        && resolve_and_check_ocg_excluded(
                            &properties,
                            Some(resources),
                            Some(self.pdf),
                            &self.off,
                        )),
                ),
                BeginMarkedContent { .. } => marks.push(shut),
                EndMarkedContent => {
                    marks.pop();
                }
                SaveState => stack.push(s),
                RestoreState => {
                    if let Some(old) = stack.pop() {
                        s = old
                    }
                }
                Cm { a, b, c, d, e, f } => {
                    s.matrix = Matrix { a, b, c, d, e, f }.multiply(&s.matrix)
                }
                SetFillRgb { r, g, b } => s.ink(&[r, g, b]),
                SetFillGray { gray } => s.ink(&[gray]),
                SetFillCmyk { c, m, y, k } => s.ink(&[c, m, y, k]),
                SetFillColor { components }
                | SetFillColorN {
                    components,
                    name: None,
                } => {
                    s.fill = if s.channels == Some(components.len()) {
                        color(&components)
                    } else {
                        None
                    }
                }
                SetFillColorSpace { name } => {
                    s.channels = channels(self.pdf, spaces.as_ref(), &name);
                    s.fill = s.channels.map(|_| [0; 3]);
                }
                SetFillColorN { .. } => s.fill = None,
                SetExtGState { dict_name } => {
                    if let Some(gs) = states
                        .as_ref()
                        .and_then(Object::as_dict)
                        .and_then(|d| d.get(&dict_name))
                        .and_then(|o| self.pdf.resolve_object(o).ok())
                        && let Some(d) = gs.as_dict()
                    {
                        if let Some(v) = d.get("ca") {
                            let v = self.pdf.resolve_object(v).ok()?;
                            let alpha = v.as_real().or_else(|| v.as_integer().map(|n| n as f64))?;
                            s.opacity = component(alpha as f32);
                            s.solid_alpha = alpha == 1.;
                        }
                        if let Some(v) = d.get("SMask") {
                            s.soft_mask =
                                self.pdf.resolve_object(v).ok()?.as_name() != Some("None");
                        }
                        if let Some(v) = d.get("BM") {
                            s.opaque = matches!(v.as_name(), Some("Normal" | "Compatible"));
                        }
                    }
                }
                Rectangle {
                    x,
                    y,
                    width,
                    height,
                } => path.add_rect(s, x, y, width, height),
                MoveTo { x, y } | LineTo { x, y } => path.point(s.matrix, x, y),
                CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => {
                    for (x, y) in [(x1, y1), (x2, y2), (x3, y3)] {
                        path.point(s.matrix, x, y);
                    }
                }
                CurveToV { x2, y2, x3, y3 }
                | CurveToY {
                    x1: x2,
                    y1: y2,
                    x3,
                    y3,
                } => {
                    path.point(s.matrix, x2, y2);
                    path.point(s.matrix, x3, y3);
                }
                PaintShading { .. } if !shut => self.forget(s.clip),
                Tr { render: 4..=7 } => s.complex_clip = true,
                ClipNonZero | ClipEvenOdd => clipping = true,
                Fill
                | FillEvenOdd
                | FillStroke
                | FillStrokeEvenOdd
                | CloseFillStroke
                | CloseFillStrokeEvenOdd
                | Stroke
                | CloseAndStroke
                | EndPath => {
                    let rect = path.bounds.and_then(|r| s.clip?.intersection(&r));
                    if !shut && !matches!(op, Stroke | CloseAndStroke | EndPath) {
                        if path.unknown || path.bounds.is_none() || s.clip.is_none() {
                            self.forget(None);
                        } else if let Some(r) = rect {
                            let solid = path.rectangle
                                && s.opaque
                                && s.solid_alpha
                                && !s.soft_mask
                                && !s.complex_clip
                                && s.fill.is_some();
                            if solid {
                                self.cover(r);
                            }
                            self.remember(r, if solid { s.fill } else { None });
                        }
                    }
                    if clipping && path.bounds.is_some() {
                        s.intersect(path.bounds.filter(|_| path.rectangle));
                    }
                    path = Path::default();
                    clipping = false;
                }
                Do { name } => {
                    self.draws = self.draws.checked_sub(1)?;
                    let Some(id) = objects
                        .as_ref()
                        .and_then(Object::as_dict)
                        .and_then(|d| d.get(&name))
                        .and_then(Object::as_reference)
                    else {
                        continue;
                    };
                    let Ok(object) = self.pdf.load_object(id) else {
                        continue;
                    };
                    let Some(d) = object.as_dict() else { continue };
                    let off = shut
                        || d.get("OC")
                            .is_some_and(|o| annotation_is_excluded(o, self.pdf, &self.off));
                    match d.get("Subtype").and_then(Object::as_name) {
                        Some("Image") => {
                            if ["Width", "Height"].iter().all(|k| {
                                d.get(*k)
                                    .and_then(|o| self.pdf.resolve_object(o).ok())
                                    .and_then(|v| v.as_integer())
                                    .is_some_and(|v| v > 0)
                            }) {
                                self.image(Some(id), s, off);
                            }
                        }
                        Some("Form") if self.forms.len() < 100 && !self.forms.contains(&id) => {
                            let mut local = s;
                            if let Some(m) = d.get("Matrix") {
                                let [a, b, c, d, e, f] =
                                    numbers(&self.pdf.resolve_object(m).ok()?)?;
                                local.matrix = Matrix { a, b, c, d, e, f }.multiply(&s.matrix);
                            }
                            if let Some(b) = d.get("BBox") {
                                let [x, y, r, t] = numbers(&self.pdf.resolve_object(b).ok()?)?;
                                local.intersect(local.rectangle(x, y, r - x, t - y));
                            }
                            let own = d
                                .get("Resources")
                                .map(|o| self.pdf.resolve_object(o))
                                .transpose()
                                .ok()?;
                            if self.streams.is_none() {
                                self.streams = Update::new(self.pdf);
                            }
                            let Object::Stream { data, .. } = &object else {
                                return None;
                            };
                            let data = self.streams.as_ref()?.decrypted(Some(id), data)?;
                            let cap = self.remaining.min(4 << 20);
                            let filter = match d.get("Filter") {
                                Some(Object::Array(v)) if v.len() == 1 => v.first(),
                                v => v,
                            };
                            let data = match filter {
                                Some(f)
                                    if matches!(f.as_name(), Some("FlateDecode" | "Fl"))
                                        && d.get("DecodeParms").is_none_or(|v| {
                                            let entry =
                                                v.as_array().and_then(|a| a.first()).unwrap_or(v);
                                            entry.is_null()
                                                || entry.as_dict().is_some_and(|p| {
                                                    p.get("Predictor")
                                                        .and_then(Object::as_integer)
                                                        .unwrap_or(1)
                                                        == 1
                                                })
                                        }) =>
                                {
                                    FlateDecoder::with_limit(cap as u64 + 1)
                                        .decode(&data)
                                        .ok()?
                                        .into()
                                }
                                None if data.len() <= cap => data,
                                _ => return None,
                            };
                            self.forms.push(id);
                            self.draw(&data, own.as_ref().unwrap_or(resources), local, off)?;
                            self.forms.pop();
                        }
                        _ => {}
                    }
                }
                InlineImage { .. } => {
                    self.draws = self.draws.checked_sub(1)?;
                    self.image(None, s, shut);
                }
                _ => {}
            }
        }
        Some(())
    }
}

// Neighbouring bands on the page can be painted out of order. Work in image
// coordinates, where the top edge is y=1 and the bottom is y=0. Both edges
// and the pitch of a source row must agree, including on a rotated page.
fn follows(a: &PdfImageHandle<'_>, b: &PdfImageHandle<'_>) -> bool {
    if a.width < 48
        || a.width != b.width
        || a.height >= a.width
        || b.height >= b.width
        || a.has_mask() != b.has_mask()
        || (a.height.max(b.height) >= 20
            && (a.color_space != b.color_space
                || a.indexed_base() != b.indexed_base()
                || a.bits_per_component != b.bits_per_component))
    {
        return false;
    }
    let (m, n) = (a.placement(), b.placement());
    // Preserve the existing half-point allowance for coordinate rounding
    // and intentional overlap. Independently paletted bands all reach the
    // canvas in RGB. A change of direction or pitch is a different grid.
    let tolerance = 0.5;
    if m.c.hypot(m.d) == 0. || m.a.hypot(m.b) == 0. || Direction::of(m, 0) != Direction::of(n, 0) {
        return false;
    }
    let close = |x: f32, y: f32| x.hypot(y) < tolerance;
    let scale = b.height as f32 / a.height as f32;
    // A repeated picture at one position is never a neighbouring strip,
    // even when reduced to a fraction of a point.
    let advance = (m.e - n.e) * m.c + (m.f - n.f) * m.d;
    advance > 0.
        && close(m.a - n.a, m.b - n.b)
        && close(m.c * scale - n.c, m.d * scale - n.d)
        && close(m.e - n.e - n.c, m.f - n.f - n.d)
        && close(m.e + m.a - n.e - n.a - n.c, m.f + m.b - n.f - n.b - n.d)
}

// The second column of the image matrix points from the bottom to the
// top of the image. Sort along it, even for a mirror or quarter turn.
fn sort_bands(pics: &mut [PdfImageHandle<'_>]) {
    let axes = |p: &PdfImageHandle<'_>| {
        let m = p.placement();
        let (line, along) = if m.c.abs() > m.d.abs() {
            (m.f, -m.e * m.c.signum())
        } else {
            (m.e, -m.f * m.d.signum())
        };
        (p.width, Direction::of(m, 0).0, line.round(), along)
    };
    pics.sort_by(|a, b| {
        let x = axes(a);
        let y = axes(b);
        x.0.cmp(&y.0)
            .then(x.1.cmp(&y.1))
            .then(x.2.total_cmp(&y.2))
            .then(x.3.total_cmp(&y.3))
    });
}

fn run(pics: &[PdfImageHandle<'_>]) -> usize {
    1 + pics
        .windows(2)
        .take_while(|pair| follows(&pair[0], &pair[1]))
        .count()
}

// Sort by geometry only to find neighbours. Deliver each group at the
// first of its paint operators, preserving the order of unrelated pictures.
// All parts of a split drawing retain the same index for one failure notice.
pub(super) type Group = (std::ops::Range<usize>, Option<usize>, usize);

pub(super) fn groups(pics: &mut [PdfImageHandle<'_>], limit: u64) -> VecDeque<Group> {
    let mut result = Vec::new();
    let mut at = 0;
    let mut order = std::collections::HashMap::new();
    for grid in super::tiles::grids(pics, limit) {
        let start = at;
        for index in grid.cells {
            order.insert(pics[index].paint_order, at);
            at += 1;
        }
        result.push((start..at, None, grid.columns));
    }
    if at > 0 {
        pics.sort_by_cached_key(|pic| order.get(&pic.paint_order).copied().unwrap_or(usize::MAX));
    }
    sort_bands(&mut pics[at..]);
    while at < pics.len() {
        let count = run(&pics[at..]);
        let end = at + count;
        // Split *between* bands before either decoder or canvas is opened.
        // A scan can exceed the per-picture limit while every strip fits.
        let mut start = at;
        let mut area = 0u64;
        let mut width = None;
        for (i, p) in pics[at..end].iter().enumerate() {
            let (w, rows, _) = if count > 1 {
                doctwill_core::quietly(|| p.painted_size())
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or((p.width, p.height, None))
            } else {
                (p.width, p.height, None)
            };
            let n = u64::from(w) * u64::from(rows);
            if at + i > start && (area.saturating_add(n) > limit || width != Some(w)) {
                result.push((start..at + i, Some(at), 1));
                start = at + i;
                area = 0;
            }
            width = Some(w);
            area = area.saturating_add(n);
        }
        result.push((start..end, (start != at).then_some(at), 1));
        at = end;
    }
    result.sort_by_cached_key(|(range, _, _)| {
        pics[range.clone()].iter().map(|h| h.paint_order).min()
    });
    result.into()
}

/// Picture placements covered by the page's own text. A scanner may store
/// its page as narrow strips or tiles. Judge them together, independently
/// of figures drawn on the page. A line crossing an edge only contributes
/// the fraction of its letters inside that edge.
pub(super) fn scans(
    pics: &mut [PdfImageHandle<'_>],
    spans: &[doctwill_pdf::layout::TextSpan],
    page: Rect,
) -> HashSet<usize> {
    let areas: Vec<_> = spans
        .iter()
        .filter_map(|s| {
            let rect = s.page_bbox();
            let n = s.text.chars().filter(|c| !c.is_whitespace()).count();
            (n > 0 && rect.intersects(&page)).then_some((rect, n))
        })
        .collect();
    let total: usize = areas.iter().map(|(_, n)| n).sum();
    let density = total as f32 / page.area().max(1.);
    let mut covered = HashSet::new();
    let mut remaining = 2_000_000usize;
    for (range, _, _) in groups(pics, u64::MAX) {
        let parts = &pics[range];
        let area = parts.iter().map(|p| p.bbox).reduce(|a, b| a.union(&b));
        let Some(area) = area.and_then(|rect| rect.intersection(&page)) else {
            continue;
        };
        // Never turn the tail of a very complex page into unbounded OCR
        // requests. When the comparison limit is reached, keep the original
        // treatment of a page whose pictures fill the sheet.
        let needed = (0.5 * density * area.area()).max(20.);
        let mut over = 0.0;
        for (rect, n) in &areas {
            if remaining == 0 {
                break;
            }
            remaining -= 1;
            if let Some(shared) = area.intersection(rect) {
                over += *n as f32 * (shared.area() / rect.area().max(0.01)).min(1.);
                if over >= needed {
                    break;
                }
            }
        }
        if over >= needed || remaining == 0 {
            covered.extend(parts.iter().map(|p| p.paint_order));
        }
    }
    pics.sort_by_key(|p| p.paint_order);
    covered
}

pub(super) fn group_key(
    group: &[PdfImageHandle<'_>],
    columns: usize,
    direction: Direction,
    page: &Page,
) -> Option<String> {
    let mut refs = Vec::with_capacity(group.len());
    for pic in group {
        if pic.has_mask() || !pic.self_colored() {
            return None;
        }
        refs.push((pic.object_ref()?, page.window(pic)));
    }
    Some(format!("pdf:bands:{}:{columns}:{refs:?}", direction.0))
}

pub(super) fn assemble(
    group: &[PdfImageHandle<'_>],
    columns: usize,
    page: &Page,
    limits: doctwill_core::Limits,
    work: &mut Work,
    extract: bool,
) -> Result<Option<image::DynamicImage>, String> {
    let (mut width, mut height) = (0u32, 0u32);
    let mut widths = Vec::with_capacity(columns);
    let mut rows = Vec::new();
    for row in group.chunks(columns) {
        let mut high = 0;
        for (col, h) in row.iter().enumerate() {
            let (w, n, _) = h.painted_size().map_err(|e| e.to_string())?;
            if rows.is_empty() {
                widths.push(w);
                width = width.checked_add(w).ok_or("PDF tile width overflow")?;
            }
            if w != widths[col] || (col > 0 && n != high) {
                return Err("PDF strips have incompatible masks".into());
            }
            high = n;
        }
        rows.push(high);
        height = height
            .checked_add(high)
            .ok_or("PDF strip height overflow")?;
    }
    if u64::from(width) * u64::from(height) > limits.max_pixels.min(32_000_000) {
        return Err(format!("exceeded max_pixels ({})", limits.max_pixels));
    }
    if !extract && (width < 48 || height < 20) {
        return Ok(None);
    }
    let mut canvas = image::RgbImage::from_pixel(width, height, image::Rgb([255; 3]));
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    let (mut x, mut y) = (0, 0);
    for (i, h) in group.iter().enumerate() {
        let (row, col) = (i / columns, i % columns);
        if col == 0 {
            x = 0;
            if row > 0 {
                y += rows[row - 1];
            }
        } else {
            x += widths[col - 1];
        }
        let window = page.window(h);
        if window == Window::Hidden {
            // Keep the row positions, even when a clip hides a middle
            // strip completely. Do not open the hidden strip's stream.
            continue;
        }
        if window != Window::Whole {
            let (w, rows, _) = h.painted_size().map_err(|e| e.to_string())?;
            if !work.allow_crop(h, w, rows) {
                return Err("PDF crop exceeds decoder work budget".into());
            }
        }
        let im = if h.has_mask() {
            let (w, rows, mask) = h.painted_size().map_err(|e| e.to_string())?;
            if !work.enlarge(
                mask,
                u64::from(h.width) * u64::from(h.height),
                u64::from(w) * u64::from(rows),
            ) {
                return Err("PDF shared mask enlargement exceeds decoder work budget".into());
            }
            let Some(ink) = page.colors(h) else {
                return Ok(None);
            };
            ink.paint(h, limits.max_pixels, limits.max_media_bytes)?
        } else {
            h.decoded_pixels(limits.max_pixels, limits.max_media_bytes)
                .map_err(|_| "image strip could not be read".to_owned())?
        };
        if im.width() != widths[col] || im.height() != rows[row] {
            return Err("PDF strip differs from declared dimensions".into());
        }
        let (dx, dy, w, visible) = window.pixels(im.width(), im.height());
        let x = x + dx;
        left = left.min(x);
        right = right.max(x + w);
        top = top.min(y + dy);
        bottom = bottom.max(y + dy + visible);
        image::imageops::replace(
            &mut canvas,
            &window.crop(im).into_rgb8(),
            i64::from(x),
            i64::from(y + dy),
        );
    }
    if right <= left || bottom <= top {
        return Ok(None);
    }
    if (left, top, right, bottom) != (0, 0, width, height) {
        canvas =
            image::imageops::crop_imm(&canvas, left, top, right - left, bottom - top).to_image();
    }
    Ok(Some(canvas.into()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn layers_of_a_strip_join_only_with_matching_pitch_and_edges() {
        let cases = [
            (
                "q 160 0 0 16 8 32 cm /A Do Q q 160 0 0 16 8 16 cm /B Do Q",
                2,
                false,
            ),
            (
                "q 160 0 0 16 8 16 cm /B Do Q q 160 0 0 16 8 32 cm /A Do Q",
                2,
                true,
            ),
            (
                "q 0 160 -16 0 24 10 cm /A Do Q q 0 160 -16 0 40 10 cm /B Do Q",
                2,
                false,
            ),
            (
                "q 160 0 0 -16 8 16 cm /A Do Q q 160 0 0 -16 8 32 cm /B Do Q",
                2,
                false,
            ),
            (
                "q 160 0 0 16 8 32 cm /A Do Q q 160 0 0 16 8 15 cm /B Do Q",
                1,
                false,
            ),
            (
                "q 160 0 0 16 8 32 cm /A Do Q q -160 0 0 16 168 16 cm /B Do Q",
                1,
                false,
            ),
            (
                "q 160 0 0 16 8 32 cm /A Do Q q 160 0 0 8 8 24 cm /B Do Q",
                1,
                false,
            ),
            (
                "q 160 0 0 16 8 32 cm /A Do Q q 160 0 0 16 8 16 cm /C Do Q",
                2,
                false,
            ),
        ];
        for (draw, expected, reverse) in cases {
            let spec = "/Width 160/Height 16/BitsPerComponent 8/ColorSpace/DeviceGray";
            let pdf = pages(
                &[(
                    "/Resources<</XObject<</A 3 0 R/B 4 0 R/C 5 0 R>>>>".into(),
                    draw.into(),
                )],
                &[
                    image(spec, &"24".repeat(2560)),
                    image(spec, &"FA".repeat(2560)),
                    image(&format!("{spec}/Decode[1 0]"), &"AA".repeat(2560)),
                ],
            );
            let mut handles = pdf.page_image_handles(0).unwrap();
            sort_bands(&mut handles);
            assert_eq!(run(&handles), expected, "{draw}");
            if expected == 2 {
                assert_eq!(handles[0].paint_order, usize::from(reverse));
                let page = Page::read(&pdf, 0);
                let mut work = Work::default();
                let im = assemble(&handles, 1, &page, Default::default(), &mut work, false)
                    .unwrap()
                    .unwrap()
                    .into_rgb8();
                assert_eq!(im.dimensions(), (160, 32));
                assert_eq!(im[(0, 0)].0, [36; 3]);
                let limits = doctwill_core::Limits {
                    max_pixels: 5119,
                    ..Default::default()
                };
                assert!(assemble(&handles, 1, &page, limits, &mut work, false).is_err());
                let parts = groups(&mut handles, 5119);
                assert_eq!(parts.len(), 2);
                assert!(parts.iter().all(|(range, split, cols)| *split == Some(0)
                    && range.len() == 1
                    && *cols == 1));
            }
        }
    }

    use super::*;
    use crate::pdf_update::sample::{pages, stream};

    fn image(entries: &str, hex: &str) -> String {
        stream(
            &format!("/Type/XObject/Subtype/Image/Filter/ASCIIHexDecode{entries}"),
            &format!("{hex}>"),
        )
    }

    fn example(base: &str, data: &str, mask: &str, alpha: &str, ground: &str) -> PdfDocument {
        pages(
            &[(
                "/Resources<</XObject<</A 3 0 R>>>>".into(),
                format!("{ground} q 40 0 0 16 11 12 cm /A Do Q"),
            )],
            &[image(base, data), image(mask, alpha)],
        )
    }

    const RGB: &str = "/Width 2/Height 1/BitsPerComponent 8/ColorSpace/DeviceRGB/SMask 4 0 R";
    const ALPHA: &str = "/Width 2/Height 1/BitsPerComponent 8/ColorSpace/DeviceGray";

    fn samples(draw: &str, crop: &str) -> Vec<Vec<u8>> {
        let pdf = pages(
            &[(
                format!(
                    "{crop}/Resources<</XObject<</A 3 0 R/F 4 0 R/G 5 0 R>>/ExtGState<</Half<</ca .5>>/Blend<</BM/Multiply>>>>>>"
                ),
                draw.into(),
            )],
            &[
                image(
                    "/Width 4/Height 2/BitsPerComponent 8/ColorSpace/DeviceGray",
                    "0102030405060708",
                ),
                stream("/Subtype/Form/BBox[0 0 2 2]", "4 0 0 2 0 0 cm /A Do"),
                stream(
                    "/Subtype/Form/BBox[0 0 40 40]/Group<</S/Transparency>>/Resources<</ExtGState<</One<</ca 1>>>>>>",
                    "/One gs 1 g 0 0 40 40 re f",
                ),
            ],
        );
        let page = Page::read(&pdf, 0);
        pdf.page_image_handles(0)
            .unwrap()
            .iter()
            .filter_map(|h| {
                let window = page.window(h);
                (window != Window::Hidden).then(|| {
                    window
                        .crop(h.decoded_pixels(8, 64).unwrap())
                        .into_luma8()
                        .into_raw()
                })
            })
            .collect()
    }

    #[test]
    fn a_crop_below_the_floor_keeps_visible_ink_and_discards_hidden_samples() {
        let mut rgb = image::RgbImage::from_pixel(256, 24, image::Rgb([31, 74, 86]));
        for (x, y, pixel) in rgb.enumerate_pixels_mut() {
            if y < 6 {
                *pixel = image::Rgb([8, 9, 10]);
            } else if x == 0 {
                *pixel = image::Rgb([255; 3]);
            }
        }
        let window = Window::Part([0., 0.25, 1., 1.]);
        let out = window.picture(rgb.into(), Direction(0)).into_rgb8();
        assert_eq!(out.dimensions(), (256, 24));
        assert_eq!(out[(10, 0)].0, [31, 74, 86]);
        assert_eq!(out[(0, 6)].0, [255; 3]);
        assert!(out.pixels().all(|p| p.0 != [8, 9, 10]));
    }

    #[test]
    fn costly_repeats_can_share_an_actual_superset_but_not_bridge_a_hole() {
        let draw = |x, w| format!("q {x} 0 {w} 40 re W n 100 0 0 40 0 0 cm /A Do Q ");
        let spec = "/Width 100/Height 40/BitsPerComponent 8/ColorSpace/DeviceGray";
        for (content, share) in [
            (draw(0, 10) + &draw(0, 50), true),
            (draw(0, 10) + &draw(80, 20), false),
            (draw(0, 10) + &draw(80, 20) + &draw(0, 100), true),
        ] {
            let pdf = pages(
                &[("/Resources<</XObject<</A 3 0 R>>>>".into(), content)],
                &[image(spec, "00")],
            );
            let page = Page::read(&pdf, 0);
            let handles = pdf.page_image_handles(0).unwrap();
            let work = Work {
                extra_pixels: EXTRA_PIXELS,
                ..Work::default()
            };
            let reuse = Reuse::plan(&page, &handles, &work);
            let windows: Vec<_> = handles
                .iter()
                .map(|h| reuse.window(h, page.window(h)))
                .collect();
            assert_eq!(windows[0] == windows[1], share);
            for (w, h) in windows.iter().zip(&handles) {
                assert!(w.contains(page.window(h)));
                assert!(handles.iter().any(|other| page.window(other) == *w));
            }
        }
    }

    #[test]
    fn a_plain_clip_keeps_the_right_samples_across_forms_and_restores() {
        let draw = "q 4 0 0 2 10 10 cm /A Do Q";
        for prefix in [
            "0 0 10 20 re W n",
            "10 12 20 8 re W* n",
            "10 10 2 2 re W n 12 10 2 2 re W n",
            "10 10 0 2 re W n",
        ] {
            assert!(
                samples(&format!("{prefix} {draw}"), "").is_empty(),
                "{prefix}"
            );
        }
        assert!(samples("4 0 0 2 10 -40 cm /A Do", "").is_empty());
        assert!(samples(draw, "/CropBox[0 20 30 50]").is_empty());
        assert_eq!(samples(draw, "/CropBox[0 0 12 50]"), [vec![1, 2, 5, 6]]);
        assert_eq!(samples("1 0 0 1 10 10 cm /F Do", ""), [vec![1, 2, 5, 6]]);
        assert_eq!(
            samples(&format!("q 10 10 2 2 re W n {draw} Q {draw}"), ""),
            [vec![1, 2, 5, 6], vec![1, 2, 3, 4, 5, 6, 7, 8]]
        );
        assert_eq!(
            samples("10 10 2 2 re W n -4 0 0 2 14 10 cm /A Do", ""),
            [vec![3, 4, 7, 8]]
        );
        assert_eq!(
            samples("10 10 1 4 re W n 0 4 -2 0 12 10 cm /A Do", ""),
            [vec![1, 2, 3, 4]]
        );
    }

    #[test]
    fn only_an_unambiguous_later_rectangle_can_cover_a_whole_placement() {
        let draw = "q 4 0 0 2 10 10 cm /A Do Q";
        assert!(samples(&format!("{draw} 1 g 0 0 40 40 re f"), "").is_empty());
        for (before, after) in [
            ("1 g 0 0 40 40 re f", ""),
            ("W n", ""),
            ("0 0 4 4 re n W n", ""),
            ("", "/Half gs 1 g 0 0 40 40 re f"),
            ("", "/Half gs /G Do"),
            ("", "/Blend gs 1 g 0 0 40 40 re f"),
            ("", "0 0 1 1 re W n 1 g 0 0 40 40 re f"),
            ("", "0 0 m 40 0 l 40 40 l h W n 1 g 0 0 40 40 re f"),
            ("", "1 g 12 10 2 2 re f"),
        ] {
            assert_eq!(
                samples(&format!("{before} {draw} {after}"), ""),
                [vec![1, 2, 3, 4, 5, 6, 7, 8]]
            );
        }
    }

    #[test]
    fn covered_strip_does_not_break_the_visible_drawing() {
        let spec = "/Width 160/Height 16/BitsPerComponent 8/ColorSpace/DeviceGray";
        let pdf = pages(&[(
            "/Resources<</XObject<</A 3 0 R/B 4 0 R>>>>".into(),
            "q 160 0 0 16 8 32 cm /A Do Q q 160 0 0 16 8 16 cm /B Do Q q 160 0 0 16 8 0 cm /A Do Q 1 g 8 16 160 16 re f".into()
        )], &[image(spec, &"24".repeat(2560)),image(spec, "00")]);
        let page = Page::read(&pdf, 0);
        let h = pdf.page_image_handles(0).unwrap();
        let result = assemble(
            &h,
            1,
            &page,
            Default::default(),
            &mut Work::default(),
            false,
        )
        .unwrap()
        .unwrap()
        .into_luma8();
        assert_eq!(result.dimensions(), (160, 48));
        assert_eq!(result[(0, 0)].0, [36]);
        assert_eq!(result[(0, 16)].0, [255]);
        assert_eq!(result[(0, 32)].0, [36]);
    }

    #[test]
    fn all_eight_directions_and_page_turn_keep_the_exact_samples() {
        // Values are laid out 1 2 3 above 4 5 6 in the stored image.
        let directions = [
            ("3 0 0 2", [1, 2, 3, 4, 5, 6]),
            ("0 -3 2 0", [4, 1, 5, 2, 6, 3]),
            ("-3 0 0 -2", [6, 5, 4, 3, 2, 1]),
            ("0 3 -2 0", [3, 6, 2, 5, 1, 4]),
            ("3 0 0 -2", [4, 5, 6, 1, 2, 3]),
            ("0 -3 -2 0", [1, 4, 2, 5, 3, 6]),
            ("-3 0 0 2", [3, 2, 1, 6, 5, 4]),
            ("0 3 2 0", [6, 3, 5, 2, 4, 1]),
        ];
        for angle in [0, 90, 180, 270] {
            let content = directions
                .iter()
                .map(|(m, _)| format!("q {m} 30 50 cm /A Do Q "))
                .collect();
            let pdf = pages(
                &[(
                    format!("/Rotate {angle}/Resources<</XObject<</A 3 0 R>>>>"),
                    content,
                )],
                &[image(
                    "/Width 3/Height 2/BitsPerComponent 8/ColorSpace/DeviceGray",
                    "010203040506",
                )],
            );
            let handles = pdf.page_image_handles(0).unwrap();
            let mut work = Work::default();
            let mut keys = HashSet::new();
            assert_eq!(handles.len(), 8);
            for (i, pic) in handles.iter().enumerate() {
                let turn = direction(pic, pdf.get_page_rotation(0).unwrap(), Matrix::identity());
                let decoded = pic.decoded_pixels(6, 64).unwrap();
                let expected = i / 4 * 4 + (i + angle / 90) % 4;
                let painted = turn.apply(decoded).into_luma8();
                assert_eq!(painted.as_raw(), &directions[expected].1, "{i}, {angle}");
                assert_eq!(
                    painted.dimensions(),
                    if expected % 2 == 0 { (3, 2) } else { (2, 3) }
                );
                let mut colors = Page::default().colors(pic).unwrap();
                keys.insert(work.key(pic.object_ref().unwrap(), &mut colors, turn));
            }
            assert_eq!(keys.len(), 8);
        }
    }

    #[test]
    fn form_matrix_acts_before_parent_mirror_and_page_rotation() {
        let pdf = pages(
            &[(
                "/Rotate 90/Resources<</XObject<</F 3 0 R>>>>".into(),
                "q -1 0 0 1 100 0 cm /F Do Q".into(),
            )],
            &[
                stream(
                    "/Subtype/Form/BBox[0 0 100 100]/Matrix[0 1 -1 0 100 0]/Resources<</XObject<</G 4 0 R>>>>",
                    "/G Do",
                ),
                stream(
                    "/Subtype/Form/BBox[0 0 100 100]/Resources<</XObject<</A 5 0 R>>>>",
                    "3 0 0 2 10 10 cm /A Do",
                ),
                image(
                    "/Width 3/Height 2/BitsPerComponent 8/ColorSpace/DeviceGray",
                    "010203040506",
                ),
            ],
        );
        let handles = pdf.page_image_handles(0).unwrap();
        let pic = &handles[0];
        let turn = direction(pic, pdf.get_page_rotation(0).unwrap(), Matrix::identity());
        let actual = turn.apply(pic.decoded_pixels(6, 64).unwrap()).into_luma8();
        assert_eq!(actual.as_raw(), &[4, 5, 6, 1, 2, 3]);
        assert_eq!(pic.bbox, Rect::new(10., 10., 2., 3.));
    }

    #[test]
    fn slanted_edges_use_the_closest_quarter_turn() {
        let m = Matrix {
            a: 1.,
            b: -0.9,
            c: 0.9,
            d: 1.,
            ..Default::default()
        };
        assert_eq!(Direction::of(m, 0), Direction(0));
        assert_eq!(Direction::of(Matrix { b: -1.1, ..m }, 0), Direction(1));
        assert_eq!(
            Direction::of(
                Matrix {
                    b: -1.1,
                    d: -2.,
                    ..m
                },
                0
            ),
            Direction(5)
        );
    }

    #[test]
    fn repeated_plain_images_depend_on_orientation_and_resources() {
        let pdf = pages(
            &[(
                "/Resources<</XObject<</A 3 0 R/B 4 0 R>>/ColorSpace<</Local/DeviceGray>>>>".into(),
                "/A Do q -1 0 0 1 1 0 cm /A Do Q /A Do /B Do".into(),
            )],
            &[
                image(ALPHA, "00FF"),
                image(&ALPHA.replace("DeviceGray", "Local"), "00FF"),
            ],
        );
        let handles = pdf.page_image_handles(0).unwrap();
        let keys: Vec<_> = handles
            .iter()
            .map(|h| Work::plain_key(h, direction(h, 0, Matrix::identity())))
            .collect();
        assert!(keys[0].is_some());
        assert_ne!(keys[0], keys[1]);
        assert_eq!(keys[0], keys[2]);
        assert!(keys[3].is_none());
    }

    fn read(pdf: &PdfDocument, limit: u64) -> Result<image::RgbImage, String> {
        let handles = pdf.page_image_handles(0).unwrap();
        let pic = &handles[0];
        let page = Page::read(pdf, 0);
        page.paint(pic, limit, 64 << 20)
            .and_then(|p| p.ok_or("invisible".into()))
            .map(|im| im.into_rgb8())
    }

    #[test]
    fn white_ink_and_background_come_from_visible_paint() {
        for (paper, expected) in [
            ("", [0, 0, 0]),
            ("q 0 0 1 rg 0 0 100 60 re f Q", [0, 0, 255]),
            ("q 1 g 0 0 100 60 re f Q", [255, 255, 255]),
            ("0 1 0 rg 80 0 30 40 re f", [0, 0, 0]),
        ] {
            let pdf = example(RGB, "FFFFFF8200AB", ALPHA, "FF00", paper);
            let result = read(&pdf, 2).unwrap();
            assert_eq!(result[(0, 0)].0, [255; 3]);
            assert_eq!(result[(1, 0)].0, expected);
            // An extraction without OCR retains the original samples.
            let old = pdf.page_image_handles(0).unwrap()[0]
                .decode()
                .unwrap()
                .to_dynamic_image()
                .unwrap();
            assert_eq!(old.into_rgb8()[(1, 0)].0, [130, 0, 171]);
        }
    }

    fn on_white(draw: &str) -> PdfDocument {
        pages(
            &[(
                "/Resources<</XObject<</A 3 0 R/B 5 0 R/F 6 0 R>>/ColorSpace<</Spot[/Separation/Blue/DeviceRGB 7 0 R]>>/Shading<</Sky 8 0 R>>>>".into(),
                format!("1 g 0 0 600 800 re f q {draw} Q q 40 0 0 16 11 12 cm /A Do Q"),
            )],
            &[
                image(RGB, "FFFFFFFFFFFF"),
                image(ALPHA,"FF00"),
                image("/Width 1/Height 1/ColorSpace/DeviceRGB/BitsPerComponent 8","0000FF"),
                stream("/Subtype/Form/BBox[0 0 100 100]/Matrix[1 .1 .2 1 0 0]", "0 0 1 rg 0 0 100 100 re f"),
                "<</FunctionType 2/Domain[0 1]/C0[1 1 1]/C1[0 0 1]/N 1>>".into(),
                "<</ShadingType 2/ColorSpace/DeviceRGB/Coords[0 0 500 0]/Function 7 0 R/Extend[true true]>>".into(),
            ],
        )
    }

    fn expect_unknown(draw: &str) {
        let pdf = on_white(draw);
        let handles = pdf.page_image_handles(0).unwrap();
        let pic = handles.last().unwrap();
        let rgb = Page::read(&pdf, 0)
            .paint(pic, 2, 64 << 20)
            .unwrap()
            .unwrap()
            .into_rgb8();
        assert_eq!(rgb[(0, 0)].0, [255; 3]);
        assert_eq!(rgb[(1, 0)].0, [0; 3], "{draw}");
    }

    #[test]
    fn uncertain_fills_hide_the_previous_white_paper() {
        for draw in [
            "0 0 1 rg 0 0 m 75 0 l 75 55 l 0 55 l h f",
            "0 0 1 rg 8 0 m 66 0 l 80 0 80 8 80 20 c 80 60 l 0 60 l 0 10 l h f",
            "0 0 1 rg 0 0 80 50 re 80 60 10 5 re f*",
        ] {
            expect_unknown(draw);
        }
        let pdf = on_white("0 g 110 110 m 150 110 l 120 130 l h f");
        assert_eq!(read(&pdf, 2).unwrap()[(1, 0)].0, [255; 3]);
    }

    #[test]
    fn gradients_and_oblique_images_or_forms_replace_the_ground() {
        for draw in [
            "/Sky sh",
            "80 4 5 50 0 0 cm /B Do",
            "/F Do",
            "1 .1 .2 1 0 0 cm 0 0 1 rg 0 0 80 50 re f",
        ] {
            expect_unknown(draw);
        }
    }

    #[test]
    fn a_spot_colour_tint_is_not_a_grey_level() {
        expect_unknown("/Spot cs 1 scn 0 0 100 100 re f");
    }

    #[test]
    fn stencil_is_painted_in_each_nonstroking_colour() {
        let pdf=pages(&[(
            "/Resources<</XObject<</A 3 0 R/F 4 0 R>>/ExtGState<</Half<</ca .5>>/None<</ca 0>>>>>>".into(),
            "0 0 1 rg q 1 0 0 rg /A Do Q /F Do q /Half gs /A Do Q /None gs /A Do".into()
        )],&[
            image("/Width 3/Height 2/ImageMask true","5FBF"),
            stream("/Subtype/Form/BBox[0 0 1 1]","/A Do"),
        ]);
        let handles = pdf.page_image_handles(0).unwrap();
        let page = Page::read(&pdf, 0);
        assert_eq!(handles.len(), 4);
        for (h, c) in handles
            .iter()
            .zip([[255, 0, 0], [0, 0, 255], [127, 127, 255]])
        {
            let rgb = page.paint(h, 6, 100).unwrap().unwrap().into_rgb8();
            assert_eq!(rgb[(0, 0)].0, c);
            assert_eq!(rgb[(1, 0)].0, [255; 3]);
            assert_eq!(rgb[(1, 1)].0, c);
            assert_eq!(rgb[(2, 1)].0, [255; 3]);
        }
        assert!(page.paint(&handles[3], 6, 100).unwrap().is_none());
    }

    #[test]
    fn inverted_white_stencil_over_dark_paper_and_invalid_near_misses() {
        let entry = "/Width 2/Height 1/ImageMask true/Decode[1 0]";
        let pdf = example(entry, "40", ALPHA, "FF00", "0 .2 .4 rg 0 0 80 80 re f 1 g");
        assert_eq!(
            read(&pdf, 2).unwrap().as_raw(),
            &[0, 51, 102, 255, 255, 255]
        );
        for other in ["/BitsPerComponent 2", "/Mask[0 1]", "/SMask 4 0 R"] {
            let pdf = example(&format!("{entry}{other}"), "40", ALPHA, "FF00", "");
            assert!(read(&pdf, 2).is_err());
        }
        let pdf = example(entry, "40", ALPHA, "FF00", "/Pattern cs /P scn");
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[255, 255, 255, 0, 0, 0]);
    }

    #[test]
    fn an_incomplete_walk_still_composes_the_image_mask() {
        for (entries, data) in [
            (RGB, "000000000000"),
            ("/Width 2/Height 1/ImageMask true", "40"),
        ] {
            let pdf = example(entries, data, ALPHA, "FF00", "");
            let handles = pdf.page_image_handles(0).unwrap();
            let im = Page::default()
                .paint(&handles[0], 2, 100)
                .unwrap()
                .unwrap()
                .into_rgb8();
            assert_eq!(im.as_raw(), &[0, 0, 0, 255, 255, 255]);
        }
    }

    #[test]
    fn inline_stencils_use_the_same_decode_rule() {
        let pdf = pages(
            &[(
                "".into(),
                "0 1 0 rg BI /W 2 /H 1 /IM true /D[1 0] /F /AHx ID 40> EI".into(),
            )],
            &[],
        );
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[255, 255, 255, 0, 255, 0]);
    }

    #[test]
    fn jpeg_levels_are_mapped_once_after_decompression() {
        use image::codecs::jpeg::JpegEncoder;
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 100)
            .encode(&[40; 64], 8, 8, image::ExtendedColorType::L8)
            .unwrap();
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        for (entries, expected) in [("", 40), ("/Decode[1 0]", 215), ("/Decode[.1 .6]", 46)] {
            let data = stream(
                &format!(
                    "/Subtype/Image/Width 8/Height 8/ColorSpace/DeviceGray/BitsPerComponent 8/Filter[/ASCIIHexDecode/DCTDecode]{entries}"
                ),
                &format!("{hex}>"),
            );
            let pdf = pages(
                &[("/Resources<</XObject<</A 3 0 R>>>>".into(), "/A Do".into())],
                &[data],
            );
            let h = pdf.page_image_handles(0).unwrap().pop().unwrap();
            let result = h.decoded_pixels(64, 64 << 20).unwrap().into_luma8();
            assert!(result.pixels().all(|p| p[0].abs_diff(expected) <= 1));
            assert!(h.decoded_pixels(63, 64 << 20).is_err());
        }
    }

    #[test]
    fn index_decode_precedes_palette_lookup_but_follows_colour_key() {
        let pdf = example(
            "/Width 3/Height 1/BitsPerComponent 2/ColorSpace[/Indexed/DeviceRGB 3<000000FF000000FF000000FF>]/Decode[3 0]/Mask[1 1]",
            "18",
            ALPHA,
            "FFFF",
            "",
        );
        assert_eq!(
            read(&pdf, 3).unwrap().as_raw(),
            &[0, 0, 255, 255, 255, 255, 255, 0, 0]
        );
    }

    #[test]
    fn high_precision_decode_preserves_contrast_before_rounding() {
        let pdf = example(
            "/Width 2/Height 1/BitsPerComponent 16/ColorSpace/DeviceGray/Decode[0 65535]",
            "00000001",
            ALPHA,
            "FFFF",
            "",
        );
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[0, 0, 0, 255, 255, 255]);
        let pdf = example(
            "/Width 2/Height 1/BitsPerComponent 8/ColorSpace/DeviceCMYK/Decode[1 0 1 0 1 0 1 0]",
            "FFFFFFFFFFFFFF00",
            ALPHA,
            "FFFF",
            "",
        );
        let rgb = read(&pdf, 2).unwrap();
        assert!(rgb[(0, 0)].0.into_iter().all(|c| c > 245));
        assert!(rgb[(1, 0)].0.into_iter().all(|c| c < 65));
    }

    #[test]
    fn compressed_image_dimensions_and_channels_win_for_unmasked_jpeg() {
        use image::codecs::jpeg::JpegEncoder;
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 100)
            .encode(&[42; 128], 16, 8, image::ExtendedColorType::L8)
            .unwrap();
        let hex: String = jpeg.iter().map(|b| format!("{b:02x}")).collect();
        let obj = stream(
            "/Subtype/Image/Width 8/Height 8/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter[/ASCIIHexDecode/DCTDecode]/Decode[0 1]",
            &format!("{hex}>"),
        );
        let pdf = pages(
            &[("/Resources<</XObject<</A 3 0 R>>>>".into(), "/A Do".into())],
            &[obj],
        );
        let handles = pdf.page_image_handles(0).unwrap();
        let pic = &handles[0];
        assert_eq!(
            pic.decoded_pixels(128, 65536)
                .unwrap()
                .into_luma8()
                .dimensions(),
            (16, 8)
        );
        assert!(pic.decoded_pixels(127, 65536).is_err());
    }

    #[test]
    fn encrypted_index_lookup_uses_its_own_object_key() {
        use crate::pdf_update::sample::encrypted;
        use doctwill_pdf::encryption::Algorithm;
        let file = encrypted(
            Algorithm::Aes128,
            "/Resources<</XObject<</A 5 0 R>>>>",
            "/A Do",
            &[],
            &[(5, 0, "ab"), (6, 0, "ABCDEF")],
        );
        let pdf = PdfDocument::from_bytes(file).unwrap();
        let mut update = Update::new(&pdf).unwrap();
        let dict = [
            ("Type", Object::Name("XObject".into())),
            ("Subtype", Object::Name("Image".into())),
            ("Width", Object::Integer(2)),
            ("Height", Object::Integer(1)),
            ("BitsPerComponent", Object::Integer(8)),
            (
                "ColorSpace",
                Object::Array(vec![
                    Object::Name("Indexed".into()),
                    Object::Name("DeviceRGB".into()),
                    Object::Integer(1),
                    Object::Reference(ObjectRef::new(6, 0)),
                ]),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        update.replace(
            ObjectRef::new(5, 0),
            &Object::Stream {
                dict,
                data: vec![0, 1].into(),
            },
        );
        let pdf = update.open(1).unwrap();
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), b"ABCDEF");
    }

    #[test]
    fn an_image_soft_mask_overrides_the_graphics_state_mask() {
        let pdf=pages(&[(
            "/Resources<</XObject<</A 3 0 R/B 5 0 R>>/ExtGState<</S<</SMask<</S/Alpha/G 6 0 R>>>>>>>>".into(),
            "/S gs /A Do /B Do".into(),
        )],&[image(RGB,"000000000000"),image(ALPHA,"FF00"),image("/Width 2/Height 1/ImageMask true","40"),
            stream("/Subtype/Form/BBox[0 0 1 1]/Group<</S/Transparency>>","")]);
        let handles = pdf.page_image_handles(0).unwrap();
        let state = Page::read(&pdf, 0);
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[0, 0, 0, 255, 255, 255]);
        assert!(state.paint(&handles[1], 2, 100).is_err());
    }

    #[test]
    fn stop_at_the_declared_stencil_rows_even_with_long_padding() {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
        z.write_all(&[0x40]).unwrap();
        z.write_all(&[0xAA; 512]).unwrap();
        let hex: String = z
            .finish()
            .unwrap()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let s = stream(
            "/Subtype/Image/Width 2/Height 1/ImageMask true/Filter[/ASCIIHexDecode/FlateDecode]",
            &format!("{hex}>"),
        );
        let pdf = pages(
            &[("/Resources<</XObject<</A 3 0 R>>>>".into(), "/A Do".into())],
            &[s],
        );
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[0, 0, 0, 255, 255, 255]);
    }

    #[test]
    fn fax_stencil_uses_black_is_one_and_decode_independently() {
        // T.6 horizontal (001), four white (1011), four black (011).
        for (black, decode, left) in [
            ("false", "0 1", 255),
            ("true", "0 1", 0),
            ("false", "1 0", 0),
            ("true", "1 0", 255),
        ] {
            let stream = stream(
                &format!(
                    "/Subtype/Image/Width 8/Height 1/ImageMask true/Decode[{decode}]/Filter[/ASCIIHexDecode/CCITTFaxDecode]/DecodeParms[null <</K -1/Columns 8/Rows 1/BlackIs1 {black}>>]"
                ),
                "36C0>",
            );
            let pdf = pages(
                &[("/Resources<</XObject<</A 3 0 R>>>>".into(), "/A Do".into())],
                &[stream],
            );
            let rgb = read(&pdf, 8).unwrap();
            assert_eq!(rgb[(0, 0)].0, [left; 3]);
            assert_eq!(rgb[(7, 0)].0, [255 - left; 3]);
        }
    }

    #[test]
    fn jbig2_stencil_decodes_a_generic_region_before_painting() {
        // T.88 page information, an immediate lossless generic region in
        // MMR mode and end of page. The same T.6 row as the fax test.
        let info = "00000001 30 00 01 00000013 00000008 00000001 00000000 00000000 00 0000";
        let region = "00000002 27 00 01 00000014 00000008 00000001 00000000 00000000 00 01 36C0";
        let end = "00000003 31 00 01 00000000";
        let stream = stream(
            "/Subtype/Image/Width 8/Height 1/ImageMask true/BitsPerComponent 8/Filter[/ASCIIHexDecode/JBIG2Decode]/DecodeParms[null <</JBIG2Globals 77 0 R>>]",
            &format!("{info}{region}{end}>"),
        );
        let pdf = pages(
            &[(
                "/Resources<</XObject<</A 3 0 R>>>>".into(),
                "1 0 0 rg /A Do".into(),
            )],
            &[stream],
        );
        let rgb = read(&pdf, 8).unwrap();
        assert_eq!(rgb[(0, 0)].0, [255; 3]);
        assert_eq!(rgb[(7, 0)].0, [255, 0, 0]);
    }

    #[test]
    fn fax_stride_is_independent_of_the_picture_width() {
        for width in [6, 12] {
            let obj = stream(
                &format!(
                    "/Subtype/Image/Width {width}/Height 1/ImageMask true/Filter[/ASCIIHexDecode/CCITTFaxDecode]/DecodeParms[null <</K -1/Columns 8.0/Rows 9999>>]"
                ),
                "36C0>",
            );
            let pdf = pages(
                &[("/Resources<</XObject<</A 3 0 R>>>>".into(), "/A Do".into())],
                &[obj],
            );
            let rgb = read(&pdf, 12).unwrap();
            assert_eq!(rgb.width(), width);
            assert_eq!(rgb[(5, 0)].0, [0; 3]);
            if width > 8 {
                assert_eq!(rgb[(8, 0)].0, [255; 3]);
            }
        }
    }

    #[test]
    fn bound_a_branching_form_even_when_its_instructions_are_short() {
        let mut objects = vec![image(RGB, "FFFFFFFFFFFF"), image(ALPHA, "00FF")];
        for child in 6..=26 {
            objects.push(stream(
                &format!("/Subtype/Form/BBox[0 0 50 50]/Resources<</XObject<</N {child} 0 R>>>>"),
                "/N Do /N Do",
            ));
        }
        objects.push(stream("/Subtype/Form/BBox[0 0 50 50]", "q Q"));
        let pdf = pages(
            &[(
                "/Resources<</XObject<</A 3 0 R/N 5 0 R>>>>".into(),
                "/N Do /A Do".into(),
            )],
            &objects,
        );
        assert!(Page::read(&pdf, 0).placements.is_empty());
    }

    #[test]
    fn refuse_operator_storage_before_parsing_a_long_page() {
        let pdf = example(RGB, "FFFFFFFFFFFF", ALPHA, "FF00", &"q Q ".repeat(5 << 20));
        assert!(Page::read(&pdf, 0).placements.is_empty());
    }

    #[test]
    fn a_bad_neighbour_does_not_discard_a_known_background() {
        let pdf = pages(
            &[(
                "/Resources<</XObject<</A 3 0 R/T 5 0 R/X 6 0 R/Gone 90 0 R>>>>".into(),
                "0 0 1 rg 0 0 80 80 re f /T Do /Gone Do /A Do /X Do".into(),
            )],
            &[
                image(RGB, "FFFFFFFFFFFF"),
                image(ALPHA, "FF00"),
                stream("/Subtype/Image", ""),
                stream("/Subtype/Form/BBox[0 0 40 40]/Filter/FlateDecode", "broken"),
            ],
        );
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn repeated_masks_vary_with_paint_but_not_page_number() {
        let mut work = Work::default();
        let id = ObjectRef::new(3, 0);
        let mut keys = HashSet::new();
        for v in 0u32..10_000 {
            let mut paint = Paint {
                ground: Some([v as u8, (v >> 8) as u8, 0]),
                ink: [0; 3],
                opacity: 255,
                soft_mask: false,
            };
            keys.insert(work.key(id, &mut paint, Direction(0)));
        }
        assert_eq!(keys.len(), 5);
        assert_eq!(work.variants.len(), 1);
        for _ in 0..10000 {
            assert!(work.enlarge(Some(id), 32_000_000, 32_000_000));
        }
        for _ in 0..8 {
            assert!(work.enlarge(Some(id), 1, 32_000_000));
        }
        assert!(!work.enlarge(Some(id), 1, 32_000_000));
        assert!(work.enlarge(Some(ObjectRef::new(4, 0)), 1, 32_000_000));
    }

    #[test]
    fn predictor_columns_can_count_each_colour_separately() {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
        z.write_all(&[0, 5, 6, 7, 8, 9, 10]).unwrap();
        let hex: String = z
            .finish()
            .unwrap()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let base = stream(
            &format!(
                "/Subtype/Image{RGB}/Filter[/ASCIIHexDecode/FlateDecode]/DecodeParms[null <</Predictor 5 0 R/Colors 6 0 R/Columns 7 0 R>>]"
            ),
            &format!("{hex}>"),
        );
        let pdf = pages(
            &[("/Resources<</XObject<</A 3 0 R>>>>".into(), "/A Do".into())],
            &[
                base,
                image(ALPHA, "FF00"),
                "15".into(),
                "1".into(),
                "6".into(),
            ],
        );
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[5, 6, 7, 255, 255, 255]);
    }

    #[test]
    fn opacity_is_decoded_before_removing_the_matte() {
        let pdf = example(
            &format!("{RGB}/Mask[0 255 0 255 0 255]"),
            "807F00ACFF23",
            &format!("{ALPHA}/Decode[1 0]/Matte[0 1 0]"),
            "7FFF",
            "",
        );
        let rgb = read(&pdf, 2).unwrap();
        assert_eq!(rgb.as_raw(), &[255, 127, 127, 255, 255, 255]);
    }

    #[test]
    fn fine_mask_on_coarse_ink_preserves_both_axes() {
        let pdf = example(
            RGB,
            "000000FF0000",
            "/Width 1/Height 3/BitsPerComponent 8/ColorSpace/DeviceGray",
            "00FF00",
            "",
        );
        let rgb = read(&pdf, 6).unwrap();
        assert_eq!(rgb.dimensions(), (2, 3));
        assert_eq!(rgb[(0, 1)].0, [0; 3]);
        assert_eq!(rgb[(1, 1)].0, [255, 0, 0]);
        assert_eq!(rgb[(1, 2)].0, [255; 3]);
        assert!(read(&pdf, 5).unwrap_err().contains("max_pixels"));
    }

    #[test]
    fn stencil_and_colour_key_test_stored_samples() {
        let pdf = example(
            &RGB.replace("SMask", "Mask"),
            "FF00000000FF",
            "/Width 2/Height 1/ImageMask true/Decode[1 0]",
            "40",
            "",
        );
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[255, 255, 255, 0, 0, 255]);
        let pdf = example(
            "/Width 3/Height 2/BitsPerComponent 2/ColorSpace[/Indexed/DeviceRGB 3<0022000022000000FF000000>]/Mask[1 2]",
            "1840",
            ALPHA,
            "00FF",
            "",
        );
        let result = read(&pdf, 6).unwrap();
        assert_eq!(result[(0, 0)].0, [0, 34, 0]);
        assert_eq!(result[(1, 0)].0, [255; 3]);
        assert_eq!(result[(2, 0)].0, [255; 3]);
        assert_eq!(result[(0, 1)].0, [255; 3]);
        let pdf = example(
            "/Width 2/Height 1/BitsPerComponent 16/ColorSpace/DeviceGray/Mask[0 0]/Decode[1 0]",
            "00000001",
            ALPHA,
            "00FF",
            "0 g 0 0 100 40 re f",
        );
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[0, 0, 0, 255, 255, 255]);
    }

    #[test]
    fn unreadable_or_excessive_mask_never_exposes_the_base() {
        for (mask, data) in [
            (ALPHA.to_string(), "FF"),
            (ALPHA.replace("Width 2", "Width 4294967298"), "FF00"),
            (ALPHA.replace("Height 1", "Height 50000000"), "FF00"),
            (format!("{ALPHA}/Decode[1]"), "FF00"),
            (format!("{ALPHA}/Matte[1]"), "FF00"),
            (ALPHA.replace("DeviceGray", "DeviceRGB"), "FF00"),
        ] {
            let pdf = example(RGB, "FF00000000FF", &mask, data, "");
            assert!(read(&pdf, 20000).is_err(), "{mask}");
        }
    }

    #[test]
    fn absent_mask_entries_are_null_and_nested_masks_are_not_followed() {
        for entry in [
            "/SMask 42 0 R",
            "/Mask 42 0 R",
            "/SMask 5",
            "/SMask<<>>",
            "/Mask[]",
            "/Mask[0 1]",
        ] {
            let pdf = example(
                &RGB.replace("/SMask 4 0 R", entry),
                "FF00000000FF",
                ALPHA,
                "FF00",
                "",
            );
            assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[255, 0, 0, 0, 0, 255]);
        }
        for entry in ["/SMask 3 0 R", "/SMask null", "/Mask 4 0 R"] {
            let pdf = example(RGB, "FF00000000FF", &format!("{ALPHA}{entry}"), "FF00", "");
            assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[255, 0, 0, 255, 255, 255]);
        }
        let pdf = example(
            &RGB.replace("/SMask 4 0 R", "/Mask[255.0 300.0 -1 0 0 0]"),
            "FF00000000FF",
            ALPHA,
            "FF00",
            "",
        );
        assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn recover_one_component_mask_dictionaries() {
        for name in [
            "",
            "/ColorSpace[/CalGray<</WhitePoint[.95 1 1.09]>>]",
            "/ColorSpace[/ICCBased 5 0 R]",
            "/ColorSpace[/Indexed/DeviceGray 1<00FF>]",
        ] {
            let alpha = if name.contains("Indexed") {
                "0100>"
            } else {
                "FF00>"
            };
            let pdf = pages(
                &[("/Resources<</XObject<</A 3 0 R>>>>".into(), "/A Do".into())],
                &[
                    image(RGB, "FF00000000FF"),
                    stream(
                        &format!(
                            "/Width 2/Height 1/BitsPerComponent 8/Filter/ASCIIHexDecode{name}"
                        ),
                        alpha,
                    ),
                    stream("/N 1", ""),
                ],
            );
            assert_eq!(read(&pdf, 2).unwrap().as_raw(), &[255, 0, 0, 255, 255, 255]);
        }
    }
}
