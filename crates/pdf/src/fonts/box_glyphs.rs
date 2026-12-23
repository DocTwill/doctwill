// Added by DocTwill to pdf_oxide 0.3.78.
//! Boxes to tick that a font draws where the file tells another sign, or none.
//!
//! The boxes of a form are letters of a symbol font more often than drawings. The file then names the key that such
//! a sign lies on, "Yes ¢ No £", or its number in the font, or nothing. What the font draws is no secret: a line
//! around a square, another around the hole in it, and nothing or a tick in there. No letter that the file could
//! mean looks like that.
use super::font_dict::FontInfo;
use super::outline_edges::{Outlines, Path, LOOK};
use crate::extractors::forms::{is_box, TICKED};

/// What is written for a box that nothing stands in.
const FREE: char = '□';

/// The width of a box, in ems. A smaller one is a point at the beginning of an item.
const WIDTHS: std::ops::Range<f32> = 0.35..1.5;
/// The part of each side of its square that a line follows, at least. The shadow of a box and the end of a tick
/// that stands out of it take the rest.
const SIDE: f32 = 0.8;
/// The width of a box in its heights, at least, and of the picture that a font has for what it lacks.
const SQUARE: f32 = 0.8;
const LACKING: f32 = 0.7;
/// The part of its square that lies inside a line where neither a shadow nor a tick takes more of it.
const FULL: f32 = 0.93;
/// What is this near to a straight line lies on it, in ems.
const GRAIN: f32 = 0.01;
/// The closed lines of a box, at most: a frame, the parts of its hole and those of a cross.
const PARTS: usize = 8;

/// A point of a closed line in em, and whether the line begins there.
type Corner = (f32, f32, bool);

/// The square that a closed line goes around.
struct Around {
    left: f32,
    low: f32,
    right: f32,
    high: f32,
    /// The part of the square that lies inside the line. It is below 0 if the line turns to the right.
    part: f32,
    /// Whether the line goes any other way than across and upwards.
    is_bent: bool,
    /// Whether it cuts off two corners across from each other and has the other two. That is a shadow, and no letter.
    is_cut: bool,
}

impl Around {
    /// `None` if the line has no straight stretch along each side of a square, whose shorter sides have the part `least`
    /// of the longer ones.
    fn of(line: &[Corner], least: f32) -> Option<Self> {
        // The longest stretches to the right, upwards, to the left and downwards, and where they are.
        let mut longest = [(0., 0.); 4];
        let (mut twice, mut is_bent) = (0., false);
        let mut stretch: Option<(usize, &Corner)> = None;
        // The first point can lie in the middle of a side: the second time around finds all of it.
        let to = line.iter().cycle().skip(1);
        let steps = line.iter().cycle().zip(to).take(2 * line.len());
        for (a, b) in steps {
            let (x, y) = (b.0 - a.0, b.1 - a.1);
            if x == 0. && y == 0. {
                continue;
            }
            twice += (a.0 * b.1 - b.0 * a.1) / 2.;
            is_bent |= x.abs().min(y.abs()) > GRAIN;
            let is_level = x.abs() > y.abs();
            let way = match is_level {
                true => usize::from(x < 0.) * 2,
                false => usize::from(y < 0.) * 2 + 1,
            };
            // How far a point is along the way, and how far beside it.
            let place = |p: &Corner| if is_level { (p.0, p.1) } else { (p.1, p.0) };
            let (end, beside) = place(b);
            let is_near = |p: &Corner| (place(p).1 - beside).abs() <= GRAIN;
            let on = stretch.filter(|(own, from)| *own == way && is_near(from));
            let from = on.map_or(a, |(_, from)| from);
            stretch = Some((way, from));
            let long = (end - place(from).0).abs();
            if is_near(from) && long > longest[way].0 {
                longest[way] = (long, place(from).1);
            }
        }
        let [below, right, above, left] = longest;
        let (width, height) = (right.1 - left.1, above.1 - below.1);
        // Both are below 0 if the line turns to the right.
        let turn = if width > 0. && height > 0. { 1. } else { -1. };
        let (width, height) = (turn * width, turn * height);
        let is_square = width.min(height) > least * width.max(height) && width.min(height) > GRAIN;
        let is_side = |(long, _): (f32, f32), side: f32| long > SIDE * side;
        let is_around = is_side(below, width)
            && is_side(above, width)
            && is_side(left, height)
            && is_side(right, height);
        let has = |x: f32, y: f32| {
            let is_there = |p: &Corner| (p.0 - x).abs().max((p.1 - y).abs()) <= GRAIN;
            line.iter().any(is_there)
        };
        (is_square && is_around).then(|| {
            let ends = [has(left.1, below.1), has(right.1, above.1)];
            let others = [has(right.1, below.1), has(left.1, above.1)];
            Self {
                left: left.1.min(right.1),
                low: below.1.min(above.1),
                right: left.1.max(right.1),
                high: below.1.max(above.1),
                part: twice / 2. / (width * height),
                is_bent,
                is_cut: ends[0] == ends[1] && others[0] == others[1] && ends[0] != others[0],
            }
        })
    }

    fn width(&self) -> f32 {
        self.right - self.left
    }

    fn holds(&self, (x, y, _): &Corner) -> bool {
        (self.left..self.right).contains(x) && (self.low..self.high).contains(y)
    }
}

/// Whether a closed line is a sign for a ticked box: a cross, whose ends above and below are as wide as all of it,
/// or a tick, which ends above on the right and below on the left of that. A smaller square is neither, and the
/// inside of a Chinese character with a frame, 因 or 囚, ends above in the middle.
fn is_tick(line: &[Corner]) -> bool {
    const END: f32 = 0.1;
    const NEAR: f32 = 0.25;
    let edges = |points: &mut dyn Iterator<Item = f32>| {
        points.fold((f32::MAX, f32::MIN), |(least, most), at| {
            (least.min(at), most.max(at))
        })
    };
    let (left, right) = edges(&mut line.iter().map(|p| p.0));
    let (low, high) = edges(&mut line.iter().map(|p| p.1));
    let (width, height) = (right - left, high - low);
    // A bar is neither.
    if width.min(height) < 0.5 * width.max(height) {
        return false;
    }
    let above = edges(
        &mut line
            .iter()
            .filter(|p| p.1 > high - END * height)
            .map(|p| p.0),
    );
    let below = edges(
        &mut line
            .iter()
            .filter(|p| p.1 < low + END * height)
            .map(|p| p.0),
    );
    let is_near = |a: f32, b: f32| (a - b).abs() < NEAR * width;
    let is_wide = |end: (f32, f32)| is_near(end.0, left) && is_near(end.1, right);
    let is_cross = is_wide(above) && is_wide(below);
    let is_hook = is_near(above.0, right) && !is_near(below.1, right);
    let is_square = Around::of(line, SQUARE).is_some();
    !is_square && (is_cross || is_hook)
}

/// Twice the area that a closed line goes around, below 0 if it turns to the right.
fn twice(line: &[Corner]) -> f32 {
    let next = line.iter().cycle().skip(1);
    let parts = line.iter().zip(next).map(|(a, b)| a.0 * b.1 - b.0 * a.1);
    parts.sum()
}

/// What stands in a frame, seen at some points of the square within it: whether there is ink, from the left and from below.
struct Ink([[bool; DOTS]; DOTS]);

/// The points of a side.
const DOTS: usize = 15;

impl Ink {
    /// `None` if the lines draw no frame around a square. A cross can touch the frame: the hole is parted then, and its
    /// parts still reach each side.
    fn within(lines: &[(f32, &[Corner])], least: f32) -> Option<Self> {
        let (area, outer) = *lines.first()?;
        let outer = Around::of(outer, least)?;
        let holes = lines
            .iter()
            .filter(|(own, _)| own * area < 0.)
            .flat_map(|(_, line)| line.iter());
        let ends = |mut all: (f32, f32, f32, f32), p: &Corner| {
            all = (
                all.0.min(p.0),
                all.1.min(p.1),
                all.2.max(p.0),
                all.3.max(p.1),
            );
            all
        };
        let start = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let (left, low, right, high) = holes.fold(start, ends);
        let breadths = [
            left - outer.left,
            low - outer.low,
            outer.right - right,
            outer.high - high,
        ];
        let least = breadths.into_iter().fold(f32::MAX, f32::min);
        let most = breadths.into_iter().fold(f32::MIN, f32::max);
        // The end of a tick goes over the edge above and on the right.
        let (out, over) = (0.1 * outer.width(), 0.35 * outer.width());
        let is_near = |p: &Corner| {
            (outer.left - out..=outer.right + over).contains(&p.0)
                && (outer.low - out..=outer.high + over).contains(&p.1)
        };
        let is_frame = WIDTHS.contains(&outer.width())
            && lines.iter().all(|(_, line)| line.iter().all(is_near))
            && outer.part.abs() > FULL
            && !outer.is_bent
            && least > 0.
            && most <= 2. * least + GRAIN
            && right - left > 0.6 * outer.width();
        is_frame.then(|| {
            let at = |dot: usize, from: f32, to: f32| {
                from + (to - from) * (dot as f32 + 0.5) / DOTS as f32
            };
            let row = |y: usize| {
                std::array::from_fn(|x| is_ink(lines, at(x, left, right), at(y, low, high)))
            };
            Self(std::array::from_fn(row))
        })
    }

    /// The points with ink, by their place in the smallest rectangle around all of them, from 0 to 1 both ways. Nothing for
    /// a sign that takes less than half of the square, such as a point.
    fn sign(&self) -> Vec<(f32, f32)> {
        let dots = (0..DOTS).flat_map(|y| (0..DOTS).map(move |x| (x, y)));
        let own: Vec<(usize, usize)> = dots.filter(|&(x, y)| self.0[y][x]).collect();
        let ends = |of: fn(&(usize, usize)) -> usize| {
            let least = own.iter().map(of).min().unwrap_or(0);
            (least, own.iter().map(of).max().unwrap_or(0) - least)
        };
        let ((left, wide), (low, high)) = (ends(|dot| dot.0), ends(|dot| dot.1));
        if wide.min(high) + 1 < DOTS.div_ceil(2) {
            return Vec::new();
        }
        let part = |at: usize, from: usize, all: usize| (at - from) as f32 / all as f32;
        let parts = own.into_iter();
        parts
            .map(|(x, y)| (part(x, left, wide), part(y, low, high)))
            .collect()
    }

    /// Whether a cross or a tick stands there. A cross goes from corner to corner and has a notch at each side, where a square
    /// has ink and the inside of a Chinese character, 因 or 図, a stroke. A tick ends above on the right, and leaves the corners
    /// beside this way free.
    fn is_ticked(&self) -> bool {
        let sign = self.sign();
        let has = |x: f32, y: f32, near: f32| {
            let is_near = |dot: &(f32, f32)| (dot.0 - x).abs().max((dot.1 - y).abs()) <= near;
            sign.iter().any(is_near)
        };
        let is_clear = |own: &dyn Fn(f32, f32) -> bool| !sign.iter().any(|&(x, y)| own(x, y));
        let is_middle = |at: f32| (0.45..=0.55).contains(&at);
        let is_side = |at: f32| !(0.15..=0.85).contains(&at);
        let mut ways = (2..=8).map(|step| step as f32 / 10.);
        let is_cross = ways.all(|at| has(at, at, 0.12) && has(1. - at, at, 0.12))
            && is_clear(&|x, y| is_middle(x) && is_side(y) || is_middle(y) && is_side(x));
        // The way from where it turns, below and left of the middle, to its end.
        let way = [(0.3, 0.1), (0.55, 0.4), (0.8, 0.75), (1., 1.)];
        let is_hook = way.into_iter().all(|(x, y)| has(x, y, 0.2))
            && is_clear(&|x, y| x < 0.5 && y > 0.65 || x > 0.65 && y < 0.35);
        is_cross || is_hook
    }
}

/// Whether the lines of a glyph leave ink at a point: they go around it, all in all.
fn is_ink(lines: &[(f32, &[Corner])], x: f32, y: f32) -> bool {
    let mut turns = 0;
    for (_, line) in lines {
        for (a, b) in line.iter().zip(line.iter().cycle().skip(1)) {
            if (a.1 > y) != (b.1 > y) && a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) > x {
                turns += if b.1 > a.1 { 1 } else { -1 };
            }
        }
    }
    turns != 0
}

/// What a glyph draws.
enum Drawn {
    Box(char),
    /// A box with a sign in it that is neither a cross nor a tick.
    Unknown,
}

/// The box that a glyph is, if it is one, with sides that differ by the part `least`.
fn box_of(path: &Path, least: f32) -> Option<Drawn> {
    let lines = path.chunk_by(|_, next| !next.2).take(PARTS + 1);
    let mut lines: Vec<(f32, &[Corner])> = lines.map(|line| (twice(line), line)).collect();
    lines.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    if lines.len() > PARTS {
        return None;
    }
    if let Some(found) = plain_box(&lines, least) {
        return Some(Drawn::Box(found));
    }
    let ink = Ink::within(&lines, least)?;
    Some(match ink.is_ticked() {
        true => Drawn::Box(TICKED),
        false => Drawn::Unknown,
    })
}

/// The same for a box of a frame, its hole, and a sign of one line that touches neither.
fn plain_box(lines: &[(f32, &[Corner])], least: f32) -> Option<char> {
    let (outer, hole, sign) = match lines[..] {
        [(_, outer), (_, hole)] => (outer, hole, None),
        [(_, outer), (_, hole), (_, sign)] => (outer, hole, Some(sign)),
        _ => return None,
    };
    let (outer, hole) = (Around::of(outer, least)?, Around::of(hole, least)?);
    let corners = [(hole.left, hole.low, true), (hole.right, hole.high, true)];
    let is_frame = WIDTHS.contains(&outer.width())
        && corners.iter().all(|corner| outer.holds(corner))
        && outer.part * hole.part < 0.
        && outer.part.abs() > FULL
        && hole.width() > 0.6 * outer.width();
    let is_free = hole.part.abs() > FULL && !hole.is_bent && (!outer.is_bent || outer.is_cut);
    match sign {
        _ if !is_frame => None,
        // The end of a tick runs into the frame, and the hole goes around the rest of it.
        None => (is_free || hole.part.abs() < FULL).then_some(if is_free { FREE } else { TICKED }),
        Some(sign) => {
            let is_ticked = is_free && sign.iter().all(|p| hole.holds(p)) && is_tick(sign);
            is_ticked.then_some(TICKED)
        }
    }
}

impl FontInfo {
    /// The text of a glyph, or the box that it draws instead. The font is asked only where the file tells nothing, or
    /// a sign that hardly any text has. No text is given back if that sign is wrong and the box holds an unknown one, so
    /// that the page is known to say more.
    pub(super) fn box_drawn(
        &self,
        code: u32,
        width: usize,
        text: Option<String>,
    ) -> Option<String> {
        let can_be_box = text.as_deref().is_none_or(|text| {
            let mut chars = text.chars();
            chars.next().is_some_and(|c| match c {
                '\u{e000}'..='\u{f8ff}' | '\u{fffd}' | '¡'..='¿' => true,
                _ => self.is_pictures && !c.is_whitespace() && !is_box(c),
            }) && chars.next().is_none()
        });
        // No sign of the font Symbol has one of these numbers. Who writes one wants the empty box that a font shows for
        // what it does not have.
        let first = text.as_deref().and_then(|text| text.chars().next());
        let is_unset = self.is_pictures && matches!(first, Some('\u{f07f}'..='\u{f09f}'));
        let drawn = || {
            let program = self.embedded_font_data.as_deref()?;
            let key = self.key_of(code, width)?;
            // At the first place a font keeps the picture for what it does not have.
            let place = self.place_of(key).filter(|place| *place != 0);
            let place = place.or(is_unset.then_some(0))?;
            let mut outlines = Outlines::new(program, &self.glyph_steps)?;
            // To open the program takes some time for each of its glyphs.
            self.glyph_steps
                .take(LOOK + usize::from(outlines.count()) / 8)?;
            let least = if place == 0 { LACKING } else { SQUARE };
            box_of(&outlines.path(place)?, least)
        };
        let found = (can_be_box && self.subtype != "Type3")
            .then(drawn)
            .flatten();
        // The keys of fonts for signs. Other private numbers are those of icons, and nobody misses one.
        let is_key = |c: char| matches!(c, '\u{f000}'..='\u{f0ff}' | '¡'..='¿');
        match found {
            Some(Drawn::Box(own)) => Some(own.to_string()),
            Some(Drawn::Unknown) => text.filter(|text| !text.starts_with(is_key)),
            None => text,
        }
    }
}
