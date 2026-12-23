//! The structure of a formula, from the places of its signs and rules.
//!
//! TeX and Word put the parts of a formula at places that tell what they are:
//! the bar of a fraction is as wide as its wider part, scripts are smaller and
//! begin where their letter ends, limits stand centred over and under their
//! sign, and all that belongs to one line shares a baseline or is centred on
//! the axis, a quarter of the size above it.
use super::signs::{Alphabet, Class, Sign, FUNCTIONS};
use super::walk::{join, Box4};

/// The height of the axis over the baseline, at size one.
const AXIS: f32 = 0.25;
/// The deepest nesting that is followed.
const DEPTH: usize = 12;

#[derive(Clone, Copy, Debug)]
pub(super) enum Place {
    Base(f32),
    Axis(f32),
}

/// What a sign adds to a tall bracket that is built from pieces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Piece {
    Whole,
    Top,
    Middle,
    Bottom,
    /// The part that repeats.
    Part,
}

#[derive(Debug)]
pub(super) enum Node {
    Sign(Sign),
    /// The name of a function, or a word.
    Name(String, Alphabet),
    /// With its bar, or without one as in a binomial coefficient.
    Fraction(Row, Row, bool),
    Root(Row, Row),
    Accent(String, Row),
    Over(Row),
    Under(Row),
    /// A brace over or under signs.
    Brace(Row, bool),
    Script {
        base: Option<Box<Unit>>,
        sub: Row,
        sup: Row,
        limits: bool,
    },
    /// Rows of cells between two brackets.
    Grid {
        open: String,
        close: String,
        rows: Vec<Vec<Row>>,
    },
}

pub(super) type Row = Vec<Unit>;

#[derive(Debug)]
pub(super) struct Unit {
    pub node: Node,
    pub ink: Box4,
    /// Where the pen is before it and after it.
    pub x: f32,
    pub end: f32,
    pub place: Place,
    pub size: f32,
    pub piece: Piece,
}

impl Unit {
    /// Its baseline, in a line of this size.
    fn level(&self, size: f32) -> f32 {
        match self.place {
            Place::Base(y) => y,
            Place::Axis(y) => y - AXIS * size,
        }
    }

    pub fn middle(&self) -> f32 {
        (self.ink[0] + self.ink[2]) / 2.0
    }

    pub fn high(&self) -> f32 {
        self.ink[3] - self.ink[1]
    }

    pub fn class(&self) -> Class {
        match &self.node {
            Node::Sign(sign) => sign.class,
            Node::Name(..) => Class::Large,
            Node::Script { base, .. } => base.as_ref().map_or(Class::Ordinary, |b| b.class()),
            _ => Class::Ordinary,
        }
    }

    pub fn latex(&self) -> &str {
        match &self.node {
            Node::Sign(sign) => &sign.latex,
            _ => "",
        }
    }

    /// Whether it is a bracket or a bar that was made taller than its line.
    pub fn tall(&self) -> bool {
        let fence = matches!(self.class(), Class::Open | Class::Close)
            || matches!(self.latex(), "|" | "\\|");
        fence && matches!(self.place, Place::Axis(_))
    }
}

/// All of a row that lies between two places.
fn extent(units: &[Unit]) -> Option<Box4> {
    units.iter().map(|unit| unit.ink).reduce(join)
}

fn take(units: &mut Vec<Unit>, gone: &[bool]) -> Vec<Unit> {
    let (mut taken, mut left) = (Vec::new(), Vec::new());
    for (unit, gone) in units.drain(..).zip(gone) {
        if *gone { &mut taken } else { &mut left }.push(unit);
    }
    *units = left;
    taken
}

/// The tree of a formula.
pub(super) fn parse(mut units: Vec<Unit>, mut rules: Vec<Box4>) -> (Row, usize) {
    build(&mut units);
    // The inner ones first. Of two bars of one width that stand close over
    // each other, the lower one is a line over a denominator.
    let wide = |rule: &Box4| rule[2] - rule[0];
    let size = units.iter().map(|unit| unit.size).fold(0.0, f32::max);
    let under = |rule: &Box4| {
        rules.iter().any(|other| {
            let way = other[1] - rule[3];
            way > 0.0
                && way < 0.45 * size
                && (wide(other) - wide(rule)).abs() < 0.1 * size
                && (other[0] - rule[0]).abs() < 0.1 * size
        })
    };
    let mut order: Vec<(f32, Box4)> = rules
        .iter()
        .map(|rule| {
            (
                wide(rule) - if under(rule) { 0.11 * size } else { 0.0 },
                *rule,
            )
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    rules = order.into_iter().map(|(_, rule)| rule).collect();
    let braces = braces(&mut units, &mut rules);
    for (at, rule) in rules.iter().enumerate() {
        bar(&mut units, rule, &rules[at + 1..]);
    }
    for (area, under) in braces {
        brace(&mut units, area, under);
    }
    // The bars are counted without those of the braces.
    (row(units, 0), rules.len())
}

/// The curly braces over and under signs, which come as four pieces with
/// rules between them: where they are, and whether each is under its signs.
fn braces(units: &mut Vec<Unit>, rules: &mut Vec<Box4>) -> Vec<(Box4, bool)> {
    let is_piece = |u: &Unit| {
        matches!(
            u.latex(),
            "\\braceld" | "\\bracerd" | "\\bracelu" | "\\braceru"
        )
    };
    if !units.iter().any(is_piece) {
        return Vec::new();
    }
    let marked: Vec<bool> = units.iter().map(is_piece).collect();
    let mut pieces = take(units, &marked);
    pieces.sort_by(|a, b| b.ink[1].total_cmp(&a.ink[1]).then(a.x.total_cmp(&b.x)));
    let mut found = Vec::new();
    for row in pieces.chunk_by(|a, b| a.ink[1] - b.ink[1] < 0.3 * a.size) {
        let mut row: Vec<&Unit> = row.iter().collect();
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        for four in row.chunks(4) {
            let ink = four.iter().map(|u| u.ink).reduce(join);
            if let (Some(ink), 4) = (ink, four.len()) {
                found.push((ink, four[0].latex() == "\\bracelu"));
            }
        }
    }
    rules.retain(|rule| {
        let inside = |(area, _): &(Box4, bool)| {
            rule[0] > area[0] - 0.5
                && rule[2] < area[2] + 0.5
                && rule[1] > area[1] - 0.5
                && rule[3] < area[3] + 0.5
        };
        !found.iter().any(inside)
    });
    // The inner ones first.
    found.sort_by(|a, b| (a.0[2] - a.0[0]).total_cmp(&(b.0[2] - b.0[0])));
    found
}

fn brace(units: &mut Vec<Unit>, area: Box4, under: bool) {
    let marked = beside(units, &area, &[], under);
    let body = take(units, &marked);
    let (ink, line) = (extent(&body), main_line(&body));
    // A brace over nothing is a sign that LaTeX has no command for.
    let (Some(ink), Some((size, base))) = (ink, line) else {
        let sign = Sign {
            latex: "\u{fffd}".to_owned(),
            class: Class::Ordinary,
            alphabet: Alphabet::Italic,
        };
        units.push(Unit {
            node: Node::Sign(sign),
            ink: area,
            x: area[0],
            end: area[2],
            place: Place::Axis(area[1]),
            size: 1.0,
            piece: Piece::Whole,
        });
        return;
    };
    let body = row(body, 1);
    units.push(Unit {
        node: Node::Brace(body, !under),
        ink: join(ink, area),
        x: area[0],
        end: area[2],
        place: Place::Base(base),
        size,
        piece: Piece::Whole,
    });
}

/// Tall brackets come as pieces that stand on each other.
fn build(units: &mut Vec<Unit>) {
    if units.iter().all(|unit| unit.piece == Piece::Whole) {
        return;
    }
    let gone: Vec<bool> = units.iter().map(|u| u.piece != Piece::Whole).collect();
    let mut pieces = take(units, &gone);
    pieces.sort_by(|a, b| a.x.total_cmp(&b.x).then(b.ink[1].total_cmp(&a.ink[1])));
    let mut open: Vec<Vec<Unit>> = Vec::new();
    for piece in pieces {
        let near = open.iter_mut().rev().take(8).find(|stack| {
            let last = &stack[stack.len() - 1];
            let (gap, step) = (last.ink[1] - piece.ink[3], (last.x - piece.x).abs());
            step < 0.12 * piece.size && gap < 0.2 * piece.size
        });
        match near {
            Some(stack) => stack.push(piece),
            None => open.push(vec![piece]),
        }
    }
    for stack in open {
        let has = |piece| stack.iter().find(|unit| unit.piece == piece);
        let main = has(Piece::Middle)
            .or_else(|| has(Piece::Top))
            .or_else(|| has(Piece::Bottom));
        let main = main.unwrap_or(&stack[0]);
        let Node::Sign(sign) = &main.node else {
            continue;
        };
        let mut sign = sign.clone();
        // A bracket without its upper or lower edge.
        let (top, bottom) = (has(Piece::Top).is_some(), has(Piece::Bottom).is_some());
        sign.latex = match (sign.latex.as_str(), top, bottom) {
            ("[", true, false) => "\\lceil".into(),
            ("[", false, true) => "\\lfloor".into(),
            ("]", true, false) => "\\rceil".into(),
            ("]", false, true) => "\\rfloor".into(),
            (latex, ..) => latex.into(),
        };
        let (x, end, size) = (main.x, main.end, main.size);
        let Some(ink) = extent(&stack) else { continue };
        units.push(Unit {
            node: Node::Sign(sign),
            ink,
            x,
            end,
            place: Place::Axis((ink[1] + ink[3]) / 2.0),
            size,
            piece: Piece::Whole,
        });
    }
}

/// The units over or under a bar that belong to it. `walls` are wider bars.
fn beside(units: &[Unit], bar: &Box4, walls: &[Box4], up: bool) -> Vec<bool> {
    let near = |u: &Unit| {
        if up {
            u.ink[1] - bar[3]
        } else {
            bar[1] - u.ink[3]
        }
    };
    let far = |u: &Unit| {
        if up {
            u.ink[3] - bar[3]
        } else {
            bar[1] - u.ink[1]
        }
    };
    let mut found: Vec<usize> = (0..units.len())
        .filter(|&i| {
            let u = &units[i];
            let (x, slack) = (u.middle(), 0.12 * u.size);
            // A script beside the bar may begin over its end.
            let common = u.end.min(bar[2]) - u.x.max(bar[0]);
            let most = common > 0.5 * (u.end - u.x) || u.end < bar[2] + 0.02 * u.size;
            let inside = most && x > bar[0] - slack && x < bar[2] + slack && near(u) > -slack;
            inside
                && !walls.iter().any(|wall| {
                    let way = if up {
                        wall[1] - bar[3]
                    } else {
                        bar[1] - wall[3]
                    };
                    wall[0] < x && x < wall[2] && way > 0.0 && way < near(u) + slack
                })
        })
        .collect();
    found.sort_by(|&a, &b| near(&units[a]).total_cmp(&near(&units[b])));
    let mut taken = vec![false; units.len()];
    let size = found.iter().map(|&i| units[i].size).fold(0.0, f32::max);
    let mut reach: Option<f32> = None;
    for i in found {
        let u = &units[i];
        let first = if up { 0.52 } else { 0.65 } * u.size;
        let joined = reach.is_some_and(|reach| near(u) - reach < 0.24 * size);
        if joined || near(u) < first {
            taken[i] = true;
            reach = Some(reach.map_or(far(u), |reach| reach.max(far(u))));
        }
    }
    taken
}

/// Read what a rule belongs to: a root, a fraction, or a line over or under
/// some signs.
fn bar(units: &mut Vec<Unit>, bar: &Box4, walls: &[Box4]) {
    let middle = (bar[1] + bar[3]) / 2.0;
    let root = units.iter().position(|u| {
        let (across, up) = (u.end.max(u.ink[2]) - bar[0], u.ink[3] - bar[3]);
        u.class() == Class::Root && across.abs() < 0.2 * u.size && up.abs() < 0.2 * u.size
    });
    if let Some(root) = root {
        let sign = units.remove(root);
        let size = sign.size;
        let inside: Vec<bool> = units
            .iter()
            .map(|u| {
                let (x, y) = (u.middle(), (u.ink[1] + u.ink[3]) / 2.0);
                x > bar[0] - 0.1 * size
                    && x < bar[2] + 0.1 * size
                    && y < bar[3]
                    && y > sign.ink[1] - 0.4 * size
            })
            .collect();
        let body = take(units, &inside);
        let half = (sign.ink[1] + sign.ink[3]) / 2.0;
        let degree: Vec<bool> = units
            .iter()
            .map(|u| {
                let x = u.middle();
                u.size < 0.8 * size.max(1.0)
                    && x > sign.x - 0.9 * size
                    && x < sign.x + 0.62 * size
                    && u.ink[1] > half - 0.15 * size
                    && u.ink[1] < sign.ink[3] + 0.2 * size
                    && u.end < sign.end
            })
            .collect();
        // It reaches into the sign. What ends before it is the script of the
        // sign before.
        let into = |(unit, marked): (&Unit, &bool)| *marked && unit.end > sign.x + 0.2 * size;
        let degree = match units.iter().zip(&degree).any(into) {
            true => take(units, &degree),
            false => Vec::new(),
        };
        let ink = extent(&body).map_or(sign.ink, |body| join(body, sign.ink));
        let line = main_line(&body);
        // The signs of a fraction alone are smaller than the line it is in.
        let axis = body
            .iter()
            .find(|_| body.iter().all(|u| matches!(u.place, Place::Axis(_))));
        let line = axis.map(|unit| (size, unit.level(size))).or(line);
        units.push(Unit {
            place: Place::Base(line.map_or(sign.ink[1], |(_, base)| base)),
            size: line.map_or(size, |(size, _)| size),
            node: Node::Root(row(degree, 1), row(body, 1)),
            ink: join(ink, *bar),
            x: sign.x,
            end: bar[2],
            piece: Piece::Whole,
        });
        return;
    }
    let over = beside(units, bar, walls, true);
    let under = beside(units, bar, walls, false);
    let (above, below) = (over.contains(&true), under.contains(&true));
    // The line of what a rule belongs to, and whether it is as wide as the rule.
    let fits = |marked: &[bool]| {
        let marked = units.iter().zip(marked).filter(|(_, m)| **m);
        let ink = marked.map(|(u, _)| [u.x.min(u.ink[0]), u.ink[1], u.end.max(u.ink[2]), u.ink[3]]);
        ink.reduce(join).is_some_and(|ink| {
            let slack =
                0.25 * (bar[3] - bar[1]).max(units.iter().map(|u| u.size).fold(0.0, f32::max));
            (ink[0] - bar[0]).abs() < slack && (ink[2] - bar[2]).abs() < slack
        })
    };
    if above && below {
        let mark: Vec<bool> = over.iter().zip(&under).map(|(a, b)| *a || *b).collect();
        let mut parts = take(units, &mark);
        let up: Vec<bool> = parts
            .iter()
            .map(|u| (u.ink[1] + u.ink[3]) / 2.0 > middle)
            .collect();
        let over = take(&mut parts, &up);
        let ink = join(
            extent(&over).unwrap_or(*bar),
            extent(&parts).unwrap_or(*bar),
        );
        let size = over
            .iter()
            .chain(&parts)
            .map(|u| u.size)
            .fold(0.0, f32::max);
        units.push(Unit {
            node: Node::Fraction(row(over, 1), row(parts, 1), true),
            ink: join(ink, *bar),
            x: bar[0],
            end: bar[2],
            place: Place::Axis(middle),
            size,
            piece: Piece::Whole,
        });
    } else if (above && fits(&over)) || (below && fits(&under)) {
        let body = take(units, if above { &over } else { &under });
        let ink = extent(&body).map_or(*bar, |ink| join(ink, *bar));
        let line = main_line(&body);
        let body = row(body, 1);
        units.push(Unit {
            node: if above {
                Node::Under(body)
            } else {
                Node::Over(body)
            },
            ink,
            x: bar[0],
            end: bar[2],
            place: line.map_or(Place::Axis(middle), |(_, base)| Place::Base(base)),
            size: line.map_or(1.0, |(size, _)| size),
            piece: Piece::Whole,
        });
    }
}

/// The size and the baseline of the line that a formula stands on.
fn main_line(units: &[Unit]) -> Option<(f32, f32)> {
    let on_line = |u: &&Unit| matches!(u.place, Place::Base(_)) && u.class() != Class::Accent;
    let size = units
        .iter()
        .filter(on_line)
        .map(|u| u.size)
        .fold(0.0, f32::max);
    if size <= 0.0 {
        let first = units.iter().min_by(|a, b| a.x.total_cmp(&b.x))?;
        return Some((first.size, first.level(first.size)));
    }
    let large = units
        .iter()
        .filter(on_line)
        .filter(|u| u.size > 0.88 * size);
    let mut lines: Vec<(f32, f32, f32)> = Vec::new();
    for unit in large {
        let (base, wide) = (unit.level(size), (unit.end - unit.x).max(0.01));
        let known = lines
            .iter_mut()
            .find(|line| (line.0 - base).abs() < 0.08 * size);
        match known {
            Some(line) => (line.1, line.2) = (line.1 + wide, line.2.min(unit.x)),
            None => lines.push((base, wide, unit.x)),
        }
    }
    // A bracket or a sign that is centred on the axis of a line speaks for it.
    for unit in units.iter().filter(|u| matches!(u.place, Place::Axis(_))) {
        let level = unit.level(size);
        if let Some(line) = lines
            .iter_mut()
            .find(|line| (line.0 - level).abs() < 0.12 * size)
        {
            (line.1, line.2) = (line.1 + unit.end - unit.x, line.2.min(unit.x));
        }
    }
    let most = lines.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
    // Scripts of the smallest size are as large as their letter.
    let first = lines.iter().copied().min_by(|a, b| a.2.total_cmp(&b.2))?;
    let near = (most.0 - first.0).abs() < 0.8 * size;
    Some((
        size,
        if near && most.1 < 3.0 * first.1 {
            first.0
        } else {
            most.0
        },
    ))
}

/// Read one line with its scripts and limits.
pub(super) fn row(mut units: Vec<Unit>, depth: usize) -> Row {
    if units.len() < 2 || depth > DEPTH {
        units.sort_by(|a, b| a.x.total_cmp(&b.x));
        for unit in &mut units {
            if let Node::Sign(sign) = &mut unit.node {
                sign.alphabet = variable(sign.alphabet);
            }
        }
        return units;
    }
    if depth > 0 {
        if let Some(stack) = stack(&mut units, depth) {
            return vec![stack];
        }
    }
    grids(&mut units, depth);
    accents(&mut units, depth);
    let Some((size, base)) = main_line(&units) else {
        return units;
    };
    let on_line = |u: &Unit| {
        let off = (u.level(size) - base).abs();
        match u.place {
            Place::Base(_) => off < 0.08 * size && u.size > 0.86 * size,
            Place::Axis(_) => off < 0.16 * size,
        }
    };
    let main: Vec<bool> = units.iter().map(on_line).collect();
    let mut line = take(&mut units, &main);
    line.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut rest = units;
    rest.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut line = signs(names(line, size), size);
    limits(&mut line, &mut rest, size, depth);
    scripts(line, rest, size, base, depth)
}

/// Lines of small signs over each other, as under a sum with two conditions.
fn stack(units: &mut Vec<Unit>, depth: usize) -> Option<Unit> {
    let size = units.iter().map(|u| u.size).fold(0.0, f32::max);
    let full = |u: &&Unit| u.size > 0.88 * size && u.class() != Class::Accent;
    let mut lines: Vec<(f32, f32, f32)> = Vec::new();
    for unit in units.iter().filter(full) {
        let level = unit.level(size);
        match lines
            .iter_mut()
            .find(|line| (line.0 - level).abs() < 0.25 * size)
        {
            Some(line) => (line.1, line.2) = (line.1.min(unit.x), line.2.max(unit.end)),
            None => lines.push((level, unit.x, unit.end)),
        }
    }
    lines.sort_by(|a, b| b.0.total_cmp(&a.0));
    let stacked = |pair: &[(f32, f32, f32)]| {
        let (a, b) = (pair[0], pair[1]);
        let way = a.0 - b.0;
        let middle = ((a.1 + a.2) - (b.1 + b.2)).abs() / 2.0;
        way > 0.75 * size
            && way < 2.0 * size
            && (middle < 0.4 * size || (a.1 - b.1).abs() < 0.2 * size)
    };
    if lines.len() < 2 || !lines.windows(2).all(stacked) {
        return None;
    }
    let ink = extent(units)?;
    let mut rows: Vec<Row> = lines.iter().map(|_| Vec::new()).collect();
    for unit in units.drain(..) {
        let off = |line: &(f32, f32, f32)| (line.0 - unit.level(size)).abs();
        let near = (0..lines.len()).min_by(|&a, &b| off(&lines[a]).total_cmp(&off(&lines[b])))?;
        rows[near].push(unit);
    }
    Some(Unit {
        node: Node::Grid {
            open: String::new(),
            close: String::new(),
            rows: rows
                .into_iter()
                .map(|cell| vec![row(cell, depth + 1)])
                .collect(),
        },
        ink,
        x: ink[0],
        end: ink[2],
        place: Place::Axis((ink[1] + ink[3]) / 2.0),
        size,
        piece: Piece::Whole,
    })
}

/// Letters of a text font that stand together are a name.
fn names(line: Row, size: f32) -> Row {
    let upright = |unit: &Unit| match &unit.node {
        Node::Sign(sign) if sign.class == Class::Letter => {
            let plain = !sign.latex.starts_with('\\');
            use Alphabet::*;
            let text = matches!(
                sign.alphabet,
                Roman | Bold | TextItalic | TextBoldItalic | Word | Sans | Mono
            );
            (plain && text).then_some(sign.alphabet)
        }
        _ => None,
    };
    let mut out: Row = Vec::new();
    for unit in line {
        let alphabet = upright(&unit);
        if let (Some(alphabet), Some(last)) = (alphabet, out.last_mut()) {
            let gap = unit.x - last.end;
            let same = match &last.node {
                Node::Name(_, other) => *other == alphabet,
                _ => upright(last) == Some(alphabet),
            };
            if same && gap < 0.1 * size && gap > -0.2 * size {
                let mut text = match &last.node {
                    Node::Name(text, _) => text.clone(),
                    _ => last.latex().to_owned(),
                };
                text.push_str(unit.latex());
                last.node = Node::Name(text, alphabet);
                last.ink = join(last.ink, unit.ink);
                last.end = unit.end;
                continue;
            }
        }
        out.push(unit);
    }
    // Where the letters of formulas come from the slanted font of the text,
    // one or two of them are variables and no word.
    for unit in &mut out {
        let Node::Name(text, alphabet) = &unit.node else {
            if let Node::Sign(sign) = &mut unit.node {
                sign.alphabet = variable(sign.alphabet);
            }
            continue;
        };
        if text.chars().count() < 3 && variable(*alphabet) != *alphabet {
            unit.node = Node::Sign(Sign {
                latex: text.clone(),
                class: Class::Letter,
                alphabet: variable(*alphabet),
            });
        }
    }
    // "lim sup" and "lim inf" are one name.
    let mut at = 0;
    while at + 1 < out.len() {
        let gap = out[at + 1].x - out[at].end;
        let name = |unit: &Unit| match &unit.node {
            Node::Name(text, _) => text.clone(),
            _ => String::new(),
        };
        let both = [name(&out[at]), name(&out[at + 1])].concat();
        let known = matches!(both.as_str(), "limsup" | "liminf" | "argmax" | "argmin");
        if known && gap < 0.35 * size {
            let next = out.remove(at + 1);
            let first = &mut out[at];
            if let Node::Name(text, _) = &mut first.node {
                *text = both;
            }
            first.ink = join(first.ink, next.ink);
            first.end = next.end;
        }
        at += 1;
    }
    out
}

fn variable(alphabet: Alphabet) -> Alphabet {
    match alphabet {
        Alphabet::TextItalic => Alphabet::Italic,
        Alphabet::TextBoldItalic => Alphabet::BoldItalic,
        other => other,
    }
}

/// Signs that TeX makes of two or three others.
fn signs(line: Row, size: f32) -> Row {
    let mut out: Row = Vec::new();
    for unit in line {
        let Some(last) = out.last_mut() else {
            out.push(unit);
            continue;
        };
        let gap = unit.x - last.end;
        let over = gap < -0.08 * size;
        let near = gap < 0.02 * size;
        let new = match (last.latex(), unit.latex()) {
            ("\\not", "=") => Some("\\neq"),
            ("\\not", "\\in") => Some("\\notin"),
            ("\\mapstochar", "\\rightarrow") | ("\\rightarrow", "\\mapstochar") => Some("\\mapsto"),
            ("\\mapstochar", "-" | "\\longrightarrow") => Some("\\longmapsto"),
            ("\\longmapsto", "\\rightarrow" | "-") if near => Some("\\longmapsto"),
            // The shaft of a long arrow comes in pieces.
            ("-", "-") if over => Some("-"),
            ("-", "\\rightarrow") if over => Some("\\longrightarrow"),
            ("\\longrightarrow", "\\rightarrow") if over => Some("\\longrightarrow"),
            ("\\leftarrow", "-") if over => Some("\\longleftarrow"),
            ("\\leftarrow", "\\rightarrow") if over => Some("\\longleftrightarrow"),
            ("=", "\\Rightarrow") if over => Some("\\Longrightarrow"),
            ("\\Leftarrow", "=") if over => Some("\\Longleftarrow"),
            ("\\Leftarrow", "\\Rightarrow") if over => Some("\\Longleftrightarrow"),
            ("\\lhook", "\\rightarrow") if near => Some("\\hookrightarrow"),
            ("\\leftarrow" | "\\longleftarrow", "\\rhook") if near => Some("\\hookleftarrow"),
            // No reader of LaTeX has a name for the long ones.
            ("\\lhook", "-") if near => Some("\\hookrightarrow"),
            ("\\hookrightarrow", "\\rightarrow") if over => Some("\\hookrightarrow"),
            ("|", "=") if over => Some("\\models"),
            ("\\triangleright", "\\triangleleft") if over => Some("\\bowtie"),
            // A stroke through the sign of an element.
            ("/", "\\in") | ("\\in", "/") if gap < -0.3 * size => Some("\\notin"),
            ("/", "=") | ("=", "/") if gap < -0.3 * size => Some("\\neq"),
            ("\\rightharpoonup", "\\leftharpoondown")
            | ("\\leftharpoondown", "\\rightharpoonup")
                if gap < -0.3 * size =>
            {
                Some("\\rightleftharpoons")
            }
            ("\\int", "\\int") if gap < 0.0 => Some("\\iint"),
            ("\\iint", "\\int") if gap < 0.0 => Some("\\iiint"),
            _ => None,
        };
        let new = match new {
            Some(new) => Some(new.to_owned()),
            None if last.latex() == "\\not" && unit.x < last.end + 0.3 * size => {
                match unit.latex() {
                    "" => None,
                    latex => Some(format!(
                        "\\not{}{latex}",
                        if latex.starts_with('\\') { "" } else { " " }
                    )),
                }
            }
            None => None,
        };
        match (new, &mut last.node) {
            (Some(new), Node::Sign(sign)) => {
                sign.latex = new;
                if sign.class != Class::Large {
                    sign.class = Class::Relation;
                }
                last.ink = join(last.ink, unit.ink);
                last.end = unit.end.max(last.end);
            }
            _ => out.push(unit),
        }
        // The first piece of the shaft may only touch the next one.
        while let [.., shaft, arrow] = &out[..] {
            let whole = shaft.latex() == "-" && arrow.latex() == "\\longrightarrow";
            if !whole || arrow.x - shaft.end > 0.02 * size {
                break;
            }
            let (x, ink) = (shaft.x, shaft.ink);
            out.remove(out.len() - 2);
            if let Some(arrow) = out.last_mut() {
                (arrow.x, arrow.ink) = (x, join(arrow.ink, ink));
            }
        }
    }
    dots(out, size)
}

/// Three dots in a row are one sign.
fn dots(line: Row, size: f32) -> Row {
    let mut out: Row = Vec::new();
    for unit in line {
        let dot = unit.latex().to_owned();
        if matches!(dot.as_str(), "." | "\\cdot") && out.len() >= 2 {
            let (a, b) = (&out[out.len() - 2], &out[out.len() - 1]);
            let (first, second) = (b.x - a.x, unit.x - b.x);
            let even = (first - second).abs() < 0.08 * size && second < 0.75 * size;
            if a.latex() == dot && b.latex() == dot && even {
                out.pop();
                if let Some(first) = out.last_mut() {
                    if let Node::Sign(sign) = &mut first.node {
                        sign.latex = if dot == "." { "\\ldots" } else { "\\cdots" }.into();
                        sign.class = Class::Ordinary;
                    }
                    first.ink = join(first.ink, unit.ink);
                    first.end = unit.end;
                }
                continue;
            }
        }
        out.push(unit);
    }
    out
}

/// Accents go to the letters below them.
fn accents(units: &mut Vec<Unit>, depth: usize) {
    let is_accent = |u: &Unit| u.class() == Class::Accent && matches!(u.node, Node::Sign(_));
    let count = units.iter().filter(|u| is_accent(u)).count();
    // Those over nothing stay in the row, and LaTeX has no command for them.
    let mut alone = Vec::new();
    for _ in 0..count.min(200) {
        // The lowest one first: it may have another one on it.
        let lowest = (0..units.len()).filter(|&i| is_accent(&units[i]));
        let lowest = lowest.min_by(|&a, &b| units[a].ink[1].total_cmp(&units[b].ink[1]));
        let Some(at) = lowest else { break };
        let accent = units.remove(at);
        let (size, ink) = (accent.size, accent.ink);
        let latex = accent.latex().to_owned();
        let wide = matches!(latex.as_str(), "\\widehat" | "\\widetilde");
        let below = |u: &Unit| {
            let gap = ink[1] - u.ink[3];
            !is_accent(u) && u.size < 1.3 * size && gap > -0.35 * size && gap < 0.45 * size
        };
        let mut marked = vec![false; units.len()];
        if wide {
            for (mark, u) in marked.iter_mut().zip(units.iter()) {
                let (x, slack) = (u.middle(), 0.08 * size);
                let low = u.ink[3] < ink[3] && ink[1] - u.ink[3] < 1.0 * size;
                *mark = low && !is_accent(u) && x > ink[0] - slack && x < ink[2] + slack;
            }
            indexed(units, &mut marked, (ink[0] + ink[2]) / 2.0);
            whole(units, &mut marked);
        }
        if !marked.contains(&true) {
            let off = |u: &Unit| (u.middle() - (ink[0] + ink[2]) / 2.0).abs();
            let best = (0..units.len())
                .filter(|&i| below(&units[i]) && units[i].size > 0.8 * size)
                .filter(|&i| {
                    let u = &units[i];
                    let half = ((u.ink[2] - u.ink[0]) / 2.0).max(0.12 * size);
                    off(u) < half + 0.2 * size
                })
                .min_by(|&a, &b| off(&units[a]).total_cmp(&off(&units[b])));
            match best {
                Some(best) => marked[best] = true,
                None => {
                    // A stroke through the letter h.
                    let through = units.iter_mut().find(|u| {
                        u.latex() == "h" && u.ink[0] - ink[2] < 0.0 && ink[0] - u.ink[2] < 0.0
                    });
                    match (through.map(|letter| &mut letter.node), latex.as_str()) {
                        (Some(Node::Sign(sign)), "\\bar") => sign.latex = "\\hbar".into(),
                        _ => alone.push(accent),
                    }
                    continue;
                }
            }
        }
        let body = take(units, &marked);
        let (Some(under), Some(line)) = (extent(&body), main_line(&body)) else {
            continue;
        };
        let x = body.iter().map(|u| u.x).fold(f32::MAX, f32::min);
        let end = body.iter().map(|u| u.end).fold(f32::MIN, f32::max);
        units.push(Unit {
            node: Node::Accent(latex, row(body, depth + 1)),
            ink: join(under, ink),
            x,
            end,
            place: Place::Base(line.1),
            size: line.0,
            piece: Piece::Whole,
        });
    }
    units.append(&mut alone);
}

/// A wide accent does not cover the comma behind its letter, nor a bracket or a
/// bar without its partner.
fn whole(units: &[Unit], marked: &mut [bool]) {
    let mut under: Vec<usize> = (0..units.len()).filter(|&i| marked[i]).collect();
    under.sort_by(|&a, &b| units[a].x.total_cmp(&units[b].x));
    let bar = |i: usize| matches!(units[i].latex(), "|" | "\\|");
    let count = |of: &dyn Fn(usize) -> bool| under.iter().filter(|&&i| of(i)).count();
    let brackets =
        count(&|i| units[i].class() == Class::Open) == count(&|i| units[i].class() == Class::Close);
    let bars = count(&bar) % 2 == 0;
    let edge = |i: usize| match units[i].class() {
        Class::Punctuation => true,
        Class::Open | Class::Close => !brackets,
        _ => bar(i) && !bars,
    };
    let from = under.iter().take_while(|&&i| edge(i)).count();
    let to = under.len() - under.iter().rev().take_while(|&&i| edge(i)).count();
    if from < to {
        under[..from]
            .iter()
            .chain(&under[to..])
            .for_each(|&i| marked[i] = false);
    }
}

/// A wide accent stands over a letter, or over the letter with its index: over
/// the one whose middle it has. Over a single letter it is moved a little to the
/// right, as the letter leans.
fn indexed(units: &[Unit], marked: &mut [bool], middle: f32) {
    let body = || {
        units
            .iter()
            .zip(marked.iter())
            .filter(|(_, mark)| **mark)
            .map(|(u, _)| u)
    };
    let size = body().map(|u| u.size).fold(0.0, f32::max);
    let index = |u: &Unit| u.size < 0.86 * size;
    let x = body().map(|u| u.x).fold(f32::MAX, f32::min);
    let end = |all: bool| {
        body()
            .filter(|u| all || !index(u))
            .map(|u| u.end)
            .fold(f32::MIN, f32::max)
    };
    let (whole, letters) = (end(true), end(false));
    if whole <= letters || letters <= x {
        return;
    }
    let single = body().filter(|u| !index(u)).count() == 1;
    let lean = if single { 0.17 * size } else { 0.0 };
    let off = middle - (x + letters) / 2.0;
    let alone = (off - off.clamp(0.0, lean)).abs();
    if alone < (middle - (x + whole) / 2.0).abs() {
        for (mark, u) in marked.iter_mut().zip(units) {
            *mark &= !index(u);
        }
    }
}

/// What stands centred over or under a sign, without a part beside it.
fn limits(line: &mut Row, rest: &mut Vec<Unit>, size: f32, depth: usize) {
    if rest.is_empty() {
        return;
    }
    for at in 0..line.len() {
        let from = if at > 0 { line[at - 1].end } else { f32::MIN };
        let to = line.get(at + 1).map_or(f32::MAX, |next| next.x);
        let sign = &line[at];
        let middle = (sign.x.min(sign.ink[0]) + sign.end.max(sign.ink[2])) / 2.0;
        let mut found = [Row::new(), Row::new()];
        for (side, found) in found.iter_mut().enumerate() {
            let apart = |u: &Unit| match side {
                0 => u.ink[3] <= sign.ink[1] + 0.12 * size,
                _ => u.ink[1] >= sign.ink[3] - 0.12 * size,
            };
            let mut near: Vec<usize> = (0..rest.len())
                .filter(|&i| {
                    let x = rest[i].middle();
                    apart(&rest[i]) && x > from - 0.1 * size && x < to + 0.1 * size
                })
                .collect();
            // What hangs together around the middle.
            let first = near.iter().position(|&i| {
                rest[i].x <= middle + 0.15 * size && rest[i].end >= middle - 0.15 * size
            });
            let Some(first) = first else { continue };
            let (mut low, mut high) = (first, first);
            let (mut left, mut right) = (rest[near[first]].x, rest[near[first]].end);
            while low > 0 && left - rest[near[low - 1]].end < 0.45 * size {
                low -= 1;
                left = left.min(rest[near[low]].x);
            }
            while high + 1 < near.len() && rest[near[high + 1]].x - right < 0.45 * size {
                high += 1;
                right = right.max(rest[near[high]].end);
            }
            let slack = match sign.class() {
                Class::Large => 0.35,
                _ if matches!(sign.node, Node::Brace(..)) => 0.35,
                _ => 0.2,
            };
            if ((left + right) / 2.0 - middle).abs() > slack * size {
                continue;
            }
            near = near[low..=high].to_vec();
            let mut marked = vec![false; rest.len()];
            near.iter().for_each(|&i| marked[i] = true);
            *found = take(rest, &marked);
        }
        let [sub, sup] = found;
        if sub.is_empty() && sup.is_empty() {
            continue;
        }
        // Some signs are made of two that stand on each other.
        let made = match (line[at].latex(), sub.as_slice(), sup.as_slice()) {
            ("=", [], [over]) if over.size > 0.9 * size => match over.latex() {
                "\\sim" => Some("\\cong"),
                "." => Some("\\doteq"),
                _ => None,
            },
            ("\\sim", [under], []) if under.size > 0.9 * size && under.latex() == "=" => {
                Some("\\cong")
            }
            _ => None,
        };
        if let (Some(made), Node::Sign(sign)) = (made, &mut line[at].node) {
            sign.latex = made.to_owned();
            for part in sub.iter().chain(&sup) {
                line[at].ink = join(line[at].ink, part.ink);
            }
            continue;
        }
        let ink = [&sub[..], &sup[..]].concat_extent(line[at].ink);
        let blank = Unit {
            node: Node::Name(String::new(), Alphabet::Roman),
            ink,
            ..copy_place(&line[at])
        };
        let base = std::mem::replace(&mut line[at], blank);
        line[at].node = Node::Script {
            base: Some(Box::new(base)),
            sub: row(sub, depth + 1),
            sup: row(sup, depth + 1),
            limits: true,
        };
    }
}

trait Extents {
    fn concat_extent(&self, first: Box4) -> Box4;
}

impl Extents for [&[Unit]; 2] {
    fn concat_extent(&self, first: Box4) -> Box4 {
        self.iter()
            .filter_map(|part| extent(part))
            .fold(first, join)
    }
}

fn copy_place(unit: &Unit) -> Unit {
    Unit {
        node: Node::Name(String::new(), Alphabet::Roman),
        ink: unit.ink,
        x: unit.x,
        end: unit.end,
        place: unit.place,
        size: unit.size,
        piece: Piece::Whole,
    }
}

/// Smaller signs after a letter, over or under its line, are its scripts.
fn scripts(line: Row, rest: Vec<Unit>, size: f32, base: f32, depth: usize) -> Row {
    if rest.is_empty() {
        return line;
    }
    let ends: Vec<f32> = line.iter().map(|u| u.end).collect();
    // The scripts of the sign before each place, from the beginning on.
    let mut slots: Vec<Vec<Unit>> = (0..=line.len()).map(|_| Vec::new()).collect();
    for unit in rest {
        let slot = ends.partition_point(|end| *end <= unit.x + 0.2 * size);
        slots[slot].push(unit);
    }
    let mut out: Row = Vec::new();
    let mut slots = slots.into_iter();
    let first = slots.next().unwrap_or_default();
    let mut line = line.into_iter().peekable();
    let start = line.peek().map_or(f32::MAX, |unit| unit.x);
    if !first.is_empty() {
        out.push(attach(None, first, size, base, start, depth));
    }
    while let Some(unit) = line.next() {
        let next = line.peek().map_or(f32::MAX, |unit| unit.x);
        let own = slots.next().unwrap_or_default();
        let Some(gap) = own.first().map(|first| first.x - unit.end) else {
            out.push(unit);
            continue;
        };
        // After a space they belong to what follows.
        let loose = matches!(
            unit.class(),
            Class::Relation | Class::Binary | Class::Open | Class::Punctuation
        );
        if loose && gap > 0.13 * size {
            out.push(unit);
            out.push(attach(None, own, size, base, next, depth));
        } else {
            out.push(attach(Some(unit), own, size, base, next, depth));
        }
    }
    out
}

/// Whether a script stands over the middle of its line.
fn raised(unit: &Unit, size: f32, base: f32) -> bool {
    match unit.place {
        Place::Base(y) => y > base,
        Place::Axis(y) => y > base + AXIS * size,
    }
}

fn attach(
    unit: Option<Unit>,
    own: Vec<Unit>,
    size: f32,
    base: f32,
    next: f32,
    depth: usize,
) -> Unit {
    let large = own
        .iter()
        .filter(|u| matches!(u.place, Place::Base(_)))
        .map(|u| u.size)
        .fold(0.0, f32::max);
    // Under and over the line. A script of a script goes with its own letter.
    let mut parts: [Row; 2] = [Vec::new(), Vec::new()];
    for part in own {
        let mut side = usize::from(raised(&part, size, base));
        if part.size < 0.92 * large && matches!(part.place, Place::Base(_)) {
            let gap = |row: &Row| {
                let last = row.iter().rev().find(|u| u.size > 0.92 * large)?;
                // An upper index in a smaller font stands higher than that.
                let up = (part.level(part.size) - last.level(last.size)) / last.size;
                (-0.5..0.7)
                    .contains(&up)
                    .then_some((part.x - last.end).abs())
            };
            side = match (gap(&parts[0]), gap(&parts[1])) {
                (Some(a), Some(b)) if (a - b).abs() > 0.05 * size => usize::from(b < a),
                (Some(_), None) => 0,
                (None, Some(_)) => 1,
                _ => side,
            };
        }
        parts[side].push(part);
    }
    let mut ink: Option<Box4> = unit.as_ref().map(|unit| unit.ink);
    let mut end = unit.as_ref().map_or(f32::MIN, |unit| unit.end);
    for part in parts.iter().flatten() {
        ink = Some(ink.map_or(part.ink, |ink| join(ink, part.ink)));
        end = end.max(part.end);
    }
    let x = unit.as_ref().map(|unit| unit.x);
    let first = parts.iter().flatten().map(|u| u.x).fold(f32::MAX, f32::min);
    let [sub, sup] = parts;
    let place = unit.as_ref().map_or(Place::Base(base), |unit| unit.place);
    // Indices of a tensor stand one after the other.
    let lean = unit
        .as_ref()
        .map_or(f32::MIN, |unit| unit.end.max(unit.ink[2]));
    let begin = |row: &Row| row.iter().map(|u| u.x).fold(f32::MAX, f32::min);
    let finish = |row: &Row| row.iter().map(|u| u.end).fold(f32::MIN, f32::max);
    let after = |first: &Row, second: &Row| {
        let both = unit.is_some() && !first.is_empty() && !second.is_empty();
        both && begin(second) > finish(first) - 0.02 * size && begin(second) > lean + 0.15 * size
    };
    let (sub_late, sup_late) = (after(&sup, &sub), after(&sub, &sup));
    if sub_late || sup_late {
        let (x, x1) = (x.unwrap_or(first), end.min(next.max(x.unwrap_or(first))));
        let ink = ink.unwrap_or([first, base, first, base]);
        let shell = |node: Node| Unit {
            node,
            ink,
            x,
            end: x1,
            place,
            size,
            piece: Piece::Whole,
        };
        let (sub, sup) = (row(sub, depth + 1), row(sup, depth + 1));
        let (first, second) = match sub_late {
            true => ((Row::new(), sup), (sub, Row::new())),
            false => ((sub, Row::new()), (Row::new(), sup)),
        };
        let inner = shell(Node::Script {
            base: unit.map(Box::new),
            sub: first.0,
            sup: first.1,
            limits: false,
        });
        return shell(Node::Script {
            base: Some(Box::new(inner)),
            sub: second.0,
            sup: second.1,
            limits: false,
        });
    }
    Unit {
        node: Node::Script {
            base: unit.map(Box::new),
            sub: row(sub, depth + 1),
            sup: row(sup, depth + 1),
            limits: false,
        },
        ink: ink.unwrap_or([first, base, first, base]),
        x: x.unwrap_or(first),
        end: end.min(next.max(x.unwrap_or(first))),
        place,
        size,
        piece: Piece::Whole,
    }
}

/// Tall brackets around several rows hold a matrix, one brace holds cases.
fn grids(units: &mut Vec<Unit>, depth: usize) {
    let mut tried = 0;
    let mut open: Vec<usize> = Vec::new();
    units.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut at = 0;
    while at < units.len() && tried < 100 {
        let unit = &units[at];
        if !unit.tall() {
            at += 1;
            continue;
        }
        let even = |i: usize| {
            let (a, b) = (&units[i], unit);
            let slack = 0.3 * b.size;
            (a.ink[1] - b.ink[1]).abs() < slack && (a.ink[3] - b.ink[3]).abs() < slack
        };
        let bar = unit.class() == Class::Ordinary;
        let pair = open.iter().rposition(|&i| {
            let other = units[i].class();
            even(i)
                && if bar {
                    other == Class::Ordinary || other == Class::Open
                } else {
                    unit.class() == Class::Close
                }
        });
        match pair {
            Some(pair) => {
                let from = open[pair];
                open.truncate(pair);
                tried += 1;
                if let Some(next) = grid(units, from, Some(at), depth) {
                    at = next;
                    continue;
                }
            }
            None if unit.class() != Class::Close => open.push(at),
            None => {}
        }
        at += 1;
    }
    // A brace that nothing closes.
    for from in open.into_iter().rev() {
        if units
            .get(from)
            .is_some_and(|u| u.latex() == "\\{" && u.tall())
        {
            grid(units, from, None, depth);
        }
    }
}

/// Read what is between two brackets as rows, if it has several. Gives the
/// place after them.
fn grid(units: &mut Vec<Unit>, from: usize, to: Option<usize>, depth: usize) -> Option<usize> {
    let mut last = to.unwrap_or(units.len());
    let (low, high) = (units[from].ink[1], units[from].ink[3]);
    let slack = 0.4 * units[from].size;
    if to.is_none() {
        // The rows after an open brace begin beside it. The first sign on
        // another line, after some room, is no part of them.
        let brace = &units[from];
        let (size, end) = (brace.size, brace.end);
        let full = |u: &Unit| {
            matches!(u.place, Place::Base(_)) && u.size > 0.88 * size && u.class() != Class::Accent
        };
        let first = units[from + 1..]
            .iter()
            .filter(|u| full(u) && u.x < end + 0.8 * size);
        let levels: Vec<f32> = first.map(|u| u.level(size)).collect();
        let mut reach = end;
        for (at, unit) in units.iter().enumerate().skip(from + 1) {
            let known = levels
                .iter()
                .any(|level| (level - unit.level(size)).abs() < 0.3 * size);
            if full(unit) && !known && unit.x > reach + 0.3 * size {
                last = at;
                break;
            }
            reach = reach.max(unit.end);
        }
    }
    let holds = |u: &Unit| {
        let y = (u.ink[1] + u.ink[3]) / 2.0;
        y > low - slack && y < high + slack
    };
    let inner = &units[from + 1..last];
    let size = inner
        .iter()
        .filter(|u| matches!(u.place, Place::Base(_)) && holds(u))
        .map(|u| u.size)
        .fold(0.0, f32::max);
    let mut bases: Vec<f32> = inner
        .iter()
        .filter(|u| holds(u) && u.class() != Class::Accent && u.size > 0.88 * size)
        .map(|u| u.level(size))
        .collect();
    bases.sort_by(|a, b| b.total_cmp(a));
    let mut lines: Vec<(f32, usize)> = Vec::new();
    for base in bases {
        match lines.last_mut() {
            Some((line, count)) if *line - base < 0.3 * size => *count += 1,
            _ => lines.push((base, 1)),
        }
    }
    let apart = lines
        .windows(2)
        .map(|w| w[0].0 - w[1].0)
        .fold(f32::MAX, f32::min);
    if lines.len() < 2 || apart < 0.8 * size {
        return None;
    }
    let marked: Vec<bool> = (0..units.len())
        .map(|i| i == from || Some(i) == to || (i > from && i < last && holds(&units[i])))
        .collect();
    let next = units[..last].len() + 1 - marked.iter().filter(|m| **m).count();
    let mut parts = take(units, &marked);
    let close = to.and_then(|_| parts.pop());
    let open = parts.remove(0);
    let mut rows: Vec<Row> = lines.iter().map(|_| Vec::new()).collect();
    for part in parts {
        let level = part.level(size);
        let off = |line: &(f32, usize)| (line.0 - level).abs();
        let row = (0..lines.len()).min_by(|&a, &b| off(&lines[a]).total_cmp(&off(&lines[b])));
        rows[row.unwrap_or(0)].push(part);
    }
    // The columns: where no row has a sign.
    let mut spans: Vec<(f32, f32)> = rows
        .iter()
        .flatten()
        .map(|u| (u.x.min(u.ink[0]), u.end.max(u.ink[2])))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut walls = Vec::new();
    let mut reach = f32::MAX;
    for (start, end) in spans {
        if reach < f32::MAX && start - reach > 0.3 * size {
            // Words of a text stand nearly as far apart as narrow columns.
            let word = |u: &Unit| {
                use Alphabet::*;
                let text = |sign: &Sign| {
                    sign.class == Class::Letter
                        && matches!(sign.alphabet, Roman | TextItalic | Word | Bold)
                };
                matches!(&u.node, Node::Sign(sign) if text(sign) || sign.class == Class::Punctuation)
            };
            let wall = (start + reach) / 2.0;
            let words = rows.iter().any(|row| {
                let left = row
                    .iter()
                    .filter(|u| u.x < wall)
                    .max_by(|a, b| a.x.total_cmp(&b.x));
                left.is_some_and(word)
            });
            if start - reach > 0.62 * size || (!words && close.is_some()) {
                walls.push(wall);
            }
        }
        reach = if reach == f32::MAX {
            end
        } else {
            reach.max(end)
        };
    }
    let ink = rows
        .iter()
        .filter_map(|row| extent(row))
        .fold(open.ink, join);
    let ink = close.as_ref().map_or(ink, |close| join(ink, close.ink));
    let end = close.as_ref().map_or(ink[2], |close| close.end);
    let latex = |unit: &Unit| unit.latex().to_owned();
    let (left, right) = (latex(&open), close.as_ref().map(latex).unwrap_or_default());
    // TeX puts the two parts of a binomial coefficient at places of their own.
    let binomial = lines.len() == 2 && walls.is_empty() && left == "(" && right == ")" && {
        let is = |size: f32, up: f32, down: f32| {
            let base = open.level(size);
            let near = |way: f32, want: f32| (way / size - want).abs() < 0.035;
            near(lines[0].0 - base, up) && near(base - lines[1].0, down)
        };
        is(size, 0.677, 0.686) || (size < 0.85 * open.size && is(open.size, 0.444, 0.345))
    };
    let rows: Vec<Vec<Row>> = rows
        .into_iter()
        .map(|cells| {
            let mut out: Vec<Row> = (0..=walls.len()).map(|_| Vec::new()).collect();
            for unit in cells {
                let x = unit.middle();
                out[walls.partition_point(|wall| *wall < x)].push(unit);
            }
            out.into_iter().map(|cell| row(cell, depth + 1)).collect()
        })
        .collect();
    let node = if binomial {
        let mut rows = rows.into_iter().map(|mut cells| cells.remove(0));
        let (over, under) = (rows.next()?, rows.next()?);
        Node::Fraction(over, under, false)
    } else {
        Node::Grid {
            open: left,
            close: right,
            rows,
        }
    };
    let place = from.min(units.len());
    units.insert(
        place,
        Unit {
            node,
            ink,
            x: open.x,
            end,
            place: open.place,
            size: open.size,
            piece: Piece::Whole,
        },
    );
    Some(next.max(place + 1))
}

/// Whether a name is one of a function that LaTeX knows.
pub(super) fn is_function(name: &str) -> bool {
    FUNCTIONS.contains(&name)
}
