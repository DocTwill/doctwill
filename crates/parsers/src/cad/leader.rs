//! Leaders and what their arrows point at.
//!
//! A leader states where each of its arrows ends. It names the object there
//! only when that object, and no other, passes within a sixteenth of an
//! arrow of the tip without running under the leader's own shaft; it names
//! its text when the file names it, or when exactly one free text stands
//! within a text height of its landing. Where the drawing does not prove a
//! relation, the record says where the arrow ends and nothing more.
use super::{
    Drawing, Frame, annotation, attribute_shown, compose, grow, record, shape, shown, template,
};
use acadrust::{
    BlockRecord, CadDocument, EntityType, Handle, Vector3 as V,
    entities::{BoundaryEdge, BoundaryPath, HatchStyleType, Leader, MultiLeaderPathType},
    types::Matrix3,
    xdata::XDataValue,
};
use doctwill_core::Source;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    f64::consts::TAU,
    ops::Range,
};

/// Share of an arrow's length within which an object passes its tip. A
/// program that snaps the tip puts it on the object; placed by eye where the
/// arrowhead is drawn some sixteen pixels long, it lands within about a pixel.
const REACH: f64 = 1. / 16.;
/// Share of an arrow's length back along its shaft where a probe tells a
/// stroke drawn under the leader, part of the callout, from what it marks.
const SHAFT: f64 = 0.5;
/// Tests of a stroke against a tip for all the leaders of a drawing. Past it
/// nothing more is measured, and no tip of the layout being measured or of a
/// later one names an object, since one left unmeasured could stand there.
const WORK: usize = 20_000_000;
/// Straight pieces in which an elliptic arc or a curved edge is measured.
const PIECES: usize = 256;
/// Nesting of blocks followed into.
const DEPTH: usize = 16;
/// Leaders whose arrows are measured in one drawing; further ones state
/// where their arrows end.
const LEADERS: usize = 10_000;
/// The objects that are leaders.
const LEADS: [&str; 3] = ["LEADER", "MULTILEADER", "MLEADER"];
/// Objects whose box is the box of their text.
const TEXTS: [&str; 3] = ["TEXT", "MTEXT", "ATTDEF"];
/// Texts that can be the text of a leader set beside its landing; the text of
/// a dimension or a block belongs to that.
const FREE: [&str; 2] = ["TEXT", "MTEXT"];
/// Share of an arrow's length and a text height together within which the
/// text of a leader stands from its landing. Programs set it a gap of half a
/// text height away, and by default an arrow is as long as a text is high:
/// half of both is one text height.
const LANDING: f64 = 0.5;

fn distance(p: [f64; 2], q: [f64; 2]) -> f64 {
    (p[0] - q[0]).hypot(p[1] - q[1])
}

/// Distance from `p` to the segment from `a` to `b`.
fn to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    let t = if length > 0. {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0., 1.)
    } else {
        0.
    };
    distance(p, [a[0] + t * dx, a[1] + t * dy])
}

/// Distance from `p` to a box, zero inside it.
fn to_box(p: [f64; 2], [x0, y0, x1, y1]: [f64; 4]) -> f64 {
    let dx = (x0 - p[0]).max(p[0] - x1).max(0.);
    let dy = (y0 - p[1]).max(p[1] - y1).max(0.);
    dx.hypot(dy)
}

/// The arrow tips of one layout in order of x, each with its reach, and the
/// probes on their shafts, which only strokes reach.
struct Tips {
    at: Vec<[f64; 2]>,
    reach: Vec<f64>,
    probe: Vec<bool>,
    order: Vec<usize>,
    xs: Vec<f64>,
    widest: f64,
}

impl Tips {
    fn new(at: Vec<[f64; 2]>, reach: Vec<f64>, probe: Vec<bool>) -> Self {
        let mut order: Vec<usize> = (0..at.len()).collect();
        order.sort_by(|&a, &b| at[a][0].total_cmp(&at[b][0]));
        let xs = order.iter().map(|&i| at[i][0]).collect();
        let widest = reach.iter().copied().fold(0., f64::max);
        Self {
            at,
            reach,
            probe,
            order,
            xs,
            widest,
        }
    }

    /// Places in `order` of the tips whose x lies within the widest reach of
    /// `lo` to `hi`.
    fn within(&self, lo: f64, hi: f64) -> Range<usize> {
        let from = self.xs.partition_point(|&x| x < lo - self.widest);
        let to = self.xs.partition_point(|&x| x <= hi + self.widest);
        from..to.max(from)
    }
}

/// What one object leaves on the tips of its layout. The marks are kept for
/// the whole layout, and only the tips an object marked are read and cleared,
/// so that an object costs the tests it makes and not one step per tip.
struct Marks {
    /// Tips the object passes within reach of, or holds in its fill.
    near: Vec<bool>,
    /// Tips a stroke of the object passes within reach of.
    edge: Vec<bool>,
    /// Tips inside a view of the model, whose objects are not measured here.
    doubt: Vec<bool>,
    /// The tips with a mark, each once.
    marked: Vec<usize>,
}

impl Marks {
    fn new(n: usize) -> Self {
        Self {
            near: vec![false; n],
            edge: vec![false; n],
            doubt: vec![false; n],
            marked: vec![],
        }
    }

    fn mark(&mut self, i: usize) {
        if !(self.near[i] || self.edge[i] || self.doubt[i]) {
            self.marked.push(i);
        }
    }

    fn near(&mut self, i: usize) {
        self.mark(i);
        self.near[i] = true;
    }

    /// A stroke passes the tip: it is near, and on an edge.
    fn edge(&mut self, i: usize) {
        self.mark(i);
        self.edge[i] = true;
        self.near[i] = true;
    }

    fn doubt(&mut self, i: usize) {
        self.mark(i);
        self.doubt[i] = true;
    }

    fn clear(&mut self) {
        for &i in &self.marked {
            self.near[i] = false;
            self.edge[i] = false;
            self.doubt[i] = false;
        }
        self.marked.clear();
    }
}

/// What one object draws, met against the tips of its layout.
struct Meet<'a> {
    tips: &'a Tips,
    marks: &'a mut Marks,
    /// The block definitions of the drawing by handle.
    blocks: &'a HashMap<Handle, &'a BlockRecord>,
    /// Part of the object is not measured.
    unknown: bool,
    /// Where the object draws is not known at all.
    everywhere: bool,
    /// Tests made, shared by the drawing.
    work: &'a mut usize,
}

impl<'a> Meet<'a> {
    fn new(
        tips: &'a Tips,
        marks: &'a mut Marks,
        work: &'a mut usize,
        blocks: &'a HashMap<Handle, &'a BlockRecord>,
    ) -> Self {
        Self {
            tips,
            marks,
            blocks,
            unknown: false,
            everywhere: false,
            work,
        }
    }

    fn spent(&self) -> bool {
        *self.work > WORK
    }

    /// Adds `tests` to the work of the drawing. Once it passes the limit,
    /// nothing more is measured and the object is marked unknown: no tip
    /// names anything then, so the tests left undone change no result.
    fn charge(&mut self, tests: usize) -> bool {
        *self.work = self.work.saturating_add(tests).saturating_add(1);
        if self.spent() {
            self.unknown = true;
            return false;
        }
        true
    }

    fn segment(&mut self, a: [f64; 2], b: [f64; 2]) {
        if !a.iter().chain(&b).all(|v| v.is_finite()) {
            self.unknown = true;
            return;
        }
        let range = self.tips.within(a[0].min(b[0]), a[0].max(b[0]));
        if !self.charge(range.len()) {
            return;
        }
        for k in range {
            let i = self.tips.order[k];
            if !self.marks.edge[i] && to_segment(self.tips.at[i], a, b) <= self.tips.reach[i] {
                self.marks.edge(i);
            }
        }
    }

    fn path(&mut self, points: &[[f64; 2]], closed: bool) {
        if let [p] = points {
            self.segment(*p, *p);
        }
        for w in points.windows(2) {
            self.segment(w[0], w[1]);
        }
        if closed && points.len() > 2 {
            self.segment(points[points.len() - 1], points[0]);
        }
    }

    /// The tips inside any of `rings`, by index, each with the number of
    /// rings around it.
    fn inside(&mut self, rings: &[Vec<[f64; 2]>]) -> Vec<(usize, usize)> {
        let mut b = None;
        for p in rings.iter().flatten() {
            grow(&mut b, p[0], p[1]);
        }
        let Some([x0, y0, x1, y1]) = b else {
            return vec![];
        };
        let range = self.tips.within(x0, x1);
        let edges: usize = rings.iter().map(Vec::len).sum();
        if !self.charge(range.len().saturating_mul(edges)) {
            return vec![];
        }
        let mut found = vec![];
        for k in range {
            let i = self.tips.order[k];
            let [x, y] = self.tips.at[i];
            if x < x0 || x > x1 || y < y0 || y > y1 {
                continue;
            }
            let around = rings
                .iter()
                .filter(|ring| {
                    let n = ring.len();
                    let mut odd = false;
                    for j in 0..n {
                        let (p, q) = (ring[j], ring[(j + 1) % n]);
                        if (p[1] > y) != (q[1] > y)
                            && x < p[0] + (y - p[1]) * (q[0] - p[0]) / (q[1] - p[1])
                        {
                            odd = !odd;
                        }
                    }
                    odd
                })
                .count();
            if around > 0 {
                found.push((i, around));
            }
        }
        found
    }

    /// A filled area: a tip inside it points at what fills it.
    fn fill(&mut self, rings: &[Vec<[f64; 2]>]) {
        self.fill_where(rings, |_| true);
    }

    /// An area of outlines that nest, filled where `filled` says from the
    /// number of outlines around a tip. A tip in a hole of it does not meet
    /// it: the arrow points at what the hole shows.
    fn fill_where(&mut self, rings: &[Vec<[f64; 2]>], filled: impl Fn(usize) -> bool) {
        for (i, around) in self.inside(rings) {
            if filled(around) && !self.tips.probe[i] {
                self.marks.near(i);
            }
        }
    }

    /// An area that hides what lies under it, such as a wipeout. What a tip
    /// inside it shows depends on the order of drawing, so it is doubted; the
    /// mask itself is nothing a leader points at.
    fn mask(&mut self, ring: Vec<[f64; 2]>) {
        if !ring.iter().flatten().all(|v| v.is_finite()) {
            self.unknown = true;
            return;
        }
        for (i, _) in self.inside(&[ring]) {
            self.marks.doubt(i);
        }
    }

    /// An endless line through `base`, or a ray from it.
    fn line(&mut self, base: [f64; 2], direction: V, ray: bool) {
        let (dx, dy) = (direction.x, direction.y);
        let length = dx.hypot(dy);
        if !(length > 0. && length.is_finite() && base.iter().all(|v| v.is_finite())) {
            self.everywhere = true;
            return;
        }
        if !self.charge(self.tips.at.len()) {
            return;
        }
        for i in 0..self.tips.at.len() {
            let (px, py) = (self.tips.at[i][0] - base[0], self.tips.at[i][1] - base[1]);
            let along = (px * dx + py * dy) / length;
            let gap = if ray && along < 0. {
                px.hypot(py)
            } else {
                (px * dy - py * dx).abs() / length
            };
            if gap <= self.tips.reach[i] {
                self.marks.edge(i);
            }
        }
    }

    fn rect(&mut self, [x0, y0, x1, y1]: [f64; 4]) {
        let ring = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        self.path(&ring, true);
        self.fill(&[ring]);
    }

    /// An elliptic arc `c + u cos t + w sin t`, `t` from `t0` over `sweep`;
    /// a circular one is measured exactly, any other in straight pieces.
    fn arc(&mut self, c: V, u: V, w: V, t0: f64, sweep: f64) {
        if ![t0, sweep, c.x, c.y].iter().all(|v| v.is_finite()) {
            self.unknown = true;
            return;
        }
        let sweep = sweep.clamp(-TAU, TAU);
        let at = |t: f64| {
            let p = c + u * t.cos() + w * t.sin();
            [p.x, p.y]
        };
        let (ru, rw) = (u.x.hypot(u.y), w.x.hypot(w.y));
        let circular = ru > 0.
            && (ru - rw).abs() <= 1e-9 * ru
            && (u.x * w.x + u.y * w.y).abs() <= 1e-9 * ru * rw;
        if !circular {
            let mut last = at(t0);
            for k in 1..=PIECES {
                let p = at(t0 + sweep * k as f64 / PIECES as f64);
                self.segment(last, p);
                last = p;
            }
            return;
        }
        let mut b = None;
        shape::arc(c, u, w, t0, sweep, &mut b);
        let Some([x0, _, x1, _]) = b else {
            self.unknown = true;
            return;
        };
        let (lo, hi) = if sweep >= 0. {
            (t0, t0 + sweep)
        } else {
            (t0 + sweep, t0)
        };
        let full = sweep.abs() >= TAU - 1e-12;
        let (first, last) = (at(lo), at(hi));
        let range = self.tips.within(x0, x1);
        if !self.charge(range.len()) {
            return;
        }
        for k in range {
            let i = self.tips.order[k];
            if self.marks.edge[i] {
                continue;
            }
            let p = self.tips.at[i];
            let d = [p[0] - c.x, p[1] - c.y];
            let along = (d[0] * w.x + d[1] * w.y) / rw;
            let across = (d[0] * u.x + d[1] * u.y) / ru;
            let t = lo + (along.atan2(across) - lo).rem_euclid(TAU);
            let gap = if full || t <= hi {
                (d[0].hypot(d[1]) - ru).abs()
            } else {
                distance(p, first).min(distance(p, last))
            };
            if gap <= self.tips.reach[i] {
                self.marks.edge(i);
            }
        }
    }

    /// A plane outline of `(x, y, bulge)` vertices in the plane `axes` at
    /// height `z`.
    fn outline(
        &mut self,
        points: &[(f64, f64, f64)],
        closed: bool,
        axes: Matrix3,
        z: f64,
        frame: &Frame,
    ) {
        let place = |x: f64, y: f64| {
            let p = frame.point(axes * V::new(x, y, z));
            [p.x, p.y]
        };
        let n = points.len();
        if let [(x, y, _)] = points {
            let p = place(*x, *y);
            self.segment(p, p);
        }
        let edges = if closed && n > 2 {
            n
        } else {
            n.saturating_sub(1)
        };
        for k in 0..edges {
            let (x, y, s) = points[k];
            let (nx, ny, _) = points[(k + 1) % n];
            match shape::bulge((x, y), (nx, ny), s) {
                Some(((cx, cy), r, t0, sweep)) => {
                    let c = frame.point(axes * V::new(cx, cy, z));
                    let u = frame.direction(axes * V::new(r, 0., 0.));
                    let w = frame.direction(axes * V::new(0., r, 0.));
                    self.arc(c, u, w, t0, sweep);
                }
                None => self.segment(place(x, y), place(nx, ny)),
            }
        }
    }

    /// A text by the box it fills, as the sheets read it.
    fn text(
        &mut self,
        frame: &Frame,
        at: V,
        text: &str,
        height: f64,
        width: Option<f64>,
        attach: Option<u8>,
    ) {
        let scale = frame.direction(V::new(0., 1., 0.)).length();
        let lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let p = frame.point(at);
        let (off, size) =
            compose::text_box(&lines, height * scale, width.map(|w| w * scale), attach);
        let (x, y) = (p.x + off[0], p.y + off[1]);
        self.rect([x, y, x + size[0], y + size[1]]);
    }

    /// The tips inside a view: what stands there is model geometry that the
    /// sheet shows, not measured here.
    fn view(&mut self, [x0, y0, x1, y1]: [f64; 4]) {
        let range = self.tips.within(x0, x1);
        if !self.charge(range.len()) {
            return;
        }
        for k in range {
            let i = self.tips.order[k];
            let [x, y] = self.tips.at[i];
            if x >= x0 && x <= x1 && y >= y0 && y <= y1 {
                self.marks.doubt(i);
            }
        }
    }

    /// The shown members of a block, placed by `frame`.
    fn block(
        &mut self,
        doc: &CadDocument,
        def: &BlockRecord,
        frame: &Frame,
        inherited: &str,
        parts: &HashSet<Handle>,
        depth: usize,
    ) {
        for &id in &def.entity_handles {
            // A member that draws nothing is a visit too. Blocks placed in
            // blocks can repeat it without end.
            if !self.charge(0) {
                return;
            }
            let Some(e) = doc.get_entity(id).filter(|_| !parts.contains(&id)) else {
                continue;
            };
            if matches!(
                e,
                EntityType::Block(_) | EntityType::BlockEnd(_) | EntityType::Seqend(_)
            ) {
                continue;
            }
            let (visible, layer) = shown(doc, e, inherited);
            if !visible || template(e) {
                continue;
            }
            self.entity(doc, e, frame, layer, parts, depth);
            if self.spent() {
                self.unknown = true;
                return;
            }
        }
    }

    /// Meet what `e` draws where `frame` places it. What is not measured
    /// here marks the object unknown.
    fn entity(
        &mut self,
        doc: &CadDocument,
        e: &EntityType,
        frame: &Frame,
        layer: &str,
        parts: &HashSet<Handle>,
        depth: usize,
    ) {
        use EntityType::*;
        if self.spent() {
            self.unknown = true;
            return;
        }
        let flat = |p: V| {
            let p = frame.point(p);
            [p.x, p.y]
        };
        match e {
            Line(v) => self.segment(flat(v.start), flat(v.end)),
            Point(v) => {
                let p = flat(v.location);
                self.segment(p, p);
            }
            Circle(v) => {
                let (a, w) = v.axes_wcs();
                self.arc(
                    frame.point(v.center_wcs()),
                    frame.direction(a * v.radius),
                    frame.direction(w * v.radius),
                    0.,
                    TAU,
                );
            }
            Arc(v) => {
                let axes = Matrix3::arbitrary_axis(v.normal);
                let c = frame.point(v.center_wcs());
                let u = frame.direction(axes * V::new(v.radius, 0., 0.));
                let w = frame.direction(axes * V::new(0., v.radius, 0.));
                self.arc(c, u, w, v.start_angle, v.sweep_angle());
            }
            Ellipse(v) => {
                let minor = v.normal.normalize().cross(&v.major_axis) * v.minor_axis_ratio;
                let mut sweep = v.end_parameter - v.start_parameter;
                if sweep <= 0. {
                    sweep += TAU;
                }
                self.arc(
                    frame.point(v.center),
                    frame.direction(v.major_axis),
                    frame.direction(minor),
                    v.start_parameter,
                    sweep,
                );
            }
            LwPolyline(v) => {
                let points: Vec<_> = v
                    .vertices
                    .iter()
                    .map(|p| (p.location.x, p.location.y, p.bulge))
                    .collect();
                let axes = Matrix3::arbitrary_axis(v.normal);
                self.outline(&points, v.is_closed, axes, v.elevation, frame);
            }
            Polyline2D(v) => {
                let points: Vec<_> = shape::drawn_2d(v)
                    .into_iter()
                    .map(|p| (p.location.x, p.location.y, p.bulge))
                    .collect();
                let axes = Matrix3::arbitrary_axis(v.normal);
                self.outline(&points, v.is_closed(), axes, v.elevation, frame);
            }
            Polyline(v) => {
                let points: Vec<_> = v.vertices.iter().map(|p| flat(p.location)).collect();
                self.path(&points, v.is_closed());
            }
            Polyline3D(v) => {
                let points: Vec<_> = shape::drawn_3d(v)
                    .into_iter()
                    .map(|p| flat(p.position))
                    .collect();
                self.path(&points, v.is_closed());
            }
            Spline(v) => match shape::spline_points(v, frame) {
                Some(points) => {
                    let points: Vec<_> = points.into_iter().map(|p| [p.x, p.y]).collect();
                    self.path(&points, false);
                }
                None => self.unknown = true,
            },
            Solid(v) => {
                let axes = Matrix3::arbitrary_axis(v.normal);
                let ring: Vec<_> = [
                    v.first_corner,
                    v.second_corner,
                    v.fourth_corner,
                    v.third_corner,
                ]
                .into_iter()
                .map(|p| flat(axes * p))
                .collect();
                self.path(&ring, true);
                self.fill(&[ring]);
            }
            Face3D(v) => {
                let ring: Vec<_> = [
                    v.first_corner,
                    v.second_corner,
                    v.third_corner,
                    v.fourth_corner,
                ]
                .into_iter()
                .map(flat)
                .collect();
                self.path(&ring, true);
            }
            Hatch(v) => {
                let axes = Matrix3::arbitrary_axis(v.normal);
                let mut rings = vec![];
                for path in &v.paths {
                    let (ring, exact) = ring(path, axes, v.elevation, frame);
                    self.unknown |= !exact;
                    self.path(&ring, true);
                    rings.push(ring);
                }
                // A hatch fills by its style: what lies inside an odd number of
                // its outlines, only inside the outermost, or all inside any.
                let style = v.style;
                self.fill_where(&rings, |around| match style {
                    HatchStyleType::Normal => around % 2 == 1,
                    HatchStyleType::Outer => around == 1,
                    HatchStyleType::Ignore => true,
                });
            }
            XLine(v) => self.line(flat(v.base_point), frame.direction(v.direction), false),
            Ray(v) => self.line(flat(v.base_point), frame.direction(v.direction), true),
            Insert(ins) => {
                let Some(child) = doc.block_records.get(&ins.block_name) else {
                    return;
                };
                if annotation::external(child) {
                    // What another file draws could stand anywhere.
                    self.everywhere = true;
                    return;
                }
                if depth >= DEPTH {
                    self.unknown = true;
                    return;
                }
                let (rows, cols) = (ins.row_count.max(1), ins.column_count.max(1));
                'cells: for r in 0..rows {
                    for c in 0..cols {
                        if !self.charge(0) {
                            break 'cells;
                        }
                        let next = frame.insert(ins, child.base_point, r, c);
                        self.block(doc, child, &next, layer, parts, depth + 1);
                    }
                }
                for attr in &ins.attributes {
                    if attribute_shown(doc, attr, layer).0 {
                        self.text(
                            frame,
                            attr.insertion_point,
                            &attr.value,
                            attr.height,
                            None,
                            None,
                        );
                    }
                }
            }
            Dimension(v) => {
                match doc
                    .block_records
                    .get(&v.base().block_name)
                    .filter(|d| !d.entity_handles.is_empty() && depth < DEPTH)
                {
                    Some(def) => self.block(doc, def, frame, layer, parts, depth + 1),
                    None => self.unknown = true,
                }
            }
            Text(v) => self.text(frame, v.insertion_point, &v.value, v.height, None, None),
            MText(v) => self.text(
                frame,
                v.insertion_point,
                &annotation::formatted(&v.value),
                v.height,
                Some(v.rectangle_width),
                Some(v.attachment_point as u8),
            ),
            Viewport(v) => {
                // The sheet itself is no view.
                if v.id >= 2 && !v.status.is_off {
                    let c = frame.point(v.center);
                    let (w, h) = (v.width / 2., v.height / 2.);
                    self.view([c.x - w, c.y - h, c.x + w, c.y + h]);
                }
            }
            Wipeout(v) => self.mask(wipeout(v, frame)),
            Table(t) => {
                // A table is drawn by its block, moved to its insertion point.
                // A turned table is not measured.
                let along = t.horizontal_direction;
                let straight = (along.x - 1.).abs() < 1e-9 && along.y.abs() < 1e-9;
                let def = t
                    .block_record_handle
                    .and_then(|h| self.blocks.get(&h).copied())
                    .or_else(|| doc.block_records.get(&t.block_name))
                    .filter(|d| !d.entity_handles.is_empty());
                match def {
                    Some(def) if straight && depth < DEPTH => {
                        let next = Frame {
                            axes: frame.axes,
                            base: frame.point(t.insertion_point) - frame.direction(def.base_point),
                        };
                        self.block(doc, def, &next, layer, parts, depth + 1);
                    }
                    _ => self.unknown = true,
                }
            }
            _ => self.unknown = true,
        }
    }
}

/// The area a wipeout hides, placed by `frame`: its clip boundary, two
/// corners standing for a rectangle, else its whole frame. The boundary is in
/// pixels with the first row on top, as the DXF reference describes images.
fn wipeout(v: &acadrust::entities::Wipeout, frame: &Frame) -> Vec<[f64; 2]> {
    let height = v.size.y;
    let mut corners: Vec<(f64, f64)> = v
        .clip_boundary_vertices
        .iter()
        .map(|p| (p.x, p.y))
        .collect();
    if corners.len() < 2 || !v.clipping_enabled {
        corners = vec![(-0.5, -0.5), (v.size.x - 0.5, height - 0.5)];
    }
    if let [a, b] = corners[..] {
        corners = vec![a, (b.0, a.1), b, (a.0, b.1)];
    }
    corners
        .into_iter()
        .map(|(x, y)| {
            let p = frame.point(
                v.insertion_point + v.u_vector * (x + 0.5) + v.v_vector * (height - y - 0.5),
            );
            [p.x, p.y]
        })
        .collect()
}

/// The outline of one boundary path of a hatch, curved edges in straight
/// pieces; `false` when a spline edge is taken by its control points only.
fn ring(path: &BoundaryPath, axes: Matrix3, z: f64, frame: &Frame) -> (Vec<[f64; 2]>, bool) {
    let place = |x: f64, y: f64| {
        let p = frame.point(axes * V::new(x, y, z));
        [p.x, p.y]
    };
    let mut out = vec![];
    let mut exact = true;
    let curve = |c: (f64, f64),
                 u: (f64, f64),
                 w: (f64, f64),
                 t0: f64,
                 sweep: f64,
                 out: &mut Vec<[f64; 2]>| {
        if !(t0.is_finite() && sweep.is_finite()) {
            return;
        }
        for k in 0..=PIECES {
            let t = t0 + sweep * k as f64 / PIECES as f64;
            out.push(place(
                c.0 + u.0 * t.cos() + w.0 * t.sin(),
                c.1 + u.1 * t.cos() + w.1 * t.sin(),
            ));
        }
    };
    // A clockwise edge runs from the negated start to the negated end.
    let sweep_of = |start: f64, end: f64, ccw: bool| {
        let (s, e) = if ccw { (start, end) } else { (-start, -end) };
        let mut sweep = e - s;
        if ccw && sweep <= 0. {
            sweep += TAU;
        } else if !ccw && sweep >= 0. {
            sweep -= TAU;
        }
        (s, sweep)
    };
    for edge in &path.edges {
        match edge {
            BoundaryEdge::Line(l) => {
                out.push(place(l.start.x, l.start.y));
                out.push(place(l.end.x, l.end.y));
            }
            BoundaryEdge::CircularArc(a) => {
                let (s, sweep) = sweep_of(a.start_angle, a.end_angle, a.counter_clockwise);
                let r = a.radius;
                curve(
                    (a.center.x, a.center.y),
                    (r, 0.),
                    (0., r),
                    s,
                    sweep,
                    &mut out,
                );
            }
            BoundaryEdge::EllipticArc(a) => {
                let (s, sweep) = sweep_of(a.start_angle, a.end_angle, a.counter_clockwise);
                let (mx, my) = (a.major_axis_endpoint.x, a.major_axis_endpoint.y);
                let k = a.minor_axis_ratio;
                curve(
                    (a.center.x, a.center.y),
                    (mx, my),
                    (-my * k, mx * k),
                    s,
                    sweep,
                    &mut out,
                );
            }
            BoundaryEdge::Polyline(p) => {
                let n = p.vertices.len();
                let edges = if p.is_closed { n } else { n.saturating_sub(1) };
                for k in 0..n {
                    let v = p.vertices[k];
                    out.push(place(v.x, v.y));
                    if k < edges {
                        let next = p.vertices[(k + 1) % n];
                        if let Some(((cx, cy), r, t0, sweep)) =
                            shape::bulge((v.x, v.y), (next.x, next.y), v.z)
                        {
                            curve((cx, cy), (r, 0.), (0., r), t0, sweep, &mut out);
                        }
                    }
                }
            }
            BoundaryEdge::Spline(s) => {
                // A rational edge keeps each weight as the third coordinate.
                let controls: Vec<V> = s
                    .control_points
                    .iter()
                    .map(|p| V::new(p.x, p.y, 0.))
                    .collect();
                let weights: Vec<f64> = if s.rational {
                    s.control_points.iter().map(|p| p.z).collect()
                } else {
                    vec![]
                };
                let curve = shape::curve_points(
                    s.degree,
                    &s.knots,
                    &controls,
                    &weights,
                    &Frame::identity(),
                );
                match curve {
                    Some(points) => out.extend(points.iter().map(|p| place(p.x, p.y))),
                    None => {
                        exact = false;
                        if s.fit_points.is_empty() {
                            out.extend(s.control_points.iter().map(|p| place(p.x, p.y)));
                        } else {
                            out.extend(s.fit_points.iter().map(|p| place(p.x, p.y)));
                        }
                    }
                }
            }
        }
    }
    (out, exact)
}

/// A leader of a layout: the tips of its arrows, where its text stands, and
/// the sizes that measure nearness, in layout units.
struct Lead {
    piece: usize,
    tips: Vec<[f64; 2]>,
    /// For each tip, the next point of its line: the arrow's shaft runs there.
    next: Vec<Option<[f64; 2]>>,
    landing: Option<[f64; 2]>,
    arrow: f64,
    height: f64,
    annotation: Option<Handle>,
}

/// A dimension variable of a leader: its style's, or the override the
/// leader keeps in its ACAD extended data.
fn variable(doc: &CadDocument, l: &Leader, code: i16) -> Option<f64> {
    for record in l.common.extended_data.records() {
        if record.application_name != "ACAD" {
            continue;
        }
        let values = &record.values;
        if !matches!(values.first(), Some(XDataValue::String(s)) if s == "DSTYLE") {
            continue;
        }
        for pair in values.windows(2) {
            if let [XDataValue::Integer16(c), XDataValue::Real(v)] = pair
                && *c == code
            {
                return Some(*v);
            }
        }
    }
    let style = doc.dim_styles.get(&l.dimension_style)?;
    Some(match code {
        41 => style.dimasz,
        40 => style.dimscale,
        _ => style.dimtxt,
    })
}

fn lead(doc: &CadDocument, e: &EntityType, piece: usize) -> Option<Lead> {
    let finite = |p: [f64; 2]| p.iter().all(|v| v.is_finite()).then_some(p);
    match e {
        EntityType::Leader(l) => {
            let scale = variable(doc, l, 40)
                .filter(|s| s.is_finite() && *s > 0.)
                .unwrap_or(1.);
            let arrow = variable(doc, l, 41)
                .filter(|a| a.is_finite() && *a > 0.)
                .or((l.arrow_size > 0.).then_some(l.arrow_size))
                .map_or(0., |a| a * scale);
            let height = if l.text_height > 0. {
                l.text_height
            } else {
                variable(doc, l, 140).unwrap_or(0.) * scale
            };
            let points: Vec<[f64; 2]> = l.vertices.iter().map(|p| [p.x, p.y]).collect();
            let tips: Vec<[f64; 2]> = if points.len() >= 2 {
                points
                    .first()
                    .copied()
                    .and_then(finite)
                    .into_iter()
                    .collect()
            } else {
                vec![]
            };
            let next = tips
                .iter()
                .map(|_| points.get(1).copied().and_then(finite))
                .collect();
            let annotation = (l.annotation_handle.value() != 0).then_some(l.annotation_handle);
            Some(Lead {
                piece,
                tips,
                next,
                landing: points.last().copied().and_then(finite),
                arrow,
                height,
                annotation,
            })
        }
        EntityType::MultiLeader(m) => {
            let c = &m.context;
            let arrow = if c.arrowhead_size > 0. {
                c.arrowhead_size
            } else {
                m.arrowhead_size * c.scale_factor
            };
            // Each line runs from its arrow over its points to the landing
            // of its root.
            let mut tips = vec![];
            let mut next = vec![];
            if m.path_type != MultiLeaderPathType::Invisible {
                for root in &c.leader_roots {
                    let landing = finite([root.connection_point.x, root.connection_point.y]);
                    for line in &root.lines {
                        let Some(tip) = line.points.first().and_then(|p| finite([p.x, p.y])) else {
                            continue;
                        };
                        tips.push(tip);
                        next.push(
                            line.points
                                .get(1)
                                .and_then(|p| finite([p.x, p.y]))
                                .or(landing),
                        );
                    }
                }
            }
            Some(Lead {
                piece,
                tips,
                next,
                landing: None,
                arrow,
                height: c.text_height,
                annotation: None,
            })
        }
        _ => None,
    }
}

/// Add a value to the last record line of an object.
fn state(record: &mut [String], key: &str, value: Value) {
    let Some(line) = record.last_mut() else {
        return;
    };
    let Ok(Value::Object(mut map)) = serde_json::from_str::<Value>(line) else {
        return;
    };
    match (map.get_mut(key), value) {
        (Some(Value::Array(list)), Value::Array(more)) => list.extend(more),
        (_, value) => {
            map.insert(key.to_owned(), value);
        }
    }
    *line = Value::Object(map).to_string();
}

fn point(p: [f64; 2]) -> Value {
    json!([record::num(p[0]), record::num(p[1])])
}

impl Drawing<'_> {
    fn handle_of(&self, i: usize) -> Option<&str> {
        match &self.pieces[i].source {
            Source::Cad { handle, .. } => handle.as_deref(),
            _ => None,
        }
    }

    fn entity_of(&self, i: usize) -> Option<&EntityType> {
        let id = u64::from_str_radix(self.handle_of(i)?, 16).ok()?;
        self.doc.get_entity(Handle::new(id))
    }

    fn top(&self, i: usize) -> bool {
        let p = &self.pieces[i];
        p.same_as.is_none() && self.occurrences[p.occurrence]["parent"].is_null()
    }

    /// The text a piece reads, one line per line.
    fn read(&self, i: usize) -> Option<String> {
        let r = self.pieces[i].reading.as_ref()?;
        let text: Vec<&str> = r.lines.iter().map(|(t, _)| t.as_str()).collect();
        (!text.is_empty()).then(|| text.join("\n"))
    }

    /// The box of the text a piece reads, in its layout.
    fn text_box(&self, i: usize) -> Option<[f64; 4]> {
        let r = self.pieces[i].reading.as_ref()?;
        let [x, y] = r.at;
        let [w, h] = r.size;
        // A text whose place is not known reads at the origin, without size.
        if !(w > 0. || h > 0.) {
            return None;
        }
        let [dx, dy] = r.offset.unwrap_or([0., 0.]);
        Some([x + dx, y + dy, x + dx + w, y + dy + h])
    }

    /// Join each leader to the object its arrow ends on and to its text,
    /// where the geometry proves it, and state where its arrows end.
    pub(super) fn join_leaders(&mut self) {
        let mut leads = vec![];
        for i in 0..self.pieces.len() {
            if !LEADS.contains(&self.pieces[i].kind.as_str()) || !self.top(i) {
                continue;
            }
            if let Some(lead) = self.entity_of(i).and_then(|e| lead(self.doc, e, i)) {
                leads.push(lead);
            }
        }
        if leads.is_empty() {
            return;
        }
        // The first definition of each handle, as a walk over them would find.
        let doc = self.doc;
        let mut blocks: HashMap<Handle, &BlockRecord> = HashMap::new();
        for b in doc.block_records.iter() {
            blocks.entry(b.handle).or_insert(b);
        }
        let by_handle: HashMap<String, usize> = (0..self.pieces.len())
            .filter_map(|i| self.handle_of(i).map(|h| (h.to_owned(), i)))
            .collect();
        let mut layouts: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (k, lead) in leads.iter().enumerate().take(LEADERS) {
            layouts
                .entry(self.pieces[lead.piece].layout.clone())
                .or_default()
                .push(k);
        }
        // For each lead and tip, the one object it ends on.
        let mut joined: HashMap<(usize, usize), usize> = HashMap::new();
        let mut work = 0;
        for (layout, ks) in &layouts {
            let mut at = vec![];
            let mut reach = vec![];
            let mut owner = vec![];
            for &k in ks {
                let lead = &leads[k];
                if !(lead.arrow.is_finite() && lead.arrow > 0.) {
                    continue;
                }
                for (t, tip) in lead.tips.iter().enumerate() {
                    at.push(*tip);
                    reach.push(REACH * lead.arrow);
                    owner.push((k, t));
                }
            }
            if at.is_empty() {
                continue;
            }
            // A probe on each shaft, after the tips.
            let n = owner.len();
            let mut probe_of = vec![None; n];
            for (i, &(k, t)) in owner.iter().enumerate() {
                let lead = &leads[k];
                let Some(next) = lead.next[t] else { continue };
                let tip = at[i];
                let length = distance(tip, next);
                if !(length.is_finite() && length > 0.) {
                    continue;
                }
                let back = (SHAFT * lead.arrow).min(length / 2.);
                let share = back / length;
                probe_of[i] = Some(at.len());
                at.push([
                    tip[0] + (next[0] - tip[0]) * share,
                    tip[1] + (next[1] - tip[1]) * share,
                ]);
                reach.push(reach[i]);
            }
            let probe = (0..at.len()).map(|i| i >= n).collect();
            let tips = Tips::new(at, reach, probe);
            let m = tips.at.len();
            let mut near: Vec<Vec<usize>> = vec![vec![]; m];
            let mut edges: Vec<Vec<usize>> = vec![vec![]; m];
            let mut doubt = vec![false; m];
            // Every tip is in doubt, which no later object can change.
            let mut all = false;
            let mut marks = Marks::new(m);
            for j in 0..self.pieces.len() {
                let p = &self.pieces[j];
                if p.layout != *layout || LEADS.contains(&p.kind.as_str()) || !self.top(j) {
                    continue;
                }
                let mut meet = Meet::new(&tips, &mut marks, &mut work, &blocks);
                match (TEXTS.contains(&p.kind.as_str()), self.text_box(j)) {
                    (true, Some(b)) => meet.rect(b),
                    _ => match self.entity_of(j) {
                        Some(e) => meet.entity(
                            self.doc,
                            e,
                            &Frame::identity(),
                            &p.layer,
                            &self.linked.parts,
                            0,
                        ),
                        None => meet.unknown = true,
                    },
                }
                let (unknown, everywhere) = (meet.unknown, meet.everywhere);
                for &i in &marks.marked {
                    if marks.near[i] {
                        near[i].push(j);
                    }
                    if marks.edge[i] {
                        edges[i].push(j);
                    }
                    doubt[i] |= marks.doubt[i];
                }
                marks.clear();
                if (unknown || everywhere) && !all {
                    // A tip within its box may stand on what was not measured.
                    match p.bbox.filter(|_| !everywhere) {
                        Some(b) => {
                            let range = tips.within(b[0], b[2]);
                            work = work.saturating_add(range.len());
                            for k in range {
                                let i = tips.order[k];
                                doubt[i] |= to_box(tips.at[i], b) <= tips.reach[i];
                            }
                        }
                        None => {
                            doubt.iter_mut().for_each(|d| *d = true);
                            all = true;
                        }
                    }
                }
                if work > WORK {
                    doubt.iter_mut().for_each(|d| *d = true);
                    break;
                }
            }
            for (i, &(k, t)) in owner.iter().enumerate() {
                let own = leads[k]
                    .annotation
                    .and_then(|h| by_handle.get(&format!("{:X}", h.value())));
                // A stroke through the tip that also runs under the shaft is
                // part of the callout; an area that holds the tip or the
                // shaft is not.
                let under = probe_of[i].map_or(&[][..], |q| edges[q].as_slice());
                let there: Vec<usize> = near[i]
                    .iter()
                    .copied()
                    .filter(|j| {
                        // The lists hold objects in the order measured.
                        Some(j) != own
                            && !(edges[i].binary_search(j).is_ok()
                                && under.binary_search(j).is_ok())
                    })
                    .collect();
                if let ([j], false) = (there.as_slice(), doubt[i]) {
                    joined.insert((k, t), *j);
                }
            }
            if work > WORK {
                break;
            }
        }
        // The texts of each layout with a leader, for the text at a landing.
        let mut boxes: HashMap<String, Vec<(usize, [f64; 4])>> = HashMap::new();
        for j in 0..self.pieces.len() {
            let layout = &self.pieces[j].layout;
            if layouts.contains_key(layout)
                && self.top(j)
                && FREE.contains(&self.pieces[j].kind.as_str())
                && let Some(b) = self.text_box(j)
            {
                boxes.entry(layout.clone()).or_default().push((j, b));
            }
        }
        // The text of each leader: its own, the one the file names, or the
        // one text at its landing.
        for (k, lead) in leads.iter().enumerate() {
            let i = lead.piece;
            let mut text = None;
            if self.pieces[i].kind == "LEADER" {
                let named = lead
                    .annotation
                    .and_then(|h| by_handle.get(&format!("{:X}", h.value())).copied());
                let found = named.or_else(|| {
                    let landing = lead.landing?;
                    let reach = LANDING * (lead.arrow.max(0.) + lead.height.max(0.));
                    let texts = boxes.get(&self.pieces[i].layout)?;
                    work += texts.len();
                    if !(reach.is_finite() && reach > 0.) || work > WORK {
                        return None;
                    }
                    let at: Vec<usize> = texts
                        .iter()
                        .filter(|(j, b)| *j != i && to_box(landing, *b) <= reach)
                        .map(|(j, _)| *j)
                        .collect();
                    match at.as_slice() {
                        [j] => Some(*j),
                        _ => None,
                    }
                });
                if let Some(j) = found
                    && let Some(said) = self.read(j)
                {
                    let leader = self.handle_of(i).map(str::to_owned);
                    state(&mut self.pieces[j].record, "leader", json!(leader));
                    let source = self.handle_of(j).map(str::to_owned);
                    state(&mut self.pieces[i].record, "text", json!(said));
                    state(&mut self.pieces[i].record, "text_handle", json!(source));
                    text = Some(said);
                }
            } else {
                text = self.read(i);
            }
            let tips: Vec<Value> = lead.tips.iter().map(|p| point(*p)).collect();
            if !tips.is_empty() {
                state(&mut self.pieces[i].record, "arrows", Value::Array(tips));
            }
            let mut points = vec![];
            for (t, tip) in lead.tips.iter().enumerate() {
                let Some(&j) = joined.get(&(k, t)) else {
                    continue;
                };
                let target = &self.pieces[j];
                let mut to = Map::new();
                to.insert("at".into(), point(*tip));
                to.insert("type".into(), json!(target.kind));
                to.insert("handle".into(), json!(self.handle_of(j)));
                to.insert("layer".into(), json!(target.layer));
                if let Source::Cad {
                    block: Some(name), ..
                } = &target.source
                {
                    to.insert("block".into(), json!(name));
                }
                points.push(Value::Object(to));
                let mut by = Map::new();
                by.insert("handle".into(), json!(self.handle_of(i)));
                if let Some(said) = &text {
                    by.insert("text".into(), json!(said));
                }
                state(
                    &mut self.pieces[j].record,
                    "leaders",
                    Value::Array(vec![Value::Object(by)]),
                );
            }
            if !points.is_empty() {
                state(
                    &mut self.pieces[i].record,
                    "points_to",
                    Value::Array(points),
                );
            }
        }
    }
}

#[cfg(test)]
mod budget {
    use super::*;

    /// Tips along the middle of a unit square, each with a small reach.
    fn tips(n: usize) -> Tips {
        let at = (0..n).map(|i| [(i as f64 + 0.5) / n as f64, 0.5]).collect();
        Tips::new(at, vec![1e-3; n], vec![false; n])
    }

    #[test]
    fn a_fill_whose_tests_would_pass_the_limit_is_left_unmeasured() {
        // Every tip lies inside a circle drawn with so many points that
        // testing each tip against each point would pass the limit.
        let n = 2_000;
        let tips = tips(n);
        let points = WORK / n + 2;
        let ring: Vec<[f64; 2]> = (0..points)
            .map(|k| {
                let t = TAU * k as f64 / points as f64;
                [0.5 + t.cos(), 0.5 + t.sin()]
            })
            .collect();
        let blocks = HashMap::new();
        let mut marks = Marks::new(n);
        let mut work = 0;
        let mut meet = Meet::new(&tips, &mut marks, &mut work, &blocks);
        meet.fill(std::slice::from_ref(&ring));
        assert!(meet.unknown);
        assert!(marks.near.iter().all(|&near| !near));
        // A circle of fewer points is measured, and it holds every tip.
        let mut work = 0;
        let mut meet = Meet::new(&tips, &mut marks, &mut work, &blocks);
        meet.fill(&[ring.iter().step_by(64).copied().collect()]);
        assert!(!meet.unknown);
        assert!(marks.near.iter().all(|&near| near));
    }

    #[test]
    fn past_the_limit_a_stroke_through_a_tip_is_not_measured() {
        let tips = tips(10);
        for (spent, named) in [(WORK + 1, false), (0, true)] {
            let blocks = HashMap::new();
            let mut marks = Marks::new(10);
            let mut work = spent;
            let mut meet = Meet::new(&tips, &mut marks, &mut work, &blocks);
            meet.segment([0., 0.5], [1., 0.5]);
            meet.line([0., 0.5], V::new(1., 0., 0.), false);
            assert_eq!(meet.unknown, !named);
            assert!(marks.near.iter().all(|&near| near == named));
        }
    }

    #[test]
    fn cells_and_members_that_draw_nothing_cost_work_too() {
        let tips = tips(10);
        let blocks = HashMap::new();
        for hidden in [false, true] {
            let mut doc = CadDocument::new();
            let owner = super::super::assembly_tests::add_block(&mut doc, "HOLLOW", 0);
            if hidden {
                let mut line = acadrust::entities::Line::from_points(V::ZERO, V::new(1., 1., 0.));
                line.common.owner_handle = owner;
                line.common.invisible = true;
                doc.add_entity(EntityType::Line(line)).unwrap();
            }
            let mut grid = acadrust::entities::Insert::new("HOLLOW", V::ZERO);
            (grid.row_count, grid.column_count) = (100, 100);
            // Arrays in arrays repeat these cells without end.
            for (left, known) in [(100_000, true), (5_000, false)] {
                let mut marks = Marks::new(10);
                let mut work = WORK - left;
                let mut meet = Meet::new(&tips, &mut marks, &mut work, &blocks);
                let grid = EntityType::Insert(grid.clone());
                meet.entity(&doc, &grid, &Frame::identity(), "0", &HashSet::new(), 0);
                assert_eq!(meet.unknown, !known, "{hidden} {left}");
            }
        }
    }

    #[test]
    fn an_object_costs_the_tips_it_reaches_and_marks_each_once() {
        let tips = tips(10);
        let blocks = HashMap::new();
        let mut marks = Marks::new(10);
        let mut work = 0;
        let mut meet = Meet::new(&tips, &mut marks, &mut work, &blocks);
        // Two strokes and a fill over the same tips mark each tip once.
        meet.segment([0., 0.5], [1., 0.5]);
        meet.segment([0., 0.5], [1., 0.5]);
        meet.fill(&[vec![[-1., -1.], [2., -1.], [2., 2.], [-1., 2.]]]);
        assert_eq!(marks.marked.len(), 10);
        marks.clear();
        assert!(marks.marked.is_empty());
        assert!(!marks.near.iter().chain(&marks.edge).any(|&m| m));
        // An object far from every tip marks none and costs one test.
        let mut work = 0;
        let mut meet = Meet::new(&tips, &mut marks, &mut work, &blocks);
        meet.segment([50., 50.], [51., 50.]);
        meet.view([50., 50., 60., 60.]);
        assert!(marks.marked.is_empty());
        assert_eq!(work, 2);
    }
}
