//! Where the shapes of a slide stand on it, and which of them nobody sees.
//!
//! A placeholder takes its place from the layout or the master, and the members of a group count in
//! the space of their group. With both resolved it can be told which shapes stand wholly beside the
//! slide, and which texts or pictures lie wholly under an opaque cover: an old version, the prompts of a
//! template, what somebody parked beside the slide. What an animation names can come to show.
use super::{
    letters::{self, Said, Style},
    package::{self, Package},
    slides::{Kind, Shape, scan},
    xml::Tags,
};
use crate::{
    picture_signs::{File, LEAST, Picture},
    pictures,
    sheet_media::links,
    slide_heads,
    slide_order::{self, Letters, Node, Order, Side, Thing},
    slide_titles::{self, Line, Text},
    threads::{Table, lock},
};
use doctwill_core::{Format, Limits};
use quick_xml::events::Event;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io::Read,
    ops::Range,
    sync::{Arc, Mutex, OnceLock},
};

/// How much of a text a picture or a box has to hide. Two frames that somebody laid over each other
/// by hand differ by less than the rest.
const WHOLE: f64 = 0.99;
/// How many times higher or wider than its frame the words have to be that hang out of it. They are
/// measured by rule of thumb.
const HANGING: f64 = 1.5;
/// How much of a title has to lie behind other words for them to stand in its place.
const REPLACED: f64 = 0.5;
/// How many covers of a slide are looked at: the largest ones, and those on top.
const COVERS: usize = 256;
/// How many times the largest picture that the limits allow is looked through in one deck.
const PICTURES: u64 = 4;
/// A picture with more pixels than a full screen, or in more bytes, is large.
const SCREEN: u64 = 1920 * 1200;
const BYTES: u64 = 2 << 20;
/// So many bytes tell a drawing from a photo.
const HEAD: u64 = 64;
/// How a text box says that its lines run down, the first one on the right, as in Chinese and Japanese.
pub(super) const UPRIGHT: &str = "eaVert";

/// What a shape lays over the ones below it.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) enum Cover {
    #[default]
    Nothing,
    Colour,
    /// The relationship of the picture.
    Picture(String),
}

impl Cover {
    fn pictured(&self) -> bool {
        matches!(self, Self::Picture(_))
    }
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

/// What a slide takes from a placeholder of its layout or master.
#[derive(Clone, Copy)]
struct Holder {
    place: Option<[i64; 4]>,
    turn: (i64, bool, bool),
    square: Option<bool>,
    letters: Style,
}

/// The placeholders of a layout or a master that something can ask for: the first one with each number
/// and the first one of each family. A file can have many thousands, and as many shapes that ask.
#[derive(Default)]
struct Holders {
    numbers: HashMap<u32, Holder>,
    families: [Option<Holder>; 6],
    /// What a master says of the letters of all titles and all other placeholders.
    letters: [Style; 2],
    /// Those of the master, which any number of layouts share.
    master: Option<Arc<Holders>>,
}

/// Where a shape shows on the slide: its left, top, right and bottom.
#[derive(Clone, Copy)]
struct Spot {
    sides: [f64; 4],
    upright: bool,
    /// Its left, top, width and height, and the space that they count in.
    place: [f64; 4],
    space: Space,
}

impl Spot {
    fn area(&self) -> f64 {
        let [left, top, right, bottom] = self.sides;
        (right - left).max(0.0) * (bottom - top).max(0.0)
    }

    /// Whether a line in it runs across the slide. Letters are not mirrored with their frame.
    fn level(&self) -> bool {
        let [a, b, c, d, ..] = self.space.0;
        d > 0.0 && b.abs() < a.abs() / 1000.0 && c.abs() < d / 1000.0
    }

    /// The share of the slide that it takes.
    fn share(&self, [width, height]: [f64; 2]) -> f64 {
        let slide = Space::SLIDE.spot([0.0, 0.0, width, height]);
        slide.under(self)
    }

    /// The share of it that another one covers.
    fn under(&self, other: &Self) -> f64 {
        let ([a, b, c, d], [p, q, r, s]) = (self.sides, other.sides);
        let shared = (c.min(r) - a.max(p)).max(0.0) * (d.min(s) - b.max(q)).max(0.0);
        shared / self.area().max(1.0)
    }

    /// Even a narrow strip may show part of a picture. A slightly turned box may leave
    /// the corners of its bounding rectangle open.
    fn inside(&self, cover: &Self) -> bool {
        let [a, b, c, d] = self.sides;
        let [left, top, right, bottom] = cover.sides;
        let [_, down, across, ..] = cover.space.0;
        down == 0.0
            && across == 0.0
            && a < c
            && b < d
            && left <= a
            && top <= b
            && right >= c
            && bottom >= d
    }

    /// An opaque box laid over a stretched picture, measured in the
    /// picture's coordinates. A turned or mirrored frame is uncertain.
    fn covered(
        &self,
        cover: &Self,
        crop: crate::office_cut::Crop,
    ) -> Option<crate::office_cut::BoxArea> {
        let [x, down, across, y, ..] = self.space.0;
        let [_, slope, tilt, ..] = cover.space.0;
        let [l, t, r, b] = self.sides;
        let [left, top, right, bottom] = cover.sides;
        if x <= 0.
            || y <= 0.
            || [down, across, slope, tilt].iter().any(|n| *n != 0.)
            || l >= r
            || t >= b
            || left.max(l) >= right.min(r)
            || top.max(t) >= bottom.min(b)
        {
            return None;
        }
        let inside = [
            (left.max(l) - l) / (r - l),
            (top.max(t) - t) / (b - t),
            (right.min(r) - l) / (r - l),
            (bottom.min(b) - t) / (b - t),
        ];
        if !inside.iter().all(|n| n.is_finite()) {
            return None;
        }
        // The frame can show only a cropped source rectangle. Convert
        // slide coordinates back into the original image before clipping.
        let [left, top, right, bottom] = inside.map(|n| n as f32);
        let [x0, y0, x1, y1] = crop;
        let (width, height) = (1. - x0 - x1, 1. - y0 - y1);
        Some([
            x0 + left * width,
            y0 + top * height,
            x0 + right * width,
            y0 + bottom * height,
        ])
    }

    fn beside(&self, [width, height]: [f64; 2]) -> bool {
        let [left, top, right, bottom] = self.sides;
        left >= width || top >= height || right <= 0.0 && left < 0.0 || bottom <= 0.0 && top < 0.0
    }

    /// The spot with the room that its words take. A frame stays small when somebody writes more into it
    /// or a program does not measure it, and the words show below it, above it or beside it, as they are
    /// aligned. Each of these counts here.
    fn reach(&self, words: &Words) -> Self {
        let [x, y, width, height] = self.place;
        let [a, b, c, d, ..] = self.space.0;
        // Letters keep their size in a group that is drawn smaller.
        let (across, down) = (a.hypot(b).max(1e-9), c.hypot(d).max(1e-9));
        let [wide, high] = words.room(width * across);
        let more = |needs: f64, has: f64| {
            if needs > has * HANGING {
                needs - has
            } else {
                0.0
            }
        };
        let (wide, high) = (more(wide / across, width), more(high / down, height));
        let place = [x - wide, y - high, width + 2.0 * wide, height + 2.0 * high];
        self.space.spot(place)
    }
}

/// The size of letters that nothing is said of, in hundredths of a point.
const USUAL: f64 = 1800.0;

/// How much room the words of a shape need at least.
#[derive(Default)]
struct Words {
    /// How long they are in one line.
    long: f64,
    letters: f64,
    rows: f64,
    /// Whether a row goes on beyond the frame instead of a new one.
    open: bool,
}

impl Words {
    /// English Metric Units in a hundredth of a point.
    const POINT: f64 = 127.0;
    /// How far the next line is, in sizes of its letters.
    const LINE: f64 = 1.2;

    /// Count them in the markup of a shape. `usual` is the size of letters that nothing else is said of, in
    /// hundredths of a point. The rows of a table are at least one line high, and as high as they say.
    fn count(shape: &str, usual: f64) -> Self {
        let mut tags = Tags::new(shape, false);
        let (mut words, mut table) = (Self::default(), 0.0);
        let (mut size, mut text, mut fresh, mut begun) = (usual, false, false, false);
        while let Ok(event) = tags.read_event() {
            match event {
                Event::Start(tag) | Event::Empty(tag) => match tag.local_name().as_ref() {
                    // What stands in the shape counts for itself.
                    "sp" | "pic" | "graphicFrame" | "grpSp" | "cxnSp" => {
                        if std::mem::replace(&mut begun, true) {
                            break;
                        }
                    }
                    "bodyPr" => {
                        let wrap = tag.try_get_attribute("wrap").ok().flatten();
                        words.open = wrap.is_some_and(|wrap| &*wrap.value == "none");
                    }
                    "tr" => {
                        let own = tag.try_get_attribute("h").ok().flatten();
                        let own = own.and_then(|own| own.value.trim().parse::<f64>().ok());
                        let lines = own.unwrap_or(0.0) / (usual * Self::POINT * Self::LINE);
                        table += lines.max(1.0);
                    }
                    "p" | "br" => fresh = true,
                    "r" | "fld" => size = usual,
                    "rPr" => {
                        let own = tag.try_get_attribute("sz").ok().flatten();
                        let own = own.and_then(|own| own.value.trim().parse().ok());
                        size = own.filter(|own| *own > 0.0).unwrap_or(size);
                    }
                    "t" => text = true,
                    _ => {}
                },
                Event::End(tag) if tag.local_name().as_ref() == "t" => text = false,
                Event::Text(own) if text && !own.trim().is_empty() => {
                    words.rows += f64::from(u8::from(std::mem::take(&mut fresh)));
                    // A letter is about half as wide as it is high, and one of East Asia as wide.
                    let half = |c: char| if c < '\u{1100}' { 1.0 } else { 2.0 };
                    let halves: f64 = own.chars().map(half).sum();
                    words.letters += halves;
                    words.long += halves * size / 2.0;
                }
                Event::Eof => break,
                _ => {}
            }
        }
        if table > 0.0 {
            words = Self {
                long: usual,
                letters: 2.0,
                rows: table,
                open: true,
            };
        }
        words
    }

    /// The width and the height that they need in a frame of this width.
    fn room(&self, width: f64) -> [f64; 2] {
        let line = 2.0 * self.long / self.letters.max(1.0) * Self::POINT * Self::LINE;
        let long = self.long * Self::POINT;
        let rows = self.rows.max(1.0);
        match self.open {
            true => [long / rows, rows * line],
            false => [0.0, rows.max(long / width.max(1.0)) * line],
        }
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
            place: [x, y, width, height],
            space: *self,
        }
    }
}

/// What a look at a slide gives. Each shape is named by its place in the list of shapes.
#[derive(Default)]
pub(super) struct Look {
    /// The shapes that nobody sees.
    pub unseen: Vec<usize>,
    /// The boxes that a picture fills.
    pub filled: Vec<usize>,
    /// The order of reading, if it is not that of the file.
    pub order: Option<Order>,
    /// The title, if no placeholder says so, or if it is only the first lines of one.
    pub title: Option<Title>,
    /// The headings below it.
    pub heads: Vec<Head>,
}

/// A heading within a slide.
pub(super) struct Head {
    /// Where its lines begin, each a paragraph or a break within one.
    pub lines: Vec<usize>,
    /// The same of the line below them in their text, if there is one.
    pub below: Option<usize>,
}

/// The title of a slide.
#[derive(Clone, Copy)]
pub(super) struct Title {
    pub at: usize,
    /// Where the first paragraph of its text begins, and the first line that is not the title any more: a
    /// paragraph, or a break within one.
    pub cut: Option<(usize, usize)>,
}

/// The texts that one sees on a slide.
#[derive(Default)]
struct Texts {
    all: Vec<Text>,
    /// The shape of each, and where its first paragraph begins in the markup of that.
    from: Vec<(usize, usize)>,
}

impl Texts {
    /// Where one sees the letters of a shape.
    fn seen(&self, at: usize) -> Option<[f64; 4]> {
        let own = self.from.binary_search_by_key(&at, |(shape, _)| *shape);
        Some(self.all[own.ok()?].seen)
    }

    /// The one that is the title by its looks.
    fn title(&self, shapes: &[Shape], height: f64) -> Option<Title> {
        let (found, lines) = slide_titles::title(&self.all, height)?;
        let (at, from) = self.from[found];
        let start = shapes[at].span.start;
        let below = self.all[found].lines.get(lines);
        let cut = below.map(|line| (start + from, start + line.at));
        Some(Title { at, cut })
    }

    /// The headings below the title, each with its shape and the one that it names.
    fn heads(
        &self,
        shapes: &[Shape],
        title: Option<Title>,
        shows: &[[f64; 4]],
        height: f64,
        opens: impl FnOnce() -> bool,
    ) -> Vec<slide_heads::Head> {
        let titled = self.all.iter().zip(&self.from).map(|(text, (at, _))| {
            let title = title.filter(|title| title.at == *at);
            match title.map(|title| title.cut) {
                Some(Some((_, below))) => {
                    let below = below - shapes[*at].span.start;
                    text.lines.partition_point(|line| line.at < below)
                }
                Some(None) => text.lines.len(),
                None if shapes[*at].titled() => slide_titles::within(&text.lines),
                None => 0,
            }
        });
        let titled: Vec<usize> = titled.collect();
        slide_heads::heads(&self.all, &titled, shows, height, opens)
    }

    /// Where a heading stands in the markup.
    fn place(&self, shapes: &[Shape], head: &slide_heads::Head) -> Head {
        let start = shapes[self.from[head.text].0].span.start;
        let lines = &self.all[head.text].lines;
        let place = |line: &Line| start + line.at;
        Head {
            lines: lines[head.lines.clone()].iter().map(place).collect(),
            below: lines.get(head.lines.end).map(place),
        }
    }
}

/// What the slides of a deck share, also those that several threads read.
pub(super) struct Shared {
    /// The width and the height of the slides, and what holds for the letters of all texts.
    deck: OnceLock<(Option<[f64; 2]>, Style)>,
    /// The slide that is the title page.
    page: OnceLock<Option<String>>,
    /// The placeholders of the layouts, and of the masters as such, that were read.
    holders: Table<(String, bool), Arc<Holders>>,
    /// Whether a picture lets nothing through, and its pixels.
    seen: Table<String, (bool, u64)>,
    /// The same as far as there were pixels left for it.
    opaque: Table<String, bool>,
    /// The pixels that may still be looked through.
    pixels: Mutex<u64>,
    /// Checking one picture over another must not consume the budget
    /// reserved for detecting text behind pictures.
    covers_images: Table<String, bool>,
    image_pixels: Mutex<u64>,
    /// Who looks at a large picture holds this, so that one of them is in memory at a time.
    large: Mutex<()>,
    limits: Limits,
}

impl Shared {
    pub fn new(limits: Limits) -> Self {
        Self {
            deck: OnceLock::new(),
            page: OnceLock::new(),
            holders: Table::default(),
            seen: Table::default(),
            opaque: Table::default(),
            pixels: Mutex::new(limits.max_pixels.saturating_mul(PICTURES)),
            covers_images: Table::default(),
            image_pixels: Mutex::new(limits.max_pixels),
            large: Mutex::default(),
            limits,
        }
    }

    /// The same deck from its first slide on, if there were too few pixels for its pictures. Then it
    /// counts which slide comes first. What was seen of a picture stays known.
    pub fn again(self) -> Option<Self> {
        let left = *lock(&self.pixels);
        (left == 0 || *lock(&self.image_pixels) == 0).then(|| Self {
            deck: self.deck,
            page: self.page,
            holders: self.holders,
            seen: self.seen,
            ..Self::new(self.limits)
        })
    }

    fn deck(&self, package: &mut Package<'_>) -> (Option<[f64; 2]>, Style) {
        *self.deck.get_or_init(|| deck(package))
    }

    /// Whether a slide is the title page of the deck.
    fn opens(&self, package: &mut Package<'_>, part: &str) -> bool {
        let page = self.page.get_or_init(|| {
            let (_, slides) = super::silent::slide_parts(&mut package.zip)?;
            let many = slides.len() > slide_heads::SLIDES;
            slides.into_iter().next().filter(|_| many)
        });
        page.as_deref() == Some(part)
    }

    fn hides(&self, package: &mut Package<'_>, file: String, picture: bool) -> bool {
        let (known, remaining) = if picture {
            (&self.covers_images, &self.image_pixels)
        } else {
            (&self.opaque, &self.pixels)
        };
        let key = file.clone();
        known.get(key, || {
            if *lock(remaining) == 0 {
                return false;
            }
            let look = || self.look(package, &file).unwrap_or_default();
            let (answer, pixels) = self.seen.get(file.clone(), look);
            let mut left = lock(remaining);
            *left = left.saturating_sub(pixels);
            answer
        })
    }

    /// Whether a picture lets nothing through, and its pixels. One that cannot be read shows nothing,
    /// and the ground of a drawing is open.
    fn look(&self, package: &mut Package<'_>, part: &str) -> Option<(bool, u64)> {
        let most = self.limits.max_media_bytes as u64;
        let file = package.zip.by_name(part).ok()?;
        if file.size() > most {
            return None;
        }
        let (large, mut file) = (file.size() > BYTES, file.take(most));
        let mut bytes = Vec::new();
        // The first bytes tell a drawing, which can be much longer than any text.
        (&mut file).take(HEAD).read_to_end(&mut bytes).ok()?;
        if pictures::is_drawing(&bytes) {
            return None;
        }
        let mut alone = large.then(|| lock(&self.large));
        file.read_to_end(&mut bytes).ok()?;
        use Format::*;
        if !matches!(
            pictures::identify(&bytes)?,
            Png | Jpeg | Bmp | Dib | Gif | Tiff | Webp
        ) {
            return None;
        }
        if pictures::pixels(&bytes).is_none_or(|pixels| pixels > SCREEN) {
            alone.get_or_insert_with(|| lock(&self.large));
        }
        pictures::opaque(&bytes, &self.limits)
    }

    /// The placeholders of a layout or a master. `above` is the kind of the part that they take their
    /// places from. A part that cannot be read gives none, and it is for others to say so.
    fn held(&self, package: &mut Package<'_>, part: String, above: &str) -> Arc<Holders> {
        let key = (part, above.is_empty());
        let part = key.0.clone();
        self.holders.get(key, || {
            let mut own = Holders::default();
            if above == "slideMaster" {
                let master = links(&mut package.zip, &part, above).ok();
                let master = master.and_then(|links| links.into_values().next());
                own.master = master.map(|master| self.held(package, master, ""));
            }
            let state = (package.broken, package.transcode);
            let xml = package::text(package, &part);
            (package.broken, package.transcode) = state;
            let xml = xml.ok().flatten().unwrap_or_default();
            if own.master.is_none() {
                let usual = self.deck(package).1;
                let of = |name| styles(&xml, name).over(&usual);
                own.letters = ["titleStyle", "bodyStyle"].map(of);
            }
            let shapes = scan(&xml).map_or_else(|_| Vec::new(), |(found, _)| found.shapes);
            for shape in shapes {
                let Some((family, number)) = shape.holder else {
                    continue;
                };
                let mut holder = Holder {
                    place: shape.place,
                    turn: shape.turn,
                    square: shape.square,
                    letters: Style::read(&xml[shape.span.clone()]),
                };
                let master = own.master.as_ref();
                let same = master.and_then(|master| master.families[family as usize]);
                let all = master.map_or(own.letters, |master| master.letters);
                let usual = all[usize::from(family != Family::Title)];
                let below = same.map_or(usual, |same| same.letters);
                holder.letters = holder.letters.over(&below);
                if let Some(same) = same {
                    holder.square = holder.square.or(same.square);
                    if holder.place.is_none() {
                        (holder.place, holder.turn) = (same.place, same.turn);
                    }
                }
                if let Some(number) = number {
                    own.numbers.entry(number).or_insert(holder);
                }
                own.families[family as usize].get_or_insert(holder);
            }
            Arc::new(own)
        })
    }
}

/// The slide that a thread has in hand.
pub(super) struct Scene<'a> {
    shared: &'a Shared,
    part: String,
    /// The placeholders of its layout, and its pictures by their relationships.
    layout: Option<Arc<Holders>>,
    images: Option<BTreeMap<String, String>>,
    /// The side from which one reads it.
    side: Side,
    /// The pictures that show on each slide.
    pub pictures: HashMap<String, Vec<Picture>>,
    pub covers: crate::office_cut::Covers,
    pub previews: Vec<(u32, String)>,
}

impl<'a> Scene<'a> {
    pub fn new(shared: &'a Shared) -> Self {
        Self {
            shared,
            part: String::new(),
            layout: None,
            images: None,
            side: Side::Left,
            pictures: HashMap::new(),
            covers: Default::default(),
            previews: Vec::new(),
        }
    }

    /// Take the next slide in hand.
    pub fn enter(&mut self, part: &str) {
        part.clone_into(&mut self.part);
        (self.layout, self.images) = (None, None);
    }

    /// Look at the slide in hand. Its pictures are kept. `backward` says that it may be read from the right
    /// to the left.
    pub fn look(
        &mut self,
        package: &mut Package<'_>,
        xml: &str,
        shapes: &[Shape],
        backward: bool,
    ) -> Look {
        self.side = if backward { side(xml) } else { Side::Left };
        let deck = self.shared.deck(package).0;
        let spots = self.spots(package, shapes);
        let Some(size) = deck else {
            // Nobody can tell what lies beside a slide of an unknown size, but its shapes have an order.
            let size = reach(&spots);
            let look = (&*spots, &BTreeSet::new(), &Texts::default(), None);
            let order = self.order(package, xml, shapes, look, &[], size);
            return Look {
                order,
                ..Look::default()
            };
        };
        let gone = self.unseen(package, xml, shapes, &spots, size);
        let mut filled = Vec::new();
        let mut pictures = Vec::new();
        for (at, (shape, spot)) in shapes.iter().zip(&spots).enumerate() {
            // The picture of an embedded object stands in its frame.
            let fill = shape.kind == Kind::Text && !shape.filled && shape.cover.pictured();
            if !fill && !matches!(shape.kind, Kind::Picture | Kind::Other) || gone.contains(&at) {
                continue;
            }
            let (Some(id), Some(spot)) = (shape.id, spot) else {
                continue;
            };
            let share = spot.share(size);
            if shape.kind == Kind::Other
                && share > 0.
                && let Some(label) = shape.preview(xml)
            {
                self.previews.push((id, label));
            }
            if fill && share >= LEAST {
                filled.push(at);
            }
            let file = self.file(package, shape);
            pictures.push(Picture {
                id,
                share,
                file,
                dark: false,
            });
        }
        if !pictures.is_empty() {
            self.pictures.insert(self.part.clone(), pictures);
        }
        let texts = self.texts(package, xml, shapes, &spots, &gone, size);
        let holder = |at: usize| shapes[at].titled() && !gone.contains(&at);
        let title = match (0..shapes.len()).any(holder) {
            true => None,
            false => texts.title(shapes, size[1]),
        };
        let shows = shapes.iter().zip(&spots).enumerate();
        let shows = shows.filter_map(|(at, (shape, spot))| {
            let shows = matches!(shape.kind, Kind::Picture | Kind::Other) && !shape.table;
            let spot = spot.filter(|spot| shows && !gone.contains(&at) && !spot.beside(size));
            Some(spot?.sides)
        });
        let shows: Vec<[f64; 4]> = shows.collect();
        let opens = || self.shared.opens(package, &self.part);
        let heads = texts.heads(shapes, title, &shows, size[1], opens);
        let captions: Vec<_> = if heads.is_empty() {
            slide_heads::table_captions(&texts.all, size[1])
                .into_iter()
                .map(|(at, grid)| (texts.from[at].0, texts.from[grid].0))
                .filter(|&(at, _)| !holder(at) && title.is_none_or(|title| title.at != at))
                .collect()
        } else {
            Vec::new()
        };
        let look = (&*spots, &gone, &texts, title);
        let (mut order, heads) = slide_heads::settle(
            &texts.all,
            |text| texts.from[text].0,
            heads,
            |pairs| {
                let pairs = if captions.len() >= 2 {
                    &captions
                } else {
                    pairs
                };
                let order = self.order(package, xml, shapes, look, pairs, size);
                let read = order.as_ref().map(slide_order::flat);
                let read = read.unwrap_or_else(|| (0..shapes.len()).collect());
                (order, read)
            },
        );
        let title = title.or_else(|| {
            let read = order.iter().flat_map(Order::values).flatten().copied();
            let shown = |at: &usize| shapes[*at].titled() && !gone.contains(at);
            let at = read.chain(0..shapes.len()).find(shown)?;
            let cut = self.cut(package, xml, &shapes[at], size);
            Some(Title { at, cut })
        });
        // What is cut off from the title follows it.
        if let (None, Some(Title { at, cut: Some(_) })) = (&order, title) {
            order = Some(slide_order::leading(&nodes(shapes), at));
        }
        Look {
            unseen: gone.into_iter().collect(),
            filled,
            order,
            title,
            heads: heads.iter().map(|head| texts.place(shapes, head)).collect(),
        }
    }

    /// The texts that one sees on a slide.
    fn texts(
        &mut self,
        package: &mut Package<'_>,
        xml: &str,
        shapes: &[Shape],
        spots: &[Option<Spot>],
        gone: &BTreeSet<usize>,
        size: [f64; 2],
    ) -> Texts {
        let mut texts = Texts::default();
        for (at, (shape, spot)) in shapes.iter().zip(spots).enumerate() {
            let shows = |spot: &Spot| !gone.contains(&at) && !spot.beside(size);
            let Some(spot) = spot.filter(shows) else {
                continue;
            };
            let mut said = Said::default();
            let mut seen = spot.sides;
            if shape.kind == Kind::Text && shape.filled && !foot(shape) {
                let usual = self.usual(package, shape);
                let markup = &xml[shape.span.clone()];
                seen = letters::read(markup, &usual, spot.sides, Some(&mut said));
            }
            if said.lines.is_empty() && !shape.table {
                continue;
            }
            texts.from.push((at, said.from));
            texts.all.push(Text {
                lines: said.lines,
                seen,
                level: spot.level() && !said.down,
                body: shape.holder.is_some(),
            });
        }
        texts
    }

    /// Where the title ends in a placeholder for it that holds more: smaller lines below it.
    fn cut(
        &mut self,
        package: &mut Package<'_>,
        xml: &str,
        shape: &Shape,
        [width, height]: [f64; 2],
    ) -> Option<(usize, usize)> {
        let markup = &xml[shape.span.clone()];
        // Most titles are one line.
        let ends = memchr::memmem::find_iter(markup.as_bytes(), "</a:p>").nth(1);
        ends.or_else(|| memchr::memmem::find(markup.as_bytes(), b"<a:br"))?;
        let mut said = Said::default();
        let usual = self.usual(package, shape);
        letters::read(markup, &usual, [0.0, 0.0, width, height], Some(&mut said));
        let first = slide_titles::first(&said.lines);
        let below = said.lines.get(first).filter(|_| first > 0)?;
        let start = shape.span.start;
        Some((start + said.from, start + below.at))
    }

    /// What holds for the letters of a text that says nothing of them.
    fn usual(&mut self, package: &mut Package<'_>, shape: &Shape) -> Style {
        let Some(own) = shape.holder else {
            return self.shared.deck(package).1;
        };
        if let Some(holder) = self.holder(package, own) {
            return holder.letters;
        }
        // The master knows the letters of a placeholder that the layout does not have.
        let layout = self.layout.as_deref();
        let master = layout.and_then(|layout| layout.master.as_deref().or(Some(layout)));
        let of = usize::from(own.0 != Family::Title);
        master.map_or_else(Style::default, |master| master.letters[of])
    }

    /// The order of reading of the shapes, if their places contradict the order of the file.
    fn order(
        &mut self,
        package: &mut Package<'_>,
        xml: &str,
        shapes: &[Shape],
        (spots, gone, texts, title): (&[Option<Spot>], &BTreeSet<usize>, &Texts, Option<Title>),
        heads: &[(usize, usize)],
        size: [f64; 2],
    ) -> Option<Order> {
        let nodes = nodes(shapes);
        let single = |at: usize| {
            let spot = spots[at].filter(|spot| !gone.contains(&at) && !spot.beside(size))?;
            let thing = thing(&shapes[at], &spot, size)?;
            let title = thing.title || title.is_some_and(|title| title.at == at);
            Some(Thing { title, ..thing })
        };
        let side = self.side;
        // The frame of a text says little about its place, unless one sees the frame.
        let letters = |at: usize| {
            let (shape, spot) = (&shapes[at], spots[at]?);
            if shape.kind != Kind::Text || !shape.filled || !spot.upright {
                return None;
            }
            if let Some(seen) = texts.seen(at) {
                return Some(seen);
            }
            let usual = self.usual(package, shape);
            let markup = &xml[shape.span.clone()];
            Some(letters::seen(markup, &usual, spot.sides))
        };
        let read = slide_order::order(&nodes, size, side, heads, single, letters);
        if !heads.is_empty() {
            return read;
        }
        slide_order::directed(&nodes, read, &arrows(xml, shapes, gone, title))
    }

    /// The file of the picture in a shape.
    fn file(&mut self, package: &mut Package<'_>, shape: &Shape) -> Option<File> {
        let Cover::Picture(id) = &shape.cover else {
            return None;
        };
        let part = self.image(package, id)?;
        let at = package.index_for_name(&part)?;
        let file = package.zip.by_index_raw(at).ok()?;
        Some((file.crc32(), file.size()))
    }

    /// The part that a relationship of the slide in hand names.
    fn image(&mut self, package: &mut Package<'_>, id: &str) -> Option<String> {
        let files = self.images.get_or_insert_with(|| {
            links(&mut package.zip, &self.part, "image").unwrap_or_default()
        });
        files.get(id).cloned()
    }

    fn unseen(
        &mut self,
        package: &mut Package<'_>,
        xml: &str,
        shapes: &[Shape],
        spots: &[Option<Spot>],
        size: [f64; 2],
    ) -> BTreeSet<usize> {
        let Some(moving) = moving(xml, shapes) else {
            return BTreeSet::new();
        };
        let still = |at: usize| !moving[at] && shapes[at].kind != Kind::Group;
        // A line or a box without words says nothing, wherever it stands.
        let speaks =
            |shape: &Shape| shape.filled || matches!(shape.kind, Kind::Picture | Kind::Other);
        // Few shapes come so far that their words are counted. PowerPoint sets a foot small.
        let reach = |at: usize, spot: &Spot| {
            use Family::{Date, Foot, Head, Number};
            let shape = &shapes[at];
            let foot = matches!(shape.holder, Some((Head | Foot | Date | Number, _)));
            let usual = if foot { 1200.0 } else { USUAL };
            spot.reach(&Words::count(&xml[shape.span.clone()], usual))
        };
        let mut gone = vec![false; shapes.len()];
        for (at, spot) in spots.iter().enumerate() {
            let beside = |spot: &Spot| {
                spot.beside(size)
                    && (shapes[at].kind == Kind::Picture || reach(at, spot).beside(size))
            };
            gone[at] = still(at)
                && speaks(&shapes[at])
                && (spot.as_ref().is_some_and(beside)
                    || shapes[at].kind == Kind::Picture
                        && shapes[at].clear
                        && super::pictures::transparent(&xml[shapes[at].span.clone()]));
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
        // Prefer a solid rectangle. Only inspect the opacity of an image
        // that actually contains a previous placement in its entirety.
        let boxes: Vec<_> = covers
            .iter()
            .filter(|(at, _)| shapes[*at].kind == Kind::Text && shapes[*at].cover == Cover::Colour)
            .filter(|(at, _)| shapes[*at].square == Some(true))
            .collect();
        let mut solid = vec![None; covers.len()];
        let mut over_image = vec![None; covers.len()];
        for (at, spot) in spots.iter().enumerate() {
            let (Some(spot), true) = (spot, still(at) && !gone[at] && speaks(&shapes[at])) else {
                continue;
            };
            if shapes[at].kind == Kind::Picture {
                // An embedded object's preview belongs to its outer frame.
                let own = shapes[at]
                    .owner
                    .is_none_or(|i| shapes[i].kind == Kind::Group);
                gone[at] = own
                    && (boxes
                        .iter()
                        .any(|(over, cover)| *over > at && spot.inside(cover))
                        || covers
                            .iter()
                            .zip(&mut over_image)
                            .any(|((over, cover), solid)| {
                                *over > at
                                    && shapes[*over].cover.pictured()
                                    && spot.inside(cover)
                                    && *solid.get_or_insert_with(|| {
                                        self.hides(package, &shapes[*over], true)
                                    })
                            }));
                continue;
            }
            let mut words = None;
            // The picture of an embedded object stands in its frame.
            gone[at] = covers.iter().zip(&mut solid).any(|((over, cover), solid)| {
                *over > at
                    && shapes[*over].owner != Some(at)
                    && spot.under(cover) >= WHOLE
                    && words.get_or_insert_with(|| reach(at, spot)).under(cover) >= WHOLE
                    && *solid.get_or_insert_with(|| self.hides(package, &shapes[*over], false))
            });
        }
        self.keep_title(&mut gone, shapes, spots);
        // A box can obscure just part of a visible vector drawing.
        // Settle full occlusion first. A hidden copy cannot contribute
        // a mask to another use of the same image.
        if !boxes.is_empty() {
            for (at, shape) in shapes.iter().enumerate() {
                if gone[at]
                    || !still(at)
                    || shape.kind != Kind::Picture
                    || shape.owner.is_some_and(|i| shapes[i].kind != Kind::Group)
                {
                    continue;
                }
                if let (Cover::Picture(id), Some(spot)) = (&shape.cover, spots[at])
                    && let Some(part) = self.image(package, id)
                    && part.rsplit_once('.').is_some_and(|(_, ext)| {
                        ["emf", "emz", "wmf", "wmz", "svg"]
                            .iter()
                            .any(|known| ext.eq_ignore_ascii_case(known))
                    })
                    && let Some(crop) = shape.stretched(xml)
                {
                    self.covers.add(
                        part,
                        boxes
                            .iter()
                            .filter(|(over, _)| *over > at)
                            .filter_map(|(_, cover)| spot.covered(cover, crop)),
                    );
                }
            }
        }
        (0..shapes.len()).filter(|&at| gone[at]).collect()
    }

    /// People lay a picture over the title of a slide, or move the title beside it, to give the slide
    /// a name that does not show. Such a title stays, unless another one shows or other words stand in
    /// its place: then it is what the slide was called before.
    fn keep_title(&self, gone: &mut [bool], shapes: &[Shape], spots: &[Option<Spot>]) {
        if (0..shapes.len()).any(|at| shapes[at].titled() && !gone[at]) {
            return;
        }
        let Some(at) = (0..shapes.len()).find(|&at| shapes[at].titled() && gone[at]) else {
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
        spots(shapes, |own| self.holder(package, own))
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

    fn hides(&mut self, package: &mut Package<'_>, shape: &Shape, picture: bool) -> bool {
        if !self.square(package, shape) {
            return false;
        }
        let id = match &shape.cover {
            Cover::Nothing => return false,
            Cover::Colour => return true,
            Cover::Picture(id) => id,
        };
        let Some(file) = self.image(package, id) else {
            return false;
        };
        self.shared.hides(package, file, picture)
    }

    /// The placeholder of the layout that one of the slide stands for, or that of the master.
    fn holder(
        &mut self,
        package: &mut Package<'_>,
        (family, number): (Family, Option<u32>),
    ) -> Option<Holder> {
        let layout = match &self.layout {
            Some(known) => known.clone(),
            None => {
                let layout = links(&mut package.zip, &self.part, "slideLayout").ok();
                let layout = layout.and_then(|links| links.into_values().next());
                let holders = layout.map(|part| self.shared.held(package, part, "slideMaster"));
                self.layout.insert(holders.unwrap_or_default()).clone()
            }
        };
        let alike = |of: &Holders| of.families[family as usize];
        let found = number.and_then(|own| layout.numbers.get(&own).copied());
        let found = found.or_else(|| alike(&layout).filter(|_| number.is_none_or(|own| own == 0)));
        found.or_else(|| alike(layout.master.as_deref()?))
    }
}

/// Require both endpoints and exactly one arrowhead on this connector.
/// DrawingML headEnd decorates the start, tailEnd the end.
fn arrow(xml: &str) -> Option<(u32, u32)> {
    let (mut from, mut to) = (None, None);
    let (mut head, mut tail) = (None, None);
    let mut tags = Tags::new(xml, true);
    let mut parents = [""; 3];
    let mut depth = 0usize;
    loop {
        let (tag, start) = match tags.read_event().ok()? {
            Event::Start(tag) => (tag, true),
            Event::Empty(tag) => (tag, false),
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                continue;
            }
            Event::Eof if depth == 0 => break,
            Event::Eof => return None,
            _ => continue,
        };
        let attr = |name| super::numbering::attribute(&tag, name);
        let name = tag.local_name();
        let role = match (parents.get(..depth).unwrap_or_default(), name.as_ref()) {
            ([], "cxnSp") => "connector",
            (["connector"], "nvCxnSpPr") => "properties",
            (["connector", "properties"], "cNvCxnSpPr") => "connect",
            (["connector"], "spPr") => "drawing",
            (["connector", "drawing"], "ln") => "line",
            (["connector", "properties", "connect"], "stCxn" | "endCxn") => {
                let place = if name.as_ref() == "stCxn" {
                    &mut from
                } else {
                    &mut to
                };
                if place.replace(attr("id")?.parse().ok()?).is_some() {
                    return None;
                }
                ""
            }
            (["connector", "drawing", "line"], "noFill") => return None,
            (["connector", "drawing", "line"], "headEnd" | "tailEnd") => {
                let mark = match attr("type")?.as_str() {
                    "triangle" | "stealth" | "arrow" => true,
                    "none" => false,
                    _ => return None,
                };
                let place = if name.as_ref() == "headEnd" {
                    &mut head
                } else {
                    &mut tail
                };
                if place.replace(mark).is_some() {
                    return None;
                }
                ""
            }
            _ => "",
        };
        if start {
            if let Some(slot) = parents.get_mut(depth) {
                *slot = role;
            }
            depth += 1;
        }
    }
    match (head.unwrap_or(false), tail.unwrap_or(false)) {
        (true, false) => Some((to?, from?)),
        (false, true) => Some((from?, to?)),
        _ => None,
    }
}

fn arrows(
    xml: &str,
    shapes: &[Shape],
    gone: &BTreeSet<usize>,
    title: Option<Title>,
) -> Vec<(usize, usize)> {
    if shapes.len() > slide_order::FLOW_LIMIT
        || !shapes.iter().any(|shape| shape.kind == Kind::Line)
    {
        return Vec::new();
    }
    let mut ids = HashMap::new();
    for (at, shape) in shapes.iter().enumerate() {
        if let Some(id) = shape.id {
            ids.entry(id)
                .and_modify(|old| *old = None)
                .or_insert(Some(at));
        }
    }
    let text = |id| {
        let at = ids.get(&id).copied().flatten()?;
        let shape = &shapes[at];
        (shape.kind == Kind::Text
            && shape.filled
            && !shape.titled()
            && title.is_none_or(|t| t.at != at)
            && !gone.contains(&at))
        .then_some(at)
    };
    shapes
        .iter()
        .enumerate()
        .filter_map(|(at, shape)| {
            if shape.kind != Kind::Line || shape.clear || gone.contains(&at) {
                return None;
            }
            let (a, b) = arrow(xml.get(shape.span.clone())?)?;
            Some((text(a)?, text(b)?))
        })
        .collect()
}

/// The tree of the shapes.
fn nodes(shapes: &[Shape]) -> Vec<Node> {
    let node = |shape: &Shape| Node {
        owner: shape.owner,
        group: shape.kind == Kind::Group,
    };
    shapes.iter().map(node).collect()
}

/// As far as the shapes reach to the right and down.
fn reach(spots: &[Option<Spot>]) -> [f64; 2] {
    [2, 3].map(|side| (spots.iter().flatten()).fold(1.0, |far, spot| spot.sides[side].max(far)))
}

/// The side from which one reads a slide.
fn side(xml: &str) -> Side {
    let mut letters = Letters::default();
    let (mut upright, mut says, mut text) = (false, false, false);
    let mut tags = Tags::new(xml, false);
    while let Ok(event) = tags.read_event() {
        match event {
            Event::Start(tag) | Event::Empty(tag) => match tag.local_name().as_ref() {
                "txBody" => upright = false,
                "bodyPr" => {
                    let lines = tag.try_get_attribute("vert").ok().flatten();
                    upright = lines.is_some_and(|lines| lines.value.trim() == UPRIGHT);
                }
                "p" => says = false,
                "pPr" => says = from_right(tag.attributes_raw()),
                "t" => text = true,
                _ => {}
            },
            Event::End(tag) if tag.local_name().as_ref() == "t" => text = false,
            Event::Text(words) if text => letters.count(words.chars(), upright, says),
            Event::Eof => break,
            _ => {}
        }
    }
    letters.side()
}

/// Whether these attributes of a paragraph say that it runs from the right.
pub(super) fn from_right(attributes: &str) -> bool {
    let value = attributes.split_once("rtl=").map(|(_, value)| value);
    value.is_some_and(|value| matches!(value.as_bytes().get(1), Some(b'1' | b't')))
}

/// Whether a shape is a head, a foot, the date or the number of its slide.
fn foot(shape: &Shape) -> bool {
    use Family::{Date, Foot, Head, Number};
    let holder = matches!(shape.holder, Some((Head | Foot | Date | Number, _)));
    holder || shape.number && !shape.words
}

/// What a shape is for the order of reading, if it says or shows something at this spot. A foot stands
/// behind all others anyway.
fn thing(shape: &Shape, spot: &Spot, size: [f64; 2]) -> Option<Thing> {
    if foot(shape) {
        return None;
    }
    let picture = match shape.kind {
        Kind::Text if shape.filled => false,
        Kind::Text | Kind::Picture => {
            let shows = shape.kind == Kind::Picture || shape.cover.pictured();
            if !shows || spot.share(size) < LEAST {
                return None;
            }
            true
        }
        Kind::Other => !shape.table,
        Kind::Group | Kind::Line => return None,
    };
    Some(Thing {
        frame: spot.sides,
        seen: spot.sides,
        letters: spot.sides,
        framed: shape.framed(),
        words: shape.filled || shape.kind == Kind::Other,
        picture,
        title: shape.titled(),
    })
}

/// What the list of styles with this name in a master or a presentation says of letters.
fn styles(xml: &str, name: &str) -> Style {
    let find =
        |sign: &str| memchr::memmem::find(xml.as_bytes(), format!("{sign}{name}").as_bytes());
    let list = find("<p:").zip(find("</p:"));
    let list = list.and_then(|(start, end)| xml.get(start..end));
    Style::read(list.unwrap_or_default())
}

/// The width and the height of the slides, and what holds for the letters of all texts.
fn deck(package: &mut Package<'_>) -> (Option<[f64; 2]>, Style) {
    let xml = crate::tree::text(&mut package.zip, "ppt/presentation.xml").unwrap_or_default();
    (slide_size(&xml), styles(&xml, "defaultTextStyle"))
}

/// The width and the height of the slides of a deck.
pub(super) fn size(package: &mut Package<'_>) -> Option<[f64; 2]> {
    slide_size(&crate::tree::text(&mut package.zip, "ppt/presentation.xml").ok()?)
}

fn slide_size(xml: &str) -> Option<[f64; 2]> {
    let mut tags = Tags::new(xml, false);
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

/// Where each shape shows. `holder` gives what a placeholder takes from the one that it stands for.
fn spots(
    shapes: &[Shape],
    mut holder: impl FnMut((Family, Option<u32>)) -> Option<Holder>,
) -> Vec<Option<Spot>> {
    let mut spots = Vec::with_capacity(shapes.len());
    let mut spaces: Vec<Space> = Vec::with_capacity(shapes.len());
    for shape in shapes {
        let around = shape.owner.and_then(|owner| spaces.get(owner));
        let around = around.copied().unwrap_or(Space::SLIDE);
        let (place, turn) = match (shape.place, shape.holder) {
            (None, Some(own)) => {
                let holder = holder(own);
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

/// Whether a frame in this markup reaches out of slides of this size. If none does, nothing stands beside
/// them.
pub(super) fn reaches_out(xml: &str, [width, height]: [f64; 2]) -> bool {
    let side = |tag: &str, name: &str| -> Option<f64> {
        let value = &tag[tag.find(name)? + name.len()..];
        value.split(['"', '\'']).nth(1)?.trim().parse().ok()
    };
    memchr::memmem::find_iter(xml.as_bytes(), "off ").any(|at| {
        let mut tags = xml[at..].splitn(3, '>');
        let (place, size) = (tags.next().unwrap_or(""), tags.next().unwrap_or(""));
        let Some((x, y)) = side(place, " x=").zip(side(place, " y=")) else {
            return false;
        };
        let end = |from: f64, name: &str| from + side(size, name).unwrap_or(f64::INFINITY);
        x < 0.0 || y < 0.0 || end(x, " cx=") > width || end(y, " cy=") > height
    })
}

/// Where the shapes of a layout or a master stand whose words are wholly beside the slides. People keep
/// there what they tell the next author. A placeholder has none, and what an animation names can come to
/// show.
pub(super) fn aside(xml: &str, shapes: &[Shape], size: [f64; 2]) -> Vec<Range<usize>> {
    let moving = moving(xml, shapes).unwrap_or_else(|| vec![true; shapes.len()]);
    let spots = spots(shapes, |_| None);
    let aside = |((shape, spot), moves): ((&Shape, Option<Spot>), bool)| {
        let says = shape.kind == Kind::Text && shape.filled && shape.holder.is_none();
        let spot = spot.filter(|spot| says && !moves && spot.beside(size))?;
        let words = Words::count(&xml[shape.span.clone()], USUAL);
        (spot.reach(&words).beside(size)).then(|| shape.span.clone())
    };
    let shapes = shapes.iter().zip(spots).zip(moving);
    shapes.filter_map(aside).collect()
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
            let [x, y, right, bottom]: [f64; 4] = sides;
            let place = [x, y, right - x, bottom - y];
            Space::SLIDE.spot(place).beside([100.0, 50.0])
        };
        assert!(!beside([0.0, 0.0, 0.0, 0.0]));
        assert!(!beside([-10.0, 0.0, 1.0, 10.0]));
        assert!(beside([-10.0, 0.0, 0.0, 10.0]));
        assert!(beside([100.0, 0.0, 120.0, 10.0]));
        assert!(beside([0.0, 50.0, 10.0, 60.0]));
        assert!(beside([0.0, -20.0, 10.0, -1.0]));
    }
}
