//! The boxes to tick that a page draws itself.
//!
//! A form without fields has squares of lines, and somebody or some program drew a cross, a tick or
//! a letter into some of them. Such a square beside a word, or in a table of equal ones, is a box to
//! tick. Squares are drawn for many other reasons: the cells for the letters of a name stand side by
//! side, the points of a diagram stand beside no word, and the keys of a legend are filled.
use super::beside::{is_leader, is_tick, letters, reach, LABEL};
use super::is_box;
use crate::elements::{PathContent, PathOperation};
use crate::geometry::{Point, Rect};
use crate::layout::{Color, TextSpan};
use crate::utils::safe_float_cmp;
use std::collections::HashMap;

/// The bits of `Square::sides`.
const ALL_SIDES: u8 = 0b1111;
/// The sides of a box to tick, in points.
const LEAST: f32 = 5.5;
const MOST: f32 = 20.0;
/// What is this near to a side lies on it, and what is this near can be its edge of light or shadow;
/// in sides of the square.
const ON_SIDE: f32 = 0.13;
const EDGE: f32 = 0.23;
/// Two squares closer than this are one, or the cells of one frame.
const NEAR: f32 = 1.5;
/// A box wider than this many times its height is one only where the page has several of them.
const WIDE: f32 = 1.25;
/// How far above a box the name of its column can stand, in heights of the box.
const HEAD: f32 = 3.0;
/// Squares that are looked at on a page, at most. A drawing can have any number.
const MAX_SQUARES: usize = 1_000;
/// The sides of a picture that can lie in a box or fill it, at most. A larger one lies under the page.
pub(super) const PICTURE: f32 = 2.0 * MOST;
/// Runs that are compared with one square, at most.
const MAX_NEAR: usize = 500;
/// Paths that are compared with the squares that have a word above or below, at most. A comparison with the
/// faint ones costs an eighth.
const MAX_LINES: usize = 1 << 21;

/// A square that a page draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Square {
    pub place: Rect,
    /// Whether something is drawn into it.
    pub marked: bool,
    /// Whether a colour fills it as far as its lines.
    full: bool,
    /// Whether it is a part of a drawing: a line ends at it or crosses it, or its ground has a
    /// colour.
    drawing: bool,
    /// The sides that have a line, as bits: left, right, below, above.
    sides: u8,
    /// Whether it is no drawing but the sign of a box in the text of the page.
    printed: bool,
    /// Whether it has no line and is only seen on the colour around it.
    bare: bool,
    /// Whether each of its sides is a line of its own, as in every drawing.
    apart: bool,
    /// Whether it is a circle. Of such buttons one is chosen, so a form has two or more.
    pub round: bool,
    /// How much is drawn into it, and how much of that is a colour without a line around it.
    things: u8,
    shapes: u8,
    /// Whether its word stands right above or below it, in a row of such boxes.
    pub named: bool,
    /// How much higher its line stands, if that is the only one beside it and not level with it.
    pub lift: f32,
}

impl Square {
    fn is_wide(&self) -> bool {
        self.place.width > WIDE * self.place.height
    }
}

/// How light a colour is, from 0 for black to 1 for white.
fn light(color: &Color) -> f32 {
    0.3 * color.r + 0.6 * color.g + 0.1 * color.b
}

fn dark(color: &Option<Color>, most: f32) -> bool {
    color.as_ref().is_some_and(|color| light(color) < most)
}

/// The colour that fills a path. The first one of a page is black.
fn fill(path: &PathContent) -> Option<Color> {
    let unnamed = path.stroke_color.is_none().then(Color::black);
    path.fill_color.or(unnamed)
}

/// Some steps of a path as a path of their own. What is larger than a box is none, and nothing in one.
fn part(path: &PathContent, own: &[PathOperation]) -> Option<PathContent> {
    let mut size = None::<(f32, f32, f32, f32)>;
    let mut see = |x: f32, y: f32| {
        let (a, b, c, d) = size.unwrap_or((x, y, x, y));
        size = Some((a.min(x), b.min(y), c.max(x), d.max(y)));
    };
    for step in own {
        match *step {
            PathOperation::MoveTo(x, y) | PathOperation::LineTo(x, y) => see(x, y),
            PathOperation::CurveTo(a, b, c, d, x, y) => {
                see(a, b);
                see(c, d);
                see(x, y);
            }
            PathOperation::Rectangle(x, y, w, h) => {
                see(x, y);
                see(x + w, y + h);
            }
            PathOperation::ClosePath => {}
        }
    }
    let (a, b, c, d) = size?;
    ((c - a).max(d - b) <= 2.0 * MOST).then(|| PathContent {
        bbox: Rect::new(a, b, c - a, d - b),
        operations: own.to_vec(),
        ..path.clone()
    })
}

fn begins(step: &PathOperation) -> bool {
    matches!(
        step,
        PathOperation::MoveTo(..) | PathOperation::Rectangle(..)
    )
}

/// Paths of which one draws several things: the boxes of a page can all be drawn at once. Such a
/// path is parted if one of its parts is a box and there is more beside it. Gives back nothing where
/// no path has to be parted.
fn in_parts(paths: &[PathContent]) -> Option<Vec<PathContent>> {
    let starts = |path: &PathContent| -> Vec<usize> {
        let steps = path.operations.iter().enumerate();
        let found = steps.filter(|(_, step)| begins(step)).map(|(i, _)| i);
        found.take(MAX_SQUARES + 1).collect()
    };
    let mut found: Vec<(usize, Vec<PathContent>)> = Vec::new();
    let mut left = MAX_SQUARES * 4;
    for (i, path) in paths.iter().enumerate() {
        // A path with one part begins once.
        if path.operations.len() < 2 || path.bbox.width.max(path.bbox.height) < LEAST {
            continue;
        }
        let from = starts(path);
        if from.len() < 2 || from.len() > MAX_SQUARES || from.len() > left || is_ring(path) {
            continue;
        }
        left -= from.len();
        let ends = from[1..].iter().copied().chain([path.operations.len()]);
        let steps = from.iter().zip(ends).map(|(&a, b)| &path.operations[a..b]);
        let small = steps.filter(|own| own.len() <= 200);
        let parts: Vec<PathContent> = small.filter_map(|own| part(path, own)).collect();
        let more = |part: &PathContent| {
            let (a, b) = (&part.bbox, &path.bbox);
            (b.width - a.width).max(b.height - a.height) > NEAR
        };
        if parts.iter().any(|part| outline(part) && more(part)) {
            found.push((i, parts));
        }
    }
    if found.is_empty() {
        return None;
    }
    let mut all = Vec::with_capacity(paths.len());
    let mut found = found.into_iter().peekable();
    for (i, path) in paths.iter().enumerate() {
        match found.next_if(|(own, _)| *own == i) {
            Some((_, parts)) => all.extend(parts),
            None => all.push(path.clone()),
        }
    }
    Some(all)
}

/// Whether a path is the four sides of a square with the size of a box to tick. Its corners can be
/// round or cut. Some forms have boxes twice as wide as they are high.
fn outline(path: &PathContent) -> bool {
    (LEAST..=MOST).contains(&path.bbox.width.max(path.bbox.height)) && goes_around(path)
}

/// Whether a path is the four sides of a square of any size, or of a box that is wide.
fn goes_around(path: &PathContent) -> bool {
    let b = &path.bbox;
    let (least, most) = (b.width.min(b.height), b.width.max(b.height));
    let square = least >= 0.8 * most;
    let wide = b.width == most && least >= LEAST.max(0.45 * most);
    if !square && !wide {
        return false;
    }
    use PathOperation::{ClosePath, Rectangle};
    if let [Rectangle(..)] | [Rectangle(..), ClosePath] = path.operations[..] {
        return true;
    }
    if path.operations.len() > 16 {
        return false;
    }
    let near = |a: f32, b: f32| (a - b).abs() < 0.05 * most;
    let at_side = |(x, y): (f32, f32)| {
        near(x, b.x) || near(x, b.right()) || near(y, b.y) || near(y, b.y + b.height)
    };
    // The body of a small figure is round at its shoulders only, a wide box at no corner or at all.
    let round = |step: &&PathOperation| matches!(step, PathOperation::CurveTo(..));
    if !square && (1..4).contains(&path.operations.iter().filter(round).count()) {
        return false;
    }
    let mut last: Option<(f32, f32)> = None;
    let mut sides = 0;
    for step in &path.operations {
        let next = match *step {
            PathOperation::MoveTo(x, y) if last.is_none() => (x, y),
            PathOperation::LineTo(x, y) | PathOperation::CurveTo(.., x, y) => (x, y),
            PathOperation::ClosePath => continue,
            _ => return false,
        };
        if !at_side(next) {
            return false;
        }
        if let Some(last) = last {
            let (across, up) = ((next.0 - last.0).abs(), (next.1 - last.1).abs());
            let (long, high) = (across >= 0.5 * b.width, up >= 0.5 * b.height);
            // A line from corner to corner is a part of a cross, and a long curve one of a circle.
            let straight = matches!(step, PathOperation::LineTo(..));
            let level = long && near(last.1, next.1) || high && near(last.0, next.0);
            if long || high {
                if !level || !straight {
                    return false;
                }
                sides += 1;
            }
        }
        last = Some(next);
    }
    (3..=5).contains(&sides)
}

/// Whether a path is a circle with the size of a button to choose.
fn is_circle(path: &PathContent) -> bool {
    (LEAST..=MOST).contains(&path.bbox.width.max(path.bbox.height)) && circular(path)
}

fn circular(path: &PathContent) -> bool {
    use PathOperation::{ClosePath, CurveTo, LineTo, MoveTo};
    let size = path.bbox.width.max(path.bbox.height);
    let is_even = path.bbox.width.min(path.bbox.height) >= 0.95 * size;
    if !is_even || path.operations.len() > 18 {
        return false;
    }
    let middle = path.bbox.center();
    let on = |(x, y): (f32, f32)| {
        let far = (x - middle.x).hypot(y - middle.y) / (0.5 * size);
        (far - 1.0).abs() < 0.06
    };
    let (mut last, mut bows) = (None::<(f32, f32)>, 0);
    for step in &path.operations {
        let next = match (*step, last) {
            (MoveTo(x, y), None) => (x, y),
            (LineTo(x, y), Some(last)) if (x - last.0).hypot(y - last.1) < 0.05 * size => (x, y),
            (CurveTo(a, b, c, d, x, y), Some(last)) => {
                // A curve goes through this point half way.
                let half = |from: f32, a: f32, b: f32, to: f32| (from + 3.0 * (a + b) + to) / 8.0;
                if !on((half(last.0, a, c, x), half(last.1, b, d, y))) {
                    return false;
                }
                bows += 1;
                (x, y)
            }
            (ClosePath, _) => continue,
            _ => return false,
        };
        if !on(next) {
            return false;
        }
        last = Some(next);
    }
    bows >= 4
}

/// A vertical series of equal filled points, each beside the beginning
/// of a line of words. Reject keys of colour legends and chart markers.
pub(super) fn list_points(paths: &[PathContent], spans: &[TextSpan]) -> Vec<super::Placed> {
    let mut points = Vec::new();
    let mut budget = MAX_LINES;
    for path in paths {
        let b = path.bbox;
        let side = b.width.max(b.height);
        if path.unseen
            || !(1.5..LEAST).contains(&side)
            || b.width.min(b.height) < 0.94 * side
            || !dark(&fill(path), 0.35)
        {
            continue;
        }
        let round = circular(path);
        if !round && !matches!(path.operations.as_slice(), [PathOperation::Rectangle(..)]) {
            continue;
        }
        let Some(rest) = budget.checked_sub(spans.len()) else {
            return Vec::new();
        };
        budget = rest;
        let y = b.center().y;
        let mut runs = spans.iter().enumerate().filter(|(_, s)| {
            !s.is_invisible
                && s.rotation_degrees == 0.
                && !s.text.trim().is_empty()
                && (s.bbox.y + 0.32 * s.font_size - y).abs() < 0.24 * s.font_size
        });
        let Some((i, run)) = runs.next() else {
            continue;
        };
        let size = run.font_size;
        if runs.next().is_some()
            || !(0.15..0.5).contains(&(side / size))
            || !(0.25..1.8).contains(&((run.bbox.x - b.right()) / size))
            || !run.text.trim_start().starts_with(char::is_alphabetic)
            || run.text.split_whitespace().nth(1).is_none()
        {
            continue;
        }
        points.push((b, i, round));
    }
    points.sort_by(|a, b| safe_float_cmp(b.0.y, a.0.y));
    let mut result = Vec::new();
    for group in points
        .chunk_by(|(a, i, round), (b, j, other)| {
            let (s, t) = (&spans[*i], &spans[*j]);
            round == other
                && (a.x - b.x).abs() < 1.
                && (a.width - b.width).abs() < 0.4
                && (s.bbox.x - t.bbox.x).abs() < 1.
                && (s.font_size - t.font_size).abs() < 0.5
                && (0.9..3.).contains(&((a.y - b.y) / s.font_size))
        })
        .filter(|g| g.len() >= 3)
    {
        for &(b, i, _) in group {
            let run = &spans[i];
            let mark = TextSpan {
                text: "•".into(),
                bbox: Rect::new(b.x, run.bbox.y, b.width, run.bbox.height),
                char_widths: vec![b.width],
                font_size: run.font_size,
                mcid: run.mcid,
                mcid_scope: run.mcid_scope.clone(),
                ..TextSpan::default()
            };
            result.push((mark, Some((i, true))));
        }
    }
    result
}

/// Whether a path is a frame that a colour fills: a square with a square hole, as far from it as a line is broad.
fn is_ring(path: &PathContent) -> bool {
    let steps = &path.operations;
    if path.stroke_color.is_some() || !(2..=14).contains(&steps.len()) || !dark(&fill(path), 0.8) {
        return false;
    }
    let Some(second) = steps.iter().skip(1).position(begins) else {
        return false;
    };
    let (outer, hole) = steps.split_at(second + 1);
    let (Some(outer), Some(hole)) = (part(path, outer), part(path, hole)) else {
        return false;
    };
    let (a, b) = (&outer.bbox, &hole.bbox);
    let line = 0.25 * a.width.min(a.height);
    let gaps = [
        b.x - a.x,
        a.right() - b.right(),
        b.y - a.y,
        a.y + a.height - b.y - b.height,
    ];
    // A hole goes round the other way.
    gaps.iter().all(|gap| *gap > 0.0 && *gap <= line)
        && outline(&outer)
        && outline(&hole)
        && turn(&outer) * turn(&hole) < 0.0
}

/// Twice the area that the lines of a path go around, below zero if they go round to the right.
fn turn(path: &PathContent) -> f32 {
    let ends = path.operations.iter().filter_map(|step| match *step {
        PathOperation::MoveTo(x, y) | PathOperation::LineTo(x, y) => Some((x, y)),
        PathOperation::CurveTo(.., x, y) => Some((x, y)),
        _ => None,
    });
    let ends: Vec<(f32, f32)> = ends.collect();
    let after = ends.iter().cycle().skip(1);
    let area = ends.iter().zip(after).map(|(a, b)| a.0 * b.1 - b.0 * a.1);
    match path.operations[..] {
        [PathOperation::Rectangle(_, _, w, h), ..] => w * h,
        _ => area.sum(),
    }
}

/// Where a line lies that goes along an axis, where it begins and how long it is.
type Way = (f32, f32, f32);

/// The level and the upright lines of a page, each kind from below or from the left. A rectangle without breadth is one, and a
/// path with other lines draws something else. `None` for a page with too many.
fn ways(paths: &[PathContent]) -> Option<[Vec<Way>; 2]> {
    let mut found = [Vec::new(), Vec::new()];
    for path in paths.iter().filter(|path| !path.unseen) {
        let b = &path.bbox;
        let (breadth, long) = (b.width.min(b.height), b.width.max(b.height));
        if !dark(&path.stroke_color, 0.9) {
            if long > LEAST && breadth <= 0.1 * MOST.min(long) && dark(&fill(path), 0.9) {
                match b.width > b.height {
                    true => found[0].push((b.y + b.height / 2.0, b.x, b.width)),
                    false => found[1].push((b.x + b.width / 2.0, b.y, b.height)),
                }
            }
        } else if path.stroke_width <= 0.2 * MOST {
            let near = |a: f32, b: f32| (a - b).abs() < 0.3;
            for [a, b] in lines(path) {
                match (near(a.1, b.1), near(a.0, b.0)) {
                    (true, _) => found[0].push((a.1, a.0.min(b.0), (a.0 - b.0).abs())),
                    (_, true) => found[1].push((a.0, a.1.min(b.1), (a.1 - b.1).abs())),
                    _ => break,
                }
            }
        }
        if found[0].len().max(found[1].len()) > 8 * MAX_SQUARES {
            return None;
        }
    }
    for kind in &mut found {
        kind.sort_by(|a, b| safe_float_cmp(a.0, b.0));
    }
    Some(found)
}

/// Whether a line of a page goes on beyond one of these ends of a side, as a whole or with the next piece.
fn goes_on(kind: &[Way], at: f32, from: f32, to: f32) -> bool {
    let first = kind.partition_point(|way| way.0 < at - 1.0);
    let near = kind[first..].iter().take(MAX_NEAR);
    let mut near = near.take_while(|way| way.0 <= at + 1.0);
    near.any(|way| {
        let end = way.1 + way.2;
        way.1 < from - 1.5 && end > from - 1.5 || end > to + 1.5 && way.1 < to + 1.5
    })
}

/// Whether a square is a cell of a table. Its sides go on in the cells beside it, though a text program draws them piece by
/// piece. Two sides of a box can be parts of longer lines, such as those of a frame.
fn is_cell([level, upright]: &[Vec<Way>; 2], square: &Rect) -> bool {
    let (right, top) = (square.x + square.width, square.y + square.height);
    let across = [square.y, top].map(|at| goes_on(level, at, square.x, right));
    let up = [square.x, right].map(|at| goes_on(upright, at, square.y, top));
    across.iter().chain(&up).filter(|longer| **longer).count() > 2
}

/// The squares whose four sides a page draws one by one.
fn of_ways([level, upright]: &[Vec<Way>; 2]) -> Vec<Rect> {
    let mut found = Vec::new();
    for (own, other, is_level) in [(level, upright, true), (upright, level, false)] {
        for (i, &(at, from, long)) in own.iter().enumerate() {
            if !(LEAST..=MOST).contains(&long) {
                continue;
            }
            let like = |way: &&Way| (way.1 - from).abs() <= 1.0 && (way.2 - long).abs() <= 1.0;
            let next = own[i + 1..].iter().take(MAX_NEAR);
            let near = next.take_while(|way| way.0 - at <= 1.25 * long);
            let Some(end) = near.skip_while(|way| way.0 - at < 0.8 * long).find(like) else {
                continue;
            };
            // Whether a line goes from one of the two to the other here, and whether it ends at them.
            let high = end.0 - at;
            let side = |place: f32| {
                let first = other.partition_point(|way| way.0 < place - 1.0);
                let near = other[first..].iter().take(MAX_NEAR);
                let near = near.take_while(|way| way.0 <= place + 1.0);
                let over = near.filter(|way| way.1 <= at + 1.0 && way.1 + way.2 >= end.0 - 1.0);
                over.map(|way| way.2 <= high + 2.0).reduce(|a, b| a || b)
            };
            if let (Some(a), Some(b)) = (side(from), side(from + long)) {
                if a || b {
                    found.push(match is_level {
                        true => Rect::new(from, at, long, high),
                        false => Rect::new(at, from, high, long),
                    });
                }
            }
        }
    }
    found
}

/// Whether a path is a rectangle that a colour fills, around a square and beyond it.
fn lies_under(path: &PathContent, square: &Rect) -> bool {
    use PathOperation::{ClosePath, Rectangle};
    let b = &path.bbox;
    let around = b.x <= square.x - 1.0
        && b.y <= square.y - 1.0
        && b.right() >= square.right() + 1.0
        && b.y + b.height >= square.y + square.height + 1.0;
    let is_plain = matches!(
        path.operations[..],
        [Rectangle(..)] | [Rectangle(..), ClosePath]
    );
    around && is_plain && !path.unseen && fill(path).is_some()
}

/// The sides of a square that a path runs along and does nothing else, as the light and the dark edge
/// of a raised field do. Such an edge has its place within the line of the field, and goes along two
/// sides that meet. A path that goes along all four that far within is a small square, a mark.
fn along(path: &PathContent, square: &Rect) -> u8 {
    let side = square.width.min(square.height);
    let (right, high) = (square.right(), square.y + square.height);
    let mut far = 0.0_f32;
    let mut near = |a: f32, b: f32| {
        let own = (a - b).abs() <= EDGE * side;
        far = if own { far.max((a - b).abs()) } else { far };
        own
    };
    let mut sides = 0;
    // The end of an edge is cut from corner to corner, which is a short way.
    let mut step = |a: (f32, f32), b: (f32, f32)| {
        let (across, up) = ((b.0 - a.0).abs(), (b.1 - a.1).abs());
        if across.max(up) <= 0.25 * side {
            return true;
        }
        let level = across.min(up) <= 0.03 * side;
        let found = match up > across {
            true if near(a.0, square.x) => 1,
            true if near(a.0, right) => 2,
            false if near(a.1, square.y) => 4,
            false if near(a.1, high) => 8,
            _ => 0,
        };
        sides |= if across.max(up) >= 0.7 * side {
            found
        } else {
            0
        };
        level && found > 0
    };
    let (mut first, mut last) = (None, (0.0, 0.0));
    let own = path.operations.len() <= 16
        && path.operations.iter().all(|operation| match *operation {
            PathOperation::MoveTo(x, y) => {
                (first, last) = (Some((x, y)), (x, y));
                true
            }
            PathOperation::LineTo(x, y) => step(std::mem::replace(&mut last, (x, y)), (x, y)),
            // A line can be drawn as a rectangle that is no broader than one.
            PathOperation::Rectangle(x, y, w, h) => {
                let (from, to) = match w.abs() > h.abs() {
                    true => ((x, y + h / 2.0), (x + w, y + h / 2.0)),
                    false => ((x + w / 2.0, y), (x + w / 2.0, y + h)),
                };
                w.abs().min(h.abs()) <= ON_SIDE * side && step(from, to)
            }
            PathOperation::ClosePath => first.is_none_or(|first| step(last, first)),
            PathOperation::CurveTo(..) => false,
        });
    let opposite = sides & 3 == 3 || sides & 12 == 12;
    if own && !(opposite && far > ON_SIDE * side) {
        sides
    } else {
        0
    }
}

fn inside(place: &Rect, x: f32, y: f32) -> bool {
    (place.x..=place.right()).contains(&x) && (place.y..=place.y + place.height).contains(&y)
}

/// Whether a path has a line that goes from outside to the lines of a square or beyond them.
fn touches(path: &PathContent, square: &Rect) -> bool {
    let near = Rect::new(
        square.x - 1.0,
        square.y - 1.0,
        square.width + 2.0,
        square.height + 2.0,
    );
    let (right, high) = (near.right(), near.y + near.height);
    let b = &path.bbox;
    if b.right() < near.x || b.x > right || b.y + b.height < near.y || b.y > high {
        return false;
    }
    let line = |a: (f32, f32), b: (f32, f32)| {
        // Only a line with an end outside can come to the square: cut it to the square.
        if inside(&near, a.0, a.1) && inside(&near, b.0, b.1) {
            return false;
        }
        let (mut from, mut to) = (0.0f32, 1.0f32);
        for (start, way, low, high) in [
            (a.0, b.0 - a.0, near.x, right),
            (a.1, b.1 - a.1, near.y, high),
        ] {
            if way.abs() < 1e-6 {
                if !(low..=high).contains(&start) {
                    return false;
                }
            } else {
                let (one, other) = ((low - start) / way, (high - start) / way);
                from = from.max(one.min(other));
                to = to.min(one.max(other));
            }
        }
        from <= to
    };
    let mut at = (0.0, 0.0);
    path.operations.iter().any(|step| match *step {
        PathOperation::MoveTo(x, y) => {
            at = (x, y);
            false
        }
        PathOperation::LineTo(x, y) | PathOperation::CurveTo(.., x, y) => {
            let found = line(at, (x, y));
            at = (x, y);
            found
        }
        PathOperation::Rectangle(x, y, w, h) => {
            let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)];
            corners.windows(2).any(|side| line(side[0], side[1]))
        }
        PathOperation::ClosePath => false,
    })
}

/// Whether something small that can be seen is drawn from well within a square to the outside of it. The line
/// of a table can cross a box.
fn leaves(path: &PathContent, square: &Rect) -> bool {
    let b = &path.bbox;
    let far = Rect::new(
        square.x - NEAR,
        square.y - NEAR,
        square.width + 2.0 * NEAR,
        square.height + 2.0 * NEAR,
    );
    let edge = EDGE * square.width.min(square.height);
    let well = Rect::new(
        square.x + edge,
        square.y + edge,
        square.width - 2.0 * edge,
        square.height - 2.0 * edge,
    );
    let meets = b.x <= well.right()
        && b.right() >= well.x
        && b.y <= well.y + well.height
        && b.y + b.height >= well.y;
    let goes_on = !inside(&far, b.x, b.y) || !inside(&far, b.right(), b.y + b.height);
    let small = b.width.max(b.height) <= 2.0 * MOST;
    if !meets || !goes_on || !small || !dark(&path.stroke_color, 0.9) && !dark(&fill(path), 0.9) {
        return false;
    }
    // One path can draw several things, and each of them begins with a move.
    let (mut within, mut out) = (false, false);
    path.operations.iter().any(|step| {
        let (x, y) = match *step {
            PathOperation::MoveTo(x, y) => {
                (within, out) = (false, false);
                (x, y)
            }
            PathOperation::LineTo(x, y) | PathOperation::CurveTo(.., x, y) => (x, y),
            PathOperation::Rectangle(x, y, w, h) => {
                let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                return corners.iter().any(|&(x, y)| inside(&well, x, y))
                    && corners.iter().any(|&(x, y)| !inside(&far, x, y));
            }
            PathOperation::ClosePath => return false,
        };
        within |= inside(&well, x, y);
        out |= !inside(&far, x, y);
        within && out
    })
}

/// Whether a path is a shape beside a square that shows what the square is: a filled one of its size
/// in its line, as another key of a legend, or a frame below or above it that is longer or higher.
fn is_like(path: &PathContent, square: &Rect) -> bool {
    let (b, side) = (&path.bbox, square.width.min(square.height));
    let sized = |length: f32, most: f32| (0.6 * side..=most * side).contains(&length);
    let level = (b.center().y - square.center().y).abs() < NEAR;
    let apart = b.x > square.right() || b.right() < square.x;
    let key = level && apart && sized(b.width, 1.6) && sized(b.height, 1.6);
    let gap = (b.y - square.y - square.height).max(square.y - b.y - b.height);
    let framed = matches!(path.operations[..], [PathOperation::Rectangle(..), ..]);
    // The button of a field stands right beside it.
    let beside = (b.x - square.right()).max(square.x - b.right());
    let field = path.operations.len() <= 16
        && level
        && (b.height - square.height).abs() < NEAR
        && b.width > 1.6 * side
        && (-NEAR..side).contains(&beside);
    let frame = framed
        && (b.x - square.x).abs() < NEAR
        && (0.0..side).contains(&gap)
        && sized(b.width, 3.0)
        && sized(b.height, 3.0)
        && b.width.max(b.height) > 1.6 * side;
    key && dark(&fill(path), 0.8) || frame || field
}

/// Whether a level or upright line leads from within a square far out of it, as a wire does from a
/// part of a plan. It goes from the first point to the second.
fn leads_away(square: &Rect, (x, y): (f32, f32), (to, up): (f32, f32)) -> bool {
    let (right, high) = (square.right(), square.y + square.height);
    let middle = |at: f32, from: f32, long: f32| (0.2..=0.8).contains(&((at - from) / long));
    let near = 0.5 * NEAR;
    let along = |at: f32, low: f32, high: f32| (low - near..=high + near).contains(&at);
    let level = (up - y).abs() < near && along(x, square.x, right);
    let upright = (to - x).abs() < near && along(y, square.y, high);
    let starts =
        level && middle(y, square.y, square.height) || upright && middle(x, square.x, square.width);
    let way = (square.x - to).max(to - right);
    starts && way.max(square.y - up).max(up - high) > square.width.min(square.height)
}

/// The straight lines of a path that are longer than the side of a small box, from end to end.
fn lines(path: &PathContent) -> impl Iterator<Item = [(f32, f32); 2]> + '_ {
    let mut at = (0.0, 0.0);
    let ends = path.operations.iter().filter_map(move |step| match *step {
        PathOperation::MoveTo(x, y) | PathOperation::CurveTo(.., x, y) => {
            at = (x, y);
            None
        }
        PathOperation::LineTo(x, y) => Some([std::mem::replace(&mut at, (x, y)), (x, y)]),
        _ => None,
    });
    ends.filter(|[a, b]| (a.0 - b.0).abs().max((a.1 - b.1).abs()) > LEAST)
}

/// Whether a path is drawn like a letter: a dark shape of some size with many steps.
fn is_letter(path: &PathContent) -> bool {
    let (b, steps) = (&path.bbox, &path.operations);
    let round = || {
        let curve = |step: &PathOperation| matches!(step, PathOperation::CurveTo(..));
        steps.iter().any(curve)
    };
    (0.5 * LEAST..=1.5 * MOST).contains(&b.width.max(b.height))
        && (dark(&fill(path), 0.8) || dark(&path.stroke_color, 0.8))
        && (steps.len() > 8 || steps.len() > 4 && round())
        && !outline(path)
}

/// How many empty frames a page has that somebody can write a line into: names, dates and numbers of a form.
pub(super) fn frames(paths: &[PathContent], spans: &[TextSpan]) -> usize {
    use PathOperation::{ClosePath, LineTo, MoveTo, Rectangle};
    let mut found: Vec<Rect> = Vec::new();
    let drawn = paths.iter().filter(|path| {
        !path.unseen && dark(&path.stroke_color, 0.9) && !dark(&path.fill_color, 0.8)
    });
    for path in drawn {
        let whole = matches!(
            path.operations[..],
            [MoveTo(..), LineTo(..), LineTo(..), LineTo(..), ClosePath]
                | [MoveTo(..), LineTo(..), LineTo(..), LineTo(..), LineTo(..)]
                | [
                    MoveTo(..),
                    LineTo(..),
                    LineTo(..),
                    LineTo(..),
                    LineTo(..),
                    ClosePath
                ]
        );
        let whole = whole.then_some(path.bbox);
        let parts = path.operations.iter().filter_map(|step| match *step {
            Rectangle(x, y, w, h) => Some(Rect::new(x.min(x + w), y.min(y + h), w.abs(), h.abs())),
            _ => None,
        });
        for place in whole.into_iter().chain(parts) {
            let sized = place.width >= 30.0 && (9.0..=45.0).contains(&place.height);
            let near = |a: f32, b: f32| (a - b).abs() < NEAR;
            let again = |other: &Rect| near(other.x, place.x) && near(other.y, place.y);
            if sized && !found.iter().any(again) {
                found.push(place);
            }
        }
        if found.len() > MAX_NEAR {
            break;
        }
    }
    let mut left = MAX_LINES;
    let mut is_free = |place: &&Rect| {
        left = left.saturating_sub(spans.len());
        let holds = |run: &TextSpan| {
            let (b, middle) = (&run.bbox, run.bbox.y + 0.3 * run.font_size);
            let across = b.right().min(place.right()) - b.x.max(place.x);
            across > 1.0 && (place.y..place.y + place.height).contains(&middle)
        };
        left > 0
            && !spans
                .iter()
                .any(|run| !run.text.trim().is_empty() && holds(run))
    };
    let frames = found.iter().filter(|place| is_free(place)).count();
    if frames >= 3
        || !spans
            .iter()
            .any(|s| s.text.trim_end().ends_with([':', '：']))
    {
        return frames;
    }
    // A writing line begins just beyond its label and has no printed
    // answer over it. Rules crossing a vertical border belong to a grid.
    let Some([horizontal, vertical]) = ways(paths) else {
        return frames;
    };
    let mut levels = Vec::<f32>::new();
    for (y, x, width) in horizontal {
        if width < 30. || levels.iter().any(|at| (at - y).abs() < NEAR) {
            continue;
        }
        let Some(room) = left.checked_sub(spans.len() + vertical.len()) else {
            break;
        };
        left = room;
        if vertical.iter().any(|&(a, b, h)| {
            a >= x - NEAR && a <= x + width + NEAR && y >= b - NEAR && y <= b + h + NEAR
        }) {
            continue;
        }
        let mut label = false;
        let mut empty = true;
        for s in spans {
            let em = s.font_size;
            if s.text.trim().is_empty()
                || s.is_invisible
                || !(0.0..=0.4 * em).contains(&(s.bbox.y - y))
            {
                continue;
            }
            label |= s.text.trim_end().ends_with([':', '：'])
                && (0.0..=5. * em).contains(&(x - s.bbox.right()));
            if s.bbox.right() > x + 1. && s.bbox.x < x + width - 1. {
                empty = false;
                break;
            }
        }
        if label && empty {
            levels.push(y);
            if levels.len() >= 3 {
                break;
            }
        }
    }
    frames.max(levels.len())
}

/// The places of the signs of boxes in the text of a page. Somebody can have drawn a tick into them.
pub(super) fn printed_boxes(spans: &[TextSpan]) -> Vec<Rect> {
    let mut found = Vec::new();
    for run in spans {
        // The signs of all boxes have three bytes or more, and nearly no run of a page holds one.
        if run.rotation_degrees != 0.0 || run.text.is_ascii() || !run.text.contains(is_box) {
            continue;
        }
        let edges = letters(run);
        let boxes = run.text.chars().enumerate().filter(|(_, c)| is_box(*c));
        let (low, high) = (run.bbox.y - 0.1 * run.font_size, 0.9 * run.font_size);
        found.extend(
            boxes.map(|(at, _)| Rect::new(edges[at], low, edges[at + 1] - edges[at], high)),
        );
        if found.len() > MAX_SQUARES {
            return Vec::new();
        }
    }
    found
}

/// The squares of lines on a page and those of its text, from the left, and whether something is
/// drawn into them. `signs` are the middles of the signs whose letter nobody knows.
pub(super) fn squares(paths: &[PathContent], printed: &[Rect], signs: &[Point]) -> Vec<Square> {
    let parts = in_parts(paths);
    let paths = parts.as_deref().unwrap_or(paths);
    let thin = |path: &PathContent| {
        dark(&path.stroke_color, 0.9) && path.stroke_width <= 0.25 * path.bbox.width
    };
    // A form that was filled and made flat has a white ground for each box, and four lines on it.
    let ground = |path: &PathContent| path.stroke_color.is_none() && !dark(&path.fill_color, 0.95);
    let is_square = |path: &PathContent, look: &dyn Fn(&PathContent) -> bool| {
        look(path) && !path.unseen && outline(path)
    };
    let find = |look: &dyn Fn(&PathContent) -> bool, sides: u8| -> Vec<(usize, Rect, u8)> {
        let found = paths.iter().enumerate();
        let found = found.filter(|(_, path)| is_square(path, look));
        let found = found.map(|(i, path)| (i, path.bbox, sides));
        found.take(MAX_SQUARES + 1).collect()
    };
    let mut found = find(&thin, ALL_SIDES);
    if found.len() > MAX_SQUARES {
        return Vec::new();
    }
    let circles = paths.iter().enumerate();
    let circles = circles.filter(|(_, path)| thin(path) && !path.unseen && is_circle(path));
    let circles: Vec<usize> = circles.map(|(i, _)| i).take(MAX_SQUARES + 1).collect();
    let grounds = find(&ground, 0);
    let white: Vec<usize> = grounds.iter().map(|(i, ..)| *i).collect();
    // A white square without a line can be seen where it lies on a colour.
    let (mut left, mut bare) = (MAX_LINES, Vec::new());
    for (i, place, _) in &grounds {
        left = left.saturating_sub(*i);
        if left == 0 {
            break;
        }
        let mut under = paths[..*i].iter().rev();
        let under = under.find(|path| lies_under(path, place));
        if under.is_some_and(|path| dark(&fill(path), 0.93)) {
            bare.push(*i);
        }
    }
    let rings = paths
        .iter()
        .enumerate()
        .filter(|(_, path)| !path.unseen && is_ring(path));
    let rings: Vec<usize> = rings.map(|(i, _)| i).take(MAX_SQUARES + 1).collect();
    let whole = |found: &[usize]| {
        let places = found.iter().map(|i| (*i, paths[*i].bbox, ALL_SIDES));
        places.collect::<Vec<_>>()
    };
    let (drawn, apart, ways) = (paths.len(), paths.len() + 1, ways(paths));
    let mut more = [
        grounds,
        whole(&rings),
        whole(&circles),
        ways.iter()
            .flat_map(of_ways)
            .map(|place| (apart, place, ALL_SIDES))
            .collect(),
    ];
    for more in more.iter_mut().filter(|more| more.len() <= MAX_SQUARES) {
        found.append(more);
    }
    found.extend(printed.iter().map(|place| (drawn, *place, ALL_SIDES)));
    if found.is_empty() {
        return Vec::new();
    }
    found.sort_by(|a, b| safe_float_cmp(a.1.x, b.1.x));
    // One square can be drawn twice, for its ground and for its lines.
    let mut all: Vec<(usize, Square)> = Vec::with_capacity(found.len());
    for (i, place, sides) in found {
        let mut close = all
            .iter_mut()
            .rev()
            .take_while(|(_, other)| place.x - other.place.x < NEAR);
        let same = close.find(|(_, other)| (place.y - other.place.y).abs() < NEAR);
        let square = Square {
            place,
            marked: false,
            full: false,
            drawing: false,
            sides,
            printed: i == drawn,
            bare: bare.binary_search(&i).is_ok(),
            apart: false,
            round: circles.binary_search(&i).is_ok(),
            things: 0,
            shapes: 0,
            named: false,
            lift: 0.0,
        };
        match same {
            // Its place stays the first one, for the others are sorted by it. A ground of its own says more than lines do.
            Some((own, other)) => {
                if other.sides == 0 && sides > 0 && i != apart || *own == apart {
                    *own = i;
                }
                other.sides |= sides;
                other.bare |= square.bare;
            }
            None => all.push((i, square)),
        }
    }
    let mut mark = |x: f32, y: f32, look: &mut dyn FnMut(usize, &mut Square)| {
        let from = all.partition_point(|(_, square)| square.place.x + MOST + 1.0 < x);
        for (i, square) in all[from..]
            .iter_mut()
            .take_while(|(_, square)| square.place.x - 1.0 <= x)
        {
            let p = &square.place;
            let around = Rect::new(p.x - 1.0, p.y - 1.0, p.width + 2.0, p.height + 2.0);
            if inside(&around, x, y) {
                look(*i, square);
            }
        }
    };
    for (n, path) in paths.iter().enumerate() {
        let b = &path.bbox;
        if path.unseen || rings.binary_search(&n).is_ok() {
            continue;
        }
        if dark(&path.stroke_color, 0.9) {
            // The parts of a plan are joined by wires.
            for [a, b] in lines(path) {
                for (from, to) in [(a, b), (b, a)] {
                    mark(from.0, from.1, &mut |_, square| {
                        square.full |= !square.printed && leads_away(&square.place, from, to);
                    });
                }
            }
        }
        if b.width.max(b.height) > 2.0 * MOST {
            continue;
        }
        let ground = fill(path);
        let middle = (b.x + b.width / 2.0, b.y + b.height / 2.0);
        if !dark(&path.stroke_color, 0.9) && !dark(&ground, 0.9) {
            if dark(&path.stroke_color, 0.97) || dark(&ground, 0.97) {
                mark(middle.0, middle.1, &mut |i, square| {
                    let side = square.place.width.min(square.place.height);
                    let sized = (0.05 * side..=0.85 * side).contains(&b.width.max(b.height));
                    if n != i && sized && inside(&square.place, middle.0, middle.1) {
                        square.things = square.things.saturating_add(1);
                        square.full |= square.things > 3 && !square.printed;
                    }
                });
            }
            continue;
        }
        mark(middle.0, middle.1, &mut |i, square| {
            let edges = if n == i {
                ALL_SIDES
            } else {
                along(path, &square.place)
            };
            square.sides |= edges;
            let (stroked, filled) = (dark(&path.stroke_color, 0.8), dark(&ground, 0.85));
            // The edges of a raised button are bows.
            let is_bow = |step: &PathOperation| !matches!(step, PathOperation::LineTo(..));
            let is_edge = square.round && !filled && path.operations.iter().all(is_bow);
            if n != i && (edges > 0 || is_edge)
                || !stroked && !filled
                || !inside(&square.place, middle.0, middle.1)
            {
                return;
            }
            let side = square.place.width.min(square.place.height);
            // A text program paints the corners of a border by themselves.
            let ends = |v: f32, from: f32, long: f32| {
                (v - from).abs().min((v - from - long).abs()) < 0.1 * side
            };
            let at_corner = ends(middle.0, square.place.x, square.place.width)
                && ends(middle.1, square.place.y, square.place.height);
            if at_corner && b.width.max(b.height) <= 0.1 * side {
                return;
            }
            // The marks in the corners of a printed code are such frames, with a black square in each.
            if rings.binary_search(&i).is_ok() && filled && goes_around(path) {
                square.full = true;
                return;
            }
            if b.width.min(b.height) > 0.85 * side && (outline(path) || is_circle(path)) {
                // The ground of the square, or a second line around it. A light colour under its
                // lines is that of the field.
                square.full |= dark(&ground, if n < i { 0.4 } else { 0.8 });
                square.drawing |= filled;
                return;
            }
            let out = 0.3 * side;
            square.drawing |= square.place.x - b.x > out
                || square.place.y - b.y > out
                || b.right() - square.place.right() > out
                || b.y + b.height - square.place.y - square.place.height > out;
            // A tick can stand out of its box, and a line can cross it on its way. The square of a
            // sign is smaller than the place of the sign, and a line has a width.
            let side = match square.printed {
                true => 0.7 * square.place.width.max(square.place.height),
                false => side,
            };
            let width = if stroked { path.stroke_width } else { 0.0 };
            let sized = |length: f32| (0.35 * side..=1.8 * side).contains(&(length + width));
            let seen = stroked || dark(&ground, 0.8);
            square.marked |= seen && sized(b.width) && sized(b.height);
            // A tick is one shape and a cross at most two. More of them are a picture.
            square.shapes = square.shapes.saturating_add(u8::from(filled && !stroked));
            square.things = square.things.saturating_add(1);
            square.full |= (square.shapes > 2 || square.things > 3) && !square.printed;
        });
    }
    for sign in signs {
        mark(sign.x, sign.y, &mut |_, square| {
            square.marked |= inside(&square.place, sign.x, sign.y);
        });
    }
    all.retain_mut(|(i, square)| {
        let is_drawn = square.sides.count_ones() >= 3;
        square.bare &= !is_drawn;
        square.apart = *i == apart;
        // The sides of these are lines of their own, which can be those of a table.
        let in_pieces = is_drawn && (*i == apart || white.binary_search(i).is_ok());
        let is_cell = |ways: &[Vec<Way>; 2]| is_cell(ways, &square.place);
        (is_drawn || square.bare) && !(in_pieces && ways.as_ref().is_none_or(is_cell))
    });
    // Some letters are squares, in a text that is drawn: those beside them have their height.
    let mut between = vec![0_u8; all.len()];
    for path in paths.iter().filter(|path| !path.unseen && is_letter(path)) {
        let b = &path.bbox;
        let from = all.partition_point(|(_, square)| square.place.x + 2.0 * MOST < b.x);
        for (at, (_, square)) in all.iter().enumerate().skip(from) {
            let p = &square.place;
            if p.x > b.right() + MOST {
                break;
            }
            let side = p.width.min(p.height);
            let gap = (b.x - p.right()).max(p.x - b.right());
            let level = (b.center().y - p.center().y).abs() < 0.3 * side;
            let sized = (0.6 * side..=1.4 * side).contains(&b.height);
            if level && sized && (-0.1 * side..0.5 * side).contains(&gap) {
                between[at] |= if b.x > p.x { 1 } else { 2 };
            }
        }
    }
    for ((_, square), between) in all.iter_mut().zip(between) {
        square.drawing |= between > 0;
        square.full |= between == 3 && !square.printed;
    }
    all.into_iter().map(|(_, square)| square).collect()
}

/// The paths of a page without the small ones that are faint, if it has any. A page where these are too many
/// to be compared is a drawing.
pub(super) fn without(paths: &[PathContent], faint: &[Rect]) -> Option<Vec<PathContent>> {
    let near = |a: f32, b: f32| (a - b).abs() < 0.5;
    let is_faint = |path: &&PathContent| {
        let own = &path.bbox;
        own.width.max(own.height) <= PICTURE
            && faint.iter().any(|other| {
                near(own.x, other.x)
                    && near(own.y, other.y)
                    && near(own.width, other.width)
                    && near(own.height, other.height)
            })
    };
    let few = paths.len().saturating_mul(faint.len()) <= 8 * MAX_LINES;
    let any = few && !faint.is_empty() && paths.iter().any(|path| is_faint(&path));
    any.then(|| {
        paths
            .iter()
            .filter(|path| !is_faint(path))
            .cloned()
            .collect()
    })
}

/// What the pictures of a page say of its squares. A small one inside of a square is a tick, as one that
/// is drawn with a shading. One that fills it can show anything, as the key of a legend does, and the
/// equal squares in its line or column are its likes.
pub(super) fn see(squares: &mut Vec<Square>, pictures: &[Rect]) {
    let mut filled: Vec<Rect> = Vec::new();
    for square in squares.iter_mut() {
        let place = square.place;
        let side = place.width.min(place.height);
        let sized = |length: f32| (0.35 * side..=1.8 * side).contains(&length);
        for picture in pictures {
            let middle = picture.center();
            if !inside(&place, middle.x, middle.y) {
                continue;
            }
            if picture.width > 0.85 * place.width && picture.height > 0.85 * place.height {
                filled.push(place);
            } else if sized(picture.width) && sized(picture.height) {
                square.marked = true;
            }
        }
    }
    let near = |a: f32, b: f32| (a - b).abs() < NEAR;
    squares.retain(|square| {
        let own = &square.place;
        let like = |other: &Rect| {
            near(own.width, other.width)
                && near(own.height, other.height)
                && (near(own.x, other.x) || near(own.y, other.y))
        };
        square.printed || !filled.iter().any(like)
    });
}

/// Whether two of the places are near each other, as `is` tells for each with those after it.
fn alike(squares: &[Square], is: impl Fn(&Rect, &Rect) -> bool) -> Vec<bool> {
    let mut found = vec![false; squares.len()];
    for (i, square) in squares.iter().enumerate() {
        for (k, other) in squares.iter().enumerate().skip(i + 1) {
            if other.place.x - square.place.x > 2.0 * MOST {
                break;
            }
            if is(&square.place, &other.place) {
                found[i] = true;
                found[k] = true;
            }
        }
    }
    found
}

/// The squares that are boxes to tick: those with a word beside them, and those in a table of equal
/// ones. A letter or a number in a square is written there for another reason, but for an X. Of the
/// boxes in the text of the page only those with a tick are given back, for the others say it.
pub(super) fn boxes(
    squares: Vec<Square>,
    spans: &[TextSpan],
    paths: &[PathContent],
) -> Vec<Square> {
    if squares.is_empty() {
        return squares;
    }
    // A drawn sign is safe at the right edge only once its label has a
    // resolved reading direction and a known beginning.
    let turned = |run: &TextSpan| run.text.chars().any(crate::text::bidi::rtl_letter);
    let rtl_page = 2 * spans.iter().filter(|run| turned(run)).count() > spans.len();
    // The bars of a chart stand above their names as well, on the line of the chart.
    let (mut squares, mut left) = (squares, MAX_LINES);
    let beside = |square: &Square| {
        let mut seen = paths.iter().filter(|path| !path.unseen);
        seen.any(|path| touches(path, &square.place) || is_like(path, &square.place))
    };
    for square in squares.iter_mut().filter(|square| square.named) {
        left = left.saturating_sub(paths.len());
        square.named = left > 0 && !beside(square);
    }
    let upright = |s: &&TextSpan| s.rotation_degrees == 0.0 && !s.text.trim().is_empty();
    let mut runs: Vec<&TextSpan> = spans.iter().filter(upright).collect();
    runs.sort_by(|a, b| safe_float_cmp(a.bbox.y, b.bbox.y));
    let (mut printed, mut squares): (Vec<_>, Vec<_>) = squares.into_iter().partition(|s| s.printed);
    if rtl_page {
        printed.clear();
    }
    printed.retain_mut(|square| {
        let place = square.place;
        let from = runs.partition_point(|s| s.bbox.y < place.y - MOST);
        let near = runs[from..].iter().take(MAX_NEAR);
        for run in near.take_while(|run| run.bbox.y <= place.y + place.height) {
            let meets = run.bbox.x < place.right() && run.bbox.right() > place.x;
            let level = (run.bbox.y - place.y).abs() <= 0.5 * place.height;
            let within = if meets && level {
                parts(run, &place).0
            } else {
                String::new()
            };
            square.marked |= within.chars().any(|c| !c.is_whitespace() && is_tick(c));
        }
        square.marked
    });
    // A cell of a table around a box is none.
    let places: Vec<Rect> = squares.iter().map(|square| square.place).collect();
    let around = |own: &Rect| {
        let from = places.partition_point(|other| other.x < own.x - NEAR);
        let mut near = places[from..].iter().take(MAX_NEAR);
        near.any(|other| {
            let middle = other.center();
            other.width < 0.95 * own.width && inside(own, middle.x, middle.y)
        })
    };
    squares.retain(|square| !square.apart || !around(&square.place));
    let level = |a: &Rect, b: &Rect| (a.y - b.y).abs() < NEAR && (a.height - b.height).abs() < NEAR;
    // The cells for the letters of a name stand side by side, and those of a frame touch each other.
    let cells = alike(&squares, |a, b| {
        let gap = b.x - a.right();
        let above = (a.y - b.y).abs() - a.height.max(b.height);
        level(a, b) && gap < 0.6 * a.height || (a.x - b.x).abs() < a.width && above < 0.2 * NEAR
    });
    let mut cells = cells.into_iter();
    squares.retain(|_| !cells.next().unwrap_or(false));
    // Whether a square has a word beside it, and whether it has words anywhere in its line.
    let mut sides = Vec::with_capacity(squares.len());
    squares.retain_mut(|square| {
        let place = square.place;
        let (middle_x, middle) = (place.x + place.width / 2.0, place.y + place.height / 2.0);
        let from = runs.partition_point(|s| s.bbox.y < place.y - MOST);
        let mut line = false;
        let mut rtl_row = rtl_page;
        let mut rtl_label = false;
        let mut stretch = None;
        // The runs of its line before it and behind it: how near they begin and end, and what they are.
        let mut beside: [Vec<InLine>; 2] = [Vec::new(), Vec::new()];
        // The lines right behind it, one above its middle and one below, and whether there are others on that side.
        let mut two = [None::<f32>; 2];
        let (mut nearest, mut others) = (None::<f32>, [false; 2]);
        for run in runs[from..].iter().take(MAX_NEAR) {
            if run.bbox.y > place.y + place.height {
                break;
            }
            let size = run.font_size;
            let off = run.bbox.y + 0.35 * size - middle;
            let mut gap = (run.bbox.x - place.right()).max(place.x - run.bbox.right());
            let mut far = if run.bbox.x < place.x {
                reach(&run.text)
            } else {
                LABEL
            };
            if gap < 0.0 && off.abs() <= 0.5 * place.height {
                let (within, rest) = parts(run, &place);
                let mut signs = within.chars().filter(|c| !c.is_whitespace());
                if signs
                    .clone()
                    .any(|c| c.is_alphanumeric() && !matches!(c, 'x' | 'X'))
                {
                    return false;
                }
                square.marked |= signs.any(|c| !is_box(c) && !matches!(c, '○' | '◯'));
                match rest {
                    Some(rest) => (gap, far) = rest,
                    None => continue,
                }
            }
            let words = run.text.chars().any(char::is_alphabetic) || is_sum(&run.text);
            // A white square or a circle that is smaller than the letters is the point of an item.
            let least = if square.bare || square.round {
                0.7
            } else {
                0.5
            };
            let fits = (least * size..=2.0 * size).contains(&place.height);
            let after = run.bbox.x > middle_x;
            if off.abs() > 0.5 * size {
                let mut from = run.bbox.x;
                if gap < 0.0 {
                    // The words of a line can be one run, with blanks where the boxes stand.
                    let Some((rest, _)) = parts(run, &place).1 else {
                        continue;
                    };
                    (gap, from) = (rest, place.right() + rest);
                }
                if words && off.abs() <= size && gap <= LABEL * size {
                    if turned(run) {
                        return false;
                    }
                    let below = usize::from(off < 0.0);
                    if fits && from > middle_x {
                        two[below].get_or_insert(from);
                        if off.abs() <= 0.8 * size && nearest.is_none_or(|n| off.abs() < n.abs()) {
                            nearest = Some(off);
                        }
                    }
                    others[below] = true;
                }
                continue;
            }
            if turned(run) {
                rtl_row = true;
                if gap > LABEL * size {
                    continue;
                }
                if after || !fits || run.is_invisible || gap < -0.15 * size {
                    return false;
                }
                // Some Arabic text runs already have the logical order
                // supplied by the font and need no numbered stretch.
                let first = match run.rtl_place {
                    Some((line, at)) => {
                        if *stretch.get_or_insert(line) != line {
                            return false;
                        }
                        at == 0
                    }
                    None if run.rtl_draw_logical
                        && run.rtl_keep_order
                        && stretch.is_none()
                        && !rtl_label =>
                    {
                        true
                    }
                    None => return false,
                };
                if !first || gap >= 1.8 * size {
                    continue;
                }
                rtl_label = true;
            }
            line |= words && (fits || !square.bare);
            let way = run.bbox.width.max(0.0);
            let kind = match () {
                () if words => Kind::Word { fits, far },
                () if is_leader(&run.text) || run.text.trim().chars().all(is_arrow) => Kind::Leader,
                () => Kind::Other,
            };
            beside[usize::from(after)].push((gap, gap + way, size, kind));
        }
        if rtl_row && !rtl_label {
            return false;
        }
        let [before, behind] = beside.map(walk);
        // It can also stand a little higher or lower than its only line.
        let is_only = !before.1 && !behind.1 && others[0] != others[1];
        square.lift = nearest.filter(|_| is_only).unwrap_or(0.0);
        let alone = square.lift != 0.0;
        let both = matches!(two, [Some(a), Some(b)] if (a - b).abs() < 0.5 * place.height) || alone;
        square.drawing |= !both && !square.named && !before.0 && !behind.0;
        // A cell for a number stands before a word now and then. Several alike are boxes.
        let label = both || square.named || behind.1 || before.1 && !square.is_wide();
        sides.push((label, line || both));
        true
    });
    let places: Vec<Square> = squares.clone();
    let in_line = |square: &Square, other: &Square| (other.place.y - square.place.y).abs() < NEAR;
    let in_column = |square: &Square, other: &Square| (other.place.x - square.place.x).abs() < NEAR;
    let like = |a: &Square, b: &Square| {
        let most = if a.round { 0.3 } else { 1.0 };
        (a.place.width - b.place.width).abs() < most
            && (a.place.height - b.place.height).abs() < most
            && a.place != b.place
    };
    let equal = |square: &Square| {
        let square = *square;
        places.iter().filter(move |other| like(&square, other))
    };
    let several = |square: &Square| {
        let own = |(other, side): &(&Square, &(bool, bool))| {
            let same = (other.place.width - square.place.width).abs() < 1.0;
            same && other.is_wide() && side.0
        };
        !square.is_wide() || places.iter().zip(&sides).filter(own).count() >= 4
    };
    let heads: Vec<Option<usize>> = places.iter().map(|s| head(&runs, &s.place)).collect();
    // The words behind squares that are no box by themselves, and those of their likes.
    let key = |square: &Square| (square.place.x.to_bits(), square.place.y.to_bits());
    let asks = places
        .iter()
        .any(|square| square.apart || square.bare || square.round);
    let words = places.iter().filter(|_| asks);
    let words = words.filter_map(|s| Some((key(s), word_behind(&runs, &s.place)?)));
    let words: HashMap<(u32, u32), (f32, &str)> = words.collect();
    let kept = |((square, (label, line)), own): ((&Square, &(bool, bool)), &Option<usize>)| {
        // The keys of a legend stand in one line or in one column, and most of them are filled.
        let legend =
            |other: &Square| other.full && (in_line(square, other) || in_column(square, other));
        let table = || {
            equal(square).any(|other| in_column(square, other))
                && equal(square).any(|other| in_line(square, other))
        };
        // The boxes of one row are alike, and one of them can stand farther away from its word.
        let row = || {
            let own = |(other, side): &(&Square, &(bool, bool))| {
                side.0 && in_line(square, other) && like(square, other)
            };
            places.iter().zip(&sides).filter(own).nth(1).is_some()
        };
        // A table can have one row only, whose boxes stand below the names of their columns.
        let headed = || {
            let other = |(other, head): (&Square, &Option<usize>)| {
                head.is_some() && head != own && in_line(square, other) && like(square, other)
            };
            own.is_some() && places.iter().zip(&heads).any(other)
        };
        let beside = *label || *line && (table() || row() || headed());
        // A drawing is full of squares that are made of lines or of a colour, and one can stand at the end of a proof. A choice
        // has others beside it or below it, or two of them elsewhere, and nothing stands between each and its word.
        let is_choice = || {
            let near = |a: f32, b: f32| (a - b).abs() < 1.25;
            let equal = |(other, _): &(&Square, &(bool, bool))| {
                near(square.place.width, other.place.width)
                    && near(square.place.height, other.place.height)
                    && square.place != other.place
            };
            let others: Vec<_> = places.iter().zip(&sides).filter(equal).collect();
            let labelled = || {
                others
                    .iter()
                    .filter(|(_, side)| side.0)
                    .map(|(other, _)| *other)
            };
            let own = |other: &Square| words.get(&key(other)).copied();
            let word = own(square);
            let is_between = |other: &Square| {
                let gap = other.place.x - square.place.right();
                in_line(square, other)
                    && (0.0..1.5 * square.place.width).contains(&gap)
                    && word.is_none_or(|(left, _)| left > other.place.x)
            };
            let line = places
                .iter()
                .filter(|other| in_line(square, other))
                .take(MAX_NEAR);
            let again = |other: &&Square| own(other).zip(word).is_some_and(|(a, b)| a.1 == b.1);
            *label
                && (labelled().any(|other| in_line(square, other) || in_column(square, other))
                    || labelled().nth(1).is_some())
                && others.iter().all(|(other, side)| side.0 || !in_line(square, other))
                && !others.iter().any(|(other, _)| is_between(other))
                && (!square.bare || !square.marked || others.iter().any(|(other, _)| !other.marked))
                // The keys of a device have the same word each.
                && line.filter(again).nth(2).is_none()
        };
        let is_drawn = !square.apart && !square.bare && !square.round;
        !square.full
            && beside
            && (is_drawn || is_choice())
            && several(square)
            && !equal(square).any(legend)
    };
    let kept: Vec<bool> = places.iter().zip(&sides).zip(&heads).map(kept).collect();
    // The points of a diagram can stand beside a word by chance.
    if 2 * kept.iter().filter(|kept| **kept).count() < kept.len() {
        return printed;
    }
    let mut kept = kept.into_iter();
    squares.retain(|_| kept.next().unwrap_or(false));
    // So can the body of a figure, whose arms begin in it.
    let mut left = MAX_LINES;
    squares.retain(|square| {
        left = left.saturating_sub(paths.len());
        let mut seen = paths.iter().filter(|path| !path.unseen);
        square.marked || left == 0 || !seen.any(|path| leaves(path, &square.place))
    });
    // A circle can be anything: the end of a wire, the point of a map, a sign for the care of cloth. Buttons are told by a choice
    // that was made: of those in one line, or below each other, exactly one has a point.
    if squares.iter().any(|square| square.round) {
        // With no selection, require a short row of labeled peers immediately
        // below a left-aligned prompt. An unlabeled legend is insufficient.
        let answer = |button: &Square| {
            let r = button.place;
            let prompt = spans.iter().any(|s| {
                let offset = (s.bbox.y - r.y) / r.height;
                (1.3..=3.5).contains(&offset)
                    && (s.bbox.x - r.x).abs() <= r.width
                    && s.text.trim_end().ends_with(['?', ':', '？', '：'])
                    && s.text.chars().any(char::is_alphabetic)
            });
            prompt
                && squares.iter().any(|s| {
                    s.round
                        && !s.marked
                        && like(button, s)
                        && in_line(button, s)
                        && (s.place.x - r.x).abs() <= 18. * r.width
                })
        };
        let made = squares.iter().find(|square| is_made(square, &squares));
        let size = made.map(|square| square.place.width);
        if let Some(size) = size {
            squares.retain(|square| (square.place.width - size).abs() < 0.3);
        } else if squares.len() <= 64 && spans.len() <= 2048 {
            let pairs: Vec<_> = squares
                .iter()
                .filter(|s| s.round && !s.marked && answer(s))
                .map(|s| s.place)
                .collect();
            squares.retain(|s| {
                s.round
                    && !s.marked
                    && pairs.iter().any(|r| {
                        (r.width - s.place.width).abs() < 0.3
                            && level(r, &s.place)
                            && (r.x - s.place.x).abs() <= 18. * r.width
                    })
            });
        } else {
            squares.clear();
        }
    }
    // So can a picture, the end of a wire, the button of a field or the ornament beside a page number.
    // One square of a page can be anything, and more of the same are there for a reason.
    if matches!(&squares[..], [only] if only.drawing || beside(only)) {
        squares.clear();
    }
    squares.extend(printed);
    squares
}

/// Whether a round button is the chosen one of several in its line, or of those below each other in its column.
fn is_made(button: &Square, all: &[Square]) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() < NEAR;
    let own = &button.place;
    let line = || all.iter().filter(|other| near(other.place.y, own.y));
    let column = || {
        let beside = |other: &&Square| {
            near(other.place.x, own.x) && (other.place.y - own.y).abs() < 2.5 * own.height
        };
        all.iter().filter(beside)
    };
    let one_of = |count: usize, chosen: usize| count > 1 && chosen == 1;
    let chosen = |square: &&Square| square.marked;
    button.marked
        && (one_of(line().count(), line().filter(chosen).count())
            || one_of(column().count(), column().filter(chosen).count()))
}

/// The first word behind a square in its line and where it begins, if one stands near it.
fn word_behind<'a>(runs: &[&'a TextSpan], square: &Rect) -> Option<(f32, &'a str)> {
    let middle = square.y + square.height / 2.0;
    let from = runs.partition_point(|run| run.bbox.y < square.y - MOST);
    let near = runs[from..].iter().take(MAX_NEAR);
    let near = near.take_while(|run| run.bbox.y <= square.y + square.height);
    let mut first: Option<(f32, &str)> = None;
    for run in near {
        let size = run.font_size;
        if (run.bbox.y + 0.35 * size - middle).abs() > 0.5 * size || run.bbox.right() < square.x {
            continue;
        }
        let edges = letters(run);
        let mut at = 0;
        for word in run.text.split_inclusive(char::is_whitespace) {
            let left = edges[at];
            at += word.chars().count();
            let is_near = (-1.0..=LABEL * size).contains(&(left - square.right()));
            if is_near && !word.trim().is_empty() && first.is_none_or(|(x, _)| left < x) {
                first = Some((left, word.trim()));
            }
        }
    }
    first
}

/// The run right above a square that can be the name of its column.
fn head(runs: &[&TextSpan], square: &Rect) -> Option<usize> {
    let top = square.y + square.height;
    let from = runs.partition_point(|run| run.bbox.y < top);
    let near = runs[from..].iter().take(MAX_NEAR);
    let mut near = near.take_while(|run| run.bbox.y <= top + HEAD * square.height);
    let own = near.position(|run| {
        let meets = run.bbox.x <= square.right() && run.bbox.right() >= square.x;
        meets && run.text.contains(char::is_alphabetic)
    });
    own.map(|at| from + at)
}

/// What stands beside a square in its line.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Word {
        /// Whether its letters are about as high as the square.
        fits: bool,
        /// How far away it can be, in letter sizes.
        far: f32,
    },
    /// The points or the arrow that lead from a word to its box.
    Leader,
    Other,
}

/// How far from the square a run begins and ends, the size of its letters, and what it is.
type InLine = (f32, f32, f32, Kind);

/// Whether a run is a sum of money. A form can offer some to choose from: "☐ $25 ☐ $50".
fn is_sum(text: &str) -> bool {
    let coin = |c: char| {
        matches!(
            c,
            '$' | '€' | '£' | '¥' | '￥' | '₩' | '₹' | '₺' | '₽' | '₫' | '₪'
        )
    };
    text.contains(coin) && text.contains(|c: char| c.is_ascii_digit())
}

fn is_arrow(c: char) -> bool {
    matches!(c, '▶' | '►' | '▸' | '➤' | '➔' | '→') || c.is_whitespace()
}

/// Go from a square along its line, and tell whether the first thing there is a word or leads to
/// one, and whether the square has a word near it. The number of an item, or a row of points, can
/// stand between the two: "☐ 5. Veterans", "Check here . . . . ☐".
fn walk(mut line: Vec<InLine>) -> (bool, bool) {
    line.sort_by(|a, b| safe_float_cmp(a.0, b.0));
    let first = line.first().is_some_and(|run| run.3 != Kind::Other);
    let mut end = 0.0_f32;
    for (gap, to, size, kind) in line {
        let far = match kind {
            Kind::Word { far, .. } => far,
            Kind::Leader | Kind::Other => LABEL,
        };
        if gap - end > far * size {
            return (first, false);
        }
        end = end.max(to);
        match kind {
            Kind::Word { fits, .. } => return (first, fits && gap >= -0.2 * size),
            Kind::Leader | Kind::Other => {}
        }
    }
    (first, false)
}

/// The words of a run inside a square, and how far away the nearest of the others is and can be, if it has any.
/// A word that goes on outside is not written into the square: it lies below it, where nobody sees its end.
fn parts(run: &TextSpan, square: &Rect) -> (String, Option<(f32, f32)>) {
    let edges = letters(run);
    let (mut within, mut rest) = (String::new(), None::<(f32, f32)>);
    let mut at = 0;
    for word in run.text.split_inclusive(char::is_whitespace) {
        let n = word.chars().count();
        let own = word.trim_end().chars().count();
        let (left, right) = (edges[at], edges[at + own]);
        at += n;
        if own == 0 {
            continue;
        }
        let middle = (left + right) / 2.0;
        let out = 0.2 * square.width;
        if left > square.x - out && right < square.right() + out {
            within.push_str(word);
        } else if !inside(square, middle, square.y) {
            let gap = (left - square.right()).max(square.x - right).max(0.0);
            if rest.is_none_or(|(nearest, _)| gap < nearest) {
                rest = Some((gap, if left < square.x { reach(word) } else { LABEL }));
            }
        }
    }
    (within, rest)
}
