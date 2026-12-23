//! Which drawings of a binary deck surely stand on a dark ground.
//!
//! A table that came from Word is a drawing without a ground of its own. On a dark slide its letters are
//! white, and by the drawing alone nobody can tell whether they show: on white paper they would not. The
//! deck tells it, by the shapes drawn before the picture, those of its master and the ground of the
//! slide. What is not surely dark counts as light, and then white letters stay out as before.
use super::{Shape, child, shapes};
use crate::{
    ppt_hidden::COLOR_SCHEME,
    ppt_pictures::{
        BACKGROUND, BSTORE, FBSE, FILL_FLAGS, FILLED, FSP, MASTER_BACKGROUND, MASTER_OBJECTS,
        PATRIARCH, PROPERTIES, USES_FILLED, pib, properties, records, slide_master_ref,
    },
    ppt_tables::{Listed, read_u32},
};
use std::{collections::HashMap, rc::Rc};

/// The luminance up to which a ground stands out from white by 3 to 1, the least that WCAG 2 allows
/// below large letters.
const DARK: f64 = 1.05 / 3.0 - 0.05;
/// How many shapes are looked at below the drawings of a deck.
const LOOKS: usize = 1 << 22;
/// How many masters follow one another at most: a title master and the main one.
const MASTERS: usize = 8;
/// What a slide takes from its master, beside its shapes and its background: the colours, and any of
/// these.
const MASTER_SCHEME: u16 = 0x0002;
const ANY: u16 = MASTER_OBJECTS | MASTER_SCHEME | MASTER_BACKGROUND;
/// The flags of the shape that stands for a group, and of the one for all shapes of a slide.
const GROUPS: u8 = 0x01 | PATRIARCH;
const DRAWING_GROUP: u16 = 0x040B;
const DGG_CONTAINER: u16 = 0xF000;
/// How a shape in a deck changes the colours of its picture ([MS-PPT] `RecolorInfoAtom`).
const RECOLOURED: u16 = 0x0FE7;
/// Properties of a shape ([MS-ODRAW] 2.3): how far it is turned, the kind of its fill, the colours at
/// both ends of it, how much they cover, those between them, how broad its line is, and the shape of
/// the master that it follows.
const ROTATION: u16 = 0x0004;
const FILL_TYPE: u16 = 0x0180;
const FILL_COLOUR: u16 = 0x0181;
const FILL_OPACITY: u16 = 0x0182;
const FILL_BACK: u16 = 0x0183;
const BACK_OPACITY: u16 = 0x0184;
const FILL_SHADES: u16 = 0x0197;
const LINE_WIDTH: u16 = 0x01CB;
const MASTER_SHAPE: u16 = 0x0301;
/// A colour that covers all below it.
const WHOLE: u32 = 0x1_0000;
/// The width from which a line can hide small letters: four and a half points.
const BROAD: u32 = 57_150;
/// "The colour of the fill, made darker" ([MS-ODRAW] 2.2.2), without the byte that says how much.
const DARKENED: u32 = 0x1000_01F0;

/// What a shape says of its fill.
#[derive(Clone, Copy, Default)]
struct Fill {
    filled: Option<bool>,
    kind: Option<u32>,
    from: Option<u32>,
    to: Option<u32>,
    /// It has other colours between the two, or a line that hides letters.
    more: bool,
    /// What stands below it shows through.
    thin: bool,
    turned: bool,
    /// The shape whose properties stand in for those that it does not have.
    master: Option<u32>,
}

/// What a shape paints over what stands below it.
#[derive(Clone, Copy)]
enum Paint {
    Nothing,
    /// Colours of the deck: the only one twice, or those between which it changes.
    Colours(u32, u32),
    Picture,
    Unknown,
}

/// A shape by its frame, if that is known, and what it paints there.
struct Painted(Option<[f64; 4]>, Paint);

/// What a slide or a master says of the ground on which its shapes stand.
struct Says {
    ground: Option<Paint>,
    scheme: Option<Scheme>,
    /// Whether it takes the shapes, the ground and the colours of its master.
    takes: [bool; 3],
}

/// What a master has below the shapes of its slides.
struct Master {
    /// Its own shapes, without the places that it only holds for those of the slides.
    painted: Vec<Painted>,
    /// What each of its shapes says of its fill, together with the masters that it follows, by its number.
    fills: HashMap<u32, Fill>,
    says: Says,
}

pub(crate) struct Grounds<'a> {
    masters: &'a HashMap<u32, Listed<'a>>,
    /// Which pictures of the deck are drawings, up to the last one.
    drawings: Vec<bool>,
    /// Those that a slide with a drawing asked for, by their places in the file.
    known: HashMap<Option<usize>, Rc<Master>>,
    looks: usize,
}

impl Fill {
    fn of(body: &[u8]) -> Self {
        let mut fill = Self::default();
        let tables = records(body).filter(|record| PROPERTIES.contains(&record.2));
        for (property, _, value) in properties(tables) {
            match property {
                FILL_FLAGS if value & USES_FILLED != 0 => fill.filled = Some(value & FILLED != 0),
                FILL_TYPE => fill.kind = Some(value),
                FILL_COLOUR => fill.from = Some(value),
                FILL_BACK => fill.to = Some(value),
                // How long the list of them is.
                FILL_SHADES => fill.more |= value != 0,
                FILL_OPACITY | BACK_OPACITY => fill.thin |= value != WHOLE,
                LINE_WIDTH => fill.more |= value >= BROAD,
                ROTATION => fill.turned = value != 0,
                MASTER_SHAPE => fill.master = Some(value),
                _ => {}
            }
        }
        fill
    }

    /// With what the shape that it follows says where it says nothing.
    fn whole(self, masters: &[Rc<Master>]) -> Self {
        let find = |id| masters.iter().find_map(|master| master.fills.get(&id));
        let Some(master) = self.master.and_then(find) else {
            return self;
        };
        Self {
            filled: self.filled.or(master.filled),
            kind: self.kind.or(master.kind),
            from: self.from.or(master.from),
            to: self.to.or(master.to),
            more: self.more || master.more,
            thin: self.thin || master.thin,
            ..self
        }
    }

    /// A shape has a fill unless it says that it has none.
    fn paint(&self) -> Paint {
        match (self.filled, self.kind.unwrap_or(0)) {
            _ if self.more => Paint::Unknown,
            (Some(false), _) => Paint::Nothing,
            (_, 1..=3) => Paint::Picture,
            (_, 0) => self
                .from
                .map_or(Paint::Unknown, |own| Paint::Colours(own, own)),
            (_, 4..=8) => match (self.from, self.to) {
                (Some(from), Some(to)) => Paint::Colours(from, to),
                _ => Paint::Unknown,
            },
            _ => Paint::Unknown,
        }
    }
}

/// The eight colours of a slide ([MS-PPT] `SlideSchemeColorSchemeAtom`).
#[derive(Clone, Copy)]
struct Scheme([[u8; 4]; 8]);

impl Scheme {
    /// The red, green and blue of a colour ([MS-ODRAW] 2.2.2), if it is one or a number of the scheme.
    fn rgb(self, colour: u32) -> Option<[u8; 3]> {
        let [red, green, blue, kind] = colour.to_le_bytes();
        match kind {
            0 | 0x02 | 0x04 => Some([red, green, blue]),
            0x08 => self
                .0
                .get(usize::from(red))
                .map(|own| [own[0], own[1], own[2]]),
            _ => None,
        }
    }

    fn dark(self, colour: u32) -> bool {
        let linear = |part: u8| match f64::from(part) / 255.0 {
            part if part <= 0.040_45 => part / 12.92,
            part => ((part + 0.055) / 1.055).powf(2.4),
        };
        self.rgb(colour).is_some_and(|[red, green, blue]| {
            0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue) <= DARK
        })
    }

    /// Whether every colour of the paint is surely dark. All between two dark ones are.
    fn covers(self, paint: Paint) -> bool {
        match paint {
            Paint::Nothing => true,
            Paint::Colours(from, to) => {
                let darkened = to & 0xFF00_FFFF == DARKENED;
                self.dark(from) && (darkened || self.dark(to))
            }
            Paint::Picture | Paint::Unknown => false,
        }
    }

    /// Whether white shows on the ground of a slide. A picture there does not say how light it is. The
    /// text of the slide stands on it too, and does so in white where it is dark.
    fn below(self, ground: Paint) -> bool {
        let [red, green, blue, _] = self.0[1];
        match ground {
            Paint::Nothing => false,
            Paint::Picture => [red, green, blue].iter().all(|part| *part >= 0xF0),
            paint => self.covers(paint),
        }
    }
}

impl Painted {
    /// Whether it may stand below something with this frame.
    fn meets(&self, [left, top, right, bottom]: [f64; 4]) -> bool {
        let meets =
            |own: [f64; 4]| own[0] < right && left < own[2] && own[1] < bottom && top < own[3];
        self.0.is_none_or(meets)
    }
}

/// The type of a shape, and what [MS-ODRAW] 2.2.40 says of it: its number and its flags.
fn form(shape: &[u8]) -> Option<(u16, &[u8])> {
    let form = records(shape).find(|record| record.2 == FSP)?;
    Some((form.1, form.3))
}

/// The shapes with what they paint, in the order in which they are drawn.
fn painted(shapes: &[Shape], masters: &[Rc<Master>]) -> Vec<Painted> {
    let mut turned = vec![false; shapes.len()];
    let each = shapes.iter().enumerate().map(|(at, shape)| {
        let fill = Fill::of(shape.body).whole(masters);
        turned[at] = fill.turned || shape.owner.is_some_and(|owner| turned[owner]);
        let (kind, flags) = form(shape.body).unwrap_or_default();
        // A line has no ground, and a group has only that of its members.
        let line = matches!(kind, 20 | 32..=40) && !fill.more;
        let group = flags.get(4).is_some_and(|flags| flags & GROUPS != 0);
        let paint = if shape.hidden || group || line || ground(flags) {
            Paint::Nothing
        } else if pib(shape.body).is_some() {
            Paint::Unknown
        } else {
            fill.paint()
        };
        // The sides of a mirrored shape can stand in the other order.
        let frame = shape.frame.filter(|_| !turned[at]);
        let frame = frame.map(|[left, top, right, bottom]| {
            [
                left.min(right),
                top.min(bottom),
                left.max(right),
                top.max(bottom),
            ]
        });
        Painted(frame, paint)
    });
    each.collect()
}

/// Whether a shape with these flags is the ground of its slide.
fn ground(flags: &[u8]) -> bool {
    flags.get(5).is_some_and(|flags| flags & BACKGROUND != 0)
}

impl Says {
    fn of(holder: &[u8], shapes: &[Shape]) -> Self {
        let mut grounds = shapes.iter().map(|shape| shape.body);
        let own = grounds.find(|body| form(body).is_some_and(|(_, flags)| ground(flags)));
        // A master also lists other colours to choose from.
        let scheme = records(holder).find(|record| (record.1, record.2) == (1, COLOR_SCHEME));
        let scheme = scheme.and_then(|record| record.3.as_chunks::<4>().0.first_chunk::<8>());
        let ground = own.map(Fill::of).filter(|fill| !fill.thin);
        Self {
            ground: ground.map(|fill| fill.paint()),
            scheme: scheme.map(|colours| Scheme(*colours)),
            takes: [MASTER_OBJECTS, MASTER_BACKGROUND, MASTER_SCHEME]
                .map(|what| slide_master_ref(holder, what).is_some()),
        }
    }

    /// The first of a slide and its masters that does not take from its own master what `at` tells.
    fn last<'b>(&'b self, masters: &'b [Rc<Master>], at: usize) -> Option<&'b Self> {
        let mut all = std::iter::once(self).chain(masters.iter().map(|master| &master.says));
        all.find(|says| !says.takes[at])
    }
}

impl Master {
    fn read(holder: &[u8], shapes: &[Shape], masters: &[Rc<Self>]) -> Self {
        let mut painted = painted(shapes, masters);
        let mut own = shapes.iter().map(|shape| shape.role().is_none());
        painted.retain(|_| own.next() == Some(true));
        let fills = shapes.iter().filter_map(|shape| {
            let (_, form) = form(shape.body)?;
            Some((read_u32(form, 0)?, Fill::of(shape.body).whole(masters)))
        });
        Self {
            painted,
            fills: fills.collect(),
            says: Says::of(holder, shapes),
        }
    }
}

impl<'a> Grounds<'a> {
    /// Of a deck with these masters.
    pub(crate) fn new(document: &[u8], masters: &'a HashMap<u32, Listed<'a>>) -> Self {
        let group = child(document, DRAWING_GROUP).and_then(|group| child(group, DGG_CONTAINER));
        let store = group.and_then(|group| child(group, BSTORE));
        let entries = records(store.unwrap_or_default()).filter(|record| record.2 == FBSE);
        // `btWin32`: 2 is an EMF, 3 a WMF.
        let mut drawings: Vec<bool> = entries
            .map(|entry| matches!(entry.3.first(), Some(2 | 3)))
            .collect();
        drawings.truncate(
            drawings
                .iter()
                .rposition(|own| *own)
                .map_or(0, |last| last + 1),
        );
        Self {
            masters,
            drawings,
            known: HashMap::new(),
            looks: LOOKS,
        }
    }

    /// The masters that a slide follows, the nearest first; nothing if one of them is not known.
    fn masters(&mut self, slide: &[u8]) -> Option<Vec<Rc<Master>>> {
        let mut listed = Vec::new();
        let mut next = slide_master_ref(slide, ANY);
        while let Some(id) = next {
            let own = self.masters.get(&id).filter(|_| listed.len() < MASTERS)?;
            next = slide_master_ref(own.body, ANY);
            listed.push(own);
        }
        let mut found: Vec<Rc<Master>> = Vec::new();
        for own in listed.into_iter().rev() {
            if !self.known.contains_key(&own.place) {
                let shapes = shapes(own.body);
                self.looks = self.looks.checked_sub(shapes.len())?;
                let read = Master::read(own.body, &shapes, &found);
                self.known.insert(own.place, Rc::new(read));
            }
            found.insert(0, self.known.get(&own.place)?.clone());
        }
        Some(found)
    }

    /// Which of the shapes of a slide are drawings that surely stand on a dark ground, by their places,
    /// up to the last one.
    pub(crate) fn dark(&mut self, slide: &[u8], shapes: &[Shape]) -> Vec<bool> {
        if self.drawings.is_empty() {
            return Vec::new();
        }
        let drawing = |shape: &Shape| {
            let drawn = pib(shape.body).and_then(|at| self.drawings.get(at));
            drawn == Some(&true) && !shape.hidden && shape.parts.added(RECOLOURED).is_none()
        };
        let mut dark: Vec<bool> = shapes.iter().map(drawing).collect();
        if !dark.contains(&true) {
            return Vec::new();
        }
        let Some(masters) = self.masters(slide) else {
            return Vec::new();
        };
        let says = Says::of(slide, shapes);
        let ground = says.last(&masters, 1).and_then(|own| own.ground);
        let scheme = says.last(&masters, 2).and_then(|own| own.scheme);
        let (Some(ground), Some(scheme)) = (ground, scheme) else {
            return Vec::new();
        };
        let ground = scheme.below(ground);
        // What stands below the next shape and is not surely dark.
        let mut light: Vec<&Painted> = Vec::new();
        let mut takes = says.takes[0];
        for master in &masters {
            if !takes {
                break;
            }
            let Some(looks) = self.looks.checked_sub(master.painted.len()) else {
                return Vec::new();
            };
            self.looks = looks;
            light.extend(master.painted.iter().filter(|own| !scheme.covers(own.1)));
            takes = master.says.takes[0];
        }
        let own = painted(shapes, &masters);
        for ((shape, painted), dark) in shapes.iter().zip(&own).zip(&mut dark) {
            if *dark {
                // A picture has a fill only if it says so.
                let fill = Fill::of(shape.body).whole(&masters);
                let own = (fill.filled == Some(true)).then(|| scheme.covers(fill.paint()));
                *dark = match painted.0 {
                    Some(_) if own.is_some() && !fill.thin => own == Some(true),
                    Some(frame) => {
                        self.looks = self.looks.saturating_sub(light.len());
                        let sure = ground && own != Some(false) && self.looks > 0;
                        sure && !light.iter().any(|own| own.meets(frame))
                    }
                    None => false,
                };
            }
            if !scheme.covers(painted.1) {
                light.push(painted);
            }
        }
        dark
    }
}
