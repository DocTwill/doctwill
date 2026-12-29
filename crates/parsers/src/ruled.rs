//! Recover rectangular cell spans from the actual drawn borders of PDF tables.
//! Coordinates here are PDF points, increasing upwards.
use super::pdf::{columns, heads::Rules, inner, paint};
use super::pdf_accents::Loose;
use super::pdf_sheet::Area;
use doctwill_core::{Merge, Shown};
use doctwill_pdf::{
    elements::{PathContent, PathOperation},
    geometry::{Point, Rect},
    layout::TextSpan,
    reads_from_right,
};
use std::{
    cell::{LazyCell, OnceCell},
    collections::{BTreeMap, HashMap},
    ops::{Deref, Range},
};

mod adjacent;
mod framed;
mod stacked;
pub(crate) mod subrows;

use stacked::Frame;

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
    heights: OnceCell<Vec<usize>>,
}

impl<'a> Texts<'a> {
    fn of(runs: &'a [TextSpan]) -> Self {
        let placed = OnceCell::new();
        Self {
            runs,
            placed,
            heights: OnceCell::new(),
        }
    }

    // Blank runs stay: painted between two words, they part them.
    fn all(&self) -> &[Text<'a>] {
        let place = |s: &'a TextSpan| (paint::centre(s), s);
        (self.placed).get_or_init(|| self.runs.iter().map(place).collect())
    }
    /// Select a band without rescanning all page text for each small grid.
    fn band(&self, low: f32, high: f32) -> impl Iterator<Item = &Text<'a>> {
        let all = self.all();
        let y = |&i: &usize| all[i].0.y;
        let order = self.heights.get_or_init(|| {
            let mut indices: Vec<_> = (0..all.len()).filter(|i| y(i).is_finite()).collect();
            indices.sort_unstable_by(|a, b| y(a).total_cmp(&y(b)));
            indices
        });
        let first = order.partition_point(|i| y(i) < low);
        let end = order.partition_point(|i| y(i) <= high);
        order[first..end.max(first)].iter().map(move |&i| &all[i])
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

/// The rules with those that stand closer to each other than any text could between them as one:
/// double rules, and the sides of two parts of a table that do not quite meet.
fn single(edges: &[Edge]) -> Vec<Edge> {
    let mut edges = edges.to_vec();
    edges.sort_by(|a, b| a.axis.total_cmp(&b.axis));
    let (mut first, mut last) = (f32::MIN, f32::MIN);
    for e in &mut edges {
        if e.axis - last >= 3. {
            first = e.axis;
        }
        last = e.axis;
        e.axis = first;
    }
    edges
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

/// `boxes` are the lines and boxes that the page draws, `sheet` its lower and its upper edge. `accents`
/// gives the accents of the page that stand beside their letters.
pub fn regions(
    paths: &[PathContent],
    spans: &[TextSpan],
    boxes: &[Area],
    limit: usize,
    sheet: Range<f32>,
    accents: &dyn Fn() -> Option<Loose>,
) -> Vec<Region> {
    let (h, v) = segments(paths);
    if h.len() < 2 || v.is_empty() || h.len().saturating_mul(v.len()) > 4_000_000 {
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
    let rules = LazyCell::new(|| Rules::of(boxes, 0));
    let accents = LazyCell::new(accents);
    let build = |frame: &Frame| build(frame, &texts, limit, (&h, &sheet), &rules, &accents);
    let mut found = Vec::new();
    for frame in &stacked::frames(components.into_values(), &texts) {
        match build(frame) {
            Some(region) => found.push(region),
            None => found.extend(side_by_side(frame, &texts, limit, build)),
        }
    }
    enclosing(found, &texts)
}

/// The share of the letters between rules that may stand in none of their tables, as a note does.
const NOTE: f32 = 0.1;
/// Names over their columns, with a title, make a closed rectangle of two rows.
const HEAD: usize = 2;
/// Two lines of text stand below each other if this share of their size is between them. A raised
/// sign stands closer to its line.
const BELOW: f32 = 0.8;

/// The tables among rules that meet, but whose outline is no rectangle: two of them side by side
/// on one frame, of which one is longer. Nothing if one of them is no more than the head of something,
/// as the name of a month with the days of the week is, or if more than a note stands in none of
/// them, since the rules tell too little about the whole then.
fn side_by_side(
    frame: &Frame,
    texts: &Texts,
    limit: usize,
    build: impl Fn(&Frame) -> Option<Region>,
) -> Vec<Region> {
    let h = &single(&frame.level)[..];
    let v = &stacked::cut(single(&frame.upright), &frame.titles)[..];
    let (xs, mut ys) = (axes(v), axes(h));
    ys.reverse();
    let (nr, nc) = (ys.len().saturating_sub(1), xs.len().saturating_sub(1));
    if nr < 2 || nc < 2 || nr * nc > limit.min(50_000) || nr * nc * (h.len() + v.len()) > 24_000_000
    {
        return vec![];
    }
    let parts = closed(&Grid::of(h, v, &xs, &ys), nr, nc);
    if parts.len() < 2 {
        return vec![];
    }
    let cell = |p: &Point| {
        let inside = xs[0] <= p.x && p.x <= xs[nc] && ys[nr] <= p.y && p.y <= ys[0];
        inside.then(|| {
            let c = xs.partition_point(|x| *x <= p.x).saturating_sub(1);
            let r = ys.partition_point(|y| *y > p.y).saturating_sub(1);
            r.min(nr - 1) * nc + c.min(nc - 1)
        })
    };
    // The height of the first line in each cell, and whether another one stands above or below it.
    let lines = LazyCell::new(|| {
        let mut lines = vec![(None, false); nr * nc];
        for (p, span) in texts.all() {
            if let Some(i) = cell(p).filter(|_| !span.text.trim().is_empty()) {
                let first = *lines[i].0.get_or_insert(p.y);
                lines[i].1 |= (first - p.y).abs() > BELOW * span.font_size.abs();
            }
        }
        lines
    });
    // Names stand in one line of each row. Several lines in a cell below them are rows of a table.
    let head = |part: &Closed| {
        let mut below = part.rows.clone().skip(1);
        let several = |r: usize| (part.columns.clone()).any(|c| lines[r * nc + c].1);
        part.parted && part.rows.len() <= HEAD && !below.any(several)
    };
    if parts.iter().any(head) {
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
            let Some(table) = build(&Frame::of(0, (cut(h, y, x), cut(v, x, y)))) else {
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
        if let Some(i) = cell(p) {
            let letters = span.text.chars().filter(|c| c.is_alphanumeric()).count();
            all += letters;
            if !held[i] {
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

/// The upper and the lower end of a grid without a rule there. All upright rules then end at the
/// same height beyond the last level rule, and the row between them has its own text. Rules that run
/// to the edge of the `sheet` belong to a table that goes on behind it.
fn open_ends(h: &[Edge], v: &[Edge], texts: &Texts, sheet: &Range<f32>) -> Vec<Edge> {
    let (xs, ys) = (axes(v), axes(h));
    let (Some(&left), Some((&low, &top))) = (xs.first(), ys.first().zip(ys.last())) else {
        return vec![];
    };
    let mut ends = vec![];
    if xs.len() * v.len() > 4_000_000 {
        return ends;
    }
    for (inner, sign) in [(top, 1.), (low, -1.)] {
        // Distances grow outwards at both ends.
        let reach = |x: f32| {
            let rules = v.iter().filter(|e| (e.axis - x).abs() < 1.5);
            let ends = rules.map(|e| if sign > 0. { e.hi } else { -e.lo });
            ends.fold(f32::MIN, f32::max)
        };
        let outer = reach(left);
        let rule = h.iter().filter(|e| (e.axis - inner).abs() < 1.5);
        let (lo, hi) = rule.fold((f32::MAX, f32::MIN), |(lo, hi), e| {
            (lo.min(e.lo), hi.max(e.hi))
        });
        let own = |p: &Point| {
            let y = p.y * sign;
            inner * sign < y && y < outer && lo < p.x && p.x < hi
        };
        let own = (texts.all().iter()).filter(|(p, s)| own(p) && !s.text.trim().is_empty());
        let axis = outer * sign;
        if outer > inner * sign + 6.
            && sheet.contains(&axis)
            && xs.iter().all(|x| (reach(*x) - outer).abs() < 1.5)
            && own.take(2).count() == 2
        {
            ends.push(Edge { axis, lo, hi });
        }
    }
    ends
}

// Journals leave the outer sides of a grid open. The rules at the top and at
// the bottom then end at the same place beyond the last vertical rule, and
// the column between them has its own text.
//
// The first rows can name several columns up to the side: the rule at the edge begins below these
// names, and another one goes on beside them. Whether a side is one behind such names. Then the
// rules at the top and at the bottom are enough for the other side, if it has one text in each row:
// the rows are only drawn beside their labels.
fn open_sides(h: &[Edge], v: &[Edge], texts: &Texts) -> (Vec<Edge>, bool) {
    let (xs, ys) = (axes(v), axes(h));
    let (mut sides, mut named) = (vec![], false);
    let (Some((&left, &right)), &[low, .., top]) = (xs.first().zip(xs.last()), &ys[..]) else {
        return (sides, named);
    };
    if ys.len() * h.len() > 4_000_000 {
        return (sides, named);
    }
    let mut close = |inner: f32, sign: f32, named: &mut bool| {
        let alone = *named;
        // Distances grow outwards on both sides.
        let reach = |y: f32| {
            let rules = h.iter().filter(|e| (e.axis - y).abs() < 1.5);
            rules
                .map(|e| if sign > 0. { e.hi } else { -e.lo })
                .fold(f32::MIN, f32::max)
        };
        let outer = reach(top);
        let level = |y: f32| (reach(y) - outer).abs() < 1.5;
        let up = |e: &&Edge| e.lo < low + 3.;
        let end = v.iter().filter(up).filter(|e| (e.axis - inner).abs() < 1.5);
        let end = end.map(|e| e.hi).fold(f32::MIN, f32::max);
        let below = ys.partition_point(|y| *y < end - 3.);
        let names = ys.len() - 1 - below.min(ys.len() - 1);
        let whole = end > top - 3.;
        let behind_names = || {
            (ys.get(below)).is_some_and(|y| (y - end).abs() < 3. && level(*y))
                && names < below
                && v.iter().filter(up).any(|e| e.hi > top - 3.)
        };
        let own = |p: &Point| {
            let x = p.x * sign;
            inner * sign < x && x < outer && low < p.y && p.y < top
        };
        let held = || (texts.all().iter()).filter(|(p, s)| own(p) && !s.text.trim().is_empty());
        let labels = || {
            let mut runs: Vec<_> = held().map(|(_, s)| (s.bbox, s.font_size)).collect();
            runs.sort_by(|(a, _), (b, _)| b.y.total_cmp(&a.y).then(a.x.total_cmp(&b.x)));
            runs.windows(2).all(|pair| {
                let [(a, em), (b, _)] = [pair[0], pair[1]];
                let apart = (b.x - a.x - a.width).max(a.x - b.x - b.width);
                (a.y - b.y).abs() > 0.5 * em || apart < em
            })
        };
        let inside = || ys[1..ys.len() - 1].iter().any(|y| level(*y));
        if (whole || behind_names())
            && outer > inner * sign + 6.
            && level(low)
            && held().take(2).count() == 2
            && (inside() || alone && labels())
        {
            let side = behind(texts.all(), (inner * sign, outer), sign, (low, top));
            sides.push(Edge {
                axis: side * sign,
                lo: low,
                hi: top,
            });
            *named |= !whole;
            return true;
        }
        false
    };
    let closed = close(left, -1., &mut named);
    let other = close(right, 1., &mut named);
    if named && closed != other {
        let (inner, sign) = if other { (left, -1.) } else { (right, 1.) };
        close(inner, sign, &mut named);
    }
    (sides, named)
}

/// Where the side of a column stands that the rules leave open. A line that begins in the column can run
/// over the end of the rules, and the side is behind it then: a run beyond the side would be neither in
/// the table nor in the text around it. `column` is measured outwards.
fn behind(texts: &[Text], column: (f32, f32), sign: f32, (low, top): (f32, f32)) -> f32 {
    /// The middle of a run, its two ends, its baseline and its size.
    struct Run {
        middle: f32,
        ends: (f32, f32),
        y: f32,
        em: f32,
    }
    let (inner, outer) = column;
    let near = |(p, _): &&Text| inner < p.x * sign && low < p.y && p.y < top;
    let runs = texts
        .iter()
        .filter(near)
        .filter(|(_, s)| !s.text.trim().is_empty());
    let mut runs: Vec<Run> = runs
        .map(|(p, s)| {
            let (a, b) = (s.bbox.x * sign, (s.bbox.x + s.bbox.width) * sign);
            Run {
                middle: p.x * sign,
                ends: (a.min(b), a.max(b)),
                y: s.bbox.y,
                em: s.font_size,
            }
        })
        .collect();
    runs.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut side = outer;
    // A raised or lowered run belongs to its line.
    for line in runs.chunk_by_mut(|a, b| b.y - a.y < 0.5 * a.em.max(b.em)) {
        line.sort_by(|a, b| a.ends.0.total_cmp(&b.ends.0));
        // The end of the line so far, and the size of its last run.
        let mut end: Option<(f32, f32)> = None;
        for run in line {
            let goes_on = end.is_some_and(|(end, em)| run.ends.0 - end < 0.5 * em.min(run.em));
            end = if run.middle < outer || goes_on {
                Some((
                    end.map_or(run.ends.1, |(end, _)| end.max(run.ends.1)),
                    run.em,
                ))
            } else {
                None
            };
            if goes_on && run.middle >= outer {
                side = side.max(run.ends.1);
            }
        }
    }
    side
}

/// Closes the corner above the labels and beside the names of a table that the page leaves open
/// because it has no text, and the one at the other end of the same rows.
fn open_corners(
    h: &mut Vec<Edge>,
    v: &mut Vec<Edge>,
    xs: &[f32],
    ys: &[f32],
    texts: &Texts,
) -> bool {
    let (nr, nc) = (ys.len() - 1, xs.len() - 1);
    let middle = |at: &[f32], k: usize| (at[k] + at[k + 1]) / 2.;
    let mut closed = false;
    for left in [true, false] {
        let edge = if left { xs[0] } else { xs[nc] };
        let open = |r: &usize| !drawn(v, edge, middle(ys, *r));
        let deep = (0..nr).take_while(open).count();
        // Two tables below each other that share a rule can begin at different places.
        if deep == 0 || deep * 2 >= nr {
            continue;
        }
        let column = |k: usize| if left { k } else { nc - 1 - k };
        let open = |k: &usize| !drawn(h, ys[0], middle(xs, column(*k)));
        let wide = (0..nc).take_while(open).count();
        if wide == 0 || wide == nc {
            continue;
        }
        let (side, end) = (edge, xs[if left { wide } else { nc - wide }]);
        let (lo, hi) = (side.min(end), side.max(end));
        let inside = |p: &Point| lo < p.x && p.x < hi && ys[deep] < p.y && p.y < ys[0];
        if (0..deep).all(|r| drawn(v, end, middle(ys, r)) && !drawn(v, side, middle(ys, r)))
            && (0..wide).all(|k| drawn(h, ys[deep], middle(xs, column(k))))
            && !(texts.all().iter()).any(|(p, s)| inside(p) && !s.text.trim().is_empty())
        {
            h.push(Edge {
                axis: ys[0],
                lo,
                hi,
            });
            v.push(Edge {
                axis: side,
                lo: ys[deep],
                hi: ys[0],
            });
            closed = true;
        }
    }
    closed
}

/// Draws the right side of the first rows where only these have none. A name over several columns is
/// often set without the rule behind it, which leaves the last name of its row open: the level rules
/// above and below go on to the side and end there, and a rule within the row parts the name from the
/// one before it.
fn open_names(h: &[Edge], v: &mut Vec<Edge>, xs: &[f32], ys: &[f32]) {
    let (nr, nc) = (ys.len() - 1, xs.len() - 1);
    let middle = |at: &[f32], k: usize| (at[k] + at[k + 1]) / 2.;
    let side = |v: &[Edge], c: usize, r: usize| drawn(v, xs[c], middle(ys, r));
    let open = (0..nr).take_while(|r| !side(v, nc, *r)).count();
    let ends = || h.iter().all(|e| e.hi < xs[nc] + 6.);
    if open == 0 || nr < open + 2 || !(open..nr).all(|r| side(v, nc, r)) || !ends() {
        return;
    }
    let several = |r: usize| {
        let from = (1..nc).rev().find(|c| side(v, *c, r));
        from.is_some_and(|from| {
            let level =
                |c: usize| drawn(h, ys[r], middle(xs, c)) && drawn(h, ys[r + 1], middle(xs, c));
            from + 1 < nc && (from..nc).all(level)
        })
    };
    if (0..open).all(several) {
        v.push(Edge {
            axis: xs[nc],
            lo: ys[open],
            hi: ys[0],
        });
    }
}

fn build(
    frame: &Frame,
    texts: &Texts,
    limit: usize,
    (page, sheet): (&[Edge], &Range<f32>),
    rules: &dyn Deref<Target = Rules>,
    accents: &dyn Deref<Target = Option<Loose>>,
) -> Option<Region> {
    let (mut h, mut v) = (single(&frame.level), single(&frame.upright));
    let mut assumed = axes(&v).len() == 1 || axes(&h).len() < 3;
    h.extend(open_ends(&h, &v, texts, sheet));
    let (sides, named) = open_sides(&h, &v, texts);
    v.extend(sides);
    let mut v = stacked::cut(v, &frame.titles);
    let xs = axes(&v);
    let mut ys = axes(&h);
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
    if squared_paper(&v, &xs, texts.all(), &bbox) {
        return None;
    }
    // The first view puts the accents of a page on their letters, and a page with a grid is not read by it.
    let accents = if assumed { &**accents } else { &None };
    if accents.as_ref().is_some_and(|a| !a.within(&bbox)) {
        return None;
    }
    assumed |= open_corners(&mut h, &mut v, &xs, &ys, texts);
    open_names(&h, &mut v, &xs, &ys);
    let grid = Grid::of(&h, &v, &xs, &ys);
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
    let steps = LazyCell::new(|| steps(&fields));
    let apart = |m: &Merge| {
        let at = (m.row - 1) * nc + m.column - 1;
        let width = xs[m.column - 1 + m.colspan] - xs[m.column - 1];
        let wide = m.colspan > 1;
        m.rowspan > 1 && in_turn(&fields[at], (width, wide), &order, &row, &steps)
    };
    let (apart, mut merges): (Vec<Merge>, Vec<Merge>) = merges.into_iter().partition(apart);
    for m in apart {
        for line in std::mem::take(&mut fields[(m.row - 1) * nc + m.column - 1]) {
            fields[row(line.y) * nc + m.column - 1].push(line);
        }
        let rows = (m.row..m.row + m.rowspan).filter(|_| m.colspan > 1);
        merges.extend(rows.map(|row| Merge {
            row,
            rowspan: 1,
            ..m
        }));
    }
    let beside = (texts.all().iter()).filter(|(p, _)| !bbox.contains_point(p));
    let from_right = from_right(&fields, nc, beside.map(|(_, run)| *run));
    let drawn = inner::Drawn::new(&fields, &xs, &ys, &merges);
    // A table has a label in half of its rows or a name for half of its columns, even where a row of
    // pictures stands below each row of texts. Charts and music are drawn with lines as well.
    let [(rows, columns), all] = drawn.filled();
    if rows * 2 < all.0 && columns * 2 < all.1 {
        return None;
    }
    let crowded = drawn.crowded();
    let painted = crowded.then(|| drawn.read(rules)).flatten();
    // A grid that is none without the ends, sides or corners that are not drawn is only taken where its
    // rows are known.
    if assumed && crowded && !painted.as_ref().is_some_and(|p| p.sure) {
        return None;
    }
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
    // Whether a grid whose names show its side joins columns, or rows at its end.
    let mut joined = false;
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
        let records = records.or_else(|| {
            (r > 0 && wide[r - 1] && !shared && !bar(r))
                .then(|| subrows::measurements(&lines, room))
                .flatten()
        });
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
            let joins = || {
                lines.iter().any(|cell| inner::values_beside(cell))
                    || r + 1 == nr && inner::several(&lines)
            };
            joined |= named && joins();
            let cell = |(c, lines): (usize, Vec<paint::Piece>)| {
                let mut end = c + 1;
                if lines.len() > 1 && wide[r] {
                    while end < nc && !grid.side(r, end) {
                        end += 1;
                    }
                }
                ruled_text(lines, xs[end] - xs[c])
            };
            values.push(lines.into_iter().enumerate().map(cell).collect());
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
    // How many rows have so many texts at least. A line that goes on with a field above it can stand
    // here in a row of its own.
    let filled = |least: usize| {
        let texts = |r: &&Vec<String>| r.iter().filter(|v| !v.is_empty()).count();
        values.iter().filter(|r| texts(r) >= least).count()
    };
    if let Some(found) = painted
        && let width = found.fields[0].len()
        && width >= columns
        && (found.rows > filled(1) || width > columns && found.rows >= filled(2))
        && found.rows * width <= limit.min(50_000)
    {
        (values, merges) = (found.fields, found.merges);
    } else if joined {
        return None;
    }
    if values.iter().flatten().filter(|s| !s.is_empty()).count() < 3 {
        return None;
    }
    if let Some(accents) = accents {
        (values.iter_mut().flatten()).for_each(|field| accents.attach(field));
    }
    let mut region = Region {
        column_rules: xs,
        bbox,
        fields: values,
        merges,
    };
    if from_right {
        // The rows that the paint shows can have more columns than the drawn ones.
        let columns = region.fields.first().map_or(nc, Vec::len);
        region.turn(columns);
    } else {
        adjacent::head(&mut region, texts, &v, ys[0] - ys[1], limit);
        adjacent::foot(&mut region, texts, &ys, page, limit);
    }
    Some(region)
}

/// Equal short lines of ideographs can be separate entries. The widest
/// line says nothing about a wrap when both have the same width. Use the
/// drawn cell to check whether the entire next entry would have fit.
fn ruled_text(lines: Vec<paint::Piece>, width: f32) -> String {
    let separate = |pair: &[paint::Piece]| {
        let (a, b) = (&pair[0], &pair[1]);
        let em = a.em.max(b.em);
        if !a.level() || !b.level() || a.y - b.y < 0.85 * em || (a.x0 - b.x0).abs() > 0.4 * em {
            return false;
        }
        let (one, two) = (a.text(), b.text());
        let amount = |text: &str| {
            text.ends_with(['円', '元', '圓', '圆', '원']) && Shown::of(text) == Shown::Number
        };
        if amount(&one) && amount(&two) {
            return true;
        }
        // A date written entirely in ideographs can have equally long
        // halves too. Its calendar units still belong together.
        if one.ends_with('年') && two.contains('月') || one.ends_with('月') && two.contains('日')
        {
            return false;
        }
        let count = one.chars().count();
        (3..=6).contains(&count)
            && count == two.chars().count()
            && one
                .chars()
                .chain(two.chars())
                .all(super::pdf::han_ideograph)
            && width >= a.x1 - a.x0 + b.x1 - b.x0 + em
    };
    if lines.len() >= 2
        && lines
            .iter()
            .all(|line| line.bits.iter().any(|b| !b.text.is_ascii()))
        && lines.windows(2).all(separate)
    {
        return lines
            .iter()
            .map(paint::Piece::text)
            .collect::<Vec<_>>()
            .join(" ");
    }
    paint::lines_text(lines)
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

/// Where values stand below each other in one drawn cell, from the top down: they show two rows.
fn steps(fields: &[Vec<paint::Piece>]) -> Vec<(f32, f32)> {
    let pairs = fields.iter().flat_map(|lines| lines.windows(2));
    let pairs = pairs.filter(|w| !subrows::level(&w[0], &w[1]) && w.iter().all(value));
    let mut steps: Vec<(f32, f32)> = pairs.map(|w| (w[0].y, w[1].y)).collect();
    steps.sort_by(|a, b| b.0.total_cmp(&a.0));
    steps
}

/// Whether a line is a number, a date or a dash.
fn value(line: &paint::Piece) -> bool {
    Shown::of(&line.text()) != Shown::Text
}

/// Whether the rules between the rows of a drawn cell are missing. Its lines are then painted in turn
/// with the other fields of their rows. Values are never the lines of one text, so one turn shows it.
/// Words can be, on a page that is painted line by line. They take two turns, or one where some cell
/// has a value beside each of two lines and the next word had room behind the first of them, and those
/// in a `wide` cell over several columns show nothing. `order` has the places of all lines of the grid
/// in the paint order.
fn in_turn(
    lines: &[paint::Piece],
    (width, wide): (f32, bool),
    order: &[usize],
    row: &impl Fn(f32) -> usize,
    steps: &impl Deref<Target = Vec<(f32, f32)>>,
) -> bool {
    let (mut pairs, mut turns, mut shown) = (0, 0, false);
    for w in lines.windows(2) {
        let (from, to) = (w[0].painted().1, w[1].painted().0);
        let between = order.partition_point(|s| *s <= from) < order.partition_point(|s| *s < to);
        let apart = row(w[0].y) != row(w[1].y);
        pairs += usize::from(apart);
        turns += usize::from(apart && between);
        shown = shown
            || between && !wide && {
                let near = |y: f32, line: &paint::Piece| (y - line.y).abs() < 0.4 * line.em;
                let first = steps.partition_point(|s| s.0 >= w[0].y + 0.4 * w[0].em);
                let mut below = steps[first..].iter().take_while(|s| near(s.0, &w[0]));
                subrows::room(&w[0], &w[1], width) && below.any(|s| near(s.1, &w[1]))
            };
    }
    turns > 0 && turns * 10 >= pairs * 9 && (shown || turns > 1 && !wide || lines.iter().all(value))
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
    /// Rules at some places, each from `lo` to `hi`.
    fn rules(places: &[(f32, f32, f32)]) -> Vec<Edge> {
        let rule = |&(axis, lo, hi): &(f32, f32, f32)| Edge { axis, lo, hi };
        places.iter().map(rule).collect()
    }
    #[test]
    fn the_last_name_over_several_columns_ends_at_the_side() {
        // Five columns and six rows. The rules within the first row end at 60.
        let h: Vec<_> = (0..7).map(|n| (n as f32 * 10., 0., 100.)).collect();
        let v = [
            (0., 60.),
            (20., 60.),
            (40., 50.),
            (60., 60.),
            (80., 50.),
            (100., 50.),
        ];
        let v = v.map(|(x, top)| (x, 0., top));
        let sides = |h: &[(f32, f32, f32)], v: &[(f32, f32, f32)]| {
            let (h, mut v) = (rules(h), rules(v));
            let (xs, mut ys) = (axes(&v), axes(&h));
            ys.reverse();
            open_names(&h, &mut v, &xs, &ys);
            drawn(&v, 100., 55.)
        };
        assert!(sides(&h, &v));
        // The last field of the row is no wider than the column below it.
        let mut own = v;
        own[4].2 = 60.;
        assert!(!sides(&h, &own));
        // Nothing parts the text of the first row, or the level rules go on.
        let mut title = v;
        (title[1].2, title[3].2) = (50., 50.);
        assert!(!sides(&h, &title));
        let on: Vec<_> = h.iter().map(|&(y, lo, _)| (y, lo, 130.)).collect();
        assert!(!sides(&on, &v));
        // A side that is drawn at one row only is none.
        let mut few = v;
        few[5].2 = 10.;
        assert!(!sides(&h, &few));
    }
    #[test]
    fn a_rule_between_two_others_parts_no_grid() {
        let part = |low: f32| {
            let level = [low, low + 10., low + 20.].map(|y| (y, 0., 100.));
            let upright = [0., 50., 100.].map(|x| (x, low, low + 20.));
            (rules(&level), rules(&upright))
        };
        let count = |gap: f32, between: &[(f32, f32, f32)]| {
            let lone = between.iter().map(|rule| (rules(&[*rule]), vec![]));
            let grids = [part(0.), part(20. + gap)].into_iter().chain(lone);
            stacked::frames(grids, &Texts::of(&[])).len()
        };
        assert_eq!(count(2., &[]), 1);
        assert_eq!(count(4., &[]), 2);
        assert_eq!(count(4., &[(22., 0., 100.)]), 1);
        assert_eq!(count(4., &[(22., 0., 70.)]), 2);
        assert_eq!(count(8., &[(22., 0., 100.)]), 2);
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
