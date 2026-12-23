//! Tables whose parts stand below each other.
//!
//! A title over all columns interrupts the upright rules of a table, and so does a double rule.
//! The rules above and below it then look like two grids.
use super::{Edge, Texts, axes, join, paint};

/// How many pairs of grids of a page are compared with its texts, so that work stays linear.
const MAX_CHECKS: usize = 64;
/// How many runs of text can stand at the height of a title.
const MAX_RUNS: usize = 200;
/// The rows without upright rules above a grid, or below it, that have an outer rule.
const MAX_ROWS: usize = 4;

/// What stands between a grid and the next one below it.
#[derive(Clone, Copy, PartialEq)]
enum Gap {
    /// Nothing, and there is no room for a text.
    Narrow,
    /// A title over all columns.
    Title,
    /// A row of several texts, as between the shaded rows of a table.
    Row,
    /// More than that.
    Wide,
}

/// The rules of a grid.
#[derive(Default)]
pub(super) struct Frame {
    pub level: Vec<Edge>,
    pub upright: Vec<Edge>,
    /// The lower and the upper end of each row with one title over all columns.
    pub titles: Vec<(f32, f32)>,
    left: f32,
    right: f32,
    low: f32,
    top: f32,
    xs: Vec<f32>,
    order: usize,
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.5
}

/// Whether one of these places is there. They are sorted.
fn holds(places: &[f32], x: f32) -> bool {
    let at = places.partition_point(|p| *p <= x - 1.5);
    places.get(at).is_some_and(|p| near(*p, x))
}

impl Frame {
    pub fn of(order: usize, (level, upright): (Vec<Edge>, Vec<Edge>)) -> Self {
        let min = |values: &mut dyn Iterator<Item = f32>| values.fold(f32::MAX, f32::min);
        let max = |values: &mut dyn Iterator<Item = f32>| values.fold(f32::MIN, f32::max);
        let heights = || level.iter().map(|e| e.axis);
        Self {
            left: min(&mut level.iter().map(|e| e.lo)),
            right: max(&mut level.iter().map(|e| e.hi)),
            low: min(&mut heights().chain(upright.iter().map(|e| e.lo))),
            top: max(&mut heights().chain(upright.iter().map(|e| e.hi))),
            xs: axes(&upright),
            titles: vec![],
            level,
            upright,
            order,
        }
    }

    /// Whether its outer sides are drawn.
    fn sided(&self) -> bool {
        holds(&self.xs, self.left) && holds(&self.xs, self.right)
    }

    /// Whether the next grid below has level rules of the same width, and one of the two has all
    /// the upright rules of the other.
    fn fits(&self, below: &Self) -> bool {
        let all = |a: &[f32], b: &[f32]| !a.is_empty() && a.iter().all(|x| holds(b, *x));
        self.left < self.right
            && near(self.left, below.left)
            && near(self.right, below.right)
            && below.top < self.low + 1.5
            && (all(&self.xs, &below.xs) || all(&below.xs, &self.xs))
    }

    /// `lone` are the level rules that touch no upright one, from the lowest one up.
    fn gap(&self, below: &Self, lone: &[Edge], texts: &Texts) -> Gap {
        let (low, top) = (below.top, self.low);
        let runs = texts.all().iter().filter(|(p, _)| low < p.y && p.y < top);
        let runs = runs.map(|(_, s)| *s).take(MAX_RUNS);
        let mut lines = paint::fields(runs, &[], 1, |_| 0).swap_remove(0);
        lines.retain(|l| l.x1 > self.left && l.x0 < self.right);
        let Some(em) = lines.first().map(|l| l.em) else {
            // A triple rule has another one between the two.
            let between = lone.partition_point(|e| e.axis < low)..;
            let between = lone[between].iter().take_while(|e| e.axis < top);
            let same = |e: &&Edge| near(e.lo, self.left) && near(e.hi, self.right);
            let mut at = low;
            let rules = between.filter(same).map(|e| e.axis).chain([top]);
            let narrow = |y: f32| y - std::mem::replace(&mut at, y) < 3.;
            return if rules.take(MAX_ROWS).all(narrow) && at == top {
                Gap::Narrow
            } else {
                Gap::Wide
            };
        };
        let y = lines[0].y;
        if top - low > 2.5 * em || lines.iter().any(|l| (l.y - y).abs() > 0.6 * em) {
            return Gap::Wide;
        }
        match &lines[..] {
            [title] if title.x0 < self.left - 1.5 || title.x1 > self.right + 1.5 => Gap::Wide,
            // The sides of one table would go on beside its title.
            [_] if self.sided() && below.sided() => Gap::Wide,
            [_] => Gap::Title,
            _ => Gap::Row,
        }
    }

    fn add(&mut self, below: Self, title: bool) {
        let (lo, hi) = (below.top.min(self.low), self.low);
        // The rules go through, until the grid has its outer sides.
        let common = self.xs.iter().filter(|x| holds(&below.xs, **x));
        let through = common.map(|&axis| Edge { axis, lo, hi });
        self.upright.extend(through.chain(below.upright));
        self.upright = join(std::mem::take(&mut self.upright));
        self.level.extend(below.level);
        if title {
            let (left, right) = (self.left, self.right);
            let end = |axis| Edge {
                axis,
                lo: left,
                hi: right,
            };
            self.level.extend([lo, hi].map(end));
            self.titles.push((lo, hi));
        }
        self.low = below.low;
        self.xs = axes(&self.upright);
    }
}

impl Frame {
    /// The level rules above and below that touch no upright one. Just beyond two upright rules, such
    /// a rule is the end of the grid. With the ends of its level rules it is the outer rule of a row
    /// without upright rules, as the head of a table can be. `lone` goes from the lowest one up.
    fn close(&mut self, lone: &[Edge], texts: &Texts, checks: &mut usize) {
        // The rules around a single row, or around its shades, are no table yet.
        if axes(&self.level).len() < 3 {
            return;
        }
        for sign in [1., -1.] {
            for _ in 0..MAX_ROWS {
                let end = if sign > 0. { self.top } else { self.low };
                let (from, to) = if sign > 0. {
                    (end - 1.5, end + 40.)
                } else {
                    (end - 40., end + 1.5)
                };
                let near_by =
                    lone.partition_point(|e| e.axis < from)..lone.partition_point(|e| e.axis <= to);
                let far = |e: &Edge| (e.axis - end) * sign;
                let rules = lone[near_by].iter().filter(|e| e.hi - e.lo > 3.);
                let ends =
                    |e: &&Edge| near(far(e), 2.) && holds(&self.xs, e.lo) && holds(&self.xs, e.hi);
                let same =
                    |e: &&Edge| far(e) > 6. && near(e.lo, self.left) && near(e.hi, self.right);
                let nearest = |a: &&Edge, b: &&Edge| far(a).total_cmp(&far(b));
                let rule = if let Some(rule) = rules.clone().find(ends) {
                    *rule
                } else if *checks > 0
                    && let Some(rule) = rules.filter(same).min_by(nearest)
                {
                    *checks -= 1;
                    let (lo, hi) = (rule.axis.min(end), rule.axis.max(end));
                    if !self.row(lo, hi, texts) {
                        break;
                    }
                    let through = self.xs.iter().map(|&axis| Edge { axis, lo, hi });
                    self.upright.extend(through);
                    self.upright = join(std::mem::take(&mut self.upright));
                    *rule
                } else {
                    break;
                };
                self.level.push(rule);
                if sign > 0. {
                    self.top = rule.axis.max(self.top + 0.1);
                } else {
                    self.low = rule.axis.min(self.low - 0.1);
                }
            }
        }
    }

    /// Whether one line of texts stands between two heights, in several columns and none of them
    /// across an upright rule.
    fn row(&self, low: f32, top: f32, texts: &Texts) -> bool {
        let runs = texts.all().iter().filter(|(p, _)| low < p.y && p.y < top);
        let runs = runs.map(|(_, s)| *s).take(MAX_RUNS);
        let lines = paint::fields(runs, &[], 1, |_| 0).swap_remove(0);
        let Some((first, em)) = lines.first().map(|l| (l.y, l.em)) else {
            return false;
        };
        let column = |x: f32| self.xs.partition_point(|rule| *rule <= x);
        let own = |l: &paint::Piece| {
            let inside = l.x0 > self.left - 1.5 && l.x1 < self.right + 1.5;
            (l.y - first).abs() < 0.6 * em && inside && column(l.x0) == column(l.x1)
        };
        let several = lines.iter().any(|l| column(l.x0) != column(lines[0].x0));
        top - low < 2.5 * em && several && lines.iter().all(own)
    }
}

/// The grids of a page, the parts of one table as one grid.
pub(super) fn frames(
    grids: impl Iterator<Item = (Vec<Edge>, Vec<Edge>)>,
    texts: &Texts,
) -> Vec<Frame> {
    // A rule that touches no upright one is no part, as the second line of a double rule.
    let (lone, grids): (Vec<_>, Vec<_>) = grids
        .enumerate()
        .partition(|(_, (_, upright))| upright.is_empty());
    let mut lone: Vec<Edge> = lone.into_iter().flat_map(|(_, (level, _))| level).collect();
    lone.sort_by(|a, b| a.axis.total_cmp(&b.axis));
    let mut parts: Vec<Frame> = grids.into_iter().map(|(n, g)| Frame::of(n, g)).collect();
    // Those of the same width from the top down.
    let width = |f: &Frame| ((f.left / 3.).round(), (f.right / 3.).round());
    parts.sort_by(|a, b| {
        let (a0, a1) = width(a);
        let (b0, b1) = width(b);
        let order = a0.total_cmp(&b0).then(a1.total_cmp(&b1));
        order.then(b.top.total_cmp(&a.top))
    });
    let mut checks = MAX_CHECKS;
    let gap = |pair: &[Frame]| {
        if checks == 0 || !pair[0].fits(&pair[1]) {
            return Gap::Wide;
        }
        checks -= 1;
        pair[0].gap(&pair[1], &lone, texts)
    };
    let mut gaps: Vec<Gap> = parts.windows(2).map(gap).collect();
    gaps.push(Gap::Wide);
    let mut out = Vec::with_capacity(parts.len());
    let mut parts = parts.into_iter();
    for chain in gaps.split_inclusive(|g| *g == Gap::Wide) {
        let mut own = parts.by_ref().take(chain.len());
        if chain.contains(&Gap::Row) {
            out.extend(own);
        } else if let Some(mut whole) = own.next() {
            for (part, gap) in own.zip(chain) {
                whole.add(part, *gap == Gap::Title);
            }
            out.push(whole);
        }
    }
    out.sort_by_key(|f: &Frame| f.order);
    let mut checks = MAX_CHECKS;
    for frame in &mut out {
        frame.close(&lone, texts, &mut checks);
    }
    out
}

/// The upright rules without the pieces that would cross a title. The outer sides go through.
pub(super) fn cut(upright: Vec<Edge>, titles: &[(f32, f32)]) -> Vec<Edge> {
    let xs = axes(&upright);
    let (Some(&left), Some(&right)) = (xs.first(), xs.last()) else {
        return upright;
    };
    let mut out = upright;
    for &(low, top) in titles {
        let outer = |e: &Edge| near(e.axis, left) || near(e.axis, right);
        let pieces = |e: Edge| {
            let parts = if outer(&e) || e.hi <= low || e.lo >= top {
                [Some(e), None]
            } else {
                [Some(Edge { hi: low, ..e }), Some(Edge { lo: top, ..e })]
            };
            parts.into_iter().flatten().filter(|e| e.lo < e.hi)
        };
        out = out.into_iter().flat_map(pieces).collect();
    }
    out
}
