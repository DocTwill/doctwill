//! The order in which one reads the things on a slide.
//!
//! A slide lists its shapes in the order in which they were drawn. Many authors set that order on
//! purpose, because a screen reader follows it. It stands unless the places of two shapes contradict it:
//! the later one is above the earlier one in its column, or left of it in its row, be it by their frames
//! or by what one sees of them. Then the things are read by their places. Free lanes cut the slide into
//! rows and columns. Rows with the same columns are read column by column, if the lanes between the
//! columns are at least as wide as the gaps within them. What lies on a larger thing is read with it.
//!
//! Places count from the side where one begins to read. Where that is the right one, they come as in a
//! mirror.
use crate::pdf_evidence::right_to_left;
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::char::is_combining_mark;

/// How many things may be looked at for a slide: twice the most that one of 45,816 slides needs.
const WORK: usize = 300_000;
/// The shares of its length by which a thing is narrowed on both sides until a lane is free.
const STEPS: [f64; 9] = [0.0, 0.05, 0.1, 0.15, 0.2, 0.25, 0.3, 0.35, 0.4];
/// How far things that follow each other in a column may overlap, as a share of the height of the slide.
/// The letters of a line do not fill its height.
const ROWS: f64 = 0.02;
/// The same for things side by side, as a share of the width.
const COLUMNS: f64 = 0.002;
/// What is left after this many cuts within one another is read from the top.
const DEEP: usize = 64;

/// Something on a slide: a text, a picture, a table, or a group of them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Thing {
    /// The left, top, right and bottom of its frame.
    pub frame: [f64; 4],
    /// The same of what one sees of it. The frame of a text can be much larger than the text.
    pub seen: [f64; 4],
    /// The same of its letters, whether one sees the frame around them or not.
    pub letters: [f64; 4],
    /// Whether one sees its frame.
    pub framed: bool,
    pub words: bool,
    /// Whether it is a picture or a chart, of which a slide shows several in rows.
    pub picture: bool,
    pub title: bool,
}

impl Thing {
    /// Both as one.
    fn with(&self, other: &Self) -> Self {
        let around = |[a, b, c, d]: [f64; 4], [p, q, r, s]: [f64; 4]| {
            [a.min(p), b.min(q), c.max(r), d.max(s)]
        };
        Self {
            frame: around(self.frame, other.frame),
            seen: around(self.seen, other.seen),
            letters: around(self.letters, other.letters),
            framed: self.framed || other.framed,
            words: self.words || other.words,
            picture: self.picture && other.picture,
            title: self.title || other.title,
        }
    }

    /// Whether at least half of it lies on a larger one.
    fn upon(&self, other: &Self) -> bool {
        let own = area(self.seen);
        area(other.seen) > own && 2.0 * shared(self.seen, other.seen) >= own.max(1.0)
    }
}

/// The side from which one reads a slide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Side {
    Left,
    Right,
    /// Nobody can tell, so the order of the file stands.
    Unsure,
}

/// The letters of a slide.
#[derive(Default)]
pub(crate) struct Letters {
    right: usize,
    /// Letters from the left in paragraphs that call themselves ones from the right.
    said: usize,
    left: usize,
}

impl Letters {
    /// Count those of a text. `upright` lines follow one another from the right. `says` is the word of the
    /// paragraph.
    pub fn count(&mut self, text: impl Iterator<Item = char>, upright: bool, says: bool) {
        // The vowels of a verse of the Quran are signs on its letters.
        for letter in text.filter(|own| own.is_alphabetic() && !is_combining_mark(*own)) {
            *match (upright || right_to_left(letter), says) {
                (true, _) => &mut self.right,
                (_, true) => &mut self.said,
                _ => &mut self.left,
            } += 1;
        }
    }

    /// Most letters of a slide decide. Programs leave the word that a paragraph runs from the right on
    /// English ones as well. Where it alone tips the scale nobody can tell.
    pub fn side(&self) -> Side {
        if self.right > self.said + self.left {
            Side::Right
        } else if self.right + self.said >= self.left.max(1) {
            Side::Unsure
        } else {
            Side::Left
        }
    }
}

/// A shape of a slide, as the order needs it.
#[derive(Clone, Copy)]
pub(crate) struct Node {
    /// The shape that it stands in.
    pub owner: Option<usize>,
    pub group: bool,
}

/// The members of a slide and of each group on it, in order.
pub(crate) type Order = BTreeMap<Option<usize>, Vec<usize>>;

/// The share of the slide that a frame takes.
pub(crate) fn share([left, top, right, bottom]: [f64; 4], [width, height]: [f64; 2]) -> f64 {
    let wide = right.min(width) - left.max(0.0);
    let high = bottom.min(height) - top.max(0.0);
    wide.max(0.0) * high.max(0.0) / (width * height)
}

/// Whether a frame stands beside the slide.
pub(crate) fn beside([left, top, right, bottom]: [f64; 4], [width, height]: [f64; 2]) -> bool {
    left >= width || top >= height || right <= 0.0 && left < 0.0 || bottom <= 0.0 && top < 0.0
}

/// The order of reading of the shapes of a slide of this `size`, if their places contradict the one in
/// which they are listed, a group before its members. `single` tells what a shape is that is no group, by
/// its frame, and `letters` where its letters stand, if that is not its whole frame. `heads` are shapes that
/// are headings, each with the shape below it that it names: both are read as one thing.
pub(crate) fn order(
    nodes: &[Node],
    size: [f64; 2],
    side: Side,
    heads: &[(usize, usize)],
    mut single: impl FnMut(usize) -> Option<Thing>,
    mut letters: impl FnMut(usize) -> Option<[f64; 4]>,
) -> Option<Order> {
    // Who reads from the right to the left finds everything as in a mirror.
    let mirrored = match side {
        Side::Left => false,
        Side::Right => true,
        Side::Unsure => return None,
    };
    let way = |[left, top, right, bottom]: [f64; 4]| match mirrored {
        true => [size[0] - right, top, size[0] - left, bottom],
        false => [left, top, right, bottom],
    };
    let mut things = together(nodes, |at| {
        single(at).map(|thing| Thing {
            frame: way(thing.frame),
            seen: way(thing.seen),
            letters: way(thing.letters),
            ..thing
        })
    });
    let mut work = WORK;
    let mut order = Order::new();
    for (at, node) in nodes.iter().enumerate() {
        if node.owner.is_none_or(|owner| nodes[owner].group) {
            order.entry(node.owner).or_default().push(at);
        }
    }
    let behind = behind(nodes, &things, heads);
    let moved = behind.follow(&mut order);
    let on = |things: &[Option<Thing>], members: &[usize]| -> Vec<Thing> {
        members.iter().filter_map(|&at| things[at]).collect()
    };
    let joined = behind.join(&things);
    let mut ask = |members| frames(&on(&joined, members), size, &mut work);
    let mut listed: Vec<_> = (order.iter())
        .map(|(key, members)| (*key, ask(members)))
        .filter(|(_, frames)| *frames != Frames::Agree)
        .collect();
    if listed.is_empty() {
        return moved.then_some(order);
    }
    things = together(nodes, |at| {
        let thing = things[at]?;
        let letters = letters(at).map_or(thing.letters, way);
        let seen = if thing.framed { thing.seen } else { letters };
        Some(Thing {
            seen,
            letters,
            ..thing
        })
    });
    things = behind.join(&things);
    listed.retain(|(key, frames)| {
        *frames == Frames::Contradict || wrong(&on(&things, &order[key]), size, &mut work)
    });
    if listed.is_empty() {
        return moved.then_some(order);
    }
    for (key, _) in listed {
        let members = order.get_mut(&key)?;
        let Some(read) = read(&on(&things, members), size, &mut work) else {
            continue;
        };
        // What is no thing of its own stays behind the one that was drawn before it.
        let mut runs = vec![Vec::new()];
        for at in members.drain(..) {
            if things[at].is_some() {
                runs.push(Vec::new());
            }
            runs.last_mut()?.push(at);
        }
        members.append(&mut runs[0]);
        (read.into_iter()).for_each(|at| members.append(&mut runs[at + 1]));
    }
    Some(order)
}

/// What is read behind each heading: the text that it names, and what that names if it is a heading too.
struct Behind(BTreeMap<usize, Vec<usize>>);

fn behind(nodes: &[Node], things: &[Option<Thing>], heads: &[(usize, usize)]) -> Behind {
    // A group with one thing that says something stands for it.
    let mut says = vec![0; nodes.len()];
    for (node, thing) in nodes.iter().zip(things) {
        if let (Some(owner), Some(thing)) = (node.owner, thing) {
            says[owner] += usize::from(thing.words || thing.picture);
        }
    }
    let up = |at: usize| {
        let owner = |at: &usize| nodes[*at].owner.filter(|&owner| says[owner] == 1);
        std::iter::successors(Some(at), owner)
    };
    let pair = |&(head, text): &(usize, usize)| {
        let texts: BTreeMap<_, _> = up(text).map(|text| (nodes[text].owner, text)).collect();
        up(head)
            .find_map(|head| Some((head, *texts.get(&nodes[head].owner)?)))
            .filter(|(head, text)| things[*head].is_some() && things[*text].is_some())
    };
    let named: BTreeMap<usize, usize> = heads.iter().filter_map(pair).collect();
    let texts: BTreeSet<&usize> = named.values().collect();
    let first = named.keys().filter(|head| !texts.contains(head));
    let all = |head: &usize| {
        let texts = std::iter::successors(named.get(head), |text| named.get(text));
        (*head, texts.copied().collect())
    };
    Behind(first.map(all).collect())
}

impl Behind {
    /// Put each text behind its heading, and say whether that moves one.
    fn follow(&self, order: &mut Order) -> bool {
        let texts: BTreeSet<usize> = self.0.values().flatten().copied().collect();
        let mut moved = false;
        for members in order.values_mut().filter(|_| !texts.is_empty()) {
            let own = members.iter().filter(|at| !texts.contains(at));
            let next = own.flat_map(|at| {
                let behind = self.0.get(at).into_iter().flatten();
                std::iter::once(*at).chain(behind.copied())
            });
            let next: Vec<usize> = next.collect();
            moved |= next != *members;
            *members = next;
        }
        moved
    }

    /// The things with one for each heading and what is read behind it.
    fn join(&self, things: &[Option<Thing>]) -> Vec<Option<Thing>> {
        let mut joined = things.to_vec();
        for (&head, texts) in &self.0 {
            for &text in texts {
                let both = joined[head].zip(joined[text].take());
                joined[head] = both.map(|(head, text)| head.with(&text)).or(joined[head]);
            }
        }
        joined
    }
}

/// Maximum size of the extra endpoint and solver maps.
pub(crate) const FLOW_LIMIT: usize = 4096;

/// A drawing can say its reading order explicitly. Follow only complete
/// single-direction chains. Keep every other shape in its existing slot,
/// and use the first existing slot to break a circular chain.
pub(crate) fn directed(
    nodes: &[Node],
    read: Option<Order>,
    edges: &[(usize, usize)],
) -> Option<Order> {
    if edges.len() < 2 || nodes.len() > FLOW_LIMIT || edges.len() > FLOW_LIMIT {
        return read;
    }
    let mut next = BTreeMap::new();
    let mut before = BTreeMap::new();
    for &(from, to) in edges {
        if from == to
            || from >= nodes.len()
            || to >= nodes.len()
            || nodes[from].owner != nodes[to].owner
            || nodes[from].group
            || nodes[to].group
            || next.insert(from, to).is_some_and(|old| old != to)
            || before.insert(to, from).is_some_and(|old| old != from)
        {
            return read;
        }
    }
    let mut changed = read.is_some();
    let mut ordered = read.unwrap_or_else(|| {
        let mut order = Order::new();
        for (at, node) in nodes.iter().enumerate() {
            if node.owner.is_none_or(|owner| nodes[owner].group) {
                order.entry(node.owner).or_default().push(at);
            }
        }
        order
    });
    for members in ordered.values_mut() {
        let places: BTreeMap<usize, usize> =
            members.iter().enumerate().map(|(i, &at)| (at, i)).collect();
        let start = members
            .iter()
            .copied()
            .filter(|at| !before.contains_key(at));
        let starts: Vec<_> = start
            .chain(members.iter().copied())
            .filter(|at| next.contains_key(at))
            .collect();
        let mut seen = BTreeSet::new();
        for start in starts {
            let mut chain = Vec::new();
            let mut at = start;
            while seen.insert(at) {
                chain.push(at);
                let Some(&following) = next.get(&at) else {
                    break;
                };
                at = following;
            }
            if chain.len() < 3 {
                continue;
            }
            let mut slots: Vec<_> = chain
                .iter()
                .filter_map(|at| places.get(at).copied())
                .collect();
            if slots.len() != chain.len() {
                continue;
            }
            slots.sort_unstable();
            for (place, shape) in slots.into_iter().zip(chain) {
                changed |= members[place] != shape;
                members[place] = shape;
            }
        }
    }
    changed.then_some(ordered)
}

/// All shapes in this order, a group before its members.
pub(crate) fn flat(order: &Order) -> Vec<usize> {
    let members = |at: Option<usize>| order.get(&at).into_iter().flatten().rev().copied();
    let mut todo: Vec<usize> = members(None).collect();
    let mut all = Vec::new();
    while let Some(at) = todo.pop() {
        all.push(at);
        todo.extend(members(Some(at)));
    }
    all
}

/// The order in which the shapes are listed, but with one of them in front, and with it the groups that it
/// stands in.
pub(crate) fn leading(nodes: &[Node], first: usize) -> Order {
    let mut path = BTreeSet::new();
    let mut around = Some(first);
    while let Some(at) = around.filter(|&at| path.insert(at)) {
        around = nodes[at].owner;
    }
    let mut order = Order::new();
    for (at, node) in nodes.iter().enumerate() {
        if node.owner.is_none_or(|owner| path.contains(&owner)) {
            let members = order.entry(node.owner).or_default();
            members.push(at);
            if path.contains(&at) {
                members.rotate_right(1);
            }
        }
    }
    order
}

/// The things that shapes are on their slide, a group with all in it as one.
fn together(nodes: &[Node], mut single: impl FnMut(usize) -> Option<Thing>) -> Vec<Option<Thing>> {
    let mut things: Vec<Option<Thing>> = vec![None; nodes.len()];
    for (at, node) in nodes.iter().enumerate().rev() {
        let owner = node.owner.filter(|&at| nodes[at].group);
        if node.owner.is_some() && owner.is_none() {
            continue;
        }
        if !node.group {
            things[at] = single(at);
        }
        if let (Some(owner), Some(own)) = (owner, things[at]) {
            let all = things[owner].map_or(own, |all| all.with(&own));
            things[owner] = Some(Thing {
                picture: false,
                title: false,
                ..all
            });
        }
    }
    things
}

/// No more things may be looked at.
struct Tired;
type Read<T> = Result<T, Tired>;

/// What the frames of the things say of the order in which these are listed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Frames {
    /// It stands, wherever in its frame one sees something.
    Agree,
    /// Some frames touch. What one sees in them can contradict the order.
    Touch,
    Contradict,
}

/// Ask the frames. `work` is what is left of [`WORK`] for the slide: without it every order stands.
fn frames(things: &[Thing], size: [f64; 2], work: &mut usize) -> Frames {
    if spend(work, things.len().saturating_mul(things.len())).is_err() {
        return Frames::Agree;
    }
    let mut touch = false;
    for (one, other) in pairs(things) {
        if contradicts(one.frame, other.frame, size) {
            return Frames::Contradict;
        }
        touch |= meet(one.frame, other.frame, size);
    }
    if touch { Frames::Touch } else { Frames::Agree }
}

/// Whether what one sees of the things contradicts the order in which these are listed. Of two texts that
/// lie on one another the letters are asked.
fn wrong(things: &[Thing], size: [f64; 2], work: &mut usize) -> bool {
    if spend(work, things.len().saturating_mul(things.len())).is_err() {
        return false;
    }
    pairs(things).any(|(one, other)| {
        contradicts(one.seen, other.seen, size)
            || one.words
                && other.words
                && shared(one.seen, other.seen) > 0.0
                && contradicts(one.letters, other.letters, size)
                && (!other.upon(one)
                    || spend(work, things.len()).is_ok()
                        && things
                            .iter()
                            .filter(|own| own.words && own.upon(one))
                            .count()
                            == 1)
    })
}

/// The places in `things` in the order of reading, or `None` if that is too much work.
fn read(things: &[Thing], size: [f64; 2], work: &mut usize) -> Option<Vec<usize>> {
    spend(work, things.len().saturating_mul(things.len())).ok()?;
    let mut slide = Slide {
        things,
        size,
        on: vec![Vec::new(); things.len()],
        titled: things.iter().map(|thing| thing.title).collect(),
        row: vec![0; things.len()],
        work,
    };
    let mut order = slide.flat().ok()?;
    debug_assert_eq!(order.len(), things.len());
    // The title is read first, wherever it stands.
    if let Some(title) = order.iter().position(|&at| things[at].title) {
        order[..=title].rotate_right(1);
    }
    Some(order)
}

fn spend(work: &mut usize, looks: usize) -> Read<()> {
    *work = work.checked_sub(looks).ok_or(Tired)?;
    Ok(())
}

/// All pairs of things of which one says something, the one that is listed first in front.
fn pairs(things: &[Thing]) -> impl Iterator<Item = (&Thing, &Thing)> {
    let later = |at: usize| things[at + 1..].iter();
    let all = (things.iter().enumerate())
        .flat_map(move |(at, one)| later(at).map(move |other| (one, other)));
    all.filter(|(one, other)| one.words || other.words)
}

/// How far two things may reach into one another and still follow one another.
fn near([_, height]: [f64; 2]) -> f64 {
    0.01 * height
}

/// Whether what stands at the second place, which is listed later, is clearly to be read first.
fn contradicts([a, b, c, d]: [f64; 4], [p, q, r, s]: [f64; 4], size: [f64; 2]) -> bool {
    let column = c.min(r) - a.max(p) > 0.3 * (c - a).min(r - p);
    let row = d.min(s) - b.max(q) > 0.5 * (d - b).min(s - q);
    column && s <= b + near(size) || row && r <= a + near(size)
}

/// Whether that can hold of two things that lie within these frames.
fn meet([a, b, c, d]: [f64; 4], [p, q, r, s]: [f64; 4], size: [f64; 2]) -> bool {
    let (column, row) = (c.min(r) > a.max(p), d.min(s) > b.max(q));
    column && q <= d + near(size) || row && p <= c + near(size)
}

fn area([left, top, right, bottom]: [f64; 4]) -> f64 {
    (right - left).max(0.0) * (bottom - top).max(0.0)
}

/// The area that two frames have in common.
fn shared([a, b, c, d]: [f64; 4], [p, q, r, s]: [f64; 4]) -> f64 {
    area([a.max(p), b.max(q), c.min(r), d.min(s)])
}

/// Things in the parts between free lanes.
struct Lanes {
    parts: Vec<Vec<usize>>,
    /// How wide each lane is.
    gaps: Vec<f64>,
}

struct Slide<'a> {
    things: &'a [Thing],
    size: [f64; 2],
    /// What lies on each thing, and whether the title is it or lies on it.
    on: Vec<Vec<usize>>,
    titled: Vec<bool>,
    /// The row that each thing of a band stands in.
    row: Vec<usize>,
    work: &'a mut usize,
}

impl Slide<'_> {
    /// Put each thing on the smallest one below it that holds at least half of it. The others are given.
    fn stack(&mut self) -> Vec<usize> {
        let things = self.things;
        let area = |at: usize| area(things[at].seen);
        let mut nodes: Vec<usize> = (0..things.len()).collect();
        nodes.sort_by(|&a, &b| area(b).total_cmp(&area(a)));
        let mut top = Vec::new();
        let mut below = vec![None; things.len()];
        for (place, &node) in nodes.iter().enumerate() {
            let holds = |&&other: &&usize| other < node && things[node].upon(&things[other]);
            below[node] = nodes[..place].iter().rev().find(holds).copied();
            match below[node] {
                Some(under) => self.on[under].push(node),
                None => top.push(node),
            }
        }
        // From the smallest, so that a title counts for all that lies below it.
        for &node in nodes.iter().rev() {
            if let (Some(under), true) = (below[node], self.titled[node]) {
                self.titled[under] = true;
            }
        }
        top
    }

    /// The text on another one that is read before it, because its letters stand above or left of the
    /// letters there: a head or a number. Several texts are what a box holds, and its letters name it.
    fn head(&self, under: usize, on: &[usize]) -> Option<usize> {
        let mut texts = on.iter().filter(|&&at| self.things[at].words);
        let own = *texts.next().filter(|_| texts.next().is_none())?;
        let [below, head] = [under, own].map(|at| &self.things[at]);
        (below.words && contradicts(below.letters, head.letters, self.size)).then_some(own)
    }

    /// The order of all things, each followed by what lies on it.
    fn flat(&mut self) -> Read<Vec<usize>> {
        let mut order = Vec::with_capacity(self.things.len());
        let mut todo = Vec::new();
        let mut on = self.stack();
        loop {
            let mut own = Vec::with_capacity(on.len());
            self.arrange(on, 0, &mut own)?;
            todo.extend(own.into_iter().rev());
            let Some(node) = todo.pop() else {
                return Ok(order);
            };
            on = std::mem::take(&mut self.on[node]);
            if let Some(head) = self.head(node, &on) {
                on.retain(|&at| at != head);
                self.on[node] = std::mem::take(&mut on);
                todo.extend([node, head]);
            } else {
                order.push(node);
            }
        }
    }

    /// The things between the lanes across the slide (`axis` 0) or down it (1), if each of them is
    /// narrowed by a share of its length on both sides.
    fn cut(&mut self, nodes: &[usize], axis: usize, narrow: f64) -> Read<Lanes> {
        spend(self.work, nodes.len())?;
        let slack = [COLUMNS, ROWS][axis] * self.size[axis];
        let mut ends: Vec<_> = (nodes.iter())
            .map(|&at| {
                let [from, to] = [axis, axis + 2].map(|side| self.things[at].seen[side]);
                let less = narrow * (to - from);
                (from + less, to - less, at)
            })
            .collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut lanes = Lanes {
            parts: Vec::new(),
            gaps: Vec::new(),
        };
        // Where the things so far end, narrowed and as they are.
        let (mut end, mut far) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (from, to, node) in ends {
            match lanes.parts.last_mut() {
                Some(part) if from < end - slack => part.push(node),
                last => {
                    if last.is_some() {
                        lanes.gaps.push(self.things[node].seen[axis] - far);
                    }
                    lanes.parts.push(vec![node]);
                }
            }
            end = end.max(to);
            far = far.max(self.things[node].seen[axis + 2]);
        }
        Ok(lanes)
    }

    fn arrange(&mut self, mut nodes: Vec<usize>, depth: usize, order: &mut Vec<usize>) -> Read<()> {
        if nodes.len() < 2 {
            order.append(&mut nodes);
            return Ok(());
        }
        let mut found = None;
        for narrow in STEPS.into_iter().filter(|_| depth < DEEP) {
            let [columns, rows] = [self.cut(&nodes, 0, narrow)?, self.cut(&nodes, 1, narrow)?];
            if columns.parts.len() > 1 || rows.parts.len() > 1 {
                found = Some((narrow, columns, rows));
                break;
            }
        }
        let Some((narrow, columns, mut rows)) = found else {
            nodes.sort_by(|&a, &b| {
                let [[left, top, ..], [other, high, ..]] = [a, b].map(|at| self.things[at].seen);
                top.total_cmp(&high).then(left.total_cmp(&other))
            });
            order.append(&mut nodes);
            return Ok(());
        };
        if rows.parts.len() == 1 {
            return self.columns(columns.parts, depth, order);
        }
        let mut at = 0;
        while at < rows.parts.len() {
            if let Some((last, columns)) = self.band(&rows, at, narrow)? {
                self.columns(columns.parts, depth, order)?;
                at = last;
            } else {
                let row = std::mem::take(&mut rows.parts[at]);
                self.arrange(row, depth + 1, order)?;
            }
            at += 1;
        }
        Ok(())
    }

    /// Columns are read one after the other, the one with the title first.
    fn columns(
        &mut self,
        mut parts: Vec<Vec<usize>>,
        depth: usize,
        order: &mut Vec<usize>,
    ) -> Read<()> {
        let titled = |part: &Vec<usize>| part.iter().any(|&at| self.titled[at]);
        if let Some(lead) = parts.iter().position(titled) {
            parts[..=lead].rotate_right(1);
        }
        let mut parts = parts.into_iter();
        parts.try_for_each(|part| self.arrange(part, depth + 1, order))
    }

    /// The longest run of rows from the one at `first` on that is read column by column: the place of its
    /// last row, and its columns.
    fn band(&mut self, rows: &Lanes, first: usize, narrow: f64) -> Read<Option<(usize, Lanes)>> {
        let mut best = None;
        let mut band = Vec::new();
        // The widest gap between two rows, and between two that are not heads and what they head.
        let (mut widest, mut apart) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (at, row) in rows.parts.iter().enumerate().skip(first) {
            spend(self.work, (at - first) * row.len())?;
            // Pictures in rows are read row by row.
            if (rows.parts[first..at].iter()).any(|other| self.alike(other, row)) {
                break;
            }
            band.extend(row);
            row.iter().for_each(|&node| self.row[node] = at);
            if at == first {
                continue;
            }
            let gap = rows.gaps[at - 1];
            widest = widest.max(gap);
            if !self.heads(&rows.parts[at - 1], row) {
                apart = apart.max(gap);
            }
            let (columns, full) = self.shared(&band, narrow, at - first + 1)?;
            if columns.parts.len() < 2 {
                break;
            }
            let least = columns.gaps.iter().copied().fold(f64::INFINITY, f64::min);
            if full && apart <= least
                || !full && 1.5 * widest <= least && self.beside(&columns.parts)
            {
                best = Some((at, columns));
            }
        }
        Ok(best)
    }

    /// The columns of some rows, and whether each of them has a part in every row. The things are
    /// narrowed a little more if that gives such columns.
    fn shared(&mut self, band: &[usize], narrow: f64, rows: usize) -> Read<(Lanes, bool)> {
        let full = |slide: &Self, lanes: &Lanes| {
            lanes.parts.len() > 1
                && lanes.parts.iter().all(|part| {
                    let mut own: Vec<_> = part.iter().map(|&at| slide.row[at]).collect();
                    own.sort_unstable();
                    own.dedup();
                    own.len() == rows
                })
        };
        let plain = self.cut(band, 0, narrow)?;
        if full(self, &plain) {
            return Ok((plain, true));
        }
        for more in STEPS {
            if more > narrow && more <= 0.2 {
                let lanes = self.cut(band, 0, more)?;
                if full(self, &lanes) {
                    return Ok((lanes, true));
                }
            }
        }
        Ok((plain, false))
    }

    /// Whether two rows hold four or more pictures of about one size.
    fn alike(&self, row: &[usize], other: &[usize]) -> bool {
        let both = || row.iter().chain(other).map(|&at| &self.things[at]);
        let even = |axis: usize| {
            let sides = both().map(|thing| thing.seen[axis + 2] - thing.seen[axis]);
            let (least, most) = sides.fold((f64::INFINITY, 0.0_f64), |(least, most), side| {
                (least.min(side), most.max(side))
            });
            least >= 0.75 * most
        };
        row.len() + other.len() >= 4 && both().all(|thing| thing.picture) && even(0) && even(1)
    }

    /// Whether one of two rows has a head or a caption for each thing of the other.
    fn heads(&self, row: &[usize], other: &[usize]) -> bool {
        if row.len() != other.len() || row.len() < 2 {
            return false;
        }
        let [width, height] = self.size;
        let [row, other] = [row, other].map(|row| {
            let mut row: Vec<_> = row.iter().map(|&at| &self.things[at]).collect();
            row.sort_by(|a, b| a.seen[0].total_cmp(&b.seen[0]));
            row
        });
        let of = |(head, thing): (&&Thing, &&Thing)| {
            let ([a, b, c, d], [p, q, r, s]) = (head.seen, thing.seen);
            let middle = (a + c) / 2.0;
            head.words
                && 2.0 * (d - b) <= s - q
                && middle >= p - 0.02 * width
                && middle <= r + 0.02 * width
                && b.max(q) - d.min(s) <= 0.05 * height
        };
        row.iter().zip(&other).all(of) || other.iter().zip(&row).all(of)
    }

    /// Whether each column stands beside the next one for at least half of the shorter one.
    fn beside(&self, columns: &[Vec<usize>]) -> bool {
        let spans: Vec<_> = (columns.iter())
            .map(|column| {
                let sides = column.iter().map(|&at| self.things[at].seen);
                sides.fold((f64::INFINITY, f64::NEG_INFINITY), |(top, end), seen| {
                    (top.min(seen[1]), end.max(seen[3]))
                })
            })
            .collect();
        spans.windows(2).all(|pair| {
            let [(a, b), (c, d)] = [pair[0], pair[1]];
            2.0 * (b.min(d) - a.max(c)) >= (b - a).min(d - c)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLIDE: [f64; 2] = [1000.0, 750.0];

    /// A text at a place given as left, top, width and height.
    fn text([left, top, width, height]: [f64; 4]) -> Thing {
        let frame = [left, top, left + width, top + height];
        Thing {
            frame,
            seen: frame,
            letters: frame,
            framed: false,
            words: true,
            picture: false,
            title: false,
        }
    }

    fn picture(place: [f64; 4]) -> Thing {
        Thing {
            words: false,
            picture: true,
            ..text(place)
        }
    }

    fn order(things: &[Thing]) -> Option<Vec<usize>> {
        let work = &mut { WORK };
        let turned = match frames(things, SLIDE, work) {
            Frames::Agree => false,
            Frames::Touch => wrong(things, SLIDE, work),
            Frames::Contradict => true,
        };
        turned.then(|| read(things, SLIDE, work))?
    }

    #[test]
    fn the_listed_order_stands_until_a_place_contradicts_it() {
        let left = text([50.0, 200.0, 400.0, 400.0]);
        let right = text([550.0, 200.0, 400.0, 400.0]);
        let below = text([50.0, 620.0, 900.0, 60.0]);
        assert_eq!(order(&[left, right, below]), None);
        assert_eq!(order(&[right, left, below]), Some(vec![1, 0, 2]));
        assert_eq!(order(&[below, left, right]), Some(vec![1, 2, 0]));
        // Two pictures say nothing that comes too early.
        let [a, b] = [[550.0, 0.0, 400.0, 100.0], [50.0, 0.0, 400.0, 100.0]].map(picture);
        assert_eq!(order(&[a, b]), None);
    }

    #[test]
    fn letters_contradict_the_listed_order_where_their_frames_overlap() {
        // The frame of the text reaches over the head above it, and its letters stand below that head.
        let head = text([50.0, 100.0, 900.0, 80.0]);
        let mut body = text([50.0, 120.0, 900.0, 500.0]);
        body.seen[1] = 300.0;
        assert_eq!(order(&[body, head]), Some(vec![1, 0]));
        assert_eq!(order(&[head, body]), None);
        body.seen = body.frame;
        assert_eq!(order(&[body, head]), None);
        // Frames that stand apart in the listed order need no look at the letters.
        let below = text([50.0, 700.0, 900.0, 40.0]);
        let ask = |things: &[Thing]| frames(things, SLIDE, &mut { WORK });
        assert_eq!(ask(&[head, below]), Frames::Agree);
        assert_eq!(ask(&[body, head]), Frames::Touch);
        assert_eq!(ask(&[below, head]), Frames::Contradict);
    }

    #[test]
    fn a_text_on_another_one_is_read_by_the_letters_of_both() {
        // A box whose letters stand in its lower right part.
        let mut held = text([50.0, 200.0, 900.0, 300.0]);
        (held.framed, held.letters) = (true, [250.0, 330.0, 950.0, 500.0]);
        let head = text([80.0, 180.0, 400.0, 60.0]);
        let number = text([60.0, 340.0, 100.0, 60.0]);
        for first in [head, number] {
            assert_eq!(order(&[held, first]), Some(vec![1, 0]));
            assert_eq!(order(&[first, held]), None);
        }
        // Several texts are what the box holds, and its letters are their head.
        let beside = text([500.0, 220.0, 400.0, 60.0]);
        assert_eq!(order(&[held, head, beside]), None);
        assert_eq!(order(&[head, beside, held]), None);
        // Letters below those of the box.
        held.letters = [50.0, 200.0, 950.0, 260.0];
        assert_eq!(order(&[held, number]), None);
        // What lies apart is as the frames say.
        let above = text([50.0, 20.0, 900.0, 60.0]);
        assert_eq!(order(&[held, number, above]), Some(vec![2, 0, 1]));
    }

    #[test]
    fn columns_are_read_one_after_the_other_and_the_title_first() {
        // Three heads, listed after the three texts below them, and the title last. Each head stands farther
        // from its text than one column from the next.
        let mut things: Vec<_> = (0..3)
            .map(|at| text([20.0 + 330.0 * f64::from(at), 245.0, 300.0, 400.0]))
            .collect();
        things.extend((0..3).map(|at| text([40.0 + 330.0 * f64::from(at), 150.0, 260.0, 60.0])));
        things.push(Thing {
            title: true,
            ..text([20.0, 20.0, 960.0, 80.0])
        });
        assert_eq!(order(&things), Some(vec![6, 3, 0, 4, 1, 5, 2]));
        // A title in the right column brings that column to the front.
        let title = Thing {
            title: true,
            ..text([550.0, 50.0, 400.0, 80.0])
        };
        let body = text([550.0, 150.0, 400.0, 500.0]);
        let left = picture([50.0, 50.0, 400.0, 500.0]);
        let caption = text([50.0, 560.0, 400.0, 40.0]);
        assert_eq!(order(&[caption, left, body, title]), Some(vec![3, 2, 1, 0]));
    }

    #[test]
    fn pictures_in_a_grid_are_read_row_by_row_with_what_lies_on_them() {
        let grid = |at: usize| {
            let (column, row) = ((at % 3) as f64, (at / 3) as f64);
            [20.0 + 330.0 * column, 20.0 + 360.0 * row, 320.0, 350.0]
        };
        let mut things: Vec<_> = (0..6).rev().map(|at| picture(grid(at))).collect();
        things.push(text([30.0, 390.0, 200.0, 40.0]));
        assert_eq!(order(&things), Some(vec![5, 4, 3, 2, 6, 1, 0]));
    }

    #[test]
    fn a_heading_and_its_text_are_one_thing() {
        // Four pairs side by side, each a little higher than the one before, and all frames touch.
        let node = |_| Node {
            owner: None,
            group: false,
        };
        let head = |at: usize| {
            let (left, top) = (50.0 + 220.0 * at as f64, 400.0 - 60.0 * at as f64);
            text([left, top, 200.0, 40.0])
        };
        let below = |at: usize| {
            let [left, top, ..] = head(at).frame;
            text([left, top + 30.0, 200.0, 250.0])
        };
        let things: Vec<Thing> = (0..4).flat_map(|at| [head(at), below(at)]).collect();
        let read = |things: &[Thing], heads: &[(usize, usize)]| {
            let nodes: Vec<Node> = (0..things.len()).map(node).collect();
            let single = |at: usize| Some(things[at]);
            let letters = |at: usize| Some(things[at].letters);
            super::order(&nodes, SLIDE, Side::Left, heads, single, letters)
                .map(|order| flat(&order))
        };
        let pairs = [(0, 1), (2, 3), (4, 5), (6, 7)];
        assert_eq!(read(&things, &pairs), None);
        // The headings are drawn first, and the last pair before the others.
        let turned = [6, 0, 2, 4, 7, 1, 3, 5].map(|at| things[at]);
        let pairs = [(0, 4), (1, 5), (2, 6), (3, 7)];
        assert_eq!(read(&turned, &pairs), Some(vec![1, 5, 2, 6, 3, 7, 0, 4]));
        // One that is no thing on the slide is followed by nothing.
        let two = [head(0), below(0)];
        assert_eq!(read(&two, &[(0, 1)]), None);
        // A heading above a heading above a text.
        let three = [below(1), head(1), text([270.0, 280.0, 200.0, 40.0])];
        assert_eq!(read(&three, &[(2, 1), (1, 0)]), Some(vec![2, 1, 0]));
    }

    #[test]
    fn every_thing_is_read_once() {
        // Places from a simple generator, things on one another, and frames of no size.
        let mut state = 7_u64;
        let mut next = |most: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005) + 1;
            ((state >> 33) % most) as f64
        };
        for count in 2..120 {
            let place = |_| text([next(1000), next(750), next(500), next(300)]);
            let things: Vec<_> = (0..count).map(place).collect();
            let mut found = order(&things).unwrap_or_else(|| (0..count).collect());
            found.sort_unstable();
            assert!(found.into_iter().eq(0..count));
        }
        // Frames within one another, and a staircase that is cut again and again.
        for step in [
            |at: f64| [at, at, 9000.0 - 2.0 * at, 9000.0 - 2.0 * at],
            |at: f64| [at, 9000.0 - at, 9000.0 - at, 1.0],
        ] {
            let things: Vec<_> = (0..2000).map(|at| text(step(f64::from(at)))).collect();
            let mut found = read(&things, [9000.0, 9000.0], &mut (1000 * WORK)).unwrap();
            found.sort_unstable();
            assert!(found.into_iter().eq(0..things.len()));
        }
    }

    #[test]
    fn a_slide_with_too_much_to_look_at_keeps_the_order_of_the_file() {
        let things = [[0.0, 500.0, 900.0, 90.0], [0.0, 0.0, 900.0, 90.0]].map(text);
        assert_eq!(frames(&things, SLIDE, &mut 4), Frames::Contradict);
        assert_eq!(frames(&things, SLIDE, &mut 3), Frames::Agree);
        assert!(wrong(&things, SLIDE, &mut 4) && !wrong(&things, SLIDE, &mut 3));
        assert_eq!(read(&things, SLIDE, &mut 100), Some(vec![1, 0]));
        assert_eq!(read(&things, SLIDE, &mut 5), None);
        assert_eq!(read(&vec![things[0]; 5000], SLIDE, &mut { WORK }), None);
    }
}
