//! Areas on a page.
use super::scan::{numbers, Scan};
use crate::content::graphics_state::Matrix;
use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

pub(super) type Point = [f32; 2];

/// Cells of the grid that finds what lies at a place, in both directions.
const CELLS: usize = 32;

pub(super) fn on(matrix: &Matrix, [x, y]: Point) -> Point {
    let point = matrix.transform_point(x, y);
    [point.x, point.y]
}

/// A rectangle with sides along the axes: its lower left and upper right.
#[derive(Clone, Copy, Debug)]
pub(super) struct Area(pub [f32; 4]);

impl Area {
    pub const NONE: Area = Area([
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ]);

    pub fn around(points: impl IntoIterator<Item = Point>) -> Self {
        points.into_iter().fold(Self::NONE, |Area(a), [x, y]| {
            Area([a[0].min(x), a[1].min(y), a[2].max(x), a[3].max(y)])
        })
    }

    /// The smallest area around both.
    pub fn join(&self, other: &Self) -> Self {
        let (Area(a), Area(b)) = (self, other);
        Area([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ])
    }

    pub fn holds(&self, [x, y]: Point) -> bool {
        let a = self.0;
        a[0] <= x && x <= a[2] && a[1] <= y && y <= a[3]
    }

    pub fn covers(&self, other: &Area) -> bool {
        let (a, b) = (self.0, other.0);
        a[0] <= b[0] && a[1] <= b[1] && b[2] <= a[2] && b[3] <= a[3]
    }

    pub fn meets(&self, other: &Area) -> bool {
        let (a, b) = (self.0, other.0);
        a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
    }

    pub fn common(&self, other: &Area) -> Area {
        let (a, b) = (self.0, other.0);
        Area([
            a[0].max(b[0]),
            a[1].max(b[1]),
            a[2].min(b[2]),
            a[3].min(b[3]),
        ])
    }

    pub fn size(&self) -> f32 {
        let [x0, y0, x1, y1] = self.0;
        (x1 - x0).max(0.0) * (y1 - y0).max(0.0)
    }

    /// The same a part of a way along.
    pub fn moved(&self, [x, y]: Point, part: f32) -> Self {
        let [x0, y0, x1, y1] = self.0;
        let (x, y) = (x * part, y * part);
        Self([x0 + x, y0 + y, x1 + x, y1 + y])
    }

    /// Whether it is at least so wide and high.
    pub fn spans(&self, size: f32) -> bool {
        let [x0, y0, x1, y1] = self.0;
        x1 - x0 >= size && y1 - y0 >= size
    }
}

pub(super) fn corners(area: Area) -> Vec<Point> {
    let [x0, y0, x1, y1] = area.0;
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

/// The columns and the rows of a grid over a page that an area touches.
fn touched(page: Area, area: Area) -> [Range<usize>; 2] {
    let area = area.common(&page).0;
    [0, 1].map(|i| {
        let step = (page.0[i + 2] - page.0[i]) / CELLS as f32;
        // A cast takes what is below the page, and what is no number, to zero.
        let cell = |v: f32| (((v - page.0[i]) / step) as usize).min(CELLS - 1);
        match area[0] <= area[2] && area[1] <= area[3] {
            true => cell(area[i])..cell(area[i + 2]) + 1,
            false => 0..0,
        }
    })
}

/// How many cells of the grid an area touches.
pub(super) fn count_cells(page: Area, area: Area) -> usize {
    let [columns, rows] = touched(page, area);
    columns.len() * rows.len()
}

/// The cells of the grid that an area touches, and their areas.
pub(super) fn cells(page: Area, area: Area) -> impl Iterator<Item = (usize, Area)> {
    let [x0, y0, x1, y1] = page.0;
    let (w, h) = ((x1 - x0) / CELLS as f32, (y1 - y0) / CELLS as f32);
    let [columns, rows] = touched(page, area);
    rows.flat_map(move |row| {
        columns.clone().map(move |column| {
            let (x, y) = (x0 + column as f32 * w, y0 + row as f32 * h);
            (row * CELLS + column, Area([x, y, x + w, y + h]))
        })
    })
}

/// What lies in each cell of the grid.
#[derive(Default)]
pub(super) struct Grid {
    /// The place in the list of the last entry of each cell, from one on.
    last: Vec<u32>,
    /// Each entry, and the place of the one before it in its cell.
    list: Vec<(u32, u32)>,
}

impl Grid {
    pub fn add(&mut self, cell: usize, item: usize) {
        self.last.resize(CELLS * CELLS, 0);
        self.list.push((item as u32, self.last[cell]));
        self.last[cell] = self.list.len() as u32;
    }

    pub fn clear(&mut self, cell: usize) {
        if let Some(last) = self.last.get_mut(cell) {
            *last = 0;
        }
    }

    /// The entries of a cell, the last one first.
    pub fn at(&self, cell: usize) -> impl Iterator<Item = usize> + '_ {
        let mut next = self.last.get(cell).copied().unwrap_or(0);
        std::iter::from_fn(move || {
            let (item, before) = *self.list.get((next as usize).checked_sub(1)?)?;
            next = before;
            Some(item as usize)
        })
    }
}

/// Letters by the place where they begin. The cells of a grid are so large on a very large page that
/// each of them holds thousands.
#[derive(Default)]
pub(super) struct Begun(HashMap<[i32; 2], Vec<(usize, Reverse<usize>)>>);

impl Begun {
    fn part(v: f32) -> i32 {
        (v / 8.0).floor() as i32
    }

    /// With the cell of the grid that it lies in.
    pub fn add(&mut self, [x, y]: Point, cell: usize, letter: usize) {
        let part = [Self::part(x), Self::part(y)];
        self.0
            .entry(part)
            .or_default()
            .push((cell, Reverse(letter)));
    }

    /// The letters that can begin within `reach` of a place, as a grid gives them: cell by cell, the
    /// last one of each first. None where that means to look at many parts of the page.
    pub fn near(&self, [x, y]: Point, reach: f32) -> Option<Vec<(usize, Reverse<usize>)>> {
        let parts = |v: f32| {
            // Rounding makes two places a little closer or farther than they are.
            let reach = reach * 1.01 + v.abs() * 1.0e-6;
            (Self::part(v - reach), Self::part(v + reach))
        };
        let ((left, right), (low, high)) = (parts(x), parts(y));
        if right.saturating_sub(left).max(high.saturating_sub(low)) > 4 {
            return None;
        }
        let mut found = Vec::new();
        for row in low..=high {
            for column in left..=right {
                found.extend(self.0.get(&[column, row]).into_iter().flatten());
            }
        }
        found.sort_unstable();
        Some(found)
    }
}

/// The inside of a path on the page.
#[derive(Debug)]
pub(super) struct Shape {
    pub area: Area,
    /// Whether it is a rectangle with sides along the axes.
    pub plain: bool,
    /// Otherwise its closed lines, the area of each, and their points.
    lines: Vec<(Area, Vec<Point>)>,
    pub points: usize,
    even_odd: bool,
}

impl Shape {
    pub fn plain(area: Area) -> Self {
        Self {
            area,
            plain: true,
            lines: Vec::new(),
            points: 0,
            even_odd: false,
        }
    }

    pub fn new(mut lines: Vec<Vec<Point>>, even_odd: bool) -> Self {
        lines.retain(|line| line.len() > 2);
        let area = Area::around(lines.iter().flatten().copied());
        let same = |a: f32, b: f32| (a - b).abs() < 0.01;
        let level = |a: Point, b: Point| same(a[0], b[0]) || same(a[1], b[1]);
        let mut plain = false;
        if let [line] = &lines[..] {
            let closed = line[0] == line[line.len() - 1];
            let corners = &line[..line.len() - usize::from(closed)];
            // Four sides along the axes, one after the other.
            if let &[a, b, c, d] = corners {
                let sides = level(a, b) && level(b, c) && level(c, d) && level(d, a);
                plain = sides && !level(a, c) && !level(b, d);
            }
        }
        if plain {
            lines.clear();
        }
        Self {
            area,
            plain,
            points: lines.iter().map(Vec::len).sum(),
            lines: lines
                .into_iter()
                .map(|line| (Area::around(line.iter().copied()), line))
                .collect(),
            even_odd,
        }
    }

    /// The same for the points of an area, with only the sides that a line to
    /// the right from there can cross.
    pub fn near(&self, area: &Area) -> Self {
        let [left, low, _, high] = area.0;
        let side = |p: &Point| i8::from(p[1] > high) - i8::from(p[1] < low);
        let crossed = self.lines.iter().filter(|(around, _)| {
            let [_, y0, x1, y1] = around.0;
            x1 >= left && y0 <= high && low <= y1
        });
        let reduced = crossed.map(|(around, line)| {
            let mut near: Vec<Point> = Vec::new();
            for point in line {
                let way = side(point);
                // What stays above or below can be left at one step.
                let stays = |last: &[Point]| last.iter().all(|p| side(p) == way);
                if way != 0 && near.len() > 1 && stays(&near[near.len() - 2..]) {
                    near.pop();
                }
                near.push(*point);
            }
            (*around, near)
        });
        let lines: Vec<_> = reduced.collect();
        Self {
            area: self.area,
            plain: self.plain,
            points: lines.iter().map(|(_, line)| line.len()).sum(),
            lines,
            even_odd: self.even_odd,
        }
    }

    /// Take out the parts that are too thin to hide a letter or to carry one.
    /// Gives the area of each to `thin`.
    pub fn thicken(&mut self, mut thin: impl FnMut(Area)) {
        if self.plain {
            if !self.area.spans(1.0) {
                thin(self.area);
                self.area = Area::NONE;
            }
        } else if self.lines.iter().any(|(area, _)| !area.spans(1.0)) {
            self.lines.retain(|(area, _)| {
                let thick = area.spans(1.0);
                if !thick {
                    thin(*area);
                }
                thick
            });
            let areas = self.lines.iter().map(|(area, _)| *area);
            self.area = areas.fold(Area::NONE, |all, area| all.join(&area));
        }
    }

    /// Whether a part of it may lie in an area.
    pub fn meets(&self, area: &Area) -> bool {
        self.area.meets(area) && (self.plain || self.lines.iter().any(|(line, _)| line.meets(area)))
    }

    /// The shape of a path that is one rectangle with sides along the axes,
    /// as most are.
    pub fn rectangle(path: &[u8], matrix: &Matrix) -> Option<Self> {
        let mut scan = Scan::new(path);
        let (op, operands) = scan.next()?;
        let straight = matrix.b == 0.0 && matrix.c == 0.0 || matrix.a == 0.0 && matrix.d == 0.0;
        if op != b"re" || !straight || scan.next().is_some() {
            return None;
        }
        let [x, y, w, h] = numbers(&path[operands])?;
        let ends = [on(matrix, [x, y]), on(matrix, [x + w, y + h])];
        Some(Self::plain(Area::around(ends)))
    }

    /// Whether an area lies inside, as far as that is easy to tell.
    pub fn covers(&self, area: &Area) -> bool {
        let [x, y, ..] = area.0;
        let passes = |(around, line): &(Area, Vec<Point>)| {
            let mut a = line[line.len() - 1];
            around.meets(area)
                && line.iter().any(|&b| {
                    let side = Area::around([a, b]);
                    a = b;
                    side.meets(area)
                })
        };
        self.area.covers(area) && !self.lines.iter().any(passes) && self.holds([x, y])
    }

    pub fn holds(&self, [x, y]: Point) -> bool {
        if !self.area.holds([x, y]) {
            return false;
        }
        if self.plain {
            return true;
        }
        let (mut turns, mut crossings) = (0i32, 0u32);
        for (area, line) in &self.lines {
            // On the way from the point to the right.
            let [_, y0, x1, y1] = area.0;
            if x > x1 || y < y0 || y > y1 {
                continue;
            }
            let mut a = line[line.len() - 1];
            for &b in line {
                if (a[1] <= y) != (b[1] <= y)
                    && a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) > x
                {
                    crossings += 1;
                    turns += if b[1] > a[1] { 1 } else { -1 };
                }
                a = b;
            }
        }
        match self.even_odd {
            true => crossings % 2 == 1,
            false => turns != 0,
        }
    }
}

/// The clipping path: a rectangle, and the shapes that cut more from it.
#[derive(Clone)]
pub(super) struct Clip {
    pub area: Area,
    pub cuts: Option<Rc<Cut>>,
    /// How many points the shapes have.
    pub points: usize,
}

pub(super) struct Cut {
    shape: Shape,
    outer: Option<Rc<Cut>>,
    /// Whether it was asked for as something that is painted.
    filled: Cell<bool>,
}

impl Clip {
    pub fn new(area: Area) -> Self {
        Self {
            area,
            cuts: None,
            points: 0,
        }
    }

    /// The same for the points of an area.
    pub fn near(&self, area: &Area) -> Self {
        let mut near = Self::new(self.area);
        let mut next = self.cuts.as_deref();
        while let Some(cut) = next {
            near.add(cut.shape.near(area));
            next = cut.outer.as_deref();
        }
        near
    }

    /// Clip with one more path. One without an inside lets nothing through.
    pub fn add(&mut self, shape: Shape) {
        self.area = self.area.common(&shape.area);
        if !shape.plain {
            self.points += shape.points;
            let outer = self.cuts.take();
            let filled = Cell::new(false);
            self.cuts = Some(Rc::new(Cut {
                shape,
                outer,
                filled,
            }));
        }
    }

    /// The lines of its last shape, and the clip around that, if a paint fills
    /// all of it. Asked once for each.
    pub fn filled(&self, paint: &Area) -> Option<(Vec<Vec<Point>>, Self)> {
        let cut = self.cuts.as_ref()?;
        if !paint.covers(&cut.shape.area.common(&self.area)) || cut.filled.replace(true) {
            return None;
        }
        let lines = cut.shape.lines.iter().map(|(_, line)| line.clone());
        let around = Self {
            area: self.area,
            cuts: cut.outer.clone(),
            points: self.points - cut.shape.points,
        };
        Some((lines.collect(), around))
    }

    fn all(&self, holds: impl Fn(&Shape) -> bool) -> bool {
        let mut next = self.cuts.as_deref();
        while let Some(cut) = next {
            if !holds(&cut.shape) {
                return false;
            }
            next = cut.outer.as_deref();
        }
        true
    }

    pub fn holds(&self, point: Point) -> bool {
        self.area.holds(point) && self.all(|shape| shape.holds(point))
    }

    /// Whether an area lies inside, as far as that is easy to tell.
    pub fn covers(&self, area: &Area) -> bool {
        self.area.covers(area) && self.all(|shape| shape.covers(area))
    }
}

/// The lines of a path on the page, with its curves as short straight ones.
/// A closed line ends where it starts.
pub(super) fn outline(path: &[u8], matrix: &Matrix) -> Vec<Vec<Point>> {
    let mut lines: Vec<Vec<Point>> = Vec::new();
    let mut scan = Scan::new(path);
    // The current point, and the start of the line, before the matrix.
    let (mut last, mut start) = ([0.0; 2], [0.0; 2]);
    // Whether the next segment starts a new line.
    let mut done = true;
    // Without a point to start from, viewers skip what a path has.
    let mut begun = false;
    while let Some((op, operands)) = scan.next() {
        begun |= matches!(op, b"m" | b"re");
        if !begun {
            continue;
        }
        let operands = &path[operands];
        let curve = match op {
            b"m" => {
                if let Some(point) = numbers(operands) {
                    (last, start, done) = (point, point, true);
                }
                continue;
            }
            b"re" => {
                if let Some([x, y, w, h]) = numbers(operands) {
                    let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]];
                    lines.push(corners.map(|p| on(matrix, p)).to_vec());
                    (last, start, done) = ([x, y], [x, y], true);
                }
                continue;
            }
            b"h" => {
                if let Some(line) = lines.last_mut().filter(|_| !done) {
                    line.push(line[0]);
                }
                (last, done) = (start, true);
                continue;
            }
            b"l" => numbers(operands).map(|p| [last, p, p]),
            b"c" => numbers(operands).map(|[a, b, c, d, e, f]| [[a, b], [c, d], [e, f]]),
            b"v" => numbers(operands).map(|[c, d, e, f]| [last, [c, d], [e, f]]),
            b"y" => numbers(operands).map(|[a, b, e, f]| [[a, b], [e, f], [e, f]]),
            _ => continue,
        };
        let Some([b, c, d]) = curve else {
            continue;
        };
        if done {
            lines.push(vec![on(matrix, last)]);
            done = false;
        }
        let line = lines.last_mut().expect("a line was started");
        let steps = if op == b"l" { 1 } else { 8 };
        if steps == 1 && last.iter().chain(&d).all(|v| v.is_finite()) {
            line.push(on(matrix, d));
            last = d;
            continue;
        }
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let u = 1.0 - t;
            let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let point = [0, 1].map(|i| {
                weights[0] * last[i] + weights[1] * b[i] + weights[2] * c[i] + weights[3] * d[i]
            });
            line.push(on(matrix, point));
        }
        last = d;
    }
    lines
}

/// Whether a path has a point to start from. Without one, viewers have no path.
pub(super) fn is_begun(path: &[u8]) -> bool {
    let mut scan = Scan::new(path);
    std::iter::from_fn(|| scan.next()).any(|(op, _)| matches!(op, b"m" | b"re"))
}

/// The ends of a path that is one straight line, which most thin lines are.
pub(super) fn straight(path: &[u8], matrix: &Matrix) -> Option<[Point; 2]> {
    let mut scan = Scan::new(path);
    let (mut last, mut start) = ([0.0; 2], [0.0; 2]);
    let (mut open, mut found) = (false, None);
    let mut begun = false;
    while let Some((op, operands)) = scan.next() {
        begun |= matches!(op, b"m" | b"re");
        if !begun {
            continue;
        }
        let operands = &path[operands];
        let more = match op {
            b"m" => {
                if let Some(point) = numbers(operands) {
                    (last, start, open) = (point, point, false);
                }
                false
            }
            b"l" => match numbers(operands) {
                Some(point) => {
                    let more = found.is_some();
                    found = Some([last, point]);
                    (last, open) = (point, true);
                    more
                }
                None => false,
            },
            b"h" => {
                last = start;
                open
            }
            b"c" => numbers::<6>(operands).is_some(),
            b"re" | b"v" | b"y" => numbers::<4>(operands).is_some(),
            _ => false,
        };
        if more {
            return None;
        }
    }
    let sound = |ends: &[Point; 2]| ends.iter().flatten().all(|v| v.is_finite());
    let ends = found.filter(sound)?;
    Some(ends.map(|point| on(matrix, point)))
}

/// Whether a path begins with some lines that do not touch each other, as a hatch
/// in one piece does.
pub(super) fn has_lines(path: &[u8]) -> bool {
    let mut scan = Scan::new(path);
    let wanted = [&b"m"[..], b"l"].into_iter().cycle().take(6);
    wanted.eq(std::iter::from_fn(|| scan.next()).map(|(op, _)| op).take(6))
}

/// The areas that lines of a width cover.
pub(super) fn bands(lines: &[Vec<Point>], width: f32) -> Vec<Vec<Point>> {
    let sides = lines.iter().flat_map(|line| line.windows(2));
    sides
        .filter_map(|side| {
            let ([ax, ay], [bx, by]) = (side[0], side[1]);
            let length = (bx - ax).hypot(by - ay);
            let (x, y) = (
                (ay - by) / length * width / 2.0,
                (bx - ax) / length * width / 2.0,
            );
            (length > 0.0).then(|| {
                vec![
                    [ax + x, ay + y],
                    [bx + x, by + y],
                    [bx - x, by - y],
                    [ax - x, ay - y],
                ]
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever is within reach comes in the order in which a grid gives it.
    #[test]
    fn letters_are_found_by_their_beginning_as_in_a_grid() {
        let mut state = 5u32;
        let mut next = |n: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 8) % n) as f32
        };
        let (mut asked, mut met) = (0, 0);
        for round in 0..300 {
            let side = [90.0, 700.0, 40_000.0][round % 3];
            let page = Area([0.0, 0.0, side, side / 2.0]);
            let (mut begun, mut grid, mut places) = (Begun::default(), Grid::default(), Vec::new());
            for letter in 0..120 {
                let new = [
                    next(400) * side / 380.0 - 2.0,
                    next(60) * side / 118.0 - 1.0,
                ];
                let reach = [0.5, 3.0, 11.0, 90.0][next(4) as usize];
                let within = |old: &Point| (0..2).all(|i| (old[i] - new[i]).abs() <= reach);
                let around = [
                    [new[0] - reach, new[1] - reach],
                    [new[0] + reach, new[1] + reach],
                ];
                let cells_around: Vec<_> = cells(page, Area::around(around)).map(|c| c.0).collect();
                let old = cells_around.iter().flat_map(|cell| grid.at(*cell));
                let old: Vec<usize> = old.filter(|letter| within(&places[*letter])).collect();
                if let Some(found) = begun.near(new, reach) {
                    let found = found.iter().filter(|(cell, _)| cells_around.contains(cell));
                    let found = found.map(|(_, letter)| letter.0);
                    let found: Vec<usize> = found.filter(|i| within(&places[*i])).collect();
                    assert_eq!(found, old);
                    (asked, met) = (asked + 1, met + usize::from(old.len() > 1));
                }
                for (cell, _) in cells(page, Area::around([new])) {
                    begun.add(new, cell, letter);
                    grid.add(cell, letter);
                }
                places.push(new);
            }
        }
        assert!(asked > 10_000 && met > 1_000, "{asked} {met}");
    }

    #[test]
    fn a_straight_path_has_the_ends_of_its_outline() {
        let parts = [
            "1 2 m",
            "3 2 l",
            "3 4.5 l",
            "0 0 m",
            "h",
            "7 m",
            "l",
            "1 1 2 2 3 3 c",
            "4 c",
            "1 1 2 2 v",
            "1 1 2 2 y",
            "0 0 5 5 re",
            "re",
            "-1 -2 l",
            "9 9 l h",
        ];
        let huge = format!("{} 0 l", "9".repeat(60));
        let matrix = Matrix {
            a: 1.5,
            b: 0.25,
            c: -0.5,
            d: 2.0,
            e: 10.0,
            f: 20.0,
        };
        let (mut state, mut straight_ones) = (7u32, 0);
        for _ in 0..20_000 {
            let mut path = String::new();
            let mut next = || {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 16) as usize
            };
            // Without a point to start from there is no path.
            if next() % 4 > 0 {
                path.push_str("1 2 m ");
            }
            for _ in 0..next() % 5 {
                let part = next() % (parts.len() + 1);
                path.push_str(parts.get(part).copied().unwrap_or(&huge));
                path.push(' ');
            }
            let lines = outline(path.as_bytes(), &matrix);
            let sound = lines.iter().flatten().flatten().all(|v| v.is_finite());
            let expected = match &lines[..] {
                [line] if line.len() == 2 && sound => Some([line[0], line[1]]),
                _ => None,
            };
            assert_eq!(straight(path.as_bytes(), &matrix), expected, "{path}");
            straight_ones += usize::from(expected.is_some());
        }
        assert!(straight_ones > 1_000);
    }
}
