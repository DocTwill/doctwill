//! The geometry of a drawing told the way a person measures it: how far what
//! is drawn reaches, with arcs and bulges at their outermost points, and
//! which objects draw a closed shape, equal ones together.
use super::{Frame, grow, record};
use acadrust::{
    BlockRecord, CadDocument, EntityType, Vector3 as V,
    entities::{Polyline2D, Polyline3D, Vertex2D, Vertex3DPolyline},
    types::Matrix3,
};
use std::{
    collections::{BTreeMap, HashSet},
    f64::consts::{PI, TAU},
};

/// Points taken on each knot span of a spline.
const SPLINE_SAMPLES: usize = 16;
/// Most points taken on one spline.
const SPLINE_POINTS: usize = 4_096;
/// Deepest block nesting measured for the size of a block.
const DEPTH: usize = 16;
/// Sizes of equal closed shapes listed for one layer or block.
const SHAPE_KINDS: usize = 16;
/// Kinds and sizes told apart on one layer or block; the shapes of further
/// ones are counted.
const GROUPS: usize = 4_096;
/// Relative tolerance of right angles and equal sides: drawings store
/// rotated corners with a few decimals only.
const SQUARE: f64 = 1e-4;

/// Vertex flag of a point of the frame a polyline was fitted to (DXF
/// reference, VERTEX group 70).
const FRAME: u8 = 16;

/// The vertices a 2D polyline draws. A polyline fitted to a spline keeps the
/// frame it was fitted to only to fit it again; the frame is not drawn. One
/// that stores nothing but its frame keeps it.
pub(super) fn drawn_2d(v: &Polyline2D) -> Vec<&Vertex2D> {
    let drawn: Vec<_> = v
        .vertices
        .iter()
        .filter(|p| p.flags.bits() & FRAME == 0)
        .collect();
    if drawn.len() < 2 && drawn.len() < v.vertices.len() {
        return v.vertices.iter().collect();
    }
    drawn
}

/// The vertices a 3D polyline draws, as for [`drawn_2d`].
pub(super) fn drawn_3d(v: &Polyline3D) -> Vec<&Vertex3DPolyline> {
    let drawn: Vec<_> = v
        .vertices
        .iter()
        .filter(|p| p.flags & i32::from(FRAME) == 0)
        .collect();
    if drawn.len() < 2 && drawn.len() < v.vertices.len() {
        return v.vertices.iter().collect();
    }
    drawn
}

/// The points of an elliptic arc `c + u cos t + w sin t` that bound it: its
/// ends and every point where it turns in x or in y.
pub(super) fn arc(c: V, u: V, w: V, t0: f64, sweep: f64, b: &mut Option<[f64; 4]>) {
    if ![t0, sweep].iter().all(|v| v.is_finite()) {
        return;
    }
    let at = |t: f64| c + u * t.cos() + w * t.sin();
    if sweep.abs() >= TAU - 1e-12 {
        let (hx, hy) = (u.x.hypot(w.x), u.y.hypot(w.y));
        grow(b, c.x - hx, c.y - hy);
        grow(b, c.x + hx, c.y + hy);
        return;
    }
    let (lo, hi) = if sweep >= 0. {
        (t0, t0 + sweep)
    } else {
        (t0 + sweep, t0)
    };
    for t in [lo, hi] {
        let p = at(t);
        grow(b, p.x, p.y);
    }
    for turn in [w.x.atan2(u.x), w.y.atan2(u.y)] {
        for t in [turn, turn + PI] {
            let t = lo + (t - lo).rem_euclid(TAU);
            if t <= hi {
                let p = at(t);
                grow(b, p.x, p.y);
            }
        }
    }
}

/// A bulged segment from `p` to `q` as an arc in their plane: centre,
/// radius, start angle and signed sweep.
pub(super) fn bulge(
    p: (f64, f64),
    q: (f64, f64),
    bulge: f64,
) -> Option<((f64, f64), f64, f64, f64)> {
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    let chord = dx.hypot(dy);
    if !(bulge.is_finite() && bulge.abs() > 1e-12 && chord > 0. && chord.is_finite()) {
        return None;
    }
    let sweep = 4. * bulge.atan();
    let offset = (1. - bulge * bulge) / (4. * bulge);
    let centre = (p.0 + dx / 2. - dy * offset, p.1 + dy / 2. + dx * offset);
    let radius = (p.0 - centre.0).hypot(p.1 - centre.1);
    let start = (p.1 - centre.1).atan2(p.0 - centre.0);
    Some((centre, radius, start, sweep))
}

/// Widen `b` by a plane outline of `(x, y, bulge)` vertices in the plane
/// `axes` at height `z`, placed by `frame`.
fn outline(
    points: &[(f64, f64, f64)],
    closed: bool,
    axes: Matrix3,
    z: f64,
    frame: &Frame,
    b: &mut Option<[f64; 4]>,
) {
    let place = |x: f64, y: f64| frame.point(axes * V::new(x, y, z));
    for (k, &(x, y, s)) in points.iter().enumerate() {
        let p = place(x, y);
        grow(b, p.x, p.y);
        let next = if k + 1 < points.len() {
            points.get(k + 1)
        } else if closed {
            points.first()
        } else {
            None
        };
        if let Some(&(nx, ny, _)) = next
            && let Some(((cx, cy), r, t0, sweep)) = bulge((x, y), (nx, ny), s)
        {
            let c = place(cx, cy);
            let u = frame.direction(axes * V::new(r, 0., 0.));
            let w = frame.direction(axes * V::new(0., r, 0.));
            arc(c, u, w, t0, sweep, b);
        }
    }
}

/// A point of a rational B-spline by de Boor's algorithm on homogeneous points.
fn de_boor(span: usize, t: f64, degree: usize, knots: &[f64], points: &[[f64; 4]]) -> [f64; 4] {
    let mut d: Vec<[f64; 4]> = (0..=degree).map(|j| points[j + span - degree]).collect();
    for r in 1..=degree {
        for j in (r..=degree).rev() {
            let (a, z) = (knots[j + span - degree], knots[j + 1 + span - r]);
            let alpha = if z > a { (t - a) / (z - a) } else { 0. };
            for (k, v) in d[j].clone().iter().enumerate() {
                d[j][k] = (1. - alpha) * d[j - 1][k] + alpha * v;
            }
        }
    }
    d[degree]
}

/// Points on a spline: its fit points and points taken on each knot span; a
/// spline without valid knots gives its control points, which hold it.
fn spline(s: &acadrust::entities::Spline, frame: &Frame, b: &mut Option<[f64; 4]>) {
    for p in &s.fit_points {
        let p = frame.point(*p);
        grow(b, p.x, p.y);
    }
    match spline_points(s, frame) {
        Some(points) => points.into_iter().for_each(|p| grow(b, p.x, p.y)),
        None => {
            for p in &s.control_points {
                let p = frame.point(*p);
                grow(b, p.x, p.y);
            }
        }
    }
}

/// Points taken on each knot span of a spline, in the order of its
/// parameter, placed by `frame`; `None` for a spline without valid knots.
pub(super) fn spline_points(s: &acadrust::entities::Spline, frame: &Frame) -> Option<Vec<V>> {
    curve_points(s.degree, &s.knots, &s.control_points, &s.weights, frame)
}

/// Points taken on each knot span of a B-spline of `degree` with `knots`,
/// `controls` and their `weights` (all 1 unless one is given for each), in
/// the order of its parameter, placed by `frame`; `None` without valid knots.
pub(super) fn curve_points(
    degree: i32,
    knots: &[f64],
    controls: &[V],
    weights: &[f64],
    frame: &Frame,
) -> Option<Vec<V>> {
    let n = controls.len();
    let degree = usize::try_from(degree).unwrap_or(0);
    let valid = n > degree
        && (1..=16).contains(&degree)
        && knots.len() == n + degree + 1
        && knots.windows(2).all(|k| k[0] <= k[1])
        && knots.iter().all(|k| k.is_finite());
    if !valid {
        return None;
    }
    let weights: Vec<f64> = if weights.len() == n {
        weights.to_vec()
    } else {
        vec![1.; n]
    };
    let points: Vec<[f64; 4]> = controls
        .iter()
        .zip(&weights)
        .map(|(p, w)| [p.x * w, p.y * w, p.z * w, *w])
        .collect();
    let spans = (degree..n).filter(|&i| knots[i] < knots[i + 1]).count();
    let per = (SPLINE_POINTS / spans.max(1)).clamp(1, SPLINE_SAMPLES);
    let mut out = vec![];
    for span in degree..n {
        let (a, z) = (knots[span], knots[span + 1]);
        if a >= z {
            continue;
        }
        for k in 0..=per {
            let t = a + (z - a) * k as f64 / per as f64;
            let [x, y, zz, w] = de_boor(span, t, degree, knots, &points);
            if w.abs() > f64::MIN_POSITIVE {
                out.push(frame.point(V::new(x / w, y / w, zz / w)));
            }
        }
    }
    Some(out)
}

/// Widen `b` by what `e` draws, placed by `frame`. Returns whether `e` is
/// drawn geometry at all; texts, dimensions, hatches and views are not.
pub(super) fn reach(e: &EntityType, frame: &Frame, b: &mut Option<[f64; 4]>) -> bool {
    use EntityType::*;
    let mut put = |p: V| {
        let p = frame.point(p);
        grow(b, p.x, p.y);
    };
    match e {
        Line(v) => {
            put(v.start);
            put(v.end);
        }
        Point(v) => put(v.location),
        Circle(v) => {
            let (a, w) = v.axes_wcs();
            let c = frame.point(v.center_wcs());
            arc(
                c,
                frame.direction(a * v.radius),
                frame.direction(w * v.radius),
                0.,
                TAU,
                b,
            );
        }
        Arc(v) => {
            let axes = Matrix3::arbitrary_axis(v.normal);
            let c = frame.point(v.center_wcs());
            let u = frame.direction(axes * V::new(v.radius, 0., 0.));
            let w = frame.direction(axes * V::new(0., v.radius, 0.));
            arc(c, u, w, v.start_angle, v.sweep_angle(), b);
        }
        Ellipse(v) => {
            let minor = v.normal.normalize().cross(&v.major_axis) * v.minor_axis_ratio;
            let mut sweep = v.end_parameter - v.start_parameter;
            if sweep <= 0. {
                sweep += TAU;
            }
            arc(
                frame.point(v.center),
                frame.direction(v.major_axis),
                frame.direction(minor),
                v.start_parameter,
                sweep,
                b,
            );
        }
        LwPolyline(v) => {
            let points: Vec<_> = v
                .vertices
                .iter()
                .map(|p| (p.location.x, p.location.y, p.bulge))
                .collect();
            let axes = Matrix3::arbitrary_axis(v.normal);
            outline(&points, v.is_closed, axes, v.elevation, frame, b);
        }
        Polyline2D(v) => {
            let points: Vec<_> = drawn_2d(v)
                .into_iter()
                .map(|p| (p.location.x, p.location.y, p.bulge))
                .collect();
            let axes = Matrix3::arbitrary_axis(v.normal);
            outline(&points, v.is_closed(), axes, v.elevation, frame, b);
        }
        Polyline(v) => v.vertices.iter().for_each(|p| put(p.location)),
        Polyline3D(v) => drawn_3d(v).into_iter().for_each(|p| put(p.position)),
        Spline(v) => spline(v, frame, b),
        Solid(v) => {
            let axes = Matrix3::arbitrary_axis(v.normal);
            for p in [
                v.first_corner,
                v.second_corner,
                v.third_corner,
                v.fourth_corner,
            ] {
                put(axes * p);
            }
        }
        Face3D(v) => {
            for p in [
                v.first_corner,
                v.second_corner,
                v.third_corner,
                v.fourth_corner,
            ] {
                put(p);
            }
        }
        _ => return false,
    }
    true
}

/// A closed shape by its kind and size in its own plane.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Shape {
    Circle(f64),
    Rectangle(f64, f64),
    Ellipse(f64, f64),
    Outline {
        vertices: usize,
        arcs: usize,
        size: [f64; 2],
    },
}

impl Shape {
    /// The sizes of the shape: a diameter, two sides or two axes.
    fn sizes(&self) -> Vec<f64> {
        match self {
            Self::Circle(d) => vec![*d],
            Self::Rectangle(w, h) | Self::Ellipse(w, h) => vec![*w, *h],
            Self::Outline { size, .. } => size.to_vec(),
        }
    }

    /// Equal shapes share their kind and their sizes as a person writes them.
    fn key(&self) -> String {
        let sizes: Vec<String> = self.sizes().into_iter().map(short).collect();
        let kind = match self {
            Self::Circle(_) => "circle".to_owned(),
            Self::Rectangle(..) => "rectangle".to_owned(),
            Self::Ellipse(..) => "ellipse".to_owned(),
            Self::Outline { vertices, arcs, .. } => format!("outline {vertices} {arcs}"),
        };
        format!("{kind} {}", sizes.join(" "))
    }

    /// `count` shapes like this one in words, with their sizes as a person
    /// writes them.
    fn words(&self, count: usize, unit: &str) -> String {
        let shown: Vec<String> = self.sizes().into_iter().map(short).collect();
        let size = format!("{}{unit}", shown.join(" × "));
        let plural =
            |one: &str, many: &str| format!("{count} {}", if count == 1 { one } else { many });
        match self {
            Self::Circle(_) => format!("{} of diameter {size}", plural("circle", "circles")),
            Self::Rectangle(..) if shown[0] == shown[1] => {
                format!("{} {size}", plural("square", "squares"))
            }
            Self::Rectangle(..) => format!("{} {size}", plural("rectangle", "rectangles")),
            Self::Ellipse(..) => format!("{} with axes {size}", plural("ellipse", "ellipses")),
            Self::Outline { vertices, arcs, .. } => {
                let arcs = match arcs {
                    0 => String::new(),
                    1 => " and 1 arc".into(),
                    n => format!(" and {n} arcs"),
                };
                format!(
                    "{} of {vertices} vertices{arcs}, {size}",
                    plural("closed outline", "closed outlines")
                )
            }
        }
    }
}

/// The closed shapes of one layer or block, equal ones counted together.
#[derive(Default)]
pub(super) struct Groups {
    groups: BTreeMap<String, (Shape, usize)>,
    /// Shapes of further kinds and sizes, past `GROUPS` told apart.
    other: usize,
}

impl Groups {
    pub(super) fn add(&mut self, shape: Shape) {
        let key = shape.key();
        if let Some(group) = self.groups.get_mut(&key) {
            group.1 += 1;
        } else if self.groups.len() < GROUPS {
            self.groups.insert(key, (shape, 1));
        } else {
            self.other += 1;
        }
    }

    /// The shapes of each kind and size that occur at least twice, most
    /// numerous first, in words; `None` when there are none. A person counts
    /// equal shapes, such as columns of one size, and a search cannot add up
    /// the records of single shapes.
    pub(super) fn equal(&self, unit: &str) -> Option<String> {
        let mut equal: Vec<(&String, &(Shape, usize))> =
            self.groups.iter().filter(|(_, (_, n))| *n > 1).collect();
        if equal.is_empty() {
            return None;
        }
        equal.sort_by(|a, b| b.1.1.cmp(&a.1.1).then(a.0.cmp(b.0)));
        let listed: Vec<String> = equal
            .iter()
            .take(SHAPE_KINDS)
            .map(|(_, (shape, n))| shape.words(*n, unit))
            .collect();
        let mut text = listed.join("; ");
        let rest = &equal[equal.len().min(SHAPE_KINDS)..];
        if !rest.is_empty() {
            let count: usize = rest.iter().map(|(_, (_, n))| n).sum();
            text.push_str(&format!(
                "; {count} more in {} other sizes of two or more",
                rest.len()
            ));
        }
        if self.other > 0 {
            text.push_str(&format!("; {} more closed shapes not compared", self.other));
        }
        Some(text)
    }
}

/// A value as a person writes it: four significant digits, every digit
/// before the point kept.
pub(super) fn short(x: f64) -> String {
    if !x.is_finite() {
        return record::num(x).to_string();
    }
    let a = x.abs();
    let decimals = if a == 0. {
        0
    } else {
        (3 - a.log10().floor() as i64).clamp(0, 9) as usize
    };
    let mut s = format!("{x:.decimals$}");
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_owned();
    }
    if s == "-0" { "0".into() } else { s }
}

/// Values as a person writes them, then as the file stores them when that
/// differs.
pub(super) fn measured(values: &[f64], unit: &str) -> String {
    let short: Vec<String> = values.iter().map(|v| short(*v)).collect();
    let exact: Vec<String> = values.iter().map(|v| record::num(*v).to_string()).collect();
    let mut text = format!("{}{unit}", short.join(" × "));
    if short != exact {
        text.push_str(&format!(" ({})", exact.join(" × ")));
    }
    text
}

/// A closed plane outline of `(x, y, bulge)` vertices as a shape: a circle
/// drawn as two half arcs, a rectangle, or an outline with its size.
fn polygon(points: &[(f64, f64, f64)], closed: bool) -> Option<Shape> {
    if points
        .iter()
        .any(|p| !(p.0.is_finite() && p.1.is_finite() && p.2.is_finite()))
    {
        return None;
    }
    let mut points = points.to_vec();
    // A last vertex on the first closes the outline.
    let closes = points.len() > 2 && {
        let (a, z) = (points[0], points[points.len() - 1]);
        let scale = a.0.abs().max(a.1.abs()).max(1.);
        (a.0 - z.0).abs() <= 1e-9 * scale && (a.1 - z.1).abs() <= 1e-9 * scale
    };
    if closes {
        points.pop();
    }
    if !(closed || closes) || points.len() < 2 {
        return None;
    }
    let arcs = points.iter().filter(|p| p.2.abs() > 1e-12).count();
    if points.len() == 2 {
        let (p, q) = (points[0], points[1]);
        let half = |b: f64| (b.abs() - 1.).abs() <= SQUARE;
        let d = (q.0 - p.0).hypot(q.1 - p.1);
        if arcs == 2 && half(p.2) && half(q.2) && p.2.signum() == q.2.signum() && d > 0. {
            return Some(Shape::Circle(d));
        }
    }
    if points.len() == 4 && arcs == 0 {
        let side = |k: usize| {
            let (p, q) = (points[k], points[(k + 1) % 4]);
            (q.0 - p.0, q.1 - p.1)
        };
        let len = |v: (f64, f64)| v.0.hypot(v.1);
        let sides: Vec<(f64, f64)> = (0..4).map(side).collect();
        let right = (0..4).all(|k| {
            let (a, b) = (sides[k], sides[(k + 1) % 4]);
            (a.0 * b.0 + a.1 * b.1).abs() <= SQUARE * len(a) * len(b)
        });
        let (w, h) = (len(sides[0]), len(sides[1]));
        let equal = |a: f64, b: f64| (a - b).abs() <= SQUARE * a.max(b);
        if right && w > 0. && h > 0. && equal(w, len(sides[2])) && equal(h, len(sides[3])) {
            return Some(Shape::Rectangle(w.max(h), w.min(h)));
        }
    }
    let mut b = None;
    let identity = Frame::identity();
    outline(&points, true, Matrix3::identity(), 0., &identity, &mut b);
    let [x0, y0, x1, y1] = b?;
    let size = [x1 - x0, y1 - y0];
    size.iter()
        .all(|v| v.is_finite())
        .then_some(Shape::Outline {
            vertices: points.len(),
            arcs,
            size,
        })
}

/// The closed shape an object draws, if it draws one.
pub(super) fn shape(e: &EntityType) -> Option<Shape> {
    match e {
        EntityType::Circle(c) => {
            let d = 2. * c.radius;
            (d.is_finite() && d > 0.).then_some(Shape::Circle(d))
        }
        EntityType::Ellipse(v) => {
            let mut sweep = v.end_parameter - v.start_parameter;
            if sweep <= 0. {
                sweep += TAU;
            }
            let a = 2. * v.major_axis.length();
            let b = a * v.minor_axis_ratio.abs();
            ((sweep - TAU).abs() <= 1e-9 && a.is_finite() && b.is_finite() && b > 0.)
                .then_some(Shape::Ellipse(a, b))
        }
        EntityType::LwPolyline(v) => {
            let points: Vec<_> = v
                .vertices
                .iter()
                .map(|p| (p.location.x, p.location.y, p.bulge))
                .collect();
            polygon(&points, v.is_closed)
        }
        EntityType::Polyline2D(v) => {
            let points: Vec<_> = drawn_2d(v)
                .into_iter()
                .map(|p| (p.location.x, p.location.y, p.bulge))
                .collect();
            polygon(&points, v.is_closed())
        }
        _ => None,
    }
}

/// What the objects of a block definition draw, in the coordinates of the
/// block, with the blocks it places measured where they stand. `budget`
/// counts the objects measured; the size is unknown when it runs out.
#[allow(clippy::too_many_arguments)]
pub(super) fn block(
    doc: &CadDocument,
    def: &BlockRecord,
    frame: &Frame,
    inherited: &str,
    parts: &HashSet<acadrust::Handle>,
    stack: &mut HashSet<u64>,
    budget: &mut usize,
    b: &mut Option<[f64; 4]>,
) -> bool {
    // Past the depth, or in a cycle, the size is unknown.
    if stack.len() >= DEPTH || !stack.insert(def.handle.value()) {
        return false;
    }
    let mut whole = true;
    for &id in &def.entity_handles {
        if *budget == 0 {
            whole = false;
            break;
        }
        *budget -= 1;
        // A part of a text, such as its stored frame, is not measured apart.
        let Some(e) = doc.get_entity(id).filter(|_| !parts.contains(&id)) else {
            continue;
        };
        // Only what is shown is measured: a hidden member draws nothing, and
        // neither does an attribute definition inside a placement.
        let (visible, layer) = super::shown(doc, e, inherited);
        if !visible || super::template(e) {
            continue;
        }
        if let EntityType::Insert(ins) = e {
            let Some(child) = doc.block_records.get(&ins.block_name) else {
                continue;
            };
            if super::annotation::external(child) {
                continue;
            }
            // Cells of an array are moved copies: its corner cells bound it.
            let (rows, cols) = (ins.row_count.max(1), ins.column_count.max(1));
            let mut corners = vec![(0, 0), (rows - 1, 0), (0, cols - 1), (rows - 1, cols - 1)];
            corners.dedup();
            for (r, c) in corners {
                let next = frame.insert(ins, child.base_point, r, c);
                whole &= block(doc, child, &next, layer, parts, stack, budget, b);
            }
            continue;
        }
        reach(e, frame, b);
    }
    stack.remove(&def.handle.value());
    whole
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(points: &[(f64, f64, f64)]) -> Option<Shape> {
        polygon(points, true)
    }

    #[test]
    fn rectangles_squares_and_circles_are_known_in_any_turn() {
        let square = [(0., 0., 0.), (14., 0., 0.), (14., 14., 0.), (0., 14., 0.)];
        assert_eq!(closed(&square), Some(Shape::Rectangle(14., 14.)));
        let (c, s) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        let turned: Vec<_> = [(0., 0.), (15.6, 0.), (15.6, 13.), (0., 13.)]
            .iter()
            .map(|&(x, y)| (x * c - y * s + 5., x * s + y * c - 2., 0.))
            .collect();
        let Some(Shape::Rectangle(w, h)) = closed(&turned) else {
            panic!("a turned rectangle")
        };
        assert_eq!(measured(&[w, h], ""), "15.6 × 13");
        // Two half arcs make a circle.
        assert_eq!(
            closed(&[(0., 0., 1.), (4.1, 0., 1.)]),
            Some(Shape::Circle(4.1))
        );
    }

    #[test]
    fn near_rectangles_are_outlines_and_open_lines_nothing() {
        // Not right-angled.
        let skew = [(0., 0., 0.), (10., 0., 0.), (12., 5., 0.), (2., 5., 0.)];
        assert!(matches!(
            closed(&skew),
            Some(Shape::Outline { vertices: 4, .. })
        ));
        // Open.
        let open = [(0., 0., 0.), (10., 0., 0.), (10., 5., 0.), (0., 5., 0.)];
        assert_eq!(polygon(&open, false), None);
        // Closed by a last vertex on the first.
        let mut shut = open.to_vec();
        shut.push((0., 0., 0.));
        assert_eq!(polygon(&shut, false), Some(Shape::Rectangle(10., 5.)));
        // Half arcs turning opposite ways are no circle.
        assert!(matches!(
            closed(&[(0., 0., 1.), (4., 0., -1.)]),
            Some(Shape::Outline { .. })
        ));
    }

    #[test]
    fn bulges_reach_their_outermost_point() {
        // A slot: two straight sides and two half circles of radius 5.
        let slot = [(0., 0., 0.), (20., 0., 1.), (20., 10., 0.), (0., 10., 1.)];
        let Some(Shape::Outline { size, arcs: 2, .. }) = closed(&slot) else {
            panic!("a slot")
        };
        assert_eq!(size, [30., 10.]);
        // A quarter arc reaches no further than its ends; a longer one turns.
        let near = |b: Option<[f64; 4]>, want: [f64; 4]| {
            b.is_some_and(|b| b.iter().zip(want).all(|(x, y)| (x - y).abs() < 1e-12))
        };
        let unit = |t0: f64, sweep: f64| {
            let mut b = None;
            arc(
                V::ZERO,
                V::new(1., 0., 0.),
                V::new(0., 1., 0.),
                t0,
                sweep,
                &mut b,
            );
            b
        };
        assert!(near(unit(0., PI / 2.), [0., 0., 1., 1.]));
        assert!(near(unit(0., -PI / 2.), [0., -1., 1., 0.]));
        let s = 0.5f64.sqrt();
        assert!(near(unit(PI / 4., PI), [-1., -s, s, 1.]));
    }

    #[test]
    fn values_read_as_a_person_writes_them() {
        for (x, s) in [
            (145.420641, "145.4"),
            (116.298, "116.3"),
            (13.999898, "14"),
            (1700., "1700"),
            (12260.4, "12260"),
            (0.0012345, "0.001234"),
            (-0.00001, "-0.00001"),
            (0., "0"),
        ] {
            assert_eq!(short(x), s);
        }
    }

    #[test]
    fn hostile_values_give_no_shape() {
        let huge = [
            (0., 0., 0.),
            (1e300, 0., 0.),
            (1e300, 1e300, 0.),
            (0., 1e300, 0.),
        ];
        // Vast coordinates give a shape or none, without a panic.
        let _ = closed(&huge);
        assert_eq!(
            closed(&[(f64::NAN, 0., 0.), (1., 0., 0.), (1., 1., 0.)]),
            None
        );
        let mut b = None;
        arc(
            V::ZERO,
            V::new(1e308, 0., 0.),
            V::new(0., 1e308, 0.),
            0.,
            f64::NAN,
            &mut b,
        );
        assert_eq!(b, None);
    }
}
