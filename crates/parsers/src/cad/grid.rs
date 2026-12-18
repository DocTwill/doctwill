//! Tables drawn with lines. Level and upright rules that cross each other
//! make a grid. Each space of the grid enclosed by rules is one cell, and a
//! space without a rule between two places of the grid spans both. Cells
//! that hold texts and no drawing, next to each other, are read as a table
//! when together they fill a rectangle of the grid: a parts list, a revision
//! table, a legend, a title block. Every rule here is a test of positions;
//! nothing is read from what the texts say.
use super::Frame;
use acadrust::{EntityType, Vector3 as V, types::Matrix3};
use doctwill_core::Merge;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Rules kept per layout; a layout with more is not searched for tables.
pub(super) const RULES: usize = 100_000;
/// Places of one grid.
const PLACES: usize = 20_000;
/// Places of all grids of a sheet.
const ALL_PLACES: usize = 1_000_000;
/// Checks for crossing rules on one sheet.
const CROSSINGS: usize = 20_000_000;
/// A cell of a table is at most this many times the middle cell of its grid,
const CELL_RATIO: f64 = 8.;
/// and, in a grid that frames the sheet, at most this share of the grid.
const CELL_SHARE: f64 = 0.5;
/// A grid frames the sheet when it spans this share of what the sheet holds
/// in both directions.
const FRAME: f64 = 0.6;
/// At least this share of the cells of a table hold text.
const FILLED: f64 = 0.25;
/// Coordinates beyond this are no place of a table.
const FAR: f64 = 1e12;
/// A rule leans by less than this share of its length.
const LEAN: f64 = 1e-4;

/// The straight level and upright lines an object draws, placed by `frame`,
/// as `[x0, y0, x1, y1]`.
pub(super) fn rules(e: &EntityType, frame: &Frame, out: &mut Vec<[f64; 4]>) {
    let mut pairs: Vec<(V, V)> = vec![];
    let mut outline = |points: Vec<(f64, f64, f64)>, closed: bool, normal: V, z: f64| {
        let axes = Matrix3::arbitrary_axis(normal);
        let n = points.len();
        let sides = if closed { n } else { n.saturating_sub(1) };
        for k in 0..sides {
            let (p, q) = (points[k], points[(k + 1) % n]);
            if p.2.abs() <= 1e-12 {
                pairs.push((axes * V::new(p.0, p.1, z), axes * V::new(q.0, q.1, z)));
            }
        }
    };
    match e {
        EntityType::Line(v) => pairs.push((v.start, v.end)),
        EntityType::LwPolyline(v) => outline(
            v.vertices
                .iter()
                .map(|p| (p.location.x, p.location.y, p.bulge))
                .collect(),
            v.is_closed,
            v.normal,
            v.elevation,
        ),
        EntityType::Polyline2D(v) => outline(
            super::shape::drawn_2d(v)
                .into_iter()
                .map(|p| (p.location.x, p.location.y, p.bulge))
                .collect(),
            v.is_closed(),
            v.normal,
            v.elevation,
        ),
        _ => {}
    }
    for (a, b) in pairs {
        let (a, b) = (frame.point(a), frame.point(b));
        let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
        let len = dx.max(dy);
        if len > 0. && len.is_finite() && (dx <= LEAN * len || dy <= LEAN * len) {
            out.push([a.x, a.y, b.x, b.y]);
        }
    }
}

/// A text placed on a sheet: one text of a unit the reader meets as a whole.
pub(super) struct Text {
    pub unit: usize,
    pub at: [f64; 2],
    pub text: String,
    pub height: f64,
}

/// A table read from a grid.
#[derive(Debug)]
pub(super) struct Table {
    pub bbox: [f64; 4],
    pub fields: Vec<Vec<String>>,
    pub merges: Vec<Merge>,
    /// The units read in the table, each with the cells (row and column,
    /// from 1) that hold its texts.
    pub units: BTreeMap<usize, Vec<[usize; 2]>>,
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    axis: f64,
    lo: f64,
    hi: f64,
}

/// Rules on axes closer than `tol` share one axis; rules of one axis that
/// meet or overlap are one rule.
fn join(mut edges: Vec<Edge>, tol: f64) -> Vec<Edge> {
    edges.sort_by(|a, b| a.axis.total_cmp(&b.axis));
    let mut start = 0;
    for k in 1..=edges.len() {
        if k == edges.len() || edges[k].axis - edges[start].axis > tol {
            let mean = edges[start..k].iter().map(|e| e.axis).sum::<f64>() / (k - start) as f64;
            for e in &mut edges[start..k] {
                e.axis = mean;
            }
            start = k;
        }
    }
    edges.sort_by(|a, b| a.axis.total_cmp(&b.axis).then(a.lo.total_cmp(&b.lo)));
    let mut out: Vec<Edge> = vec![];
    for e in edges {
        match out.last_mut() {
            Some(last) if last.axis == e.axis && e.lo <= last.hi + tol => {
                last.hi = last.hi.max(e.hi);
            }
            _ => out.push(e),
        }
    }
    out
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn union(parent: &mut [usize], a: usize, b: usize) {
    let (a, b) = (find(parent, a), find(parent, b));
    if a != b {
        parent[b.max(a)] = a.min(b);
    }
}

/// Whether one of the rules of an axis, sorted and apart, reaches `at`.
fn covers(rules: &[(f64, f64)], at: f64, tol: f64) -> bool {
    let k = rules.partition_point(|r| r.0 - tol <= at);
    k > 0 && rules[k - 1].1 + tol >= at
}

/// A space of the grid enclosed by rules.
struct Face {
    rows: [usize; 2],
    cols: [usize; 2],
    places: usize,
    /// A side of the face on the edge of the grid has no rule.
    open: bool,
    /// Something other than text is drawn in it.
    drawing: bool,
}

impl Face {
    fn rectangular(&self) -> bool {
        self.places == (self.rows[1] - self.rows[0] + 1) * (self.cols[1] - self.cols[0] + 1)
    }
}

/// The tables of one sheet: its rules, its texts and the middle points of
/// what else it draws. `tol` is how far apart two places may be and still be
/// one.
pub(super) fn tables(
    rules: &[[f64; 4]],
    texts: &[Text],
    drawings: &[[f64; 2]],
    tol: f64,
) -> Vec<Table> {
    let mut out = vec![];
    if !(tol.is_finite() && tol > 0.) || rules.len() > RULES {
        return out;
    }
    let near = |v: f64| v.is_finite() && v.abs() <= FAR;
    let (mut h, mut v) = (vec![], vec![]);
    for &[x0, y0, x1, y1] in rules {
        if ![x0, y0, x1, y1].into_iter().all(near) {
            continue;
        }
        let (dx, dy) = ((x1 - x0).abs(), (y1 - y0).abs());
        if dy <= tol && dx > tol {
            h.push(Edge {
                axis: (y0 + y1) / 2.,
                lo: x0.min(x1),
                hi: x0.max(x1),
            });
        } else if dx <= tol && dy > tol {
            v.push(Edge {
                axis: (x0 + x1) / 2.,
                lo: y0.min(y1),
                hi: y0.max(y1),
            });
        }
    }
    let (h, v) = (join(h, tol), join(v, tol));
    if h.len() < 3 || v.len() < 3 {
        return out;
    }
    // Rules that cross belong to one grid.
    let mut parent: Vec<usize> = (0..h.len() + v.len()).collect();
    let mut order: Vec<usize> = (0..v.len()).collect();
    order.sort_by(|&a, &b| v[a].axis.total_cmp(&v[b].axis));
    let at: Vec<f64> = order.iter().map(|&j| v[j].axis).collect();
    let mut work = 0usize;
    for (i, e) in h.iter().enumerate() {
        let from = at.partition_point(|x| *x < e.lo - tol);
        let to = at.partition_point(|x| *x <= e.hi + tol);
        work += to.saturating_sub(from);
        if work > CROSSINGS {
            return out;
        }
        for &j in &order[from..to.max(from)] {
            if v[j].lo - tol <= e.axis && e.axis <= v[j].hi + tol {
                union(&mut parent, i, h.len() + j);
            }
        }
    }
    let mut grids: BTreeMap<usize, (Vec<Edge>, Vec<Edge>)> = BTreeMap::new();
    for (i, e) in h.iter().enumerate() {
        grids.entry(find(&mut parent, i)).or_default().0.push(*e);
    }
    for (j, e) in v.iter().enumerate() {
        let root = find(&mut parent, h.len() + j);
        grids.entry(root).or_default().1.push(*e);
    }
    // Texts and drawings by x, to find those of a grid.
    let sorted = |points: Vec<(usize, [f64; 2])>| {
        let mut points: Vec<_> = points
            .into_iter()
            .filter(|(_, p)| near(p[0]) && near(p[1]))
            .collect();
        points.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        points
    };
    let text_points = sorted(texts.iter().map(|t| t.at).enumerate().collect());
    let drawn_points = sorted(drawings.iter().copied().enumerate().collect());
    // What the sheet holds, to know a frame.
    let mut sheet = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for (_, p) in text_points.iter().chain(&drawn_points) {
        sheet = [
            sheet[0].min(p[0]),
            sheet[1].min(p[1]),
            sheet[2].max(p[0]),
            sheet[3].max(p[1]),
        ];
    }
    let mut of_unit: HashMap<usize, Vec<usize>> = HashMap::new();
    for (k, t) in texts.iter().enumerate() {
        of_unit.entry(t.unit).or_default().push(k);
    }
    let mut taken: HashSet<usize> = HashSet::new();
    let mut places = 0usize;
    for (hs, vs) in grids.into_values() {
        if hs.len() < 2 || vs.len() < 2 {
            continue;
        }
        let mut xs: Vec<f64> = vs.iter().map(|e| e.axis).collect();
        xs.sort_by(f64::total_cmp);
        xs.dedup();
        let mut ys: Vec<f64> = hs.iter().map(|e| e.axis).collect();
        ys.sort_by(|a, b| b.total_cmp(a));
        ys.dedup();
        if xs.len() < 3 || ys.len() < 3 {
            continue;
        }
        let (nr, nc) = (ys.len() - 1, xs.len() - 1);
        if nr.saturating_mul(nc) > PLACES {
            continue;
        }
        places += nr * nc;
        if places > ALL_PLACES {
            break;
        }
        let grid = Grid::new(&hs, &vs, xs, ys, tol);
        grid.read(
            texts,
            (&text_points, &drawn_points, sheet),
            &of_unit,
            &mut taken,
            &mut out,
        );
    }
    out
}

struct Grid {
    xs: Vec<f64>,
    /// Downwards: the top rule first.
    ys: Vec<f64>,
    tol: f64,
    /// The face of each place, row by row.
    face_of: Vec<usize>,
    faces: Vec<Face>,
}

impl Grid {
    fn new(hs: &[Edge], vs: &[Edge], xs: Vec<f64>, ys: Vec<f64>, tol: f64) -> Self {
        let (nr, nc) = (ys.len() - 1, xs.len() - 1);
        let mut upright: Vec<Vec<(f64, f64)>> = vec![vec![]; xs.len()];
        for e in vs {
            upright[xs.partition_point(|x| *x < e.axis)].push((e.lo, e.hi));
        }
        let mut level: Vec<Vec<(f64, f64)>> = vec![vec![]; ys.len()];
        for e in hs {
            level[ys.partition_point(|y| *y > e.axis)].push((e.lo, e.hi));
        }
        for rules in upright.iter_mut().chain(level.iter_mut()) {
            rules.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        let ym = |r: usize| (ys[r] + ys[r + 1]) / 2.;
        let xm = |c: usize| (xs[c] + xs[c + 1]) / 2.;
        // Whether the upright rule at column edge `c` reaches row `r`, and
        // the level rule at row edge `r` reaches column `c`.
        let side = |c: usize, r: usize| covers(&upright[c], ym(r), tol);
        let top = |r: usize, c: usize| covers(&level[r], xm(c), tol);
        let mut parent: Vec<usize> = (0..nr * nc).collect();
        for r in 0..nr {
            for c in 0..nc {
                if c + 1 < nc && !side(c + 1, r) {
                    union(&mut parent, r * nc + c, r * nc + c + 1);
                }
                if r + 1 < nr && !top(r + 1, c) {
                    union(&mut parent, r * nc + c, (r + 1) * nc + c);
                }
            }
        }
        let mut index: HashMap<usize, usize> = HashMap::new();
        let mut faces: Vec<Face> = vec![];
        let mut face_of = vec![0; nr * nc];
        for r in 0..nr {
            for c in 0..nc {
                let root = find(&mut parent, r * nc + c);
                let f = *index.entry(root).or_insert_with(|| {
                    faces.push(Face {
                        rows: [r, r],
                        cols: [c, c],
                        places: 0,
                        open: false,
                        drawing: false,
                    });
                    faces.len() - 1
                });
                face_of[r * nc + c] = f;
                let face = &mut faces[f];
                face.rows = [face.rows[0].min(r), face.rows[1].max(r)];
                face.cols = [face.cols[0].min(c), face.cols[1].max(c)];
                face.places += 1;
                face.open |= (c == 0 && !side(0, r))
                    || (c + 1 == nc && !side(nc, r))
                    || (r == 0 && !top(0, c))
                    || (r + 1 == nr && !top(nr, c));
            }
        }
        Self {
            xs,
            ys,
            tol,
            face_of,
            faces,
        }
    }

    fn bbox(&self) -> [f64; 4] {
        let (nr, nc) = (self.ys.len() - 1, self.xs.len() - 1);
        [self.xs[0], self.ys[nr], self.xs[nc], self.ys[0]]
    }

    /// The place of a point inside the grid.
    fn place(&self, p: [f64; 2]) -> Option<(usize, usize)> {
        let [x0, y0, x1, y1] = self.bbox();
        let t = self.tol;
        if !(x0 - t <= p[0] && p[0] <= x1 + t && y0 - t <= p[1] && p[1] <= y1 + t) {
            return None;
        }
        let (nr, nc) = (self.ys.len() - 1, self.xs.len() - 1);
        let c = self.xs.partition_point(|x| *x <= p[0]).saturating_sub(1);
        let r = self.ys.partition_point(|y| *y >= p[1]).saturating_sub(1);
        Some((r.min(nr - 1), c.min(nc - 1)))
    }

    fn area(&self, f: &Face) -> f64 {
        (self.xs[f.cols[1] + 1] - self.xs[f.cols[0]])
            * (self.ys[f.rows[0]] - self.ys[f.rows[1] + 1])
    }

    /// The points of `sorted` (by x) inside the grid.
    fn inside<'a>(
        &'a self,
        sorted: &'a [(usize, [f64; 2])],
    ) -> impl Iterator<Item = (usize, (usize, usize))> + 'a {
        let [x0, _, x1, _] = self.bbox();
        let from = sorted.partition_point(|(_, p)| p[0] < x0 - self.tol);
        let to = sorted.partition_point(|(_, p)| p[0] <= x1 + self.tol);
        sorted[from..to.max(from)]
            .iter()
            .filter_map(|(k, p)| self.place(*p).map(|at| (*k, at)))
    }

    /// The lines of a row of single places whose texts line up: at least
    /// three, with at most one text of each place on a line and two places
    /// with texts on several lines. A label over its value is no such row.
    fn lines(
        &self,
        r: usize,
        cols: [usize; 2],
        in_face: &HashMap<usize, Vec<usize>>,
        texts: &[Text],
    ) -> Option<Vec<f64>> {
        let nc = self.xs.len() - 1;
        let mut faces = vec![];
        for c in cols[0]..=cols[1] {
            let f = self.face_of[r * nc + c];
            if self.faces[f].rows != [r, r] || self.faces[f].cols != [c, c] {
                return None;
            }
            faces.push(f);
        }
        let mut ys: Vec<(f64, f64)> = faces
            .iter()
            .filter_map(|f| in_face.get(f))
            .flatten()
            .map(|&k| (texts[k].at[1], texts[k].height))
            .collect();
        if ys.len() < 4 {
            return None;
        }
        ys.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut lines: Vec<(f64, f64)> = vec![];
        for (y, h) in ys {
            match lines.last() {
                Some(&(top, height)) if top - y < 0.5 * height.max(h) => {}
                _ => lines.push((y, h)),
            }
        }
        if lines.len() < 3 {
            return None;
        }
        let ys: Vec<f64> = lines.iter().map(|l| l.0).collect();
        let mut several = 0;
        for f in &faces {
            let Some(list) = in_face.get(f) else {
                continue;
            };
            let mut seen = HashSet::new();
            for &k in list {
                if !seen.insert(nearest(&ys, texts[k].at[1])) {
                    return None;
                }
            }
            several += usize::from(seen.len() >= 2);
        }
        (several >= 2).then_some(ys)
    }

    fn read(
        mut self,
        texts: &[Text],
        (text_points, drawn_points, sheet): (&[Point], &[Point], [f64; 4]),
        of_unit: &HashMap<usize, Vec<usize>>,
        taken: &mut HashSet<usize>,
        out: &mut Vec<Table>,
    ) {
        let nc = self.xs.len() - 1;
        let marks: Vec<usize> = self
            .inside(drawn_points)
            .map(|(_, (r, c))| self.face_of[r * nc + c])
            .collect();
        for f in marks {
            self.faces[f].drawing = true;
        }
        let [x0, y0, x1, y1] = self.bbox();
        let whole = (x1 - x0) * (y1 - y0);
        let frame =
            x1 - x0 >= FRAME * (sheet[2] - sheet[0]) && y1 - y0 >= FRAME * (sheet[3] - sheet[1]);
        let closed: Vec<bool> = self
            .faces
            .iter()
            .map(|f| f.rectangular() && !f.open)
            .collect();
        let mut sizes: Vec<f64> = (0..self.faces.len())
            .filter(|&f| closed[f])
            .map(|f| self.area(&self.faces[f]))
            .collect();
        if sizes.is_empty() {
            return;
        }
        sizes.sort_by(f64::total_cmp);
        let middle = sizes[sizes.len() / 2];
        let cell: Vec<bool> = (0..self.faces.len())
            .map(|f| {
                let a = self.area(&self.faces[f]);
                closed[f]
                    && !self.faces[f].drawing
                    && (!frame || a <= CELL_SHARE * whole)
                    && a <= CELL_RATIO * middle
            })
            .collect();
        // Cells next to each other make one table.
        let nr = self.ys.len() - 1;
        let mut parent: Vec<usize> = (0..self.faces.len()).collect();
        for r in 0..nr {
            for c in 0..nc {
                let f = self.face_of[r * nc + c];
                for g in [
                    (c + 1 < nc).then(|| self.face_of[r * nc + c + 1]),
                    (r + 1 < nr).then(|| self.face_of[(r + 1) * nc + c]),
                ]
                .into_iter()
                .flatten()
                {
                    if f != g && cell[f] && cell[g] {
                        union(&mut parent, f, g);
                    }
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for f in (0..self.faces.len()).filter(|&f| cell[f]) {
            groups.entry(find(&mut parent, f)).or_default().push(f);
        }
        let placed: Vec<(usize, usize)> = self
            .inside(text_points)
            .map(|(k, (r, c))| (k, self.face_of[r * nc + c]))
            .collect();
        for group in groups.into_values() {
            if group.len() < 2 {
                continue;
            }
            let rows = [
                group
                    .iter()
                    .map(|&f| self.faces[f].rows[0])
                    .min()
                    .unwrap_or(0),
                group
                    .iter()
                    .map(|&f| self.faces[f].rows[1])
                    .max()
                    .unwrap_or(0),
            ];
            let cols = [
                group
                    .iter()
                    .map(|&f| self.faces[f].cols[0])
                    .min()
                    .unwrap_or(0),
                group
                    .iter()
                    .map(|&f| self.faces[f].cols[1])
                    .max()
                    .unwrap_or(0),
            ];
            // Every space of the rectangle lies inside it, whole and closed.
            let mut members: Vec<usize> = vec![];
            let mut whole_inside = true;
            for r in rows[0]..=rows[1] {
                for c in cols[0]..=cols[1] {
                    let f = self.face_of[r * nc + c];
                    let face = &self.faces[f];
                    whole_inside &= closed[f]
                        && face.rows[0] >= rows[0]
                        && face.rows[1] <= rows[1]
                        && face.cols[0] >= cols[0]
                        && face.cols[1] <= cols[1];
                    if face.rows[0] == r && face.cols[0] == c {
                        members.push(f);
                    }
                }
            }
            if !whole_inside {
                continue;
            }
            let member: HashSet<usize> = members.iter().copied().collect();
            // A unit is read in the table only with all its texts.
            let inside: HashMap<usize, usize> = placed
                .iter()
                .filter(|(_, f)| member.contains(f))
                .map(|&(k, f)| (k, f))
                .collect();
            let mut units: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for &k in inside.keys() {
                let unit = texts[k].unit;
                if taken.contains(&unit) || units.contains_key(&unit) {
                    continue;
                }
                let all = &of_unit[&unit];
                if all.iter().all(|j| inside.contains_key(j)) {
                    units.insert(unit, all.clone());
                }
            }
            let mut in_face: HashMap<usize, Vec<usize>> = HashMap::new();
            for list in units.values() {
                for &k in list {
                    in_face.entry(inside[&k]).or_default().push(k);
                }
            }
            let (height, width) = (rows[1] - rows[0] + 1, cols[1] - cols[0] + 1);
            let filled_rows: HashSet<usize> =
                in_face.keys().map(|&f| self.faces[f].rows[0]).collect();
            let filled_cols: HashSet<usize> =
                in_face.keys().map(|&f| self.faces[f].cols[0]).collect();
            if in_face.len() < 3
                || filled_rows.len() < 2
                || filled_cols.len() < 2
                || (in_face.len() as f64) < FILLED * members.len() as f64
            {
                continue;
            }
            // A row without rules between its lines of text is read line by
            // line, when each of its places holds lines of single texts.
            let lines: Vec<Option<Vec<f64>>> = (rows[0]..=rows[1])
                .map(|r| self.lines(r, cols, &in_face, texts))
                .collect();
            let mut first = vec![0; height];
            let mut next = 0;
            for r in 0..height {
                first[r] = next;
                next += lines[r].as_ref().map_or(1, Vec::len);
            }
            let mut fields = vec![vec![String::new(); width]; next];
            let mut merges = vec![];
            let mut cells_of: HashMap<usize, [usize; 2]> = HashMap::new();
            for &f in &members {
                let face = &self.faces[f];
                let (r, c) = (face.rows[0] - rows[0], face.cols[0] - cols[0]);
                // A place of a row read line by line is one place per line.
                let span_r: usize = match &lines[r] {
                    Some(_) => 1,
                    None => (face.rows[0]..=face.rows[1])
                        .map(|g| lines[g - rows[0]].as_ref().map_or(1, Vec::len))
                        .sum(),
                };
                let span_c = face.cols[1] - face.cols[0] + 1;
                let at = first[r];
                if span_r > 1 || span_c > 1 {
                    merges.push(Merge {
                        row: at + 1,
                        column: c + 1,
                        rowspan: span_r,
                        colspan: span_c,
                    });
                }
                let Some(list) = in_face.get(&f) else {
                    continue;
                };
                match &lines[r] {
                    Some(ys) => {
                        for &k in list {
                            let j = nearest(ys, texts[k].at[1]);
                            fields[at + j][c] = texts[k].text.trim().to_owned();
                            cells_of.insert(k, [at + j + 1, c + 1]);
                        }
                    }
                    None => {
                        fields[at][c] = in_reading_order(texts, list);
                        for &k in list {
                            cells_of.insert(k, [at + 1, c + 1]);
                        }
                    }
                }
            }
            let units = units
                .into_iter()
                .map(|(unit, list)| {
                    let mut cells: Vec<[usize; 2]> = list.iter().map(|k| cells_of[k]).collect();
                    cells.sort_unstable();
                    cells.dedup();
                    (unit, cells)
                })
                .collect::<BTreeMap<_, _>>();
            taken.extend(units.keys().copied());
            out.push(Table {
                bbox: [
                    self.xs[cols[0]],
                    self.ys[rows[1] + 1],
                    self.xs[cols[1] + 1],
                    self.ys[rows[0]],
                ],
                fields,
                merges,
                units,
            });
        }
    }
}

/// A point of a text or of a drawing, with its index.
type Point = (usize, [f64; 2]);

/// The line nearest to `y`.
fn nearest(lines: &[f64], y: f64) -> usize {
    let mut best = 0;
    for (k, line) in lines.iter().enumerate() {
        if (line - y).abs() < (lines[best] - y).abs() {
            best = k;
        }
    }
    best
}

/// The texts of one cell as one: lines from the top, each from the left.
fn in_reading_order(texts: &[Text], list: &[usize]) -> String {
    let mut list = list.to_vec();
    list.sort_by(|&a, &b| texts[b].at[1].total_cmp(&texts[a].at[1]));
    let mut lines: Vec<Vec<usize>> = vec![];
    for k in list {
        let t = &texts[k];
        match lines.last_mut() {
            Some(line)
                if texts[line[0]].at[1] - t.at[1] < 0.5 * texts[line[0]].height.max(t.height) =>
            {
                line.push(k)
            }
            _ => lines.push(vec![k]),
        }
    }
    let mut words = vec![];
    for mut line in lines {
        line.sort_by(|&a, &b| texts[a].at[0].total_cmp(&texts[b].at[0]));
        words.extend(line.into_iter().map(|k| texts[k].text.trim().to_owned()));
    }
    words.retain(|w| !w.is_empty());
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(unit: usize, s: &str, x: f64, y: f64) -> Text {
        Text {
            unit,
            at: [x, y],
            text: s.into(),
            height: 2.,
        }
    }

    /// Rules of a grid of `cols` × `rows` places of 20 × 10 from (0, 0) up.
    fn ruled(cols: usize, rows: usize) -> Vec<[f64; 4]> {
        let (w, h) = (20. * cols as f64, 10. * rows as f64);
        let mut out = vec![];
        for c in 0..=cols {
            let x = 20. * c as f64;
            out.push([x, 0., x, h]);
        }
        for r in 0..=rows {
            let y = 10. * r as f64;
            out.push([0., y, w, y]);
        }
        out
    }

    #[test]
    fn a_ruled_list_is_read_in_rows_and_columns() {
        let rules = ruled(3, 3);
        let texts = vec![
            text(0, "ITEM", 2., 25.),
            text(1, "PART", 22., 25.),
            text(2, "QTY", 42., 25.),
            text(3, "1", 2., 15.),
            text(4, "BOLT", 22., 15.),
            text(5, "4", 42., 15.),
            text(6, "2", 2., 5.),
            text(7, "NUT", 22., 5.),
            text(8, "8", 42., 5.),
            text(9, "OUTSIDE", 100., 5.),
        ];
        let found = tables(&rules, &texts, &[], 0.5);
        assert_eq!(found.len(), 1);
        let t = &found[0];
        assert_eq!(
            t.fields,
            vec![
                vec!["ITEM", "PART", "QTY"],
                vec!["1", "BOLT", "4"],
                vec!["2", "NUT", "8"]
            ]
        );
        assert!(t.merges.is_empty());
        assert_eq!(t.units.len(), 9);
        assert_eq!(t.units[&4], vec![[2, 2]]);
        assert_eq!(t.bbox, [0., 0., 60., 30.]);
    }

    #[test]
    fn a_place_without_a_rule_between_spans_both() {
        // The top row has no rule between its columns: one title over both.
        let mut rules = ruled(2, 3);
        rules.retain(|r| !(r[0] == 20. && r[2] == 20.));
        rules.push([20., 0., 20., 20.]);
        let texts = vec![
            text(0, "LEGEND", 15., 25.),
            text(1, "A", 2., 15.),
            text(2, "Water", 22., 15.),
            text(3, "B", 2., 5.),
            text(4, "Sewer", 22., 5.),
        ];
        let found = tables(&rules, &texts, &[], 0.5);
        assert_eq!(found.len(), 1, "{found:?}");
        let t = &found[0];
        assert_eq!(t.fields[0][0], "LEGEND");
        assert_eq!(
            t.merges,
            vec![Merge {
                row: 1,
                column: 1,
                rowspan: 1,
                colspan: 2
            }]
        );
        assert_eq!(t.fields[2], vec!["B", "Sewer"]);
    }

    #[test]
    fn the_texts_of_one_cell_read_from_the_top_and_from_the_left() {
        let rules = ruled(2, 2);
        let texts = vec![
            text(0, "DRAFTER", 6., 13.),
            text(1, "DRAWN BY:", 1., 17.),
            text(2, "A&B", 1., 13.),
            text(3, "DATE:", 21., 17.),
            text(4, "JAN. 2001", 21., 13.),
            text(5, "SCALE:", 1., 7.),
            text(6, "NTS", 21., 3.),
        ];
        let found = tables(&rules, &texts, &[], 0.5);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].fields[0][0], "DRAWN BY: A&B DRAFTER");
        assert_eq!(found[0].fields[0][1], "DATE: JAN. 2001");
    }

    #[test]
    fn a_frame_around_a_drawing_is_no_table_but_its_title_block_is() {
        // A sheet border of 200 × 100 with a title block of 2 × 2 places in
        // its lower right corner, and a drawing with notes above.
        let mut rules = vec![
            [0., 0., 200., 0.],
            [200., 0., 200., 100.],
            [200., 100., 0., 100.],
            [0., 100., 0., 0.],
        ];
        rules.extend([
            [140., 20., 200., 20.],
            [140., 10., 200., 10.],
            [140., 0., 140., 20.],
            [170., 0., 170., 20.],
        ]);
        let texts = vec![
            text(0, "NOTE 1", 10., 90.),
            text(1, "NOTE 2", 10., 80.),
            text(2, "PROJECT", 142., 15.),
            text(3, "PUMP HOUSE", 172., 15.),
            text(4, "SHEET", 142., 5.),
            text(5, "3 OF 7", 172., 5.),
            text(6, "LOOSE", 60., 10.),
        ];
        let found = tables(&rules, &texts, &[[50., 50.]], 0.5);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            found[0].fields,
            vec![vec!["PROJECT", "PUMP HOUSE"], vec!["SHEET", "3 OF 7"]]
        );
        assert_eq!(found[0].bbox, [140., 0., 200., 20.]);
    }

    #[test]
    fn near_misses_are_no_tables() {
        // Open sides, one column of text, a drawing in the cells, and texts
        // that lie across the edge of the grid.
        let texts = |dx: f64| {
            vec![
                text(0, "A", 2. + dx, 15.),
                text(1, "B", 22. + dx, 15.),
                text(2, "C", 2. + dx, 5.),
                text(3, "D", 22. + dx, 5.),
            ]
        };
        let mut open = ruled(2, 2);
        open.retain(|r| r[0] != 0. || r[2] != 0.);
        assert!(tables(&open, &texts(0.), &[], 0.5).is_empty());
        let single = vec![
            text(0, "A", 2., 15.),
            text(1, "C", 2., 5.),
            text(2, "E", 3., 6.),
        ];
        assert!(tables(&ruled(2, 2), &single, &[], 0.5).is_empty());
        let drawn = [[30., 15.], [10., 5.], [10., 15.], [30., 5.]];
        assert!(tables(&ruled(2, 2), &texts(0.), &drawn, 0.5).is_empty());
        // One unit with a text inside and a text outside stays out.
        let mut split = texts(0.);
        split.push(text(3, "D2", 90., 5.));
        let found = tables(&ruled(2, 2), &split, &[], 0.5);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].fields[1], vec!["C", ""]);
    }

    #[test]
    fn a_column_of_values_without_row_rules_is_read_line_by_line() {
        // A header row, then one ruled row with the lines of two columns.
        let rules = ruled(2, 2);
        let mut texts = vec![text(0, "mm", 2., 15.), text(1, "inch", 22., 15.)];
        let rows = [
            ("0.00", None),
            ("0.05", Some(".002")),
            ("0.09", Some(".003")),
        ];
        for (k, (mm, inch)) in rows.iter().enumerate() {
            let y = 8. - 2.5 * k as f64;
            texts.push(text(10 + k, mm, 2., y));
            if let Some(inch) = inch {
                texts.push(text(20 + k, inch, 22., y));
            }
        }
        let found = tables(&rules, &texts, &[], 0.5);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].fields,
            vec![
                vec!["mm", "inch"],
                vec!["0.00", ""],
                vec!["0.05", ".002"],
                vec!["0.09", ".003"]
            ]
        );
        assert_eq!(found[0].units[&21], vec![[3, 2]]);
        assert!(found[0].merges.is_empty(), "{:?}", found[0].merges);
        // A label over its value stays one place.
        let label = vec![
            text(0, "DRAWN BY:", 1., 17.),
            text(1, "A&B", 1., 13.),
            text(2, "DATE:", 21., 17.),
            text(3, "JAN. 2001", 21., 13.),
            text(4, "SCALE:", 1., 7.),
            text(5, "NTS", 21., 3.),
        ];
        let found = tables(&rules, &label, &[], 0.5);
        assert_eq!(found[0].fields[0], vec!["DRAWN BY: A&B", "DATE: JAN. 2001"]);
    }

    #[test]
    fn hostile_rules_stay_bounded() {
        // Rules at the end of the range of numbers, crossing everywhere.
        let mut rules = vec![[f64::MAX, 0., -f64::MAX, 0.], [f64::NAN, 1., 2., 3.]];
        for k in 0..400 {
            let x = k as f64;
            rules.push([x, 0., x, 400.]);
            rules.push([0., x, 400., x]);
        }
        let texts: Vec<Text> = (0..1000).map(|k| text(k, "T", 5.5, 5.5)).collect();
        // 399 × 399 places pass the bound of one grid: nothing is read.
        assert!(tables(&rules, &texts, &[], 0.25).is_empty());
        let many = vec![[0., 0., 1., 0.]; RULES + 1];
        assert!(tables(&many, &texts, &[], 0.25).is_empty());
        assert!(tables(&ruled(2, 2), &texts, &[], f64::NAN).is_empty());
    }
}
