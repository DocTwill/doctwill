//! Recover rectangular cell spans from the actual drawn borders of PDF tables.
//! Coordinates here are PDF points, increasing upwards.
use super::pdf::{columns, paint};
use doctwill_core::Merge;
use doctwill_pdf::{
    elements::{PathContent, PathOperation},
    geometry::{Point, Rect},
    layout::TextSpan,
    reads_from_right,
};
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

mod framed;
pub(crate) mod subrows;

#[derive(Clone, Copy)]
struct Edge {
    axis: f32,
    lo: f32,
    hi: f32,
}
impl Edge {
    fn covers(&self, x: f32) -> bool {
        self.lo - 1.5 <= x && x <= self.hi + 1.5
    }
}

type Text<'a> = (Point, &'a TextSpan);

/// The runs of a page with the middle of each. Few pages with rules have a grid that asks for them.
struct Texts<'a> {
    runs: &'a [TextSpan],
    placed: OnceCell<Vec<Text<'a>>>,
}

impl<'a> Texts<'a> {
    fn of(runs: &'a [TextSpan]) -> Self {
        let placed = OnceCell::new();
        Self { runs, placed }
    }

    // Blank runs stay: painted between two words, they part them.
    fn all(&self) -> &[Text<'a>] {
        let place = |s: &'a TextSpan| (paint::centre(s), s);
        (self.placed).get_or_init(|| self.runs.iter().map(place).collect())
    }
}

pub struct Region {
    pub column_rules: Vec<f32>,
    pub bbox: Rect,
    pub fields: Vec<Vec<String>>,
    pub merges: Vec<Merge>,
}

impl Region {
    /// Make the right column the first one. The places of its rules then count from the right, so
    /// that a table which begins at the left does not go on with this one.
    fn turn(&mut self, columns: usize) {
        for merge in &mut self.merges {
            let last = merge.column + merge.colspan - 1;
            // The text of a cell stands in its first column.
            let row = self.fields.get_mut(merge.row - 1);
            if let Some(row) = row.filter(|row| row.len() == columns) {
                row.swap(merge.column - 1, last - 1);
            }
            merge.column = columns + 1 - last;
        }
        self.fields.iter_mut().for_each(|row| row.reverse());
        self.column_rules.reverse();
        self.column_rules.iter_mut().for_each(|x| *x = -*x);
    }
}

fn edge(list: &mut Vec<Edge>, axis: f32, from: f32, to: f32) {
    if (from - to).abs() >= 3.0 && axis.is_finite() && from.is_finite() && to.is_finite() {
        list.push(Edge {
            axis,
            lo: from.min(to),
            hi: from.max(to),
        });
    }
}
fn segments(paths: &[PathContent]) -> (Vec<Edge>, Vec<Edge>) {
    let (mut h, mut v) = (Vec::new(), Vec::new());
    for path in paths {
        let mut last = None;
        for op in &path.operations {
            match *op {
                PathOperation::Rectangle(x, y, w, t) => {
                    if w.abs() <= 2.5 {
                        edge(&mut v, x + w * 0.5, y, y + t);
                    } else if t.abs() <= 2.5 {
                        edge(&mut h, y + t * 0.5, x, x + w);
                    } else if path.stroke_color.is_some() {
                        for a in [x, x + w] {
                            edge(&mut v, a, y, y + t);
                        }
                        for a in [y, y + t] {
                            edge(&mut h, a, x, x + w);
                        }
                    }
                }
                PathOperation::MoveTo(x, y) => last = Some((x, y)),
                PathOperation::LineTo(x, y) => {
                    if let Some((a, b)) = last {
                        if (x - a).abs() < 0.6 {
                            edge(&mut v, x, y, b);
                        }
                        if (y - b).abs() < 0.6 {
                            edge(&mut h, y, x, a);
                        }
                    }
                    last = Some((x, y));
                }
                _ => last = None,
            }
        }
    }
    (join(h), join(v))
}

// Office PDF exporters draw a border in pieces, even across a merged cell.
// Join the pieces before looking for perpendicular intersections.
fn join(mut edges: Vec<Edge>) -> Vec<Edge> {
    edges.sort_by(|a, b| {
        a.axis
            .round()
            .total_cmp(&b.axis.round())
            .then(a.lo.total_cmp(&b.lo))
    });
    let mut result: Vec<Edge> = Vec::new();
    for e in edges {
        if let Some(last) = result.last_mut()
            && (last.axis - e.axis).abs() < 1.0
            && e.lo <= last.hi + 2.5
            && e.hi >= last.lo - 2.5
        {
            // Ordering groups rounded axes first, so a later segment
            // may start earlier, or belong to an entirely different grid.
            last.lo = last.lo.min(e.lo);
            last.hi = last.hi.max(e.hi);
        } else {
            result.push(e);
        }
    }
    result
}

fn axes(edges: &[Edge]) -> Vec<f32> {
    let mut a: Vec<_> = edges.iter().map(|e| e.axis).collect();
    a.sort_by(f32::total_cmp);
    a.dedup_by(|x, y| (*x - *y).abs() < 1.5);
    a
}
fn drawn(edges: &[Edge], axis: f32, position: f32) -> bool {
    edges
        .iter()
        .any(|e| (e.axis - axis).abs() < 1.5 && e.covers(position))
}

/// The places of a grid where a rule is drawn: as `drawn` says for the middle of each side of each of
/// its cells, but every rule names the places that it covers. A drawing has thousands of both.
struct Grid {
    columns: usize,
    side: Vec<bool>,
    level: Vec<bool>,
}

impl Grid {
    /// `xs` rise, and `ys` fall. There are two of each at least.
    fn of(h: &[Edge], v: &[Edge], xs: &[f32], ys: &[f32]) -> Self {
        let (rows, columns) = (ys.len() - 1, xs.len() - 1);
        let middles =
            |a: &[f32]| -> Vec<f32> { a.windows(2).map(|w| (w[0] + w[1]) / 2.).collect() };
        let mut side = vec![false; rows * (columns + 1)];
        for (c, along) in covered(v, xs, &middles(ys)) {
            along.for_each(|r| side[r * (columns + 1) + c] = true);
        }
        let mut level = vec![false; (rows + 1) * columns];
        for (r, along) in covered(h, ys, &middles(xs)) {
            level[r * columns..][along].fill(true);
        }
        Self {
            columns,
            side,
            level,
        }
    }

    /// Whether a rule stands on the left of a cell. The column behind the last one is the right end.
    fn side(&self, row: usize, column: usize) -> bool {
        self.side[row * (self.columns + 1) + column]
    }

    /// Whether a rule lies above a cell. The row behind the last one is the lower end.
    fn level(&self, row: usize, column: usize) -> bool {
        self.level[row * self.columns + column]
    }
}

/// For each rule the axes on which it lies, with the middles along them that it covers. Both lists are sorted.
fn covered<'a>(
    edges: &'a [Edge],
    axes: &'a [f32],
    middles: &'a [f32],
) -> impl Iterator<Item = (usize, Range<usize>)> + 'a {
    edges.iter().flat_map(|e| {
        let near = |a: f32| (e.axis - a).abs() < 1.5;
        let on = within(axes, |a| a < e.axis && !near(a), |a| a > e.axis && !near(a));
        let along = within(middles, |m| m < e.lo - 1.5, |m| m > e.hi + 1.5);
        on.map(move |i| (i, along.clone()))
    })
}

/// The places in a sorted list that are neither below nor above. It rises or falls.
fn within(list: &[f32], below: impl Fn(f32) -> bool, above: impl Fn(f32) -> bool) -> Range<usize> {
    let falls = list.first() > list.last();
    let (from, to) = match falls {
        false => (
            list.partition_point(|x| below(*x)),
            list.partition_point(|x| !above(*x)),
        ),
        true => (
            list.partition_point(|x| above(*x)),
            list.partition_point(|x| !below(*x)),
        ),
    };
    from..to.max(from)
}

fn root(groups: &mut [usize], mut idx: usize) -> usize {
    while groups[idx] != idx {
        groups[idx] = groups[groups[idx]];
        idx = groups[idx];
    }
    idx
}

pub fn regions(paths: &[PathContent], spans: &[TextSpan], limit: usize) -> Vec<Region> {
    let (h, v) = segments(paths);
    if h.len() < 2 || v.len() < 2 || h.len().saturating_mul(v.len()) > 4_000_000 {
        return vec![];
    }
    let mut groups: Vec<_> = (0..h.len() + v.len()).collect();
    for (i, a) in h.iter().enumerate() {
        for (j, b) in v.iter().enumerate() {
            if a.covers(b.axis) && b.covers(a.axis) {
                let x = root(&mut groups, i);
                let y = root(&mut groups, h.len() + j);
                groups[y] = x;
            }
        }
    }
    let mut components: BTreeMap<usize, (Vec<Edge>, Vec<Edge>)> = BTreeMap::new();
    for (i, e) in h.iter().copied().enumerate() {
        components
            .entry(root(&mut groups, i))
            .or_default()
            .0
            .push(e);
    }
    let offset = groups.len() - v.len();
    for (j, e) in v.into_iter().enumerate() {
        components
            .entry(root(&mut groups, offset + j))
            .or_default()
            .1
            .push(e);
    }
    let texts = Texts::of(spans);
    let mut found = Vec::new();
    for (rules, v) in components.into_values() {
        match build(&rules, &v, &texts, limit, &h) {
            Some(region) => found.push(region),
            None => found.extend(side_by_side(&rules, &v, &texts, limit, &h)),
        }
    }
    enclosing(found, &texts)
}

/// The share of the letters between rules that may stand in none of their tables, as a note does.
const NOTE: f32 = 0.1;
/// Names over their columns, with a title, make a closed rectangle of two rows.
const HEAD: usize = 2;

/// The tables among rules that meet, but whose outline is no rectangle: two of them side by side
/// on one frame, of which one is longer. Nothing if one of them is no more than the head of something,
/// as the name of a month with the days of the week is, or if more than a note stands in none of
/// them, since the rules tell too little about the whole then.
fn side_by_side(h: &[Edge], v: &[Edge], texts: &Texts, limit: usize, page: &[Edge]) -> Vec<Region> {
    let (xs, mut ys) = (axes(v), axes(h));
    ys.reverse();
    let (nr, nc) = (ys.len().saturating_sub(1), xs.len().saturating_sub(1));
    if nr < 2 || nc < 2 || nr * nc > limit.min(50_000) || nr * nc * (h.len() + v.len()) > 24_000_000
    {
        return vec![];
    }
    let parts = closed(&Grid::of(h, v, &xs, &ys), nr, nc);
    let head = |part: &Closed| part.parted && part.rows.len() <= HEAD;
    if parts.len() < 2 || parts.iter().any(head) {
        return vec![];
    }
    let mut tables = Vec::new();
    let mut held = vec![false; nr * nc];
    // The last row of the tables so far, and whether another one begins above it.
    let (mut last, mut beside) = (0, false);
    for part in parts {
        if part.parted {
            let x = (xs[part.columns.start], xs[part.columns.end]);
            let y = (ys[part.rows.end], ys[part.rows.start]);
            let Some(table) = build(&cut(h, y, x), &cut(v, x, y), texts, limit, page) else {
                continue;
            };
            tables.push(table);
            beside |= part.rows.start < last;
            last = last.max(part.rows.end);
        }
        for r in part.rows {
            held[r * nc + part.columns.start..r * nc + part.columns.end].fill(true);
        }
    }
    if !beside {
        return vec![];
    }
    let (mut all, mut loose) = (0, 0);
    for (p, span) in texts.all() {
        if xs[0] <= p.x && p.x <= xs[nc] && ys[nr] <= p.y && p.y <= ys[0] {
            let c = xs.partition_point(|x| *x <= p.x).saturating_sub(1);
            let r = ys.partition_point(|y| *y > p.y).saturating_sub(1);
            let letters = span.text.chars().filter(|c| c.is_alphanumeric()).count();
            all += letters;
            if !held[r.min(nr - 1) * nc + c.min(nc - 1)] {
                loose += letters;
            }
        }
    }
    if loose as f32 > NOTE * all as f32 {
        return vec![];
    }
    tables
}

/// A closed rectangle of rules.
struct Closed {
    rows: Range<usize>,
    columns: Range<usize>,
    /// Rules stand within it, so it is more than a frame around a text.
    parted: bool,
}

/// The closed rectangles in a grid of rules: the cells side by side that cannot be reached from
/// beyond the grid without crossing a rule, for as many rows as they are the same.
fn closed(grid: &Grid, nr: usize, nc: usize) -> Vec<Closed> {
    let side = |r: usize, c: usize| grid.side(r, c);
    let level = |r: usize, c: usize| grid.level(r, c);
    let mut open = vec![false; nr * nc];
    let mut next = Vec::new();
    for r in 0..nr {
        next.extend((!side(r, 0)).then_some((r, 0)));
        next.extend((!side(r, nc)).then_some((r, nc - 1)));
    }
    for c in 0..nc {
        next.extend((!level(0, c)).then_some((0, c)));
        next.extend((!level(nr, c)).then_some((nr - 1, c)));
    }
    while let Some((r, c)) = next.pop() {
        if std::mem::replace(&mut open[r * nc + c], true) {
            continue;
        }
        next.extend((r > 0 && !level(r, c)).then(|| (r - 1, c)));
        next.extend((r + 1 < nr && !level(r + 1, c)).then_some((r + 1, c)));
        next.extend((c > 0 && !side(r, c)).then(|| (r, c - 1)));
        next.extend((c + 1 < nc && !side(r, c + 1)).then_some((r, c + 1)));
    }
    let mut found: Vec<Closed> = Vec::new();
    let mut above: Vec<usize> = Vec::new();
    for r in 0..nr {
        let mut row = Vec::new();
        let mut c = 0;
        while c < nc {
            let start = c;
            while c < nc && !open[r * nc + c] {
                c += 1;
            }
            if c == start {
                c += 1;
                continue;
            }
            let columns = start..c;
            let ruled = columns.clone().skip(1).any(|c| side(r, c));
            let known = above.binary_search_by_key(&start, |&i| found[i].columns.start);
            match known.map(|i| above[i]) {
                Ok(i) if found[i].columns == columns => {
                    found[i].rows.end = r + 1;
                    found[i].parted |= ruled || columns.into_iter().any(|c| level(r, c));
                    row.push(i);
                }
                _ => {
                    row.push(found.len());
                    found.push(Closed {
                        rows: r..r + 1,
                        columns,
                        parted: ruled,
                    });
                }
            }
        }
        above = row;
    }
    found
}

/// The pieces of rules within a rectangle.
fn cut(edges: &[Edge], axis: (f32, f32), along: (f32, f32)) -> Vec<Edge> {
    (edges.iter())
        .filter(|e| axis.0 - 1.5 < e.axis && e.axis < axis.1 + 1.5)
        .map(|e| Edge {
            axis: e.axis,
            lo: e.lo.max(along.0),
            hi: e.hi.min(along.1),
        })
        .filter(|e| e.hi - e.lo > 1.5)
        .collect()
}

// Rules around some columns of a table are no grid of it. Its rows are then
// painted beyond them, and would lose their labels.
fn enclosing(mut regions: Vec<Region>, texts: &Texts) -> Vec<Region> {
    let pieces = (!regions.is_empty())
        .then(|| paint::pieces(texts.runs))
        .flatten();
    let Some(pieces) = pieces else {
        return regions;
    };
    let centre: HashMap<_, _> = (texts.all().iter())
        .map(|(p, s)| (std::ptr::from_ref(*s), *p))
        .collect();
    let mut rows = vec![(0, 0); regions.len()];
    for row in paint::groups(pieces).iter().flat_map(|g| &g.rows) {
        let first = row.cells.iter().map(|c| c.lines[0].bits[0].span);
        let mut at: Vec<_> = first
            .map(|s| centre.get(&std::ptr::from_ref(s)).copied())
            .map(|p| p.and_then(|p| regions.iter().position(|r| r.bbox.contains_point(&p))))
            .collect();
        at.sort_unstable();
        at.dedup();
        let beyond = at[0].is_none();
        for i in at.into_iter().flatten() {
            rows[i].0 += 1;
            rows[i].1 += usize::from(beyond);
        }
    }
    let mut rows = rows.into_iter();
    regions.retain(|_| {
        let (all, beyond) = rows.next().unwrap_or_default();
        beyond < 2 || beyond * 2 < all
    });
    regions
}

// Journals leave the outer sides of a grid open. The rules at the top and at
// the bottom then end at the same place beyond the last vertical rule, and
// the column between them has its own text.
fn open_sides(h: &[Edge], v: &[Edge], texts: &Texts) -> Vec<Edge> {
    let (xs, ys) = (axes(v), axes(h));
    let (&[left, .., right], &[low, .., top]) = (&xs[..], &ys[..]) else {
        return vec![];
    };
    if ys.len() * h.len() > 4_000_000 {
        return vec![];
    }
    let mut sides = vec![];
    for (inner, sign) in [(left, -1.), (right, 1.)] {
        // Distances grow outwards on both sides.
        let reach = |y: f32| {
            let rules = h.iter().filter(|e| (e.axis - y).abs() < 1.5);
            rules
                .map(|e| if sign > 0. { e.hi } else { -e.lo })
                .fold(f32::MIN, f32::max)
        };
        let outer = reach(top);
        let level = |y: f32| (reach(y) - outer).abs() < 1.5;
        let whole = v
            .iter()
            .any(|e| (e.axis - inner).abs() < 1.5 && e.lo < low + 3. && e.hi > top - 3.);
        let own = |p: &Point| {
            let x = p.x * sign;
            inner * sign < x && x < outer && low < p.y && p.y < top
        };
        if whole
            && outer > inner * sign + 6.
            && level(low)
            && ys[1..ys.len() - 1].iter().any(|y| level(*y))
            && (texts.all().iter())
                .filter(|(p, s)| own(p) && !s.text.trim().is_empty())
                .take(2)
                .count()
                == 2
        {
            sides.push(Edge {
                axis: outer * sign,
                lo: low,
                hi: top,
            });
        }
    }
    sides
}

fn build(h: &[Edge], v: &[Edge], texts: &Texts, limit: usize, page: &[Edge]) -> Option<Region> {
    let mut v = v.to_vec();
    v.extend(open_sides(h, &v, texts));
    let v = &v[..];
    let xs = axes(v);
    let mut ys = axes(h);
    ys.reverse();
    if xs.len() < 3 || ys.len() < 3 {
        return None;
    }
    let (nr, nc) = (ys.len() - 1, xs.len() - 1);
    if nr * nc > limit.min(50000) || nr * nc * (h.len() + v.len()) > 24_000_000 {
        return None;
    }
    let bbox = Rect {
        x: xs[0],
        y: ys[nr],
        width: xs[nc] - xs[0],
        height: ys[0] - ys[nr],
    };
    if squared_paper(v, &xs, texts.all(), &bbox) {
        return None;
    }
    let grid = Grid::of(h, v, &xs, &ys);
    let mut anchors: Vec<Option<(usize, usize)>> = vec![None; nr * nc];
    let mut merges = vec![];
    for r in 0..nr {
        if !grid.side(r, 0) || !grid.side(r, nc) {
            return None;
        }
        for c in 0..nc {
            if anchors[r * nc + c].is_some() {
                continue;
            }
            if !grid.level(0, c) || !grid.level(nr, c) {
                return None;
            }
            let mut end = c + 1;
            while end < nc && !grid.side(r, end) {
                end += 1;
            }
            let mut bottom = r + 1;
            while bottom < nr && !grid.level(bottom, c) {
                bottom += 1;
            }
            for row in r..bottom {
                for col in c..end {
                    if anchors[row * nc + col].replace((r, c)).is_some() {
                        return None;
                    }
                }
            }
            if end > c + 1 || bottom > r + 1 {
                merges.push(Merge {
                    row: r + 1,
                    column: c + 1,
                    rowspan: bottom - r,
                    colspan: end - c,
                });
            }
        }
    }
    let inside = (texts.all().iter()).filter(|(p, _)| bbox.contains_point(p));
    let row = |y: f32| ys.partition_point(|r| *r > y).saturating_sub(1).min(nr - 1);
    let mut fields = paint::fields(inside.map(|(_, s)| *s), &xs, nr * nc, |p| {
        let c = xs.partition_point(|x| *x <= p.x).saturating_sub(1);
        let at = row(p.y) * nc + c.min(nc - 1);
        anchors[at].map_or(at, |(r, c)| r * nc + c)
    });
    if framed::page(&fields) {
        return None;
    }
    let mut order: Vec<usize> = fields.iter().flatten().map(|l| l.painted().0).collect();
    order.sort_unstable();
    merges.retain(|m| {
        let at = (m.row - 1) * nc + m.column - 1;
        m.rowspan < 2 || m.colspan > 1 || !in_turn(&fields[at], &order, &row) || {
            for line in std::mem::take(&mut fields[at]) {
                fields[row(line.y) * nc + m.column - 1].push(line);
            }
            false
        }
    });
    let beside = texts.iter().filter(|(p, _)| !bbox.contains_point(p));
    let from_right = from_right(&fields, nc, beside.map(|(_, run)| *run));
    let mut shared = vec![false; nr];
    let mut held = vec![false; nr * nc];
    let mut wide = vec![false; nr];
    for m in &merges {
        let rows = m.row - 1..m.row - 1 + m.rowspan;
        shared[rows.clone()].fill(true);
        if m.colspan > 1 {
            wide[rows].fill(true);
        } else {
            for r in rows {
                held[r * nc + m.column - 1] = true;
            }
        }
    }
    let mut values: Vec<Vec<String>> = Vec::with_capacity(nr);
    // A fraction bar need not touch any of the grid lines. Include the
    // unattached strokes, in the rounded axis order used by join.
    let bar = |r: usize| {
        let low = page.partition_point(|e| e.axis.round() <= ys[r + 1].round());
        let high = page.partition_point(|e| e.axis.round() < ys[r].round());
        high - low > 200
            || page[low..high]
                .iter()
                .any(|e| e.lo >= xs[0] && e.hi <= xs[nc])
    };
    // A full-width title or a continuation starting with stacked data
    // cannot supply column names when a passage breaks between records.
    let headed = !merges.iter().any(|m| m.row == 1 && m.colspan == nc)
        && !fields[..nc]
            .iter()
            .any(|c| c.len() > 1 && c.iter().all(|l| subrows::amount(&l.text())));
    let mut fields = fields.into_iter();
    let mut boundaries = vec![0];
    let mut groups = Vec::new();
    for (r, shared) in shared.into_iter().enumerate() {
        let lines: Vec<_> = fields.by_ref().take(nc).collect();
        let records = (!shared).then(|| {
            // Rules around the header, the body and at most a sum below it.
            let alone = r > 0 && nr <= 3 && !bar(r);
            columns::records(&lines, &xs).or_else(|| subrows::body(&lines, &xs, alone))
        });
        let records = records.flatten();
        // Reserve a place for every remaining physical row.
        let room = (limit.min(50_000) / nc).saturating_sub(values.len() + nr - r - 1);
        if let Some(rows) = records.filter(|v| (nr + values.len() + v.len()) * nc <= limit) {
            values.extend(rows);
        } else if r > 0
            && headed
            && !wide[r]
            && room >= 2
            && lines.iter().any(|c| c.len() >= 2)
            && !bar(r)
            && let Some(split) = subrows::drawn(&lines, &held[r * nc..(r + 1) * nc], &xs, room)
        {
            if let Some(c) = split.group {
                groups.push(Merge {
                    row: values.len() + 1,
                    column: c + 1,
                    rowspan: split.rows.len(),
                    colspan: 1,
                });
            }
            values.extend(split.rows);
        } else {
            values.push(lines.into_iter().map(paint::lines_text).collect());
        }
        boundaries.push(values.len());
    }
    // A span starts on a boundary of the original grid and ends on
    // another, even if several rows within the span have expanded.
    for m in &mut merges {
        let start = m.row - 1;
        m.rowspan = boundaries[start + m.rowspan] - boundaries[start];
        m.row = boundaries[start] + 1;
    }
    merges.extend(groups);
    if values.iter().flatten().filter(|s| !s.is_empty()).count() < 3 {
        return None;
    }
    let mut region = Region {
        column_rules: xs,
        bbox,
        fields: values,
        merges,
    };
    if from_right {
        region.turn(nc);
    }
    Some(region)
}

/// How many cells of a table are painted to the left of the one before in their row, for each that
/// is painted to its right, at least, if the table begins at its right side.
const LEFTWARDS: usize = 2;
/// So many runs beside a table tell from which side they are read.
const RUNS: usize = 2000;

/// Whether the first column of a table is the right one. The letters alone do not tell: a table can
/// begin at the left in a text that is read from the right. But the cells of a row are painted in
/// the order in which they are read.
fn from_right<'a>(
    fields: &[Vec<paint::Piece>],
    columns: usize,
    beside: impl Iterator<Item = &'a TextSpan>,
) -> bool {
    let (mut left, mut right) = (0, 0);
    for row in fields.chunks(columns) {
        let begun = |cell: &Vec<paint::Piece>| cell.iter().map(|line| line.painted().0).min();
        let begun: Vec<usize> = row.iter().filter_map(begun).collect();
        for pair in begun.windows(2) {
            left += usize::from(pair[1] < pair[0]);
            right += usize::from(pair[1] > pair[0]);
        }
    }
    let bits = || fields.iter().flatten().flat_map(|line| &line.bits);
    // A table of numbers or of names in Latin letters is read as the text around it.
    left > LEFTWARDS * right
        && (reads_from_right(bits().map(|bit| &*bit.span.text))
            || reads_from_right(beside.take(RUNS).map(|run| &*run.text)))
}

// Text is written on squared paper without regard to its lines, so they pass
// through the letters of its words. A rule of a table stands between the words
// of its cells, and one of a form with a box for each letter between letters.
// The invisible text of a scan does not count: its places are not exact.
fn squared_paper(v: &[Edge], xs: &[f32], texts: &[Text], bbox: &Rect) -> bool {
    let (mut words, mut crossed) = (0, 0);
    let inside = texts.iter().filter(|(p, _)| bbox.contains_point(p));
    for s in inside
        .map(|t| t.1)
        .filter(|s| s.rotation_degrees == 0. && !s.is_invisible)
    {
        let (em, y) = (s.font_size, s.bbox.y + 0.25 * s.font_size);
        let widths = (s.char_widths.len() == s.text.chars().count()).then_some(&s.char_widths);
        let even = s.bbox.width / s.text.chars().count().max(1) as f32;
        let (mut x, mut word, mut cut) = (s.bbox.x, false, false);
        for (i, c) in s.text.chars().chain([' ']).enumerate() {
            let width = widths.map_or(even, |w| w.get(i).copied().unwrap_or(0.));
            if c.is_whitespace() {
                words += usize::from(word);
                crossed += usize::from(cut);
                (word, cut) = (false, false);
            } else {
                word = true;
                // Behind a letter can stand the blank to the next box.
                let (from, to) = (x + 0.1 * em, x + width.min(0.6 * em) - 0.1 * em);
                let first = xs.partition_point(|a| *a <= from);
                cut |= xs[first..]
                    .iter()
                    .take_while(|a| **a < to)
                    .any(|a| drawn(v, *a, y));
            }
            x += width;
        }
    }
    crossed * 2 > words
}

// A rule can be missing between the rows of one column. The lines there are
// then painted in turn with the other fields of their rows. `order` has the
// places of all lines of the grid in the paint order.
fn in_turn(lines: &[paint::Piece], order: &[usize], row: &impl Fn(f32) -> usize) -> bool {
    let (mut pairs, mut turns) = (0, 0);
    for w in lines.windows(2).filter(|w| row(w[0].y) != row(w[1].y)) {
        let (from, to) = (w[0].painted().1, w[1].painted().0);
        let between = order.partition_point(|s| *s <= from) < order.partition_point(|s| *s < to);
        pairs += 1;
        turns += usize::from(between);
    }
    turns >= 2 && turns * 10 >= pairs * 9
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_grid_names_the_places_that_are_drawn() {
        let mut state = 7_u64;
        let mut below = |n: u64| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        let mut drawn_places = [0; 2];
        for _ in 0..400 {
            let mut rules = |n: u64| {
                let mut edges = vec![];
                for _ in 0..n {
                    let at = below(12) as f32 * 10. + below(8) as f32 * 0.5;
                    let from = below(12) as f32 * 10. + below(5) as f32;
                    edge(&mut edges, at, from, from + below(60) as f32);
                }
                join(edges)
            };
            let (h, v) = (rules(14), rules(14));
            let (xs, mut ys) = (axes(&v), axes(&h));
            ys.reverse();
            if xs.len() < 2 || ys.len() < 2 {
                continue;
            }
            let grid = Grid::of(&h, &v, &xs, &ys);
            let middle = |a: &[f32], i: usize| (a[i] + a[i + 1]) / 2.;
            for r in 0..ys.len() {
                for c in 0..xs.len() {
                    if r + 1 < ys.len() {
                        let there = drawn(&v, xs[c], middle(&ys, r));
                        assert_eq!(grid.side(r, c), there);
                        drawn_places[usize::from(there)] += 1;
                    }
                    if c + 1 < xs.len() {
                        assert_eq!(grid.level(r, c), drawn(&h, ys[r], middle(&xs, c)));
                    }
                }
            }
        }
        assert!(drawn_places.iter().all(|n| *n > 1000), "{drawn_places:?}");
    }
    #[test]
    fn nearby_axes_do_not_swallow_an_earlier_table() {
        let mut edges = vec![];
        edge(&mut edges, 11.45, 100., 180.);
        edge(&mut edges, 11.55, 5., 35.);
        let merged = join(edges);
        assert_eq!(merged.len(), 2);
        assert!(!drawn(&merged, 11.5, 70.));
        assert!(drawn(&merged, 11.5, 20.));
    }
}
