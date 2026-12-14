//! Recover rectangular cell spans from the actual drawn borders of PDF tables.
//! Coordinates here are PDF points, increasing upwards.
use doctwill_core::Merge;
use pdf_oxide::{
    elements::{PathContent, PathOperation},
    geometry::Rect,
    layout::TextSpan,
};
use std::collections::BTreeMap;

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

pub struct Region {
    pub bbox: Rect,
    pub fields: Vec<Vec<String>>,
    pub merges: Vec<Merge>,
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
                    if w.abs() <= 2.0 {
                        edge(&mut v, x + w * 0.5, y, y + t);
                    } else if t.abs() <= 2.0 {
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
            && e.lo <= last.hi + 1.5
        {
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
    for (i, e) in h.into_iter().enumerate() {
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
    components
        .into_values()
        .filter_map(|(h, v)| build(&h, &v, spans, limit))
        .collect()
}

fn build(h: &[Edge], v: &[Edge], spans: &[TextSpan], limit: usize) -> Option<Region> {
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
    let mut values = vec![vec![String::new(); nc]; nr];
    let mut anchors: Vec<Option<(usize, usize)>> = vec![None; nr * nc];
    let mut merges = vec![];
    for r in 0..nr {
        let y = (ys[r] + ys[r + 1]) / 2.0;
        if !drawn(v, xs[0], y) || !drawn(v, xs[nc], y) {
            return None;
        }
        for c in 0..nc {
            if anchors[r * nc + c].is_some() {
                continue;
            }
            let x = (xs[c] + xs[c + 1]) / 2.;
            if !drawn(h, ys[0], x) || !drawn(h, ys[nr], x) {
                return None;
            }
            let mut end = c + 1;
            while end < nc && !drawn(v, xs[end], y) {
                end += 1;
            }
            let mut bottom = r + 1;
            while bottom < nr && !drawn(h, ys[bottom], x) {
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
    let mut parts: Vec<_> = spans
        .iter()
        .filter(|s| bbox.contains_point(&s.bbox.center()))
        .collect();
    parts.sort_by(|a, b| {
        b.bbox
            .y
            .total_cmp(&a.bbox.y)
            .then(a.bbox.x.total_cmp(&b.bbox.x))
    });
    let mut previous = vec![None::<Rect>; nr * nc];
    for span in parts {
        let p = span.bbox.center();
        let r = ys
            .partition_point(|y| *y > p.y)
            .saturating_sub(1)
            .min(nr - 1);
        let c = xs
            .partition_point(|x| *x <= p.x)
            .saturating_sub(1)
            .min(nc - 1);
        let (row, col) = anchors[r * nc + c]?;
        let value = &mut values[row][col];
        let word = span.text.trim();
        if word.is_empty() {
            continue;
        }
        let last = &mut previous[row * nc + col];
        let contiguous = last.is_some_and(|prior| {
            let gap = span.bbox.x - prior.x - prior.width;
            let em = prior.height.min(span.bbox.height);
            (prior.y - span.bbox.y).abs() < em * 0.18 && gap >= -em * 0.15 && gap < em * 0.15
        });
        if !value.is_empty()
            && !(contiguous
                && value.ends_with(|c: char| c.is_ascii_digit())
                && word.starts_with(|c: char| c.is_ascii_digit()))
        {
            value.push(' ');
        }
        *last = Some(span.bbox);
        value.push_str(word);
    }
    if values.iter().flatten().filter(|s| !s.is_empty()).count() < 3 {
        return None;
    }
    Some(Region {
        bbox,
        fields: values,
        merges,
    })
}
