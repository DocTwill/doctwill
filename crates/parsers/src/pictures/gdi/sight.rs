//! Which words of a drawing surely show, while they are gathered without painting it.
//!
//! A clip is kept as rectangles that it surely shows, and what the records paint as boxes with
//! their colour, both in the pixels of the drawing. A run of text gives its words only where one
//! of those rectangles holds its letters, where the letters do not stand on their own colour, and
//! where nothing is painted over them later. What cannot be placed counts against the run, so
//! that a rectangle that is left out hides more and never less.
use super::*;
use tiny_skia::PathSegment;

/// A box in the pixels of the drawing: left, top, right, bottom.
pub(super) type Span = [f32; 4];
/// More than any drawing.
const ALL: Span = [-1e9, -1e9, 1e9, 1e9];
/// The rectangles of a clip that are kept.
const MOST: usize = 64;
/// The letters of a run that are looked at one by one; in a longer run, each stands for several.
const CELLS: usize = 64;
/// The part of a letter's height that every letter uses, up from the baseline.
const BODY: f32 = 0.6;
/// The part of a letter's height by which a run may stick out at either end: its letters do
/// not fill their advance.
const EDGE: f32 = 0.1;
/// The part of a letter's height that a line is wide which can hide the letter. A thinner one
/// only runs through it.
const BROAD: f32 = 0.2;
/// The straight parts that stand for a curve.
const PARTS: u8 = 16;

/// Letters lower than this part of the longer side of a picture are smaller than one point
/// where it fills a slide of ten inches. No one can read them there.
pub(super) const SMALL: f32 = 1. / 720.;

/// A letter that is read from right to left, or a mark that turns the direction.
fn turns(c: char) -> bool {
    crate::pdf_evidence::right_to_left(c)
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
        || c >= '\u{10000}'
}

pub(super) fn meet(a: Span, b: Span) -> Option<Span> {
    let both = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (both[0] < both[2] && both[1] < both[3]).then_some(both)
}

/// Whether the outer box holds the inner one, but for the rounding of device pixels. In a
/// drawing whose letters are smaller than that, only a part of a letter may stick out.
pub(super) fn holds(outer: Span, inner: Span) -> bool {
    let short = (inner[2] - inner[0]).min(inner[3] - inner[1]);
    let slack = (0.25 * short).min(0.75);
    inner[0] >= outer[0] - slack
        && inner[1] >= outer[1] - slack
        && inner[2] <= outer[2] + slack
        && inner[3] <= outer[3] + slack
}

/// The box around some points. `None` without any, or when one has no place.
fn around(points: impl IntoIterator<Item = Point>) -> Option<Span> {
    let mut span: Option<Span> = None;
    for p in points {
        if !(p.x.abs() <= ALL[2] && p.y.abs() <= ALL[3]) {
            return None;
        }
        let [l, t, r, b] = span.unwrap_or([p.x, p.y, p.x, p.y]);
        span = Some([l.min(p.x), t.min(p.y), r.max(p.x), b.max(p.y)]);
    }
    span
}

/// The box around a rectangle once it is mapped, and whether the rectangle fills it.
fn placed(t: Transform, p: Point, q: Point) -> Option<(Span, bool)> {
    let mut corners = [p, q, Point::from_xy(p.x, q.y), Point::from_xy(q.x, p.y)];
    t.map_points(&mut corners);
    let straight = (t.kx == 0. && t.ky == 0.) || (t.sx == 0. && t.sy == 0.);
    Some((around(corners)?, straight))
}

/// The corners of a figure that are kept, to tell a rectangle.
pub(super) const CORNERS: usize = 9;

/// The rectangle that these corners go around once, when its sides follow the axes. A corner
/// may be repeated, and the first one may stand at the end again.
pub(super) fn rectangle(corners: &[Point]) -> Option<Span> {
    if corners.len() >= CORNERS {
        return None;
    }
    let mut corners = corners.to_vec();
    corners.dedup();
    if corners.len() == 5 && corners[4] == corners[0] {
        corners.pop();
    }
    let &[a, b, c, d] = corners.as_slice() else {
        return None;
    };
    let turns = (a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y)
        || (a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x);
    turns.then(|| around([a, b, c, d])).flatten()
}

/// Exact device-coordinate union of an EMF region supplied in bands.
/// Merge touching boxes in a band, then require all bands to have the
/// same width with no missing strip. Never trust the region's bounds
/// alone. A small cap keeps this proof independent of drawing size.
fn tiled(region: Record<'_>) -> Result<Option<(Point, Point)>> {
    let count = region.dword(8)? as usize;
    if !(2..=MOST).contains(&count)
        || region.dword(0)? != 32
        || region.dword(4)? != 1
        || region.dword(12)? as usize != count * 16
        || region.0.len() != 32 + count * 16
    {
        return Ok(None);
    }
    let mut boxes = Vec::with_capacity(count);
    for i in 0..count {
        let at = 32 + 16 * i;
        let (l, t, r, b) = (
            region.dword(at)? as i32,
            region.dword(at + 4)? as i32,
            region.dword(at + 8)? as i32,
            region.dword(at + 12)? as i32,
        );
        // Keep integral device coordinates exact when converting to f32.
        if l >= r || t >= b || [l, t, r, b].iter().any(|n| n.unsigned_abs() > 1 << 24) {
            return Ok(None);
        }
        boxes.push((t, b, l, r));
    }
    boxes.sort_unstable();
    let mut bands: Vec<[i32; 4]> = Vec::new();
    for (t, b, l, r) in boxes {
        if let Some(last) = bands.last_mut()
            && (last[1], last[3]) == (t, b)
            && last[2] == l
        {
            last[2] = r;
        } else {
            bands.push([l, t, r, b]);
        }
    }
    let [left, top, right, mut bottom] = bands[0];
    for &[l, t, r, b] in &bands[1..] {
        if (l, t, r) != (left, bottom, right) {
            return Ok(None);
        }
        bottom = b;
    }
    Ok(Some((
        Point::from_xy(left as f32, top as f32),
        Point::from_xy(right as f32, bottom as f32),
    )))
}

/// What a clip shows: some rectangles, or everything.
#[derive(Clone, Default)]
pub(super) struct Sight {
    shown: Option<Arc<Vec<Span>>>,
    /// It may show more than its rectangles say.
    more: bool,
}

impl Sight {
    fn new(mut shown: Vec<Span>, more: bool) -> Self {
        let more = more || shown.len() > MOST;
        shown.truncate(MOST);
        Self {
            shown: Some(Arc::new(shown)),
            more,
        }
    }
    /// A clip that cannot be told: nothing shows for sure.
    pub(super) fn unknown() -> Self {
        Self::new(Vec::new(), true)
    }
    pub(super) fn only(span: Option<(Span, bool)>) -> Self {
        match span {
            Some((span, true)) => Self::new(vec![span], false),
            _ => Self::unknown(),
        }
    }
    fn spans(&self) -> &[Span] {
        self.shown.as_ref().map_or(&[ALL], |shown| shown)
    }
    fn both(&self, other: &Self) -> Self {
        if other.shown.is_none() {
            return self.clone();
        }
        if self.shown.is_none() {
            return other.clone();
        }
        let shown = (self.spans().iter())
            .flat_map(|a| other.spans().iter().filter_map(|b| meet(*a, *b)))
            .take(MOST + 1)
            .collect();
        Self::new(shown, self.more || other.more)
    }
    fn either(&self, other: &Self) -> Self {
        if self.shown.is_none() || other.shown.is_none() {
            return Self::default();
        }
        let shown = [self.spans(), other.spans()].concat();
        Self::new(shown, self.more || other.more)
    }
    /// What is left around a hole that lies in the given box.
    fn without(&self, hole: Option<(Span, bool)>) -> Self {
        let Some((hole, straight)) = hole else {
            return Self::unknown();
        };
        let mut shown = Vec::new();
        for &span in self.spans().iter() {
            let Some([l, t, r, b]) = meet(span, hole) else {
                shown.push(span);
                continue;
            };
            let [left, top, right, bottom] = span;
            let strips = [
                [left, top, right, t],
                [left, b, right, bottom],
                [left, top, l, bottom],
                [r, top, right, bottom],
            ];
            shown.extend(strips.into_iter().filter(|s| s[0] < s[2] && s[1] < s[3]));
        }
        Self::new(shown, self.more || !straight)
    }
    pub(super) fn moved(&self, by: Point) -> Self {
        let Some(shown) = &self.shown else {
            return self.clone();
        };
        let shown = shown
            .iter()
            .map(|s| [s[0] + by.x, s[1] + by.y, s[2] + by.x, s[3] + by.y])
            .collect();
        Self::new(shown, self.more)
    }
    /// The clip once a region is combined with it, by the modes of [MS-EMF] 2.1.29. `area` is
    /// what the region holds, and `hole` a box around it.
    pub(super) fn combined(&self, mode: u32, area: Self, hole: Option<(Span, bool)>) -> Self {
        match mode {
            1 => self.both(&area),
            2 => self.either(&area),
            4 => self.without(hole),
            5 => area,
            _ => Self::unknown(),
        }
    }
    pub(super) fn shows(&self, span: Span) -> bool {
        self.shown.is_none() || self.spans().iter().any(|s| holds(*s, span))
    }
    /// No rounding allowance when a filled outline is the sole evidence
    /// that a character in a parallel PDF is visible.
    pub(super) fn contains(&self, [x, y, r, b]: Span) -> bool {
        self.spans()
            .iter()
            .any(|s| s[0] <= x && s[1] <= y && s[2] >= r && s[3] >= b)
    }
    /// The largest part of the box that surely shows.
    fn part(&self, span: Span) -> Option<Span> {
        let size = |s: &Span| (s[2] - s[0]) * (s[3] - s[1]);
        (self.spans().iter())
            .filter_map(|s| meet(*s, span))
            .max_by(|a, b| size(a).total_cmp(&size(b)))
    }
    /// A box that holds all of it that may show.
    fn bound(&self, span: Span) -> Option<Span> {
        if self.more {
            return Some(span);
        }
        let parts = self.spans().iter().filter_map(|s| meet(*s, span));
        parts.reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })
    }
}

/// What a record paints: a box that holds it and one that it surely fills, and its colour to
/// six bits a channel when it is one plain colour.
struct Area {
    most: Span,
    least: Option<Span>,
    colour: Option<[u8; 3]>,
    /// The corners of a polygon, which may leave much of its box free, like a frame does.
    corners: Box<[Point]>,
    /// How far from its sides the pen may paint that draws them.
    pen: f32,
    /// Only the pen paints, along the corners from the first one to the last.
    line: bool,
}

impl Area {
    /// Whether it comes near the run and can hide one of its letters.
    fn meets(&self, run: &Run) -> bool {
        (!self.line || 2. * self.pen >= BROAD * run.body.size)
            && meet(self.most, run.span).is_some()
    }
    /// The points of the letters that it can paint at most.
    fn reach(&self, run: &Run, cells: usize, budget: &mut u64) -> Option<Rows> {
        *budget = budget.checked_sub(1024 + self.corners.len() as u64)?;
        let rows = run.body.points(cells, |p| within(self.most, p));
        if self.corners.is_empty() || rows.none() {
            return Some(rows);
        }
        // Of its sides, only those that pass the height of the run count for its letters.
        let next = self.corners.iter().cycle().skip(1);
        let (top, foot) = (run.span[1] - self.pen, run.span[3] + self.pen);
        let passing = |(a, b): &(&Point, &Point)| a.y.min(b.y) <= foot && a.y.max(b.y) >= top;
        let count = self.corners.len() - usize::from(self.line);
        let sides: Vec<_> = (self.corners.iter().zip(next).take(count))
            .filter(passing)
            .collect();
        let (left, right) = (run.span[0] - self.pen, run.span[2] + self.pen);
        let near = |(a, b): &(&Point, &Point)| a.x.min(b.x) <= right && a.x.max(b.x) >= left;
        if !sides.iter().any(near) {
            // No side comes near the run, so that it is wholly inside or outside.
            let inside = !self.line && goes_around(&sides, run.body.at(0.5, 0.5));
            return Some(if inside { rows } else { Rows::default() });
        }
        *budget = budget.checked_sub(512 * sides.len() as u64)?;
        let drawn = |p| sides.iter().any(|(a, b)| away(**a, **b, p) < self.pen);
        let painted = |p| !self.line && goes_around(&sides, p) || self.pen > 0. && drawn(p);
        Some(rows.and(run.body.points(cells, painted)))
    }
}

/// The point that lies a part of the way between two others.
fn mixed(a: Point, b: Point, part: f32) -> Point {
    Point::from_xy(a.x + part * (b.x - a.x), a.y + part * (b.y - a.y))
}

/// The corners of a line, with a way out and back wherever its pen goes further than half its
/// width: at a corner that is drawn as a point, and at ends that are drawn as squares.
fn pointed(mut line: Vec<Point>, half: f32, style: u32, limit: f32) -> Vec<Point> {
    line.dedup();
    if line.len() == 1 {
        // A dot.
        line.push(line[0]);
    }
    let count = line.len();
    let closed = count > 2 && line[0] == line[count - 1];
    let (points, squares) = (style & 0xf000 == 0x2000, style & 0x0f00 == 0x0100);
    if !points && !squares {
        return line;
    }
    let way = |a: Point, b: Point| {
        let (x, y) = (b.x - a.x, b.y - a.y);
        let long = x.hypot(y).max(f32::MIN_POSITIVE);
        Point::from_xy(x / long, y / long)
    };
    let off = |p: Point, way: Point, by: f32| Point::from_xy(p.x + by * way.x, p.y + by * way.y);
    let mut out = Vec::with_capacity(count);
    for (i, &p) in line.iter().enumerate() {
        out.push(p);
        let before = match i {
            0 if closed => Some(line[count - 2]),
            0 => None,
            _ => Some(line[i - 1]),
        };
        match (before, line.get(i + 1)) {
            (Some(a), Some(&b)) if points => {
                let (u, v) = (way(a, p), way(p, b));
                let along = u.x * v.x + u.y * v.y;
                // The point of a corner is 1 / sin(half its angle) times as far away as the
                // sides of the line. Where the limit is passed, the corner is cut.
                if limit * limit * (1. + along) >= 2. {
                    let far = half * ((1. - along).max(0.) / (1. + along)).sqrt();
                    if far > 0.1 * half {
                        out.extend([off(p, u, far), p, off(p, v, -far), p]);
                    }
                }
            }
            (None, Some(&b)) if squares => out.extend([off(p, way(p, b), -half), p]),
            (Some(a), None) if squares && !closed => out.push(off(p, way(a, p), half)),
            _ => (),
        }
    }
    out
}

/// How far a point is from a side.
fn away(a: Point, b: Point, p: Point) -> f32 {
    let (x, y) = (b.x - a.x, b.y - a.y);
    let long = (x * x + y * y).max(f32::MIN_POSITIVE);
    let along = (((p.x - a.x) * x + (p.y - a.y) * y) / long).clamp(0., 1.);
    (p.x - a.x - along * x).hypot(p.y - a.y - along * y)
}

/// Whether the sides of a polygon go around a point. A point that they do not go around is left
/// free by either rule that fills polygons.
fn goes_around(sides: &[(&Point, &Point)], p: Point) -> bool {
    let mut turns = 0;
    for (a, b) in sides {
        let left = (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y);
        if a.y <= p.y && p.y < b.y && left > 0. {
            turns += 1;
        } else if b.y <= p.y && p.y < a.y && left < 0. {
            turns -= 1;
        }
    }
    turns != 0
}

fn within(span: Span, p: Point) -> bool {
    p.x >= span[0] && p.x < span[2] && p.y >= span[1] && p.y < span[3]
}

/// The letters of a run, from their baseline up to where every letter still has a part.
#[derive(Clone, Copy)]
pub(super) struct Body {
    /// The start of its baseline.
    pub start: Point,
    pub along: Point,
    /// Across the baseline, towards the foot of the letters.
    pub down: Point,
    pub length: f32,
    /// The height of its letters.
    pub size: f32,
}

impl Body {
    /// A point of the letters: parts of the way along the run and up from its baseline.
    fn at(&self, along: f32, up: f32) -> Point {
        let edge = (EDGE * self.size).min(self.length / 4.);
        let x = edge + along * (self.length - 2. * edge);
        let y = -up * BODY * self.size;
        Point::from_xy(
            self.start.x + self.along.x * x + self.down.x * y,
            self.start.y + self.along.y * x + self.down.y * y,
        )
    }
    fn span(&self) -> Option<Span> {
        around([
            self.at(0., 0.),
            self.at(1., 0.),
            self.at(0., 1.),
            self.at(1., 1.),
        ])
    }
    /// The box around the whole height of the letters, which their background fills.
    fn cell(&self) -> Option<(Span, bool)> {
        let corner = |x: f32, y: f32| {
            Point::from_xy(
                self.start.x + self.along.x * x + self.down.x * y,
                self.start.y + self.along.y * x + self.down.y * y,
            )
        };
        let (top, foot) = (-0.8 * self.size, 0.2 * self.size);
        let span = around([
            corner(0., top),
            corner(self.length, top),
            corner(0., foot),
            corner(self.length, foot),
        ])?;
        let straight = self.along.x.abs().min(self.along.y.abs()) < 1e-3;
        Some((span, straight))
    }
    fn cells(&self) -> usize {
        // Half as wide as high, like most letters.
        ((2. * self.length / self.size).ceil() as usize).clamp(1, CELLS)
    }
    /// The points of the letters that are held: two for each letter in four rows.
    fn points(&self, cells: usize, held: impl Fn(Point) -> bool) -> Rows {
        let mut rows = Rows::default();
        for (j, row) in rows.0.iter_mut().enumerate() {
            for i in 0..2 * cells {
                let p = self.at((i as f32 + 0.5) / (2 * cells) as f32, (j as f32 + 0.5) / 4.);
                *row |= u128::from(held(p)) << i;
            }
        }
        rows
    }
}

/// Points of the letters of a run, one bit each.
#[derive(Clone, Copy, Default)]
struct Rows([u128; 4]);

impl Rows {
    fn and(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & other.0[i]))
    }
    fn or(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] | other.0[i]))
    }
    fn less(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & !other.0[i]))
    }
    fn none(self) -> bool {
        self.0 == [0; 4]
    }
    /// Whether the points hold a whole letter: both of its points in three of its four rows. A
    /// line through a run does not.
    fn letter(self) -> bool {
        const FIRST: u128 = u128::MAX / 3;
        let [a, b, c, d] = self.0.map(|row| row & (row >> 1) & FIRST);
        (a & b & c) | (a & b & d) | (a & c & d) | (b & c & d) != 0
    }
}

/// A run of text whose clip shows it, until the whole drawing is known.
struct Run {
    piece: words::Piece,
    body: Body,
    span: Span,
    ink: [u8; 3],
    /// It surely paints its own background, in another colour.
    grounded: bool,
    /// The areas painted before the run, and those painted once its letters stand.
    below: usize,
    above: usize,
    /// A GetDC record makes this run part of the modern drawing too.
    modern: Option<usize>,
}

/// The figure of a path bracket: the box around it, and its corners while it is one figure of
/// straight lines.
#[derive(Default)]
struct Trace {
    most: Option<Span>,
    corners: Vec<Point>,
    /// Where the next line starts, after a move.
    start: Option<Point>,
    odd: bool,
    /// The bracket is closed: what is drawn now is no part of it.
    ended: bool,
    /// Runs whose letters are part of the path: they show once it is filled or drawn.
    runs: Vec<Run>,
}

impl Trace {
    fn grow(&mut self, span: Option<Span>) {
        let span = span.unwrap_or(ALL);
        let [l, t, r, b] = self.most.unwrap_or(span);
        self.most = Some([
            l.min(span[0]),
            t.min(span[1]),
            r.max(span[2]),
            b.max(span[3]),
        ]);
    }
    fn lines(&mut self, from: Point, to: &[Point]) {
        let from = match self.start.take() {
            Some(start) => {
                self.odd |= !self.corners.is_empty();
                Some(start)
            }
            None => self.corners.is_empty().then_some(from),
        };
        for &p in from.iter().chain(to) {
            self.grow(around([p]));
            if self.corners.len() < CORNERS && self.corners.last() != Some(&p) {
                self.corners.push(p);
            }
        }
    }
    /// A closed figure of its own.
    fn figure(&mut self, corners: &[Point], most: Option<Span>) {
        self.odd |= !self.corners.is_empty();
        self.corners.extend(corners.iter().take(CORNERS));
        self.grow(most);
    }
    fn curve(&mut self, most: Option<Span>) {
        self.odd = true;
        self.grow(most);
    }
    fn rectangle(&self) -> Option<Span> {
        if self.odd {
            return None;
        }
        rectangle(&self.corners)
    }
    /// An exporter can split an edge into several straight segments.
    /// Drop only intermediate points strictly between both neighbours,
    /// even if the path starts in the middle of a side. A reversal
    /// remains a turn. A path truncated at CORNERS is never simplified.
    fn clip_rectangle(&self) -> Option<Span> {
        if self.odd || self.corners.len() >= CORNERS {
            return None;
        }
        if self.corners.len() <= 4 {
            return self.rectangle();
        }
        let mut points = self.corners.clone();
        points.dedup();
        if points.first() == points.last() {
            points.pop();
        }
        let between = |a: f32, b: f32, c: f32| a.min(c) < b && b < a.max(c);
        let n = points.len();
        if n < 4 {
            return None;
        }
        let corners: Vec<_> = (0..n)
            .filter_map(|i| {
                let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
                let side = a.x == b.x && b.x == c.x && between(a.y, b.y, c.y)
                    || a.y == b.y && b.y == c.y && between(a.x, b.x, c.x);
                (!side).then_some(b)
            })
            .collect();
        rectangle(&corners)
    }

    /// What a clip to it shows, and the box around it.
    fn clip(&self) -> (Sight, Option<(Span, bool)>) {
        let rectangle = self.clip_rectangle();
        let area = Sight::only(rectangle.map(|span| (span, true)));
        let hole = rectangle
            .map(|span| (span, true))
            .or_else(|| self.most.map(|span| (span, false)));
        (area, hole)
    }
}

/// What the walk over the records notes while the words are gathered.
#[derive(Default)]
pub(super) struct Scene {
    areas: Vec<Area>,
    runs: Vec<Run>,
    /// The words of runs that no clip surely shows, or that stand on their own colour.
    hidden: Vec<String>,
    trace: Option<Trace>,
    /// The clip of the EMF+ records that stand beside the others and draw the same.
    pub(super) beside: Option<plus::Beside>,
    /// The height that letters need to be read.
    least: f32,
    /// The drawing surely stands on a dark ground.
    dark: bool,
}

impl Scene {
    /// Of a drawing that shows a part of this size, on a ground that is surely dark or not.
    pub(super) fn new(shown: Point, dark: bool) -> Self {
        Self {
            least: SMALL * shown.x.max(shown.y),
            dark,
            ..Self::default()
        }
    }
    /// The path bracket that takes what is drawn now.
    fn bracket(&mut self) -> Option<&mut Trace> {
        self.trace.as_mut().filter(|trace| !trace.ended)
    }
    /// The path is used up. Its letters show in this colour, or not at all.
    fn take(&mut self, ink: Option<[u8; 3]>) -> Trace {
        let mut trace = self.trace.take().unwrap_or_default();
        for mut run in trace.runs.drain(..) {
            match ink {
                Some(ink) => {
                    run.ink = ink;
                    (run.below, run.above) = (self.areas.len(), self.areas.len());
                    self.runs.push(run);
                }
                None => self.hidden.push(run.piece.text),
            }
        }
        trace
    }
    /// The runs that show, how many others the drawing holds whose words it does not show
    /// elsewhere, and whether there are no others at all.
    pub(super) fn settle(self, mut budget: u64) -> (Vec<words::Piece>, usize, bool) {
        let mut hidden = self.hidden;
        // A path that is never painted shows nothing.
        let unused = self.trace.into_iter().flat_map(|trace| trace.runs);
        hidden.extend(unused.map(|run| run.piece.text));
        let mut pieces = Vec::new();
        for run in self.runs {
            // Looking at an area takes little, so a hostile file cannot keep this busy.
            let contrast = self.dark
                || (!run.grounded
                    && run.ink.iter().all(|c| *c >= 60)
                    && self.beside.as_ref().and_then(|beside| {
                        let (whole, _) = run.body.cell()?;
                        beside.contrast(whole, &run.piece.text, run.ink, run.modern, &mut budget)
                    }) == Some(true));
            if visible(&run, &self.areas, contrast, &mut budget) == Some(true) {
                pieces.push(run.piece);
            } else {
                hidden.push(run.piece.text);
            }
        }
        // The shadow of a run, or a run drawn again on a new ground, is no loss.
        let shown: HashSet<&str> = pieces.iter().map(|p| p.text.trim()).collect();
        let lost = hidden.iter().filter(|t| !shown.contains(t.trim())).count();
        (pieces, lost, hidden.is_empty())
    }
}

/// Whether every letter of the run stands on another colour and nothing is painted over it.
/// `None` when the drawing has more areas than can be looked at.
fn visible(run: &Run, areas: &[Area], dark: bool, budget: &mut u64) -> Option<bool> {
    let cells = run.body.cells();
    let all = run.body.points(cells, |p| within(ALL, p));
    *budget = budget.checked_sub(areas.len() as u64)?;
    let (below, above) = (&areas[..run.below], &areas[run.above..]);
    if !run.grounded {
        // From the letters down: the points whose ground is not known yet, those that stand on
        // the colour of the letters, and those with something else below them.
        let (mut open, mut same, mut other) = (all, Rows::default(), Rows::default());
        for area in below.iter().rev() {
            let alike = area.colour.is_some_and(|c| near(c, run.ink));
            // A line is no ground that letters surely stand on, but may take them away.
            if !area.meets(run) || area.line && !alike {
                continue;
            }
            let most = area.reach(run, cells, budget)?.and(open);
            if alike {
                same = same.or(most);
                open = open.less(most);
            } else {
                other = other.or(most);
                // A picture or a pattern may have the colour of the letters itself, but it
                // does not say so.
                if let (Some(_), Some(least)) = (area.colour, area.least) {
                    open = open.less(run.body.points(cells, |p| within(least, p)));
                }
            }
            if open.none() {
                break;
            }
        }
        // White letters do not show on the bare page, unless the document puts them on a dark ground.
        if !dark && run.ink.iter().all(|v| *v >= 60) {
            same = same.or(open.less(other));
        }
        if same.letter() {
            return Some(false);
        }
    }
    let mut over = Rows::default();
    for area in above {
        if area.meets(run) {
            over = over.or(area.reach(run, cells, budget)?);
        }
    }
    Some(!over.letter())
}

/// The shapes of an area with the brush, by how much of their box they surely fill.
#[derive(Clone, Copy)]
enum Shape {
    Box,
    /// Corners rounded by these radii.
    Round(Point),
    Oval,
    Part,
}

impl Drawing<'_> {
    /// What the brush of the context paints: a plain colour, or one that it does not say.
    /// `None` for a hollow brush.
    fn brushed(&self) -> Option<Option<[u8; 3]>> {
        if self.dc.pattern.is_some() {
            return Some(None);
        }
        self.dc.fill.map(|colour| Some(level(colour)))
    }
    /// An area is painted. A box that is not known is the whole drawing.
    fn painted(&mut self, most: Option<Span>, least: Option<Span>, colour: Option<[u8; 3]>) {
        let (clip, meta) = (&self.dc.shows, &self.dc.meta);
        let Some(most) = (clip.bound(most.unwrap_or(ALL))).and_then(|most| meta.bound(most)) else {
            return;
        };
        let least = (least.and_then(|l| clip.part(l))).and_then(|l| meta.part(l));
        if let Some(scene) = &mut self.scene {
            scene.areas.push(Area {
                most,
                least,
                colour,
                corners: Box::default(),
                pen: 0.,
                line: false,
            });
        }
    }
    /// From here on the drawing is mirrored. Its places do not compare with those before it,
    /// and a crop is not mirrored.
    fn mirrored(&mut self) {
        let clipped = !(self.dc.meta.shows(ALL) && self.dc.shows.shows(ALL));
        let begun = (self.scene.as_ref()).is_some_and(|s| s.areas.len() + s.runs.len() > 0);
        if clipped || begun {
            self.painted(None, None, None);
            self.dc.meta = Sight::unknown();
        }
    }
    /// The brush of the context fills an area, with the raster operation in force.
    fn brush_over(&mut self, most: Option<Span>, least: Option<Span>) {
        let Some(colour) = self.brushed() else {
            return;
        };
        if self.dc.mix != 11 {
            let whole = |span| self.dc.shows.shows(span) && self.dc.meta.shows(span);
            self.cuts |= self.clipped && !most.is_some_and(whole);
            self.filled += 1;
        }
        match self.dc.mix {
            11 => (),
            1 => self.painted(most, least, Some([0; 3])),
            16 => self.painted(most, least, Some([63; 3])),
            13 => self.painted(most, least, colour),
            // The colours below and that of the brush make another one.
            _ => self.painted(most, None, colour),
        }
    }
    /// A path bracket takes the figure, or the brush fills it.
    fn shaped(&mut self, p: Point, q: Point, shape: Shape) -> Result<()> {
        let t = self.matrix()?;
        let found = placed(t, p, q);
        let trace = self.scene.as_mut().and_then(Scene::bracket);
        if let Some(trace) = trace {
            match (shape, found) {
                (Shape::Box, Some((span, true))) => {
                    let [l, t, r, b] = span;
                    let corners = [(l, t), (r, t), (r, b), (l, b)];
                    trace.figure(&corners.map(Point::from), Some(span));
                }
                _ => trace.curve(found.map(|f| f.0)),
            }
            return Ok(());
        }
        // The corners of a curve reach three tenths into its box or its corner.
        const BOW: f32 = 0.3;
        let inset = match shape {
            Shape::Box => Some(Point::zero()),
            Shape::Round(r) => Some(Point::from_xy(BOW * r.x.abs(), BOW * r.y.abs())),
            Shape::Oval => Some(Point::from_xy(
                BOW / 2. * (q.x - p.x).abs(),
                BOW / 2. * (q.y - p.y).abs(),
            )),
            Shape::Part => None,
        };
        let least = inset.and_then(|i| {
            let (l, r) = (p.x.min(q.x) + i.x, p.x.max(q.x) - i.x);
            let (top, foot) = (p.y.min(q.y) + i.y, p.y.max(q.y) - i.y);
            let inner = placed(t, Point::from_xy(l, top), Point::from_xy(r, foot))?;
            (l < r && top < foot && inner.1).then_some(inner.0)
        });
        self.brush_over(found.map(|f| f.0), least);
        Ok(())
    }
    /// The brush fills one or more polygons.
    fn polygon(&mut self, points: &[Point], figures: usize) {
        if points.is_empty() {
            return;
        }
        let most = around(points.iter().copied());
        let trace = self.scene.as_mut().and_then(Scene::bracket);
        match trace {
            Some(trace) if figures == 1 => trace.figure(points, most),
            Some(trace) => trace.curve(most),
            None => {
                let least = (figures == 1).then(|| rectangle(points)).flatten();
                let before = self.scene.as_ref().map_or(0, |s| s.areas.len());
                self.brush_over(most, least);
                let pen = self.dc.pen.width.abs() * f32::from(self.dc.pen.style & 15 != 5);
                if figures == 1
                    && most.is_some()
                    && least.is_none()
                    && let Ok((x, y)) = self.matrix().map(|t| t.get_scale())
                    && let Some(scene) = &mut self.scene
                {
                    for area in &mut scene.areas[before..] {
                        area.corners = points.into();
                        // Half as wide on each side, and wider where two sides meet.
                        area.pen = pen * x.max(y);
                    }
                }
            }
        }
    }
    /// A picture is copied into the drawing, or a pattern with a raster operation.
    fn copied(&mut self, at: Point, size: Point, rop: u32, source: bool) -> Result<()> {
        let end = Point::from_xy(at.x + size.x, at.y + size.y);
        let found = placed(self.matrix()?, at, end);
        let most = found.map(|f| f.0);
        let least = found.filter(|f| f.1).map(|f| f.0);
        match rop {
            0x00AA_0029 => (),
            0x0000_0042 => self.painted(most, least, Some([0; 3])),
            0x00FF_0062 => self.painted(most, least, Some([63; 3])),
            0x00F0_0021 if !source => {
                if let Some(colour) = self.brushed() {
                    self.painted(most, least, colour);
                }
            }
            _ => self.painted(most, None, None),
        }
        Ok(())
    }
    /// The clip is combined with rectangles in the pixels of the device.
    fn region(&mut self, region: Record<'_>, mode: u32) -> Result<()> {
        let (area, hole) = self.rectangles(region)?;
        self.dc.shows = self.dc.shows.combined(mode, area, hole);
        Ok(())
    }
    /// What the rectangles of a region hold, and the box around them.
    fn rectangles(&self, region: Record<'_>) -> Result<(Sight, Option<(Span, bool)>)> {
        let count = region.dword(8)? as usize;
        let mut spans = Vec::new();
        let mut hole: Option<Span> = None;
        for i in 0..count {
            let at = 32 + i * 16;
            let Some((span, _)) = placed(self.device, region.pair(at)?, region.pair(at + 8)?)
            else {
                return Ok((Sight::unknown(), None));
            };
            let [l, t, r, b] = hole.unwrap_or(span);
            hole = Some([
                l.min(span[0]),
                t.min(span[1]),
                r.max(span[2]),
                b.max(span[3]),
            ]);
            if spans.len() <= MOST {
                spans.push(span);
            }
        }
        // The box around several rectangles is more than they hold.
        Ok((Sight::new(spans, false), hole.map(|h| (h, count == 1))))
    }

    /// While the words are gathered: the clip and what is painted, record by record. A record
    /// that cannot be read shows nothing for sure and may paint anywhere.
    pub(super) fn watch_emf(&mut self, k: u32, r: Record<'_>) {
        if self.scene.is_some() && self.look_emf(k, r).is_err() {
            match k {
                26 | 28..=30 | 67 | 75 => {
                    self.doubt = true;
                    self.dc.shows = Sight::unknown();
                }
                _ => self.painted(None, None, None),
            }
        }
        // The pen draws over what the brush fills. Paths and single lines come from the walk.
        if matches!(k, 2..=8 | 41..=47 | 55 | 56 | 63 | 64 | 85..=92)
            && self.followed(matches!(k, 5 | 6 | 55 | 88 | 89))
        {
            let found = match k {
                63 | 64 => Ok(()),
                41 | 56 | 92 => Err(short()),
                _ => self.figure_emf(k, r),
            };
            if found.is_err() {
                self.painted(None, None, None);
            }
        }
    }
    fn look_emf(&mut self, k: u32, r: Record<'_>) -> Result<()> {
        match k {
            26 => {
                self.clipped = true;
                self.shift_clip(r.pair(8)?)?;
            }
            28 => {
                self.dc.meta = self.dc.meta.both(&self.dc.shows);
                self.dc.shows = Sight::default();
            }
            29 | 30 => self.clip_box(r.pair(8)?, r.pair(16)?, k == 29)?,
            75 => {
                let (size, mode) = (r.dword(8)? as usize, r.dword(12)?);
                if size == 0 {
                    self.clipped |= mode != 5;
                    self.dc.shows = if mode == 5 {
                        Sight::default()
                    } else {
                        Sight::unknown()
                    };
                } else {
                    let region = Record(r.slice(16, size)?);
                    if matches!(mode, 1 | 2 | 5)
                        && let Some((p, q)) = tiled(region)?
                    {
                        self.clipped |= !self.covers(bounds(p, q).ok(), Some(self.device));
                        let box_in_drawing = placed(self.device, p, q);
                        self.dc.shows = self.dc.shows.combined(
                            mode,
                            Sight::only(box_in_drawing),
                            box_in_drawing,
                        );
                        return Ok(());
                    }
                    let whole = region.dword(8)? == 1
                        && matches!(mode, 1 | 2 | 5)
                        && self.covers(
                            bounds(region.pair(32)?, region.pair(40)?).ok(),
                            Some(self.device),
                        );
                    self.clipped |= !whole;
                    self.region(region, mode)?;
                }
            }
            70 => {
                let data = r.slice(12, r.dword(8)? as usize)?;
                if data.starts_with(b"EMF+") {
                    self.watch_plus(data);
                }
            }
            // Path brackets.
            59 => self.trace(Some(Trace::default())),
            60 => {
                if let Some(trace) = self.scene.as_mut().and_then(Scene::bracket) {
                    trace.ended = true;
                }
            }
            64 => self.outlined(),
            68 => self.trace(None),
            // A widened path.
            66 => {
                if let Some(trace) = self.scene.as_mut().and_then(|s| s.trace.as_mut()) {
                    trace.curve(None);
                }
            }
            62 | 63 => {
                let lettered = (self.scene.as_ref())
                    .and_then(|s| s.trace.as_ref())
                    .is_some_and(|t| !t.runs.is_empty());
                if lettered {
                    // Letters fill themselves, and nothing around them.
                    match self.brushed() {
                        Some(Some(ink)) if self.dc.mix == 13 => self.used(Some(ink)),
                        None if k == 63 => self.outlined(),
                        _ => self.used(None),
                    };
                } else if let Some(trace) = self.scene.as_mut().map(|s| s.take(None))
                    && trace.most.is_some()
                {
                    self.brush_over(trace.most, trace.rectangle());
                }
            }
            67 => {
                let mode = r.dword(8)?;
                let trace = self.scene.as_mut().map(|s| s.take(None));
                let trace = trace.unwrap_or_default();
                let (area, hole) = trace.clip();
                let rectangle = hole
                    .filter(|(_, exact)| *exact && matches!(mode, 1 | 2 | 5))
                    .map(|(span, _)| span);
                let rectangle = rectangle.and_then(|[l, t, r, b]| Rect::from_ltrb(l, t, r, b));
                self.clipped |= !self.covers(rectangle, Some(Transform::identity()));
                self.dc.shows = self.dc.shows.combined(mode, area, hole);
            }
            27 => {
                let to = self.mapped(r.pair(8)?)?;
                if let Some(trace) = self.scene.as_mut().and_then(Scene::bracket) {
                    trace.start = Some(to);
                }
            }
            54 => {
                let to = self.mapped(r.pair(8)?)?;
                self.lines(&[to])?;
            }
            6 | 89 if self.tracing() => {
                let (points, _) = self.points(k, r)?;
                self.lines(&points)?;
            }
            4 | 87 if self.tracing() => {
                let (points, _) = self.points(k, r)?;
                if let Some(trace) = self.scene.as_mut().and_then(Scene::bracket)
                    && let Some((first, rest)) = points.split_first()
                {
                    trace.start = Some(*first);
                    trace.lines(*first, rest);
                }
            }
            2 | 5 | 7 | 85 | 88 | 90 if self.tracing() => {
                let (mut points, _) = self.points(k, r)?;
                // Only two of them go on from where the last one ended.
                if matches!(k, 5 | 88) {
                    points.push(self.mapped(self.dc.current)?);
                }
                self.curve(around(points));
            }
            3 | 8 | 86 | 91 => {
                let (points, figures) = self.points(k, r)?;
                self.polygon(&points, figures);
            }
            42 => self.shaped(r.pair(8)?, r.pair(16)?, Shape::Oval)?,
            43 => self.shaped(r.pair(8)?, r.pair(16)?, Shape::Box)?,
            44 => {
                let corner = r.pair(24)?;
                let radii = Point::from_xy(corner.x / 2., corner.y / 2.);
                self.shaped(r.pair(8)?, r.pair(16)?, Shape::Round(radii))?;
            }
            46 | 47 => self.shaped(r.pair(8)?, r.pair(16)?, Shape::Part)?,
            // Arcs, single points and short text of a path.
            41 | 45 | 55 | 56 | 92 | 108 if self.tracing() => self.curve(None),
            53 => self.brush_over(None, None),
            71 | 74 => {
                // [MS-EMF] 2.3.5.8 and 2.3.5.38: the region stands behind the brush, if any.
                let colour = if k == 74 {
                    self.brushed()
                } else {
                    self.brush_of(r.dword(28)?)
                };
                if let Some(colour) = colour {
                    let region =
                        Record(r.slice(if k == 74 { 28 } else { 32 }, r.dword(24)? as usize)?);
                    let (area, hole) = self.rectangles(region)?;
                    let least = area.part(ALL);
                    self.painted(hole.map(|h| h.0), least, colour);
                }
            }
            115 if r.dword(8)? != 0 => self.mirrored(),
            76..=78 | 114 | 116 => {
                let rop = if k == 114 || k == 116 {
                    0
                } else {
                    r.dword(40)?
                };
                let source = k > 76 || r.dword(88)? != 0;
                self.copied(r.pair(24)?, r.pair(32)?, rop, source)?;
            }
            80 => {
                // Its size is in pixels of the device, but is often read like the others.
                let (at, size) = (r.pair(24)?, r.pair(40)?);
                self.copied(at, size, 1, true)?;
                let start = self.mapped(at)?;
                let (w, h) = (size.x * self.device.sx, size.y * self.device.sy);
                let end = Point::from_xy(start.x + w, start.y + h);
                self.painted(around([start, end]), None, None);
            }
            81 => self.copied(r.pair(24)?, r.pair(72)?, r.dword(68)?, true)?,
            79 => self.painted(None, None, None),
            118 => {
                let mut points = Vec::new();
                for i in 0..r.dword(24)? as usize {
                    points.push(self.mapped(r.pair(36 + 16 * i)?)?);
                }
                self.painted(around(points), None, None);
            }
            _ => (),
        }
        Ok(())
    }
    /// As for the records of an EMF.
    pub(super) fn watch_wmf(&mut self, k: u32, r: Record<'_>) {
        if self.scene.is_some() && self.look_wmf(k, r).is_err() {
            match k {
                0x0220 | 0x0415 | 0x0416 | 0x012c => {
                    self.doubt = true;
                    self.dc.shows = Sight::unknown();
                }
                _ => self.painted(None, None, None),
            }
        }
        let lines = matches!(
            k,
            0x0324 | 0x0325 | 0x0418 | 0x041b | 0x0538 | 0x061c | 0x0817 | 0x081a | 0x0830
        );
        if lines && self.followed(false) && self.figure_wmf(k, r).is_err() {
            self.painted(None, None, None);
        }
    }
    fn look_wmf(&mut self, k: u32, r: Record<'_>) -> Result<()> {
        match k {
            0x0220 => {
                self.clipped = true;
                self.shift_clip(r.reverse(0)?)?;
            }
            0x0149 if r.word(0)? != 0 => self.mirrored(),
            0x0415 | 0x0416 => self.clip_box(r.reverse(0)?, r.reverse(4)?, k == 0x0415)?,
            0x012c => {
                // Object 0 stands for no region, unless the first object is one.
                let id = u32::from(r.word(0)?);
                let none = id == 0 && !matches!(self.objects.get(&0), Some(Object::Region));
                self.clipped |= !none;
                self.dc.shows = if none {
                    Sight::default()
                } else {
                    Sight::unknown()
                };
            }
            0x041b => self.shaped(r.reverse(0)?, r.reverse(4)?, Shape::Box)?,
            0x0418 => self.shaped(r.reverse(0)?, r.reverse(4)?, Shape::Oval)?,
            0x061c => {
                let corner = r.reverse(0)?;
                let radii = Point::from_xy(corner.x / 2., corner.y / 2.);
                self.shaped(r.reverse(4)?, r.reverse(8)?, Shape::Round(radii))?;
            }
            0x081a | 0x0830 => self.shaped(r.reverse(8)?, r.reverse(12)?, Shape::Part)?,
            0x0324 | 0x0538 => {
                let figures = usize::from(if k == 0x0324 { 1 } else { r.word(0)? });
                let (mut total, mut start) = (usize::from(r.word(0)?), 2);
                if k == 0x0538 {
                    total = 0;
                    for i in 0..figures {
                        total += usize::from(r.word(2 + 2 * i)?);
                    }
                    start = 2 + 2 * figures;
                }
                let mut points = Vec::with_capacity(total.min(r.0.len() / 4));
                for i in 0..total {
                    points.push(r.point(start + 4 * i)?);
                }
                if !points.is_empty() {
                    self.matrix()?.map_points(&mut points);
                }
                self.polygon(&points, figures);
            }
            // Fills up to a border, and fills of a region.
            0x0419 | 0x0548 | 0x012b => self.brush_over(None, None),
            0x0228 => {
                if let Some(colour) = self.brush_of(u32::from(r.word(2)?)) {
                    self.painted(None, None, colour);
                }
            }
            0x061d => self.copied(r.reverse(8)?, r.reverse(4)?, r.dword(0)?, false)?,
            // Without a bitmap, a word that says nothing stands before the size.
            0x0922 | 0x0940 if r.0.len() == 18 => {
                self.copied(r.reverse(14)?, r.reverse(10)?, r.dword(0)?, false)?;
            }
            0x0922 | 0x0940 => {
                self.copied(r.reverse(12)?, r.reverse(8)?, r.dword(0)?, true)?;
            }
            0x0b23 | 0x0b41 => {
                self.copied(r.reverse(16)?, r.reverse(12)?, r.dword(0)?, true)?;
            }
            0x0f43 => self.copied(r.reverse(18)?, r.reverse(14)?, r.dword(0)?, true)?,
            0x0d33 => self.copied(r.reverse(14)?, r.reverse(10)?, 1, true)?,
            _ => (),
        }
        Ok(())
    }

    pub(super) fn mapped(&self, mut p: Point) -> Result<Point> {
        self.matrix()?.map_point(&mut p);
        Ok(p)
    }
    /// The clip moves by a distance in logical units.
    fn shift_clip(&mut self, by: Point) -> Result<()> {
        let (start, end) = (self.mapped(Point::zero())?, self.mapped(by)?);
        let by = Point::from_xy(end.x - start.x, end.y - start.y);
        self.dc.shows = if by.x.is_finite() && by.y.is_finite() {
            self.dc.shows.moved(by)
        } else {
            Sight::unknown()
        };
        Ok(())
    }
    /// The clip loses a rectangle, or everything outside it.
    fn clip_box(&mut self, p: Point, q: Point, hole: bool) -> Result<()> {
        let t = self.matrix()?;
        let whole = !hole && self.covers(bounds(p, q).ok(), Some(t));
        self.clipped |= !whole;
        let found = placed(t, p, q);
        self.dc.shows = if hole {
            self.dc.shows.without(found)
        } else {
            self.dc.shows.both(&Sight::only(found))
        };
        Ok(())
    }
    fn trace(&mut self, trace: Option<Trace>) {
        if let Some(scene) = &mut self.scene {
            scene.take(None);
            scene.trace = trace;
        }
    }
    /// The path is used up, and its letters show in this colour.
    fn used(&mut self, ink: Option<[u8; 3]>) {
        if let Some(scene) = &mut self.scene {
            scene.take(ink);
        }
    }
    /// The path is drawn with the pen of the context.
    fn outlined(&mut self) {
        let pen = &self.dc.pen;
        let drawn = pen.style & 15 != 5 && self.dc.mix == 13;
        self.used(drawn.then(|| level(pen.color)));
    }
    /// How wide the pen of the context draws, in pixels. The widest line is noted.
    pub(super) fn drawn(&mut self) -> Option<f32> {
        let pen = &self.dc.pen;
        if self.scene.is_none() || pen.style & 15 == 5 || self.dc.mix == 11 {
            return None;
        }
        let (x, y) = self.matrix().ok()?.get_scale();
        let width = pen.width.abs() * x.max(y);
        self.widest = self.widest.max(width);
        Some(width)
    }
    /// Whether a record that draws is followed: its pen can hide letters, or it is part of a path
    /// whose pen is not known yet, or the next line starts where it `ends`.
    fn followed(&mut self, ends: bool) -> bool {
        let width = self.drawn();
        self.broad.is_some_and(|broad| {
            ends || self.tracing() || width.is_some_and(|width| width >= broad)
        })
    }
    /// How wide a line is at least that hides one of the letters, if there is one.
    pub(super) fn hiding(&self) -> Option<f32> {
        let runs = self.scene.iter().flat_map(|scene| &scene.runs);
        let least = runs.map(|run| run.body.size).min_by(f32::total_cmp)?;
        Some(BROAD * least).filter(|broad| self.widest >= *broad)
    }
    /// The pen of the context draws the figures of a path.
    pub(super) fn stroked(&mut self, path: &Path) {
        let (Some(width), Ok(t)) = (self.drawn(), self.matrix()) else {
            return;
        };
        if self.broad.is_none_or(|broad| width < broad) {
            return;
        }
        // A pen of the style 6 stays inside of a box.
        let half = if self.dc.pen.style & 15 == 6 {
            width
        } else {
            width / 2.
        };
        let colour = match self.dc.mix {
            1 => Some([0; 3]),
            13 => Some(level(self.dc.pen.color)),
            16 => Some([63; 3]),
            _ => None,
        };
        let mut figures: Vec<Vec<Point>> = Vec::new();
        for segment in path.segments() {
            if let PathSegment::MoveTo(p) = segment {
                figures.push(vec![p]);
                continue;
            }
            let Some(figure) = figures.last_mut() else {
                continue;
            };
            let from = figure[figure.len() - 1];
            let mut curve = |at: &dyn Fn(f32) -> Point| {
                figure.extend((1..=PARTS).map(|i| at(f32::from(i) / f32::from(PARTS))));
            };
            match segment {
                PathSegment::LineTo(p) => figure.push(p),
                PathSegment::QuadTo(a, p) => {
                    curve(&|s| mixed(mixed(from, a, s), mixed(a, p, s), s));
                }
                PathSegment::CubicTo(a, b, p) => curve(&|s| {
                    let (c, d, e) = (mixed(from, a, s), mixed(a, b, s), mixed(b, p, s));
                    mixed(mixed(c, d, s), mixed(d, e, s), s)
                }),
                PathSegment::MoveTo(_) => (),
                PathSegment::Close => figure.push(figure[0]),
            }
        }
        let (style, limit) = (self.dc.pen.style, self.dc.miter);
        // A move alone draws nothing.
        for mut figure in figures.into_iter().filter(|figure| figure.len() > 1) {
            t.map_points(&mut figure);
            let corners = pointed(figure, half, style, limit);
            let most = around(corners.iter().copied());
            let before = self.scene.as_ref().map_or(0, |s| s.areas.len());
            let most = most.map(|[l, t, r, b]| [l - half, t - half, r + half, b + half]);
            self.painted(most, None, colour);
            if most.is_some()
                && let Some(scene) = &mut self.scene
            {
                for area in &mut scene.areas[before..] {
                    (area.corners, area.pen, area.line) = (corners.as_slice().into(), half, true);
                }
            }
        }
    }
    pub(super) fn tracing(&self) -> bool {
        self.scene
            .as_ref()
            .is_some_and(|s| s.trace.as_ref().is_some_and(|t| !t.ended))
    }
    fn curve(&mut self, most: Option<Span>) {
        if let Some(trace) = self.scene.as_mut().and_then(Scene::bracket) {
            trace.curve(most);
        }
    }
    fn lines(&mut self, to: &[Point]) -> Result<()> {
        if self.tracing() {
            let from = self.mapped(self.dc.current)?;
            if let Some(trace) = self.scene.as_mut().and_then(Scene::bracket) {
                trace.lines(from, to);
            }
        }
        Ok(())
    }
    /// The points of a record of lines or curves in the pixels of the drawing, and how many
    /// figures they are.
    pub(super) fn points(&self, k: u32, r: Record<'_>) -> Result<(Vec<Point>, usize)> {
        let small = k >= 85;
        let kind = if small { k - 83 } else { k };
        let count = r.dword(24)? as usize;
        let (figures, total, start) = if matches!(kind, 7 | 8) {
            let start = count.checked_mul(4).and_then(|n| n.checked_add(32));
            (count, r.dword(28)? as usize, start.ok_or_else(short)?)
        } else {
            (1, count, 28)
        };
        let stride = if small { 4 } else { 8 };
        let data = Record(r.slice(start, total.checked_mul(stride).ok_or_else(short)?)?);
        let mut points = Vec::with_capacity(total);
        for i in 0..total {
            points.push(if small {
                data.point(i * 4)?
            } else {
                data.pair(i * 8)?
            });
        }
        self.matrix()?.map_points(&mut points);
        Ok((points, figures))
    }
    /// What the brush with this handle paints, as [`Self::brushed`].
    fn brush_of(&self, id: u32) -> Option<Option<[u8; 3]>> {
        if id & 0x8000_0000 != 0 {
            let shade = [255u8, 192, 128, 64, 0].get((id & 0x7fff_ffff) as usize);
            return shade.map(|&v| Some(level(Color::from_rgba8(v, v, v, 255))));
        }
        match self.objects.get(&id) {
            Some(Object::Brush(colour)) => colour.map(|c| Some(level(c))),
            _ => Some(None),
        }
    }
    /// An area that EMF+ records paint.
    pub(super) fn painted_path(&mut self, path: &Path, t: Transform, colour: Color) {
        let rect = path.bounds();
        let (p, q) = (
            Point::from_xy(rect.left(), rect.top()),
            Point::from_xy(rect.right(), rect.bottom()),
        );
        self.painted(placed(t, p, q).map(|f| f.0), None, Some(level(colour)));
    }
    /// The whole drawing is painted in one colour.
    pub(super) fn cleared(&mut self, colour: Color) {
        self.painted(None, Some(ALL), Some(level(colour)));
    }
    /// The rectangle that a text record paints in the colour of the background.
    pub(super) fn backed(&mut self, area: Rect) -> Result<()> {
        let (p, q) = (
            Point::from_xy(area.left(), area.top()),
            Point::from_xy(area.right(), area.bottom()),
        );
        let found = placed(self.matrix()?, p, q);
        let least = found.filter(|f| f.1).map(|f| f.0);
        let paper = level(self.dc.paper);
        self.painted(found.map(|f| f.0), least, Some(paper));
        Ok(())
    }
    /// Whether the rectangle of a text record holds its letters.
    pub(super) fn fits(&self, area: Rect, t: Transform, body: Body) -> bool {
        let (p, q) = (
            Point::from_xy(area.left(), area.top()),
            Point::from_xy(area.right(), area.bottom()),
        );
        let area = Sight::only(placed(t, p, q));
        body.span().is_some_and(|span| area.shows(span))
    }
    /// The background of a run covers what stood there before. Its length is `sure` when the
    /// record stores the widths of the letters. Returns how many areas were painted before.
    pub(super) fn ground(&mut self, cell: Body, sure: bool) -> usize {
        let below = self.scene.as_ref().map_or(0, |s| s.areas.len());
        if self.dc.opaque && !self.tracing() {
            let found = cell.cell();
            let least = found.filter(|f| f.1 && sure).map(|f| f.0);
            let paper = level(self.dc.paper);
            self.painted(found.map(|f| f.0), least, Some(paper));
        }
        below
    }
    /// Whether the clips in force surely show these letters.
    pub(super) fn clear(&self, body: Body) -> bool {
        let beside = self.scene.as_ref().and_then(|s| s.beside.as_ref());
        body.span().is_some_and(|span| {
            self.dc.shows.shows(span)
                && self.dc.meta.shows(span)
                && beside.is_none_or(|b| b.clip.shows(span))
        })
    }
    /// The words that surely show of a run that a clip cuts, with the place of each part, and the
    /// letters that are left. Nothing shows for sure unless the record says how far each letter
    /// advances and the letters follow each other from left to right. An ideograph is a word.
    pub(super) fn uncut(
        &self,
        letters: &str,
        advances: &[Point],
        body: Body,
        fits: impl Fn(Body) -> bool,
    ) -> (Vec<(std::ops::Range<usize>, Body)>, String) {
        let whole: f32 = advances.iter().map(|a| a.x).sum();
        let placed = letters.chars().count() == advances.len()
            && advances.iter().all(|a| a.x >= 0. && a.y == 0.)
            && whole > 0.
            && !letters.chars().any(turns);
        if !placed || self.tracing() {
            return Default::default();
        }
        // Each word: where it begins and ends among the letters, and along the baseline.
        let mut words: Vec<(std::ops::Range<usize>, [f32; 2])> = Vec::new();
        let (mut at, mut open) = (0., false);
        for ((i, c), advance) in letters.char_indices().zip(advances) {
            let from = at;
            at += advance.x * body.length / whole;
            if c.is_whitespace() {
                open = false;
                continue;
            }
            let alone = c >= '\u{2e80}';
            match words.last_mut().filter(|_| open && !alone) {
                Some((word, along)) => (word.end, along[1]) = (i + c.len_utf8(), at),
                None => words.push((i..i + c.len_utf8(), [from, at])),
            }
            open = !alone;
        }
        let part = |[from, to]: [f32; 2]| Body {
            start: Point::from_xy(
                body.start.x + body.along.x * from,
                body.start.y + body.along.y * from,
            ),
            length: to - from,
            ..body
        };
        let shows =
            |along| Some(part(along)).filter(|&b| b.length > 0. && self.clear(b) && fits(b));
        let mut parts: Vec<(std::ops::Range<usize>, Body)> = Vec::new();
        let (mut from, mut rest, mut kept) = (None, String::new(), 0);
        for (word, along) in words {
            // Words that show side by side stay together.
            let joined = from.and_then(|from| shows([from, along[1]]));
            if let Some((body, last)) = joined.zip(parts.last_mut()) {
                (last.0.end, last.1) = (word.end, body);
            } else if let Some(body) = shows(along) {
                rest.push_str(&letters[kept..word.start]);
                from = Some(along[0]);
                parts.push((word.clone(), body));
            } else {
                from = None;
                continue;
            }
            kept = word.end;
        }
        rest.push_str(&letters[kept..]);
        (parts, rest)
    }
    /// Letters of a run that no clip surely shows.
    pub(super) fn concealed(&mut self, letters: String) {
        if let Some(scene) = &mut self.scene
            && !letters.trim().is_empty()
        {
            scene.hidden.push(letters);
        }
    }
    /// Mirrored letters, whose place is not known, and their background.
    pub(super) fn unplaced(&mut self, letters: String) {
        if self.tracing() {
            self.curve(None);
        } else if self.dc.opaque {
            self.painted(None, None, None);
        }
        self.concealed(letters);
    }
    /// A run of text is drawn over so many areas and its background. `body` is as long as its
    /// letters may be, and `fits` says whether the record's own rectangle holds them.
    pub(super) fn lettered(&mut self, piece: words::Piece, body: Body, fits: bool, below: usize) {
        let (ink, paper) = (level(self.dc.ink), level(self.dc.paper));
        // Text paints its background unless a record says otherwise. Not every viewer keeps to
        // that, so without a record the letters have to show both ways.
        let (opaque, told) = (self.dc.opaque, self.dc.told);
        let shown = body.span().filter(|_| self.clear(body));
        let Some(scene) = &mut self.scene else {
            return;
        };
        let above = scene.areas.len();
        let large = body.size >= scene.least;
        let modern = scene.beside.as_ref().and_then(plus::Beside::dc_position);
        let run = |span: Span, grounded: bool| Run {
            piece,
            body,
            span,
            ink,
            grounded,
            below,
            above,
            modern,
        };
        match (shown.filter(|_| fits && large), scene.bracket()) {
            (Some(span), Some(path)) => {
                path.curve(body.cell().map(|cell| cell.0));
                path.runs.push(run(span, false));
            }
            (Some(span), None) if !(opaque && near(ink, paper)) => {
                scene.runs.push(run(span, opaque && told));
            }
            (None, Some(path)) => {
                path.curve(None);
                scene.hidden.push(run(ALL, false).piece.text);
            }
            _ => scene.hidden.push(run(ALL, false).piece.text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [u8; 3] = [63; 3];
    const BLACK: [u8; 3] = [0; 3];
    const BLUE: [u8; 3] = [0, 0, 40];

    fn body(x: f32, y: f32, letters: usize) -> Body {
        Body {
            start: Point::from_xy(x, y),
            along: Point::from_xy(1., 0.),
            down: Point::from_xy(0., 1.),
            length: 10. * letters as f32,
            size: 20.,
        }
    }

    fn seen(ink: [u8; 3], before: Vec<Area>, after: Vec<Area>) -> bool {
        let body = body(100., 100., 6);
        let run = Run {
            piece: words::Piece {
                text: "letter".into(),
                start: body.start,
                along: body.along,
                length: body.length,
                height: body.size,
                exact: true,
            },
            span: body.span().unwrap(),
            body,
            ink,
            grounded: false,
            below: before.len(),
            above: before.len(),
            modern: None,
        };
        let areas: Vec<Area> = before.into_iter().chain(after).collect();
        visible(&run, &areas, false, &mut 1_000_000).unwrap()
    }

    fn area(span: Span, colour: [u8; 3]) -> Area {
        Area {
            most: span,
            least: Some(span),
            colour: Some(colour),
            corners: Box::default(),
            pen: 0.,
            line: false,
        }
    }

    #[test]
    fn a_clip_shows_what_all_its_records_leave() {
        let all = Sight::default();
        let left = all.both(&Sight::only(Some(([0., 0., 100., 50.], true))));
        assert!(left.shows([10., 10., 90., 40.]) && !left.shows([10., 10., 120., 40.]));
        let holed = left.without(Some(([40., 0., 60., 50.], true)));
        assert!(holed.shows([5., 5., 35., 45.]) && holed.shows([65., 5., 95., 45.]));
        assert!(!holed.shows([30., 5., 50., 45.]) && !holed.shows([5., 5., 95., 45.]));
        let moved = holed.moved(Point::from_xy(0., 100.));
        assert!(moved.shows([5., 105., 35., 145.]) && !moved.shows([5., 5., 35., 45.]));
        // A turned rectangle, a mode that is not known and a path with curves say nothing.
        assert!(
            !all.both(&Sight::only(Some(([0., 0., 9., 9.], false))))
                .shows([1., 1., 2., 2.])
        );
        assert!(
            !all.combined(3, Sight::default(), None)
                .shows([1., 1., 2., 2.])
        );
        assert!(
            all.combined(5, Sight::default(), None)
                .shows([1., 1., 2., 2.])
        );
        assert!(
            !all.combined(4, Sight::unknown(), None)
                .shows([1., 1., 2., 2.])
        );
        // More rectangles than are kept leave some out and never add one.
        let many = (0..100)
            .map(|i| [i as f32 * 10., 0., i as f32 * 10. + 5., 9.])
            .collect();
        let many = Sight::new(many, false);
        assert!(many.shows([0., 0., 5., 9.]) && !many.shows([990., 0., 995., 9.]));
        assert!(many.more && many.bound([0., 0., 2000., 9.]) == Some([0., 0., 2000., 9.]));
    }

    #[test]
    fn letters_show_on_another_colour_only() {
        let page = [0., 0., 400., 300.];
        assert!(seen(BLACK, vec![], vec![]));
        assert!(seen(BLACK, vec![area(page, WHITE)], vec![]));
        assert!(!seen(BLACK, vec![area(page, BLACK)], vec![]));
        // The same colour elsewhere, or below another one, does not matter.
        assert!(seen(BLACK, vec![area([0., 0., 90., 300.], BLACK)], vec![]));
        assert!(seen(
            BLACK,
            vec![area(page, BLACK), area([95., 80., 170., 110.], WHITE)],
            vec![]
        ));
        assert!(!seen(
            BLACK,
            vec![area(page, BLACK), area([95., 80., 130., 110.], WHITE)],
            vec![]
        ));
        // White letters need something below them.
        assert!(!seen(WHITE, vec![], vec![]));
        assert!(!seen(WHITE, vec![area([0., 0., 90., 300.], BLUE)], vec![]));
        assert!(seen(WHITE, vec![area(page, BLUE)], vec![]));
        assert!(!seen(
            WHITE,
            vec![area(page, BLUE), area(page, WHITE)],
            vec![]
        ));
        // A shape that may not reach a letter proves nothing over its own colour.
        let round = Area {
            least: None,
            ..area(page, BLUE)
        };
        assert!(!seen(WHITE, vec![area(page, WHITE), round], vec![]));
    }

    #[test]
    fn a_letter_that_is_painted_over_is_hidden_and_a_line_through_it_is_not() {
        assert!(!seen(
            BLACK,
            vec![],
            vec![area([0., 0., 400., 300.], WHITE)]
        ));
        assert!(!seen(
            BLACK,
            vec![],
            vec![area([138., 80., 152., 110.], WHITE)]
        ));
        assert!(seen(BLACK, vec![], vec![area([0., 94., 400., 95.,], BLUE)]));
        assert!(seen(
            BLACK,
            vec![],
            vec![area([133., 0., 134., 300.], BLUE)]
        ));
        assert!(seen(
            BLACK,
            vec![],
            vec![area([0., 104., 400., 300.], WHITE)]
        ));
        // Strips hide a letter together.
        let strips = (0..20).map(|i| area([0., 80. + i as f32, 400., 81. + i as f32], WHITE));
        assert!(!seen(BLACK, vec![], strips.collect()));
    }

    #[test]
    fn a_broad_line_hides_what_is_nearer_than_half_its_pen() {
        let line = |points: &[(f32, f32)], pen: f32, colour| {
            let corners: Vec<Point> = points.iter().map(|&p| p.into()).collect();
            let [l, t, r, b] = around(corners.iter().copied()).unwrap();
            Area {
                least: None,
                corners: corners.into(),
                pen,
                line: true,
                ..area([l - pen, t - pen, r + pen, b + pen], colour)
            }
        };
        let through = |pen| line(&[(0., 95.), (400., 95.)], pen, WHITE);
        assert!(!seen(BLACK, vec![], vec![through(8.)]));
        // Too thin, too far away, and beside its end.
        assert!(seen(BLACK, vec![], vec![through(1.9)]));
        let below = line(&[(0., 120.), (400., 120.)], 15., WHITE);
        assert!(seen(BLACK, vec![], vec![below]));
        let before = line(&[(0., 95.), (80., 95.)], 15., WHITE);
        assert!(seen(BLACK, vec![], vec![before]));
        // What a line goes around is free, and so is the way from its end to its start.
        let around_it = line(
            &[(60., 60.), (240., 60.), (240., 140.), (60., 140.)],
            9.,
            WHITE,
        );
        assert!(seen(BLACK, vec![], vec![around_it]));
        let open = [(60., 140.), (60., 60.), (240., 60.), (240., 95.)];
        assert!(seen(BLACK, vec![], vec![line(&open, 9., WHITE)]));
        // Below the letters, only their own colour matters.
        assert!(seen(BLACK, vec![through(8.)], vec![]));
        assert!(!seen(BLUE, vec![line(&open, 60., BLUE)], vec![]));
        let page = area([0., 0., 400., 300.], BLUE);
        assert!(!seen(WHITE, vec![page, through(8.)], vec![]));
    }

    #[test]
    fn a_line_goes_on_where_its_corners_are_points() {
        let points = |list: &[(f32, f32)]| list.iter().map(|&p| p.into()).collect::<Vec<Point>>();
        let turn = [(0., 0.), (50., 0.), (50., 50.)];
        assert_eq!(pointed(points(&turn), 5., 0, 10.), points(&turn));
        let out = [(50., 0.), (55., 0.), (50., 0.), (50., -5.), (50., 0.)];
        let sharp = [&turn[..1], &out, &turn[2..]].concat();
        assert_eq!(pointed(points(&turn), 5., 0x2000, 10.), points(&sharp));
        // Past the limit the corner is cut, and a line that turns back has none.
        assert_eq!(pointed(points(&turn), 5., 0x2000, 1.4), points(&turn));
        let back = [(0., 0.), (50., 0.), (0., 0.)];
        assert_eq!(pointed(points(&back), 5., 0x2000, 1e9), points(&back));
        // Straight on, in a closed figure, at the ends, and a dot.
        let on = [(0., 0.), (50., 0.), (90., 0.)];
        assert_eq!(pointed(points(&on), 5., 0x2000, 10.), points(&on));
        let closed = [(0., 0.), (50., 0.), (50., 50.), (0., 0.)];
        assert_eq!(pointed(points(&closed), 5., 0x2000, 10.).len(), 4 + 3 * 4);
        let ends = [(0., 0.), (-5., 0.), (0., 0.), (90., 0.), (95., 0.)];
        assert_eq!(
            pointed(points(&[(0., 0.), (90., 0.)]), 5., 0x0100, 10.),
            points(&ends)
        );
        let dot = [(7., 7.), (7., 7.)];
        assert_eq!(pointed(points(&dot), 5., 0x2100, 10.)[..2], points(&dot));
    }

    #[test]
    fn only_one_rectangle_along_the_axes_is_one() {
        let points = |list: &[(f32, f32)]| list.iter().map(|&p| p.into()).collect::<Vec<Point>>();
        let square = [(0., 0.), (9., 0.), (9., 5.), (0., 5.)];
        assert_eq!(rectangle(&points(&square)), Some([0., 0., 9., 5.]));
        let closed = [(0., 0.), (0., 5.), (9., 5.), (9., 0.), (0., 0.)];
        assert_eq!(rectangle(&points(&closed)), Some([0., 0., 9., 5.]));
        let open = [(0., 0.), (0., 5.), (9., 5.), (9., 0.), (4., 0.)];
        assert_eq!(rectangle(&points(&open)), None);
        let slanted = [(0., 0.), (9., 1.), (9., 5.), (0., 5.)];
        assert_eq!(rectangle(&points(&slanted)), None);
        let mut path = Trace {
            start: Some(Point::zero()),
            ..Trace::default()
        };
        path.lines(Point::zero(), &points(&closed)[1..]);
        // A move at the end adds nothing, a second figure does.
        path.start = Some(Point::from_xy(50., 50.));
        assert_eq!(path.rectangle(), Some([0., 0., 9., 5.]));
        path.lines(Point::zero(), &points(&[(60., 60.)]));
        assert_eq!(path.rectangle(), None);
        assert_eq!(path.most, Some([0., 0., 60., 60.]));
    }
}
