//! Where the shapes of a slide stand on it, and which of them nobody sees.
//!
//! A placeholder takes its place from the layout or the master, and the members of a group count in
//! the space of their group. With both resolved it can be told which shapes stand wholly beside the
//! slide, and which texts lie wholly under an opaque picture or box: an old version, the prompts of a
//! template, what somebody parked beside the slide. What an animation names can come to show.
use super::{
    package::{self, Package},
    slides::{Kind, Shape, scan},
    xml::Tags,
};
use crate::{pictures, sheet_media::links};
use doctwill_core::{Format, Limits};
use quick_xml::events::Event;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    io::Read,
    rc::Rc,
};

/// How much of a text a picture or a box has to hide. Two frames that somebody laid over each other
/// by hand differ by less than the rest.
const WHOLE: f64 = 0.99;
/// How much of a title has to lie behind other words for them to stand in its place.
const REPLACED: f64 = 0.5;
/// How many covers of a slide are looked at: the largest ones, and those on top.
const COVERS: usize = 256;
/// How many times the largest picture that the limits allow is looked through in one deck.
const PICTURES: u64 = 4;

/// What a shape lays over the ones below it.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) enum Cover {
    #[default]
    Nothing,
    Colour,
    /// The relationship of the picture.
    Picture(String),
}

/// The kinds of placeholders that take their place from one another.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    Title,
    Body,
    Head,
    Foot,
    Date,
    Number,
}

impl Family {
    pub fn of(kind: Option<&str>) -> Self {
        match kind {
            Some("title" | "ctrTitle") => Self::Title,
            Some("hdr") => Self::Head,
            Some("ftr") => Self::Foot,
            Some("dt") => Self::Date,
            Some("sldNum") => Self::Number,
            _ => Self::Body,
        }
    }
}

/// A placeholder of a layout or a master.
#[derive(Clone)]
struct Holder {
    family: Family,
    number: Option<u32>,
    place: Option<[i64; 4]>,
    turn: (i64, bool, bool),
    square: Option<bool>,
    /// The layout does not have it.
    master: bool,
}

/// Where a shape shows on the slide: its left, top, right and bottom.
#[derive(Clone, Copy)]
struct Spot {
    sides: [f64; 4],
    upright: bool,
}

impl Spot {
    fn area(&self) -> f64 {
        let [left, top, right, bottom] = self.sides;
        (right - left).max(0.0) * (bottom - top).max(0.0)
    }

    /// The share of it that another one covers.
    fn under(&self, other: &Self) -> f64 {
        let ([a, b, c, d], [p, q, r, s]) = (self.sides, other.sides);
        let shared = (c.min(r) - a.max(p)).max(0.0) * (d.min(s) - b.max(q)).max(0.0);
        shared / self.area().max(1.0)
    }

    fn beside(&self, [width, height]: [f64; 2]) -> bool {
        let [left, top, right, bottom] = self.sides;
        left >= width || top >= height || right <= 0.0 && left < 0.0 || bottom <= 0.0 && top < 0.0
    }
}

/// How the places in a group come to the slide: `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy)]
struct Space([f64; 6]);

impl Space {
    const SLIDE: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn point(&self, x: f64, y: f64) -> [f64; 2] {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }

    /// This one after `first`.
    fn after(&self, first: Self) -> Self {
        let [a, b, c, d, ..] = self.0;
        let [p, q, r, s, t, u] = first.0;
        let [e, f] = self.point(t, u);
        Self([
            a * p + c * q,
            b * p + d * q,
            a * r + c * s,
            b * r + d * s,
            e,
            f,
        ])
    }

    /// A turn about the middle of a frame that is mirrored first.
    fn turned((angle, across, over): (i64, bool, bool), [x, y, width, height]: [f64; 4]) -> Self {
        if angle == 0 && !across && !over {
            return Self::SLIDE;
        }
        let (sin, cos) = (angle as f64 / 60_000.0).to_radians().sin_cos();
        let sign = |mirrored: bool| if mirrored { -1.0 } else { 1.0 };
        let [a, b] = [cos, sin].map(|part| part * sign(across));
        let [c, d] = [-sin, cos].map(|part| part * sign(over));
        let (x, y) = (x + width / 2.0, y + height / 2.0);
        Self([a, b, c, d, x - a * x - c * y, y - b * x - d * y])
    }

    /// The space of a group with this frame, whose members count in `inner`.
    fn group(frame: [f64; 4], inner: [f64; 4]) -> Self {
        let scale = |own: f64, counted: f64| if counted > 0.0 { own / counted } else { 1.0 };
        let (across, down) = (scale(frame[2], inner[2]), scale(frame[3], inner[3]));
        let (x, y) = (frame[0] - inner[0] * across, frame[1] - inner[1] * down);
        Self([across, 0.0, 0.0, down, x, y])
    }

    fn spot(&self, [x, y, width, height]: [f64; 4]) -> Spot {
        let corners = [
            self.point(x, y),
            self.point(x + width, y),
            self.point(x, y + height),
            self.point(x + width, y + height),
        ];
        let side = |at: usize, pick: fn(f64, f64) -> f64| {
            corners
                .iter()
                .map(|corner| corner[at])
                .fold(corners[0][at], pick)
        };
        let [a, b, c, d, ..] = self.0;
        Spot {
            sides: [
                side(0, f64::min),
                side(1, f64::min),
                side(0, f64::max),
                side(1, f64::max),
            ],
            upright: a > 0.0 && d > 0.0 && b.abs() < a / 1000.0 && c.abs() < d / 1000.0,
        }
    }
}

/// What the slides of a deck share.
pub(super) struct Scene {
    /// The slide in hand.
    pub part: String,
    size: Option<Option<[f64; 2]>>,
    /// The placeholders of the layouts and masters that were read.
    holders: HashMap<String, Rc<Vec<Holder>>>,
    opaque: HashMap<String, bool>,
    /// The pixels that may still be looked through.
    pixels: u64,
    limits: Limits,
}

impl Scene {
    pub fn new(limits: Limits) -> Self {
        Self {
            part: String::new(),
            size: None,
            holders: HashMap::new(),
            opaque: HashMap::new(),
            pixels: limits.max_pixels.saturating_mul(PICTURES),
            limits,
        }
    }

    /// The shapes that nobody sees on the slide in hand, by their place in `shapes`.
    pub fn unseen(&mut self, package: &mut Package<'_>, xml: &str, shapes: &[Shape]) -> Vec<usize> {
        let Some(size) = *self.size.get_or_insert_with(|| slide_size(package)) else {
            return Vec::new();
        };
        let spots = self.spots(package, shapes);
        let Some(moving) = moving(xml, shapes) else {
            return Vec::new();
        };
        let still = |at: usize| !moving[at] && shapes[at].kind != Kind::Group;
        // A line or a box without words says nothing, wherever it stands.
        let speaks =
            |shape: &Shape| shape.filled || matches!(shape.kind, Kind::Picture | Kind::Other);
        let mut gone = vec![false; shapes.len()];
        for (at, spot) in spots.iter().enumerate() {
            let beside = spot.is_some_and(|spot| spot.beside(size));
            gone[at] = beside && still(at) && speaks(&shapes[at]);
        }
        let mut covers: Vec<_> = (spots.iter().zip(shapes).enumerate())
            .filter(|&(at, (_, shape))| still(at) && !gone[at] && !shape.clear)
            .filter(|(_, (_, shape))| shape.cover != Cover::Nothing)
            .filter_map(|(at, (spot, _))| Some((at, (*spot)?)))
            .filter(|(_, spot)| spot.upright)
            .collect();
        if covers.len() > COVERS {
            covers.sort_by_key(|(at, spot)| Reverse((spot.area() as u128, *at)));
            covers.truncate(COVERS);
        }
        // A picture is opened when it lies on words, and once.
        let mut solid = vec![None; covers.len()];
        for (at, spot) in spots.iter().enumerate() {
            let (Some(spot), true) = (spot, still(at) && !gone[at] && shapes[at].filled) else {
                continue;
            };
            gone[at] = covers.iter().zip(&mut solid).any(|((over, cover), solid)| {
                *over > at
                    && spot.under(cover) >= WHOLE
                    && *solid.get_or_insert_with(|| self.hides(package, &shapes[*over]))
            });
        }
        self.keep_title(&mut gone, shapes, &spots);
        (0..shapes.len()).filter(|&at| gone[at]).collect()
    }

    /// People lay a picture over the title of a slide, or move the title beside it, to give the slide
    /// a name that does not show. Such a title stays, unless another one shows or other words stand in
    /// its place: then it is what the slide was called before.
    fn keep_title(&self, gone: &mut [bool], shapes: &[Shape], spots: &[Option<Spot>]) {
        let title = |at: usize| {
            let holder = shapes[at].holder.map(|(family, _)| family);
            shapes[at].filled && holder == Some(Family::Title)
        };
        if (0..shapes.len()).any(|at| title(at) && !gone[at]) {
            return;
        }
        let Some(at) = (0..shapes.len()).find(|&at| title(at) && gone[at]) else {
            return;
        };
        let replaced = spots[at].is_some_and(|spot| {
            (at + 1..shapes.len()).any(|over| {
                shapes[over].filled
                    && !gone[over]
                    && spots[over].is_some_and(|other| spot.under(&other) >= REPLACED)
            })
        });
        gone[at] = replaced;
    }

    fn spots(&mut self, package: &mut Package<'_>, shapes: &[Shape]) -> Vec<Option<Spot>> {
        let mut spots = Vec::with_capacity(shapes.len());
        let mut spaces: Vec<Space> = Vec::with_capacity(shapes.len());
        for shape in shapes {
            let around = shape.owner.and_then(|owner| spaces.get(owner));
            let around = around.copied().unwrap_or(Space::SLIDE);
            let (place, turn) = match (shape.place, shape.holder) {
                (None, Some(own)) => {
                    let holder = self.holder(package, own);
                    let turn = holder.as_ref().map_or(shape.turn, |holder| holder.turn);
                    (holder.and_then(|holder| holder.place), turn)
                }
                (place, _) => (place, shape.turn),
            };
            // Words hang out of a frame that has no height, and nobody knows how far.
            let roomy = |[_, _, width, height]: &[i64; 4]| *width > 0 && *height > 0;
            let place = place.filter(|place| shape.kind != Kind::Text || roomy(place));
            let place = place.map(|place| place.map(|side| side as f64));
            let own = place.map(|place| around.after(Space::turned(turn, place)));
            spots.push(place.zip(own).map(|(place, own)| own.spot(place)));
            spaces.push(match (shape.kind, place, own) {
                (Kind::Group, Some(place), Some(own)) => {
                    let inner = shape.inner.map(|inner| inner.map(|side| side as f64));
                    own.after(Space::group(place, inner.unwrap_or(place)))
                }
                _ => around,
            });
        }
        spots
    }

    /// Whether the outline of a shape is a rectangle. A placeholder can take it from its layout. A
    /// picture without one is a rectangle, a box without one does not show.
    fn square(&mut self, package: &mut Package<'_>, shape: &Shape) -> bool {
        let given = shape.square.or_else(|| {
            let holder = self.holder(package, shape.holder?)?;
            holder.square
        });
        given.unwrap_or(shape.kind == Kind::Picture || shape.holder.is_some())
    }

    fn hides(&mut self, package: &mut Package<'_>, shape: &Shape) -> bool {
        if !self.square(package, shape) {
            return false;
        }
        let id = match &shape.cover {
            Cover::Nothing => return false,
            Cover::Colour => return true,
            Cover::Picture(id) => id,
        };
        let Ok(files) = links(&mut package.zip, &self.part, "image") else {
            return false;
        };
        let Some(file) = files.get(id) else {
            return false;
        };
        if let Some(&known) = self.opaque.get(file) {
            return known;
        }
        let answer = self.opaque(package, file).unwrap_or(false);
        self.opaque.insert(file.clone(), answer);
        answer
    }

    /// Whether a picture lets nothing through. One that cannot be read shows nothing, and the ground of
    /// a drawing is open.
    fn opaque(&mut self, package: &mut Package<'_>, part: &str) -> Option<bool> {
        let most = self.limits.max_media_bytes as u64;
        let file = package.zip.by_name(part).ok()?;
        if file.size() > most || self.pixels == 0 {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(most).read_to_end(&mut bytes).ok()?;
        use Format::*;
        if !matches!(
            pictures::identify(&bytes)?,
            Png | Jpeg | Bmp | Dib | Gif | Tiff | Webp
        ) {
            return None;
        }
        let page = pictures::decode(&bytes, &self.limits).ok()?.next()?.ok()?;
        let pixels = u64::from(page.image.width()) * u64::from(page.image.height());
        self.pixels = self.pixels.saturating_sub(pixels);
        let pale = || {
            page.image
                .to_rgba8()
                .pixels()
                .any(|pixel| pixel[3] < u8::MAX)
        };
        Some(!page.image.color().has_alpha() || !pale())
    }

    /// The placeholder of the layout that one of the slide stands for, or that of the master.
    fn holder(
        &mut self,
        package: &mut Package<'_>,
        (family, number): (Family, Option<u32>),
    ) -> Option<Holder> {
        let part = self.part.clone();
        let layout = match self.holders.get(&part) {
            Some(known) => known.clone(),
            None => {
                let layout = links(&mut package.zip, &part, "slideLayout").ok();
                let layout = layout.and_then(|links| links.into_values().next());
                let holders = layout.map(|layout| self.layout(package, layout));
                let holders = holders.unwrap_or_default();
                // The slides are read one after the other.
                self.holders
                    .retain(|part, _| !part.starts_with("ppt/slides/"));
                self.holders.insert(part, holders.clone());
                holders
            }
        };
        let numbered = |own: u32| {
            let mut known = layout.iter();
            known.find(|holder| !holder.master && holder.number == Some(own))
        };
        let alike = |master: bool| {
            let mut known = layout.iter();
            known.find(|holder| holder.master == master && holder.family == family)
        };
        let found = number.and_then(numbered);
        let found = found.or_else(|| alike(false).filter(|_| number.is_none_or(|own| own == 0)));
        found.or_else(|| alike(true)).cloned()
    }

    /// The placeholders of a layout, and behind them those of its master.
    fn layout(&mut self, package: &mut Package<'_>, part: String) -> Rc<Vec<Holder>> {
        if let Some(known) = self.holders.get(&part) {
            return known.clone();
        }
        let mut holders = holders(package, &part, false);
        let master = links(&mut package.zip, &part, "slideMaster").ok();
        if let Some(master) = master.and_then(|links| links.into_values().next()) {
            let above = match self.holders.get(&master) {
                Some(known) => known.clone(),
                None => {
                    let above = Rc::new(self::holders(package, &master, true));
                    self.holders.insert(master, above.clone());
                    above
                }
            };
            for holder in &mut holders {
                let same = above.iter().find(|above| above.family == holder.family);
                let Some(same) = same else {
                    continue;
                };
                holder.square = holder.square.or(same.square);
                if holder.place.is_none() {
                    (holder.place, holder.turn) = (same.place, same.turn);
                }
            }
            holders.extend(above.iter().cloned());
        }
        let holders = Rc::new(holders);
        self.holders.insert(part, holders.clone());
        holders
    }
}

/// The placeholders of one layout or master. A part that cannot be read gives none, and it is for
/// others to say so.
fn holders(package: &mut Package<'_>, part: &str, master: bool) -> Vec<Holder> {
    let state = (package.broken, package.transcode);
    let xml = package::text(package, part);
    (package.broken, package.transcode) = state;
    let Ok(Some(xml)) = xml else {
        return Vec::new();
    };
    let Ok((found, _)) = scan(&xml) else {
        return Vec::new();
    };
    let shapes = found.shapes.into_iter();
    let shapes = shapes.filter_map(|shape| {
        let (family, number) = shape.holder?;
        Some(Holder {
            family,
            number,
            place: shape.place,
            turn: shape.turn,
            square: shape.square,
            master,
        })
    });
    shapes.collect()
}

/// The width and the height of the slides.
fn slide_size(package: &mut Package<'_>) -> Option<[f64; 2]> {
    let xml = crate::tree::text(&mut package.zip, "ppt/presentation.xml").ok()?;
    let mut tags = Tags::new(&xml, false);
    loop {
        match tags.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == "sldSz" => {
                let side = |key: &str| -> Option<f64> {
                    let value = tag.try_get_attribute(key).ok().flatten()?.value;
                    value.trim().parse().ok().filter(|side| *side > 0.0)
                };
                return Some([side("cx")?, side("cy")?]);
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// Which shapes an animation names, by themselves or by a group around them. `None` when it names one
/// in a way that nobody knows.
fn moving(xml: &str, shapes: &[Shape]) -> Option<Vec<bool>> {
    const NAMED: &str = "spid=";
    let mut ids = HashSet::new();
    for at in memchr::memmem::find_iter(xml.as_bytes(), NAMED) {
        let value = &xml[at + NAMED.len()..];
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let value = value[1..].split(quote).next()?.trim();
        // An embedded object names its picture in the older markup.
        if !value.starts_with("_x") {
            ids.insert(value.parse::<u32>().ok()?);
        }
    }
    let mut moving: Vec<bool> = Vec::with_capacity(shapes.len());
    for shape in shapes {
        let own = shape.id.is_some_and(|id| ids.contains(&id));
        let around = shape
            .owner
            .is_some_and(|owner| moving.get(owner) == Some(&true));
        moving.push(own || around);
    }
    Some(moving)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_of_a_turned_and_scaled_group_stands_where_it_shows() {
        // A group at (100, 100), twice as large as its members count, turned by a quarter.
        let frame = [100.0, 100.0, 200.0, 100.0];
        let quarter = Space::turned((5_400_000, false, false), frame);
        let space = quarter.after(Space::group(frame, [0.0, 0.0, 100.0, 50.0]));
        let spot = space.spot([0.0, 0.0, 10.0, 10.0]);
        let sides = spot.sides.map(f64::round);
        assert_eq!((sides, spot.upright), ([230.0, 50.0, 250.0, 70.0], false));
        // Mirrored, the first member stands on the right.
        let mirror = Space::turned((0, true, false), frame);
        let space = mirror.after(Space::group(frame, [0.0, 0.0, 100.0, 50.0]));
        let sides = space.spot([0.0, 0.0, 10.0, 10.0]).sides.map(f64::round);
        assert_eq!(sides, [280.0, 100.0, 300.0, 120.0]);
    }

    #[test]
    fn a_frame_of_no_size_in_the_corner_is_on_the_slide() {
        let beside = |sides| {
            Spot {
                sides,
                upright: true,
            }
            .beside([100.0, 50.0])
        };
        assert!(!beside([0.0, 0.0, 0.0, 0.0]));
        assert!(!beside([-10.0, 0.0, 1.0, 10.0]));
        assert!(beside([-10.0, 0.0, 0.0, 10.0]));
        assert!(beside([100.0, 0.0, 120.0, 10.0]));
        assert!(beside([0.0, 50.0, 10.0, 60.0]));
        assert!(beside([0.0, -20.0, 10.0, -1.0]));
    }
}
