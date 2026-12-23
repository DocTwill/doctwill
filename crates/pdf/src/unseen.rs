//! Text that a page holds but does not show.
//!
//! A page can paint words that nobody sees (ISO 32000-1): in the colour of
//! what lies under them, outside the clipping path (8.5.4) or the crop box
//! (14.11.2), at a size that leaves a row of dots, without opacity (11.6.4.4),
//! or under a shape that is filled afterwards. The drawing of a page is
//! followed here once, each glyph is compared with what is painted at its
//! place, and the content is written again without the glyphs that do not
//! show. Every reader of the page then finds the same text.
//!
//! Nine points between the baseline and the height of a small letter stand for
//! a glyph. It shows if a third of them do, so a letter that the edge of a cell
//! cuts in half stays.
//!
//! What the drawing alone does not tell counts as shown: glyphs over a
//! picture, a shading or a pattern. Glyphs that are not painted at all (render
//! mode 3), or that have no outline, are the text layer of a scan where a
//! picture lies at their place that can show letters, or where letters are drawn
//! as lines at the place of each. Elsewhere nothing shows them.
//!
//! Annotations are drawn over the content of the page. A black box laid over a
//! name hides it, and the value of a field is as hidden as the glyphs of its
//! appearance.
//!
//! The other way round, `told` finds text that shows as a picture only.
use crate::content::graphics_state::{Matrix, Saved};
use crate::document::PdfDocument;
use crate::extractors::images::{colours, Colours};
use crate::extractors::text::spaced_script;
use crate::extractors::TextExtractor;
use crate::fonts::ink::{letters, KnownInk, Shows, FEW};
use crate::fonts::known_texts::GlyphText;
use crate::fonts::unicode_decode::TextCharIter;
use crate::fonts::{listed, of_state, FontInfo, FontSet, PageFont};
use crate::object::{Held, Object, ObjectRef};
use crate::optional_content::{
    annotation_is_excluded, decode_pdf_text_string, resolve_and_check_ocg_excluded,
    resolve_bdc_properties,
};
use crate::rendering::resolution::color::ColorResolver;
use crate::rendering::resolution::{LogicalColor, ResolutionContext, ResolvedColor};
use crate::replacement::Glyphs;
use light::{Blend, Mark, Shade};
use memchr::memmem;
use notes::{drawings, Note};
use scan::{all_numbers, matrix_of, name, numbers, one, pieces, plain, Piece, Scan};
use shape::{
    bands, cells, corners, count_cells, is_begun, on, outline, straight, Area, Begun, Clip, Grid,
    Point, Shape,
};
use smallvec::SmallVec;
use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use tiles::Tile;
pub use told::TOLD_FONT;
use told::{Shapes, Stencil, Told};
use traced::{broad, Traced};

mod alphabet;
mod light;
mod notes;
mod pictures;
mod rims;
pub(crate) mod scan;
mod shape;
mod tiles;
mod told;
mod traced;

/// The largest difference in red, green or blue between two colours that look
/// the same.
const SAME: f32 = 0.04;
/// A font size, in points on the page, that leaves dots instead of letters.
const SMALLEST: f32 = 1.0;
/// How many of the nine points of a glyph must show.
const ENOUGH: u32 = 3;
/// How many of them must lie on the scan that shows a letter of its text layer. At
/// the edge of a scan stand specks that were taken for letters.
const MOST: usize = 5;
/// All points of a glyph.
const ALL: u16 = 0x1ff;
/// Letters that say something without the rest of their word. Few words of any
/// language are as long.
const REST: usize = 16;
/// Letters of a page of text. A title or the foot of a page that a photo covers
/// has some tens of them, the text layer of a scan a thousand or more.
const LAYER: usize = 200;
/// How far from a letter its next part begins, against the height of the font.
const NEXT: f32 = 0.3;
/// The width in points of a line that text can lie on or under.
const BAND: f32 = 3.0;
/// Pixels in the height of a font below which a picture cannot show its letters.
const PIXELS: f32 = 4.0;
/// Forms within forms deeper than this are drawn by no real producer.
const DEPTH: usize = 32;
/// Comparisons for one page, so that no drawing takes more than a fraction of
/// a second. Text that is not told from its ground by then is taken out. The
/// largest page seen, of a printed magazine, needs 240 million of them.
const PATIENCE: usize = 400_000_000;
/// So many paths of a page are kept, to look for letters among them. A page with
/// more is followed for a second time without this look.
const PATHS: usize = 1 << 17;
/// So many colours of a page are kept.
const INKS: usize = 1 << 12;
/// The pixels of pictures that are looked at in a document. Each page has the same share of them, as pages are
/// read side by side, and at least those of a sheet of paper with 150 for each inch.
const SHARP: usize = 1_000_000_000;
const SHARP_PAGE: usize = 2_200_000;
/// What it takes to find the nine points of a glyph, in comparisons.
const GLYPH: usize = 40;
/// Steps to look at the outline of a glyph, at most.
const LOOK: usize = 1 << 14;
/// The operators that paint something (8.2, table 50).
const PAINTS: [&[u8]; 16] = [
    b"f", b"F", b"f*", b"B", b"B*", b"b", b"b*", b"S", b"s", b"sh", b"Do", b"ID", b"Tj", b"TJ",
    b"'", b"\"",
];
/// How many comparisons the decoding of one pixel costs.
const PIXEL: usize = 8;
/// How many bytes the decoding of a picture may take for a look at it, and what is
/// kept of all pictures of a page. A sheet of paper with 300 pixels for each inch
/// fits, if its samples are colours as they stand.
const ROOM: usize = 56 << 20;
/// No more pixels are kept of a picture from side to side, so that two of them always
/// have room.
const SIDE: f32 = 3000.0;
/// How far the colours of two pictures may lie apart that show the same.
const ALIKE: f32 = 0.1;
/// An outline with more points is first reduced to those near a text.
const LONG: usize = 64;
/// How much larger than a text the letters are that it can stand on.
const LARGER: f32 = 1.2;
/// The height in points of a font whose letters reach far beyond the middle of their
/// line.
const LARGE: f32 = 24.0;
/// So many letters of one string are looked at as a ground.
const SIGNS: usize = 256;

/// A page without the text that it does not show.
pub struct ShownPage {
    /// The content of the page, all its streams as one.
    pub content: Vec<u8>,
    /// Forms that the new content draws. The resources do not list them.
    pub forms: Vec<ShownForm>,
    /// Annotations with hidden text: their places in the list of the page, in
    /// order, and their appearances without that text. None without one.
    pub notes: Vec<(usize, Option<ShownForm>)>,
    /// A font for the text of pictures that the tags tell. The resources lack
    /// it. Its codes are those of UTF-16, each half as wide as the font is high.
    pub told: Option<String>,
    /// Whether the tags tell a text for a picture that may not show it, or not all of it.
    pub untold: bool,
    /// Whether anything was left out, and how many strings, in whole or in part.
    pub hides: bool,
    pub withheld: usize,
    /// The drawing is too large to tell which text shows. Text that may be
    /// hidden is left out.
    pub unclear: bool,
    /// A string, an array or a dictionary has no end, which takes text with it.
    pub torn: bool,
}

impl ShownPage {
    /// Whether the page has to be written again.
    pub fn is_new(&self) -> bool {
        self.hides || self.told.is_some()
    }
}

/// A form without the text that it does not show at one of its places.
pub struct ShownForm {
    /// A name that the resources around it do not have. Forms with the same
    /// name are the same, on all pages.
    pub name: String,
    /// The form as the file holds it.
    pub source: ObjectRef,
    pub content: Vec<u8>,
    pub forms: Vec<ShownForm>,
}

impl PdfDocument {
    /// The page without the text that it does not show, and with that of its
    /// pictures. `None` when it stays as it is.
    pub fn shown_page(&self, page: usize) -> Option<ShownPage> {
        let content = self.cached_page_content(page).unwrap_or_default();
        let entries = self.get_page(page).ok()?;
        let drawings = drawings(self, &entries);
        let without = |op: &[u8]| memmem::find(&content, op).is_none();
        if drawings.is_empty() && without(b"BT") && without(b"Do") {
            return None;
        }
        let resources = entries.as_dict().and_then(|page| page.get("Resources"));
        let resources = resources.cloned().unwrap_or(Object::Null);
        let (x0, y0, x1, y1) = self.get_page_visible_box(page).ok()?;
        let area = Area([x0, y0, x1, y1]);
        let unit = entry(self, &entries, "UserUnit").as_ref().and_then(number);
        let unit = unit.filter(|unit| *unit > 0.0).unwrap_or(1.0);
        let inks = Rc::<RefCell<Inks>>::default();
        let scope = Rc::new(Scope {
            names: Rc::new(Names::of(&resources, self).unwrap_or_default()),
            outer: None,
        });
        let read = |traced: Option<Traced>| {
            let mut walk = Walk::new(self, area, unit);
            walk.index = page as u32;
            walk.inks = Rc::clone(&inks);
            walk.traced = traced;
            walk.frames.push(Frame {
                content: Arc::clone(&content),
                scope: Rc::clone(&scope),
                drawn: Drawn::Page,
            });
            walk.read(0, State::new(area), 0);
            walk.annotate(&drawings);
            walk
        };
        let walk = read(None);
        let layers = walk.runs.iter();
        let scanned = layers.map(|run| run.layer.then(|| walk.scanned(run)));
        let scanned: Vec<_> = scanned.collect();
        // Letters that no picture shows may be drawn as lines, and so may others.
        let unread = scanned.iter().flatten().any(|read| read.contains(&false));
        let asked = unread || walk.runs.iter().any(|run| walk.veiled(run));
        let traced = asked.then(|| Traced::asked(&walk)).flatten();
        let traced = traced.and_then(|traced| read(Some(traced)).into_traced());
        walk.finish(&scanned, traced.as_ref())
    }
}

type Dict = HashMap<String, Object>;
/// The colours in spaces of their own: the space by its address, the numbers of the
/// colour, and what it is.
type Inks = HashMap<(*const Object, SmallVec<[u32; 8]>), (Rc<Object>, Ink)>;
type Colour = [f32; 3];
const WHITE: Colour = [1.0; 3];
const BLACK: Ink = Ink::Colour([0.0; 3]);

fn near(a: Colour, b: Colour) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= SAME)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ink {
    Colour(Colour),
    /// The only colour of a pattern, which may leave places free.
    Dots(Colour),
    /// A colour that the drawing alone does not tell: a picture, a shading, a
    /// pattern of more colours, or a mix with what lies under it.
    Unknown,
    /// The colorant that marks nothing (8.6.6.4).
    Nothing,
}

fn gray(operands: &[u8]) -> Option<Ink> {
    one(operands).map(|v| Ink::Colour([v.clamp(0.0, 1.0); 3]))
}

fn rgb(operands: &[u8]) -> Option<Ink> {
    numbers(operands).map(|parts: Colour| Ink::Colour(parts.map(|v| v.clamp(0.0, 1.0))))
}

fn cmyk(operands: &[u8]) -> Option<Ink> {
    numbers(operands).map(|[c, m, y, k]| from_cmyk(c, m, y, k))
}

fn from_cmyk(c: f32, m: f32, y: f32, k: f32) -> Ink {
    let (r, g, b) = crate::color::cmyk_to_rgb(c, m, y, k);
    Ink::Colour([r, g, b])
}

/// Something painted over an area.
struct Paint {
    /// Its part of the page.
    area: Area,
    shape: Shape,
    clip: Clip,
    mark: Mark,
    picture: Option<Picture>,
}

/// Something too thin to hide a letter or to carry one. Side by side, many of them can.
struct Strip {
    /// Its area is that of the strip.
    clip: Clip,
    mark: Mark,
    /// How many paints lie under it.
    above: usize,
}

impl Strip {
    /// It as a paint, for the points of an area.
    fn paint(&self, area: &Area) -> Paint {
        Paint {
            area: self.clip.area,
            shape: Shape::plain(self.clip.area),
            clip: self.clip.near(area),
            mark: self.mark,
            picture: None,
        }
    }
}

/// A picture, which may be a scan.
#[derive(Clone)]
struct Picture {
    source: Source,
    /// From its unit square to the page.
    place: Matrix,
    /// How wide and high it is on the page.
    sides: [f32; 2],
    /// Whether it is mixed with what lies under it.
    mixed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Object(ObjectRef),
    /// The frame that holds it in its content, and the place of its entries.
    Inline(usize, usize),
    /// Something that is painted through a soft mask, which may be a picture.
    Mask,
}

/// The pixels of a picture, if they can be told, and how many were asked for from
/// side to side and from top to bottom.
struct Sight {
    image: Option<Colours>,
    size: [u32; 2],
}

/// What a picture is like, whatever it shows.
#[derive(Clone, Copy, Default)]
struct Pixels {
    /// How many it has from side to side and from top to bottom.
    count: Option<[f32; 2]>,
    /// Whether what lies under it may show through.
    masked: bool,
}

impl Pixels {
    fn new(doc: &PdfDocument, dict: &Dict) -> Self {
        let long = |key: &str, short: &str| {
            let found = dict.get(key).or_else(|| dict.get(short))?;
            number(&doc.resolve_object(found).ok()?)
        };
        let count = long("Width", "W").zip(long("Height", "H"));
        let none = [Object::Boolean(false), Object::Integer(0)];
        let set = |key: &str| dict.get(key).is_some_and(|mask| !none.contains(mask));
        let masks = ["SMask", "Mask", "ImageMask", "IM", "SMaskInData"];
        Self {
            count: count.map(|(wide, high)| [wide, high]),
            masked: masks.into_iter().any(set),
        }
    }
}

/// What a reader sees at a place where text is not painted.
#[derive(Clone, Copy, PartialEq)]
enum Seen {
    /// Neither a picture nor what hides one.
    Nothing,
    /// A picture that can show letters.
    Picture,
    /// Something that is painted over such a picture.
    Cover,
}

impl Paint {
    fn holds(&self, point: Point) -> bool {
        self.area.holds(point) && self.shape.holds(point) && self.clip.holds(point)
    }

    /// Whether a part of it may lie in an area.
    fn meets(&self, area: &Area) -> bool {
        self.area.meets(area) && self.shape.meets(area)
    }

    /// Whether it is painted on all of an area.
    fn covers(&self, area: &Area) -> bool {
        self.shape.plain && self.clip.cuts.is_none() && self.area.covers(area)
    }

    fn points(&self) -> usize {
        self.shape.points + self.clip.points
    }

    /// The same for the points of an area, if its outline is long.
    fn near(&self, area: &Area) -> Option<Self> {
        (self.points() > LONG).then(|| Self {
            area: self.area,
            shape: self.shape.near(area),
            clip: self.clip.near(area),
            mark: self.mark,
            picture: self.picture.clone(),
        })
    }

    /// Whether a place under it may have a colour in the end.
    fn may_give(&self, colour: Colour) -> bool {
        let Mark {
            ink, alpha, blend, ..
        } = self.mark;
        match (ink, blend) {
            (Ink::Colour(own), Blend::Normal) => (0..3).all(|i| {
                // What lies below can add this much light.
                let least = own[i] * alpha;
                (least - SAME..=least + 1.0 - alpha + SAME).contains(&colour[i])
            }),
            (Ink::Colour(_), blend) => blend != Blend::Unknown,
            _ => false,
        }
    }

    /// Its colour, if nothing shows through.
    fn opaque(&self) -> Option<Colour> {
        self.mark.colour()
    }
}

#[derive(Clone)]
enum Space {
    Gray,
    Rgb,
    Cmyk,
    /// Patterns, and the colours of those that bring none.
    Pattern(Option<Rc<Space>>),
    Other(Rc<Object>),
}

/// What is painted under a text, the last one first, with its turn on the page.
struct Ground<'a>(Vec<(usize, Near<'a>)>);

/// A paint, or what there is of it near a text.
enum Near<'a> {
    Whole(&'a Paint),
    Part(Box<Paint>),
}

impl<'a> Near<'a> {
    fn of(paint: &'a Paint, area: &Area) -> Self {
        let near = paint.near(area).map(Box::new);
        near.map_or(Self::Whole(paint), Self::Part)
    }
}

impl Ground<'_> {
    fn paints(&self) -> impl Iterator<Item = &Paint> {
        self.0.iter().map(|(_, near)| match near {
            Near::Whole(paint) => paint,
            Near::Part(paint) => &**paint,
        })
    }

    /// The turn of a paint, and that of what is drawn after so many paints.
    const fn turn(paint: usize) -> usize {
        2 * paint + 1
    }

    const fn after(paints: usize) -> usize {
        2 * paints
    }

    /// The colours that a point may have.
    fn shade(&self, point: Point) -> Shade {
        self.shade_with(point, |_| None)
    }

    /// The same, where `known` may tell what a picture shows at the point.
    fn shade_with(&self, point: Point, known: impl Fn(&Paint) -> Option<Colour>) -> Shade {
        let mut over: SmallVec<[Mark; 4]> = SmallVec::new();
        let (mut shade, mut light) = (Shade::PAPER, 1.0);
        for paint in self.paints().filter(|paint| paint.holds(point)) {
            let known = known(paint).map(Shade::of);
            if let Some(alone) = known.or_else(|| paint.mark.alone()) {
                shade = alone;
                break;
            }
            over.push(paint.mark);
            light *= paint.mark.through();
            // What lies below makes no difference any more.
            if light < 0.01 {
                break;
            }
        }
        let over = over.iter().rev();
        over.fold(shade, |shade, mark| shade.under(mark))
    }
}

/// What a graphics state dictionary changes.
#[derive(Clone, Default)]
struct Look {
    fill: Option<f32>,
    stroke: Option<f32>,
    blend: Option<Blend>,
    masked: Option<bool>,
    width: Option<f32>,
    /// Where its font has the empty name, and the size.
    font: Option<(Rc<Scope>, f32)>,
}

/// What matters here of the properties of a marked sequence.
#[derive(Clone, Default)]
struct Property {
    hidden: bool,
    /// The text that stands for its glyphs.
    replaced: Option<Rc<str>>,
    id: Option<i64>,
}

/// The widths of the glyphs of a font, where the file does not give them for
/// the codes of the text.
enum Widths {
    Text(HashMap<String, f32>),
    Codes(Box<[f32; 256]>),
}

/// What the names in a content stream stand for: by its own resources, and for
/// a font that these do not list, by those of what draws it.
#[derive(Default)]
struct Scope {
    names: Rc<Names>,
    outer: Option<Rc<Scope>>,
}

impl std::ops::Deref for Scope {
    type Target = Names;

    fn deref(&self) -> &Names {
        &self.names
    }
}

/// The resources that names stand for. Forms can share them.
#[derive(Default)]
struct Names {
    /// Where the resources stand, if they are an object of their own.
    place: Option<ObjectRef>,
    resources: Arc<Object>,
    parts: RefCell<HashMap<&'static str, Arc<Object>>>,
    fonts: OnceCell<FontSet>,
    widths: RefCell<HashMap<String, Option<Rc<Widths>>>>,
    procedures: RefCell<HashMap<String, Rc<Object>>>,
    spaces: RefCell<HashMap<String, Space>>,
    looks: RefCell<HashMap<String, Look>>,
    tiles: RefCell<HashMap<String, Tile>>,
    properties: RefCell<HashMap<Vec<u8>, Property>>,
}

impl Names {
    /// None if the object cannot be read.
    fn of(resources: &Object, doc: &PdfDocument) -> Option<Self> {
        let place = resources.as_reference();
        let resources = match place {
            Some(id) => doc.shared_object(id).ok()?,
            None => Arc::new(resources.clone()),
        };
        Some(Self {
            place,
            resources,
            ..Self::default()
        })
    }

    /// One of the dictionaries of the resources. It can hold thousands of
    /// names, so it is read where it stands.
    fn part(&self, doc: &PdfDocument, key: &'static str) -> Held<'_> {
        static NONE: Object = Object::Null;
        let part = self.resources.as_dict().and_then(|parts| parts.get(key));
        let Some(id) = part.and_then(Object::as_reference) else {
            return Held::Here(part.unwrap_or(&NONE));
        };
        let mut known = self.parts.borrow_mut();
        let read = || doc.shared_object(id).unwrap_or_default();
        Held::Shared(Arc::clone(known.entry(key).or_insert_with(read)))
    }

    fn fonts(&self, doc: &PdfDocument) -> &FontSet {
        self.fonts.get_or_init(|| {
            let mut loaded = TextExtractor::new();
            // The library reads a string without its font in the same way.
            let resources = self.place.map(Object::Reference);
            let resources = resources.as_ref().unwrap_or(&self.resources);
            let _ = doc.load_fonts(resources, &mut loaded);
            loaded.into_fonts()
        })
    }

    fn widths(&self, name: &str, font: &FontInfo) -> Option<Rc<Widths>> {
        if let Some(known) = self.widths.borrow().get(name) {
            return known.clone();
        }
        let codes = || font.substitute_widths().map(Box::new).map(Widths::Codes);
        let found = font.widths_by_text().map(Widths::Text);
        let found = found.or_else(codes).map(Rc::new);
        self.widths.borrow_mut().insert(name.into(), found.clone());
        found
    }

    /// The content streams that draw the glyphs of a font (9.6.4).
    fn procedures(&self, doc: &PdfDocument, name: &str) -> Rc<Object> {
        if let Some(known) = self.procedures.borrow().get(name) {
            return Rc::clone(known);
        }
        let font = entry(doc, &self.part(doc, "Font"), name);
        let found = font.and_then(|font| entry(doc, &font, "CharProcs"));
        let found = Rc::new(found.unwrap_or(Object::Null));
        let mut known = self.procedures.borrow_mut();
        known.insert(name.into(), Rc::clone(&found));
        found
    }

    fn drawn(&self, doc: &PdfDocument, name: &str) -> Option<ObjectRef> {
        let drawn = self.part(doc, "XObject");
        drawn.as_dict()?.get(name)?.as_reference()
    }

    /// Whether a name stands for a shading. Any other one paints nothing.
    fn shades(&self, doc: &PdfDocument, name: &str) -> bool {
        let shadings = self.part(doc, "Shading");
        shadings
            .as_dict()
            .is_some_and(|shadings| shadings.contains_key(name))
    }

    fn space(&self, doc: &PdfDocument, name: &str, may: impl Fn(usize) -> bool) -> Space {
        if let Some(known) = self.spaces.borrow().get(name) {
            return known.clone();
        }
        let found = match name {
            "DeviceGray" | "CalGray" => Space::Gray,
            "DeviceRGB" | "CalRGB" => Space::Rgb,
            "DeviceCMYK" => Space::Cmyk,
            "Pattern" => Space::Pattern(None),
            _ => {
                let spaces = self.part(doc, "ColorSpace");
                let given = spaces.as_dict().and_then(|spaces| spaces.get(name));
                given
                    .and_then(|given| space(doc, given, &may))
                    .unwrap_or(Space::Gray)
            }
        };
        self.spaces.borrow_mut().insert(name.into(), found.clone());
        found
    }

    /// What a pattern paints.
    fn tile(&self, doc: &PdfDocument, name: &str, may: impl Fn(usize) -> bool) -> Tile {
        if let Some(known) = self.tiles.borrow().get(name) {
            return *known;
        }
        let patterns = self.part(doc, "Pattern");
        let pattern = patterns.as_dict().and_then(|patterns| patterns.get(name));
        let id = pattern.and_then(Object::as_reference);
        let found = id.and_then(|id| Tile::of(doc, id, may));
        let found = found.unwrap_or(Tile::UNKNOWN);
        self.tiles.borrow_mut().insert(name.into(), found);
        found
    }

    fn look(&self, doc: &PdfDocument, name: &str) -> Look {
        if let Some(known) = self.looks.borrow().get(name) {
            return known.clone();
        }
        let state = entry(doc, &self.part(doc, "ExtGState"), name);
        let value = |key| entry(doc, state.as_ref()?, key);
        let font = value("Font").and_then(|font| of_state(&font));
        let look = Look {
            fill: value("ca").as_ref().and_then(number),
            stroke: value("CA").as_ref().and_then(number),
            blend: value("BM").as_ref().map(Blend::of),
            masked: value("SMask").map(|mask| mask.as_name() != Some("None")),
            width: value("LW").as_ref().and_then(number),
            font: font.map(|(font, size)| {
                let names = Rc::new(Names::of(&listed(font), doc).unwrap_or_default());
                (Rc::new(Scope { names, outer: None }), size)
            }),
        };
        self.looks.borrow_mut().insert(name.into(), look.clone());
        look
    }

    /// The properties of a marked sequence, by the operands that open it.
    fn property(&self, doc: &PdfDocument, operands: &[u8]) -> Property {
        let layer = name(tag(operands)).as_deref() == Some("OC");
        let inline = memchr::memchr(b'<', operands);
        // A name can be written with the numbers of its letters.
        let named = memmem::find(operands, b"ActualText").is_some() || operands.contains(&b'#');
        if inline.is_some() && !layer && !named {
            return Property::default();
        }
        if let Some(known) = self.properties.borrow().get(operands) {
            return known.clone();
        }
        let list = match inline {
            Some(at) => crate::parser::parse_object(&operands[at..])
                .ok()
                .map(|(_, list)| list),
            None => name(operands).map(|name| Object::Name(name.into())),
        };
        let found = list.map_or_else(Property::default, |list| {
            // Only the entry that is meant.
            let all = self.part(doc, "Properties");
            let own = |name: &str| Some((name.to_owned(), all.as_dict()?.get(name)?.clone()));
            let own = list.as_name().and_then(own).into_iter().collect();
            let own = HashMap::from([("Properties".to_owned(), Object::Dictionary(own))]);
            let resources = &Object::Dictionary(own.into());
            let resources = Some(resources);
            let dict = resolve_bdc_properties(&list, resources, Some(doc)).unwrap_or_default();
            let off = doc.default_off();
            Property {
                hidden: layer && resolve_and_check_ocg_excluded(&list, resources, Some(doc), off),
                replaced: dict.get("ActualText").map(|text| {
                    let text = text.as_string().map(decode_pdf_text_string);
                    text.unwrap_or_default().into()
                }),
                id: dict.get("MCID").and_then(Object::as_integer),
            }
        });
        let key = operands.to_vec();
        self.properties.borrow_mut().insert(key, found.clone());
        found
    }
}

/// The first name among the operands of a marked sequence.
fn tag(operands: &[u8]) -> &[u8] {
    let start = memchr::memchr(b'/', operands).unwrap_or(operands.len());
    let name = operands[start..].iter().skip(1);
    let length = name
        .take_while(|b| !b" \t\r\n\x0c\0/<([%".contains(b))
        .count();
    &operands[start..operands.len().min(start + 1 + length)]
}

/// An entry of a dictionary, without the reference to it.
fn entry(doc: &PdfDocument, dict: &Object, key: &str) -> Option<Object> {
    let found = dict.as_dict()?.get(key)?;
    doc.resolve_object(found).ok()
}

fn number(object: &Object) -> Option<f32> {
    match object {
        Object::Integer(v) => Some(*v as f32),
        Object::Real(v) => Some(*v as f32),
        _ => None,
    }
}

/// The numbers of an array.
fn parts(doc: &PdfDocument, list: &Object) -> Option<Vec<f32>> {
    let list = doc.resolve_object(list).ok()?;
    let value = |part: &Object| number(&doc.resolve_object(part).ok()?);
    list.as_array()?.iter().map(value).collect()
}

/// The matrix of a form.
fn matrix(doc: &PdfDocument, form: &Object) -> Option<Matrix> {
    let found = parts(doc, &entry(doc, form, "Matrix")?)?;
    let &[a, b, c, d, e, f] = &found[..] else {
        return None;
    };
    Some(Matrix { a, b, c, d, e, f })
}

fn space(doc: &PdfDocument, object: &Object, may: &dyn Fn(usize) -> bool) -> Option<Space> {
    let object = doc.resolve_object(object).ok()?;
    let part = |i: usize| object.as_array().and_then(|parts| parts.get(i));
    let family = part(0).unwrap_or(&object).as_name()?;
    Some(match family {
        "DeviceGray" | "CalGray" => Space::Gray,
        "DeviceRGB" | "CalRGB" => Space::Rgb,
        "DeviceCMYK" => Space::Cmyk,
        "Pattern" => {
            // Its colours are no patterns (8.6.6.2).
            let under = part(1).and_then(|under| doc.resolve_object(under).ok());
            let family = |under: &Object| {
                let first = under.as_array().and_then(|parts| parts.first());
                first.unwrap_or(under).as_name() != Some("Pattern")
            };
            let under = under
                .filter(family)
                .and_then(|under| space(doc, &under, may));
            Space::Pattern(under.map(Rc::new))
        }
        // The profile gives its components a shade, not another colour.
        "ICCBased" => {
            let profile = doc.resolve_object(part(1)?).ok()?;
            match components(doc, &profile) {
                Some(1) => Space::Gray,
                Some(4) => Space::Cmyk,
                _ => match with_lab(doc, &object, &may, 0) {
                    Some(lab) => Space::Other(Rc::new(lab)),
                    None => Space::Rgb,
                },
            }
        }
        _ => Space::Other(Rc::new(with_lab(doc, &object, &may, 2).unwrap_or(object))),
    })
}

/// A space with the one for Lab in the place of a colour profile that says in its
/// header that it is one (ICC.1, 7.2.8). Those of spot colours are, and their
/// three numbers are no red, green and blue. The profile can be the space of a
/// tint, and that one of a palette.
fn with_lab(
    doc: &PdfDocument,
    space: &Object,
    may: &impl Fn(usize) -> bool,
    depth: usize,
) -> Option<Object> {
    let space = doc.resolve_object(space).ok()?;
    let parts = space.as_array()?;
    let inner = match parts.first()?.as_name()? {
        "ICCBased" => {
            let id = parts.get(1)?.as_reference()?;
            let profile = doc.load_object(id).ok()?;
            // Those with four numbers are for print and can hold half a megabyte.
            if components(doc, &profile) != Some(3) {
                return None;
            }
            let profile = form_content(doc, &profile, id)?;
            if !may(profile.len()) || profile.get(16..20)? != b"Lab " {
                return None;
            }
            let range = [-128, 127, -128, 127].map(Object::Integer).to_vec();
            let entries = [("Range".to_owned(), Object::Array(range))];
            let entries = Object::Dictionary(entries.into());
            return Some(Object::Array(vec![Object::Name("Lab".to_owned()), entries]));
        }
        "Indexed" => 1,
        "Separation" | "DeviceN" => 2,
        _ => return None,
    };
    let lab = with_lab(doc, parts.get(inner)?, may, depth.checked_sub(1)?)?;
    let mut parts = parts.clone();
    parts[inner] = lab;
    Some(Object::Array(parts))
}

/// How many numbers a colour by a profile has.
fn components(doc: &PdfDocument, profile: &Object) -> Option<i32> {
    let count = entry(doc, profile, "N")?;
    number(&count).map(|count| count as i32)
}

/// The decoded content of a form.
fn form_content(doc: &PdfDocument, form: &Object, id: ObjectRef) -> Option<Arc<Vec<u8>>> {
    use crate::cache::MutexExt;
    use std::sync::atomic::Ordering::Relaxed;
    if let Some(known) = doc.xobject_stream_cache.lock_or_recover().get(&id) {
        return Some(Arc::clone(known));
    }
    let content = Arc::new(doc.decode_stream_with_encryption(form, id).ok()?);
    // The same limit as for the other readers of forms.
    if doc.xobject_stream_cache_bytes.load(Relaxed) + content.len() <= 50 << 20 {
        doc.xobject_stream_cache_bytes
            .fetch_add(content.len(), Relaxed);
        let mut cache = doc.xobject_stream_cache.lock_or_recover();
        cache.insert(id, Arc::clone(&content));
    }
    Some(content)
}

/// The font and spacing of a text.
#[derive(Clone)]
struct Type {
    font: Option<PageFont>,
    widths: Option<Rc<Widths>>,
    /// Where a font is named that draws its glyphs (9.6.4).
    drawn: Option<Rc<(Rc<Scope>, String)>>,
    size: f32,
    /// Added after each glyph, and after each space.
    after: f32,
    word: f32,
    stretch: f32,
    rise: f32,
}

impl Type {
    fn select(&mut self, doc: &PdfDocument, scope: &Rc<Scope>, name: &str) {
        let mut scope = Some(scope);
        (self.font, self.widths, self.drawn) = (None, None, None);
        while let Some(here) = scope {
            if let Some(font) = here.fonts(doc).get(name) {
                self.widths = here.widths(name, &font);
                if font.subtype == "Type3" {
                    self.drawn = Some(Rc::new((Rc::clone(here), name.to_owned())));
                }
                self.font = Some(font);
                return;
            }
            scope = here.outer.as_ref();
        }
    }

    fn vertical(&self) -> bool {
        self.font.as_ref().is_some_and(|font| font.wmode == 1)
    }

    /// Whether glyphs of the font bring colours of their own.
    fn coloured(&self, doc: &PdfDocument) -> bool {
        let read = || {
            let (scope, name) = &**self.drawn.as_ref()?;
            let glyphs = scope.procedures(doc, name);
            let mut glyphs: Vec<_> = glyphs.as_dict()?.iter().collect();
            glyphs.sort_unstable_by_key(|(name, _)| *name);
            Some(glyphs.iter().take(8).any(|(_, glyph)| {
                let id = glyph.as_reference();
                let content = id.and_then(|id| form_content(doc, &doc.load_object(id).ok()?, id));
                content.is_some_and(|content| {
                    let first = Scan::new(&content).next();
                    first.is_some_and(|(op, _)| op == b"d0")
                })
            }))
        };
        read().unwrap_or(false)
    }

    /// Whether the content stream for a glyph paints anything. One that is not
    /// there does not.
    fn paints(&self, doc: &PdfDocument, code: u16) -> Option<bool> {
        let (scope, name) = &**self.drawn.as_ref()?;
        let names = &self.font.as_ref()?.diff_glyph_names;
        let glyphs = scope.procedures(doc, name);
        let glyphs = glyphs.as_dict()?;
        let Some(glyph) = names.get(&u8::try_from(code).ok()?) else {
            // The encoding below the differences may name others.
            let named = |glyph: &String| names.values().any(|name| name == glyph);
            return glyphs.keys().all(named).then_some(false);
        };
        let content = || {
            let id = glyphs.get(glyph)?.as_reference()?;
            form_content(doc, &doc.load_object(id).ok()?, id)
        };
        let content = content().unwrap_or_default();
        let mut scan = Scan::new(&content);
        while let Some((op, _)) = scan.next() {
            if PAINTS.contains(&op) {
                return Some(true);
            }
        }
        Some(false)
    }

    /// The characters of a glyph, if the font tells them.
    fn text(&self, glyph: &Glyph) -> Option<GlyphText> {
        let font = self.font.as_ref()?;
        font.glyph_text(glyph.value.into(), glyph.code.len())
    }

    fn blank(&self, glyph: &Glyph) -> bool {
        let white = |text: GlyphText| text.chars().all(char::is_whitespace);
        glyph.code == b" " || self.text(glyph).is_some_and(white)
    }

    /// The widths of a simple font.
    fn table(&self) -> Option<&[f32; 256]> {
        match self.widths.as_deref() {
            Some(Widths::Codes(table)) => Some(table),
            _ => self.font.as_deref().map(FontInfo::get_byte_to_width_table),
        }
    }

    /// Where the text of an operator begins and ends, and where it stops the
    /// pen. The font has one byte for each glyph and writes to the right.
    fn measure(&self, operands: &[u8], font: Option<&FontInfo>) -> Extent {
        let widths = self.table();
        let unit = self.size * font.map_or(0.001, |font| font.font_matrix_a);
        let mut found = Extent::default();
        let mut pen = 0.0;
        let known = font.map(|font| &font.known_ink);
        for piece in pieces(operands) {
            match piece {
                Piece::Shift(by) => pen -= by / 1000.0 * self.size,
                Piece::Text(text) => {
                    let start = pen;
                    let (mut width, mut spaces) = (0.0, 0);
                    for &byte in &text[..] {
                        width += widths.map_or(500.0, |widths| widths[byte as usize]);
                        spaces += usize::from(byte == b' ');
                        if let Some(known) = known {
                            found.see(known, byte.into(), 1);
                        }
                    }
                    let count = text.len();
                    width *= unit;
                    pen += width + count as f32 * self.after + spaces as f32 * self.word;
                    found.low = found.low.min(start).min(pen);
                    found.high = found.high.max(start).max(pen);
                    found.count += count;
                    found.inked |= spaces < count;
                }
            }
        }
        found.low *= self.stretch;
        found.high *= self.stretch;
        found.end = pen * self.stretch;
        found
    }

    fn extent(&self, operands: &[u8]) -> Extent {
        let font = self.font.as_deref();
        let simple = |font: &FontInfo| font.subtype != "Type0" && font.font_matrix_a >= 0.0;
        // Letters may move together, but not over each other.
        let least = self.size * -0.1;
        if least <= 0.0 && self.after >= least && self.word >= least && font.is_none_or(simple) {
            return self.measure(operands, font);
        }
        let vertical = self.vertical();
        let mut found = Extent::default();
        found.end = self.write(operands, |glyph| {
            let far = glyph.pen + if vertical { glyph.step } else { glyph.width };
            found.low = found.low.min(glyph.pen).min(far);
            found.high = found.high.max(glyph.pen).max(far);
            found.count += 1;
            found.inked |= glyph.code != b" ";
            if let Some(font) = font {
                found.see(&font.known_ink, glyph.value, glyph.code.len());
            }
        });
        found
    }

    /// The height of a font that draws its glyphs. Its size says nothing about them. A
    /// small letter is about as high as the letters are wide, and a Chinese one is as
    /// wide as the font is high.
    fn height(&self, operands: &[u8]) -> f32 {
        let (mut sum, mut count) = (0.0, 0);
        self.write(operands, |glyph| {
            let broad = self.text(&glyph).is_some_and(|text| text.contains(broad));
            sum += glyph.width.abs() * if broad { 1.0 } else { 2.0 };
            count += 1;
        });
        sum / count.max(1) as f32
    }

    /// Follow the pen over the text of an operator. Gives where it stops.
    fn write(&self, operands: &[u8], mut each: impl FnMut(Glyph)) -> f32 {
        let font = self.font.as_deref();
        let vertical = self.vertical();
        let stretch = if vertical { 1.0 } else { self.stretch };
        let unit = self.size * font.map_or(0.001, |font| font.font_matrix_a);
        let simple = font.filter(|font| font.subtype != "Type0");
        let widths = simple.and_then(|_| self.table());
        let (mut pen, mut shift) = (0.0, 0.0);
        for piece in pieces(operands) {
            let text = match piece {
                Piece::Text(text) => text,
                Piece::Shift(by) => {
                    pen -= by / 1000.0 * self.size * stretch;
                    shift += by;
                    continue;
                }
            };
            let mut first = true;
            let mut write = |value: u16, code: &[u8], width: f32| {
                let width = width * unit * stretch;
                let word = if code == b" " { self.word } else { 0.0 };
                let step = width + (self.after + word) * stretch;
                each(Glyph {
                    code,
                    value,
                    first,
                    shift,
                    pen,
                    width,
                    step,
                });
                (first, shift) = (false, 0.0);
                pen += step;
            };
            match font {
                Some(font) if widths.is_none() => {
                    let mut at = 0;
                    for (value, length) in TextCharIter::new(&text, Some(font)) {
                        let width = match vertical {
                            true => font.vertical_for_code(value, length).w1y,
                            false => self.advance(font, value, length),
                        };
                        write(value, &text[at..at + length], width);
                        at += length;
                    }
                }
                _ => {
                    for (at, &byte) in text.iter().enumerate() {
                        let width = widths.map_or(500.0, |widths| widths[byte as usize]);
                        write(byte.into(), &text[at..=at], width);
                    }
                }
            }
        }
        pen
    }

    /// The width of a glyph of a composite font. Where the file gives none, a
    /// viewer takes 1000 (9.7.4.3), and the library what most letters have.
    fn advance(&self, font: &FontInfo, code: u16, length: usize) -> f32 {
        let other = match font.has_explicit_dw {
            true => font.cid_default_width,
            false => 1000.0,
        };
        if let Some(Widths::Text(widths)) = self.widths.as_deref() {
            let text = font.composite_text(code.into(), length);
            let width = text.and_then(|text| widths.get(&text).copied());
            return width.unwrap_or(other);
        }
        if !font.has_explicit_dw {
            let id = match &font.code_to_cid {
                Some(map) => map.cid_for_width(code, length).unwrap_or(0),
                None => code,
            };
            let widths = font.cid_widths.as_ref();
            if widths.is_none_or(|widths| !widths.contains_key(&id)) {
                return other;
            }
        }
        font.width_for_code(code, length)
    }
}

/// Where a text lies on its line.
struct Extent {
    low: f32,
    high: f32,
    end: f32,
    /// The number of its glyphs.
    count: usize,
    /// Whether there is anything but spaces.
    inked: bool,
    /// Whether a glyph is known to show less than its text, and the codes of
    /// those that nobody has looked at.
    odd: bool,
    new: SmallVec<[(u16, u8); 8]>,
}

impl Extent {
    #[inline]
    fn see(&mut self, known: &KnownInk, code: u16, width: usize) {
        match known.get(code, width) {
            Some(Shows::Text) => {}
            Some(_) => self.odd = true,
            None => self.new.push((code, width as u8)),
        }
    }
}

impl Default for Extent {
    fn default() -> Self {
        Self {
            low: f32::MAX,
            high: f32::MIN,
            end: 0.0,
            count: 0,
            inked: false,
            odd: false,
            new: SmallVec::new(),
        }
    }
}

/// One character code of a text.
struct Glyph<'a> {
    code: &'a [u8],
    value: u16,
    /// Whether it begins a string, and the shifts since the last glyph.
    first: bool,
    shift: f32,
    /// Where the pen is, how long the glyph is, and the way to the next one.
    pen: f32,
    width: f32,
    step: f32,
}

#[derive(Clone)]
struct State {
    matrix: Matrix,
    text: Matrix,
    line: Matrix,
    leading: f32,
    mode: i32,
    kind: Type,
    fill: Ink,
    stroke: Ink,
    fill_space: Space,
    stroke_space: Space,
    fill_alpha: f32,
    stroke_alpha: f32,
    blend: Blend,
    /// Whether it has a soft mask.
    masked: bool,
    around: Around,
    width: f32,
    dashed: bool,
    clip: Clip,
    /// Strings that became part of the clipping path (9.3.6).
    letters: Range<usize>,
}

impl State {
    fn new(page: Area) -> Self {
        let kind = Type {
            font: None,
            widths: None,
            drawn: None,
            size: 0.0,
            after: 0.0,
            word: 0.0,
            stretch: 1.0,
            rise: 0.0,
        };
        Self {
            matrix: Matrix::identity(),
            text: Matrix::identity(),
            line: Matrix::identity(),
            leading: 0.0,
            mode: 0,
            kind,
            fill: BLACK,
            stroke: BLACK,
            fill_space: Space::Gray,
            stroke_space: Space::Gray,
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            blend: Blend::Normal,
            masked: false,
            around: Around::default(),
            width: 1.0,
            dashed: false,
            clip: Clip::new(page),
            letters: 0..0,
        }
    }

    fn next_line(&mut self, x: f32, y: f32) {
        self.line = Matrix::translation(x, y).multiply(&self.line);
        self.text = self.line;
    }

    /// The marks of fills and of lines.
    fn marks(&self) -> [Mark; 2] {
        let Around {
            clear,
            mixed,
            partly,
            any,
        } = self.around;
        let mark = |ink, alpha: f32| {
            let (ink, dots) = match ink {
                Ink::Dots(own) => (Ink::Colour(own), true),
                ink => (ink, false),
            };
            Mark {
                ink,
                alpha: alpha * (1.0 - clear),
                blend: if mixed { Blend::Unknown } else { self.blend },
                partly: partly || self.masked || dots,
                apart: any,
            }
        };
        [
            mark(self.fill, self.fill_alpha),
            mark(self.stroke, self.stroke_alpha),
        ]
    }

    /// What paints a picture, a shading or a pattern.
    fn unknown(&self) -> Mark {
        self.marks()[0].unknown()
    }
}

/// The groups around what is painted, each of which is painted as a whole.
#[derive(Clone, Copy, Default)]
struct Around {
    /// How much light they let through.
    clear: f32,
    /// Whether one of them has a blend mode, and whether one has a soft mask.
    mixed: bool,
    partly: bool,
    /// Whether there is any.
    any: bool,
}

/// The place of a picture.
fn on_square(matrix: &Matrix) -> Vec<Point> {
    let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    square.map(|p| on(matrix, p)).to_vec()
}

/// A content stream as it is drawn.
struct Frame {
    content: Arc<Vec<u8>>,
    scope: Rc<Scope>,
    drawn: Drawn,
}

/// How far a content stream was read, and what it has set by then.
struct Reading {
    at: usize,
    /// Whether that place is in a text object.
    text: bool,
    /// Whether it has lost all that viewers skip.
    is_plain: bool,
    state: State,
    saved: Saved<State>,
    sequences: Vec<Sequence>,
    /// Where the current path starts, and the rule by which it clips.
    path: Option<usize>,
    clip: Option<bool>,
}

/// What a content stream belongs to.
#[derive(Clone)]
enum Drawn {
    Page,
    /// The form, the frame that draws it, and the operands of `Do` there.
    Form(ObjectRef, usize, Range<usize>),
    /// The appearance of an annotation.
    Note(ObjectRef),
    /// What a viewer makes up for an annotation without one.
    Made,
}

#[derive(Clone, Copy)]
enum Show {
    /// `Tj` and `TJ`.
    Here,
    /// `'` moves to the next line first.
    NextLine,
    /// `"` also sets the word and character spacing.
    Spaced(f32, f32),
}

/// A letter at a place of the page, in texts that a clip cuts.
struct Letter {
    /// The first run that paints it.
    run: usize,
    code: SmallVec<[u8; 4]>,
    text: Option<GlyphText>,
    /// Two of its nine points.
    ends: [Point; 2],
    /// The texts that hold it, and where it stands in them.
    copies: SmallVec<[(usize, usize); 2]>,
    /// Which of its points one of the clips leaves.
    cut: u16,
    /// The same after words are made whole.
    shown: u16,
}

/// What one text-showing operator shows.
struct Run {
    frame: usize,
    /// The operands and the operator, and where the string or the array begins.
    bytes: Range<usize>,
    text: usize,
    show: Show,
    kind: Type,
    /// From text space to the page.
    matrix: Matrix,
    /// The height of the font.
    em: f32,
    /// Where its small letters lie. Nowhere once all of it is covered.
    core: Area,
    /// How many glyphs it has.
    count: usize,
    /// What paints it, how many paints lie under it, and the clip if it cuts it.
    mark: Option<Mark>,
    above: usize,
    clip: Option<Box<Clip>>,
    /// Of each glyph, which of its nine points show. None for all.
    points: Option<Vec<u16>>,
    /// The same as the clip leaves it, before words are made whole. None for
    /// text that no clip cuts.
    cut: Option<Vec<u16>>,
    /// The glyphs whose text no reader sees, as those without an outline.
    bare: Option<Vec<bool>>,
    /// Both for text in the colour of its ground, without that judgement. A
    /// picture that is painted over it takes the ground away.
    pale: Option<Pale>,
    /// Whether such text has a picture over all of it.
    under: bool,
    /// Other runs at the same place give all letters that this one loses.
    copy: bool,
    /// Not painted: the text layer of a scan, or hidden text.
    layer: bool,
    /// Part of the clipping path for what is painted next.
    clips: bool,
    /// The next string goes on where this one ends.
    continued: bool,
}

impl Run {
    /// The points of each glyph that a clip leaves. Letters that clip what is
    /// painted next show where it stands out.
    fn left(&self) -> Option<&[u16]> {
        match self.clips {
            true => self.points.as_deref(),
            false => self.cut.as_deref(),
        }
    }

    /// The same, or what is seen of a text that something else hides in part. On the
    /// edge of a dark box a word can lie twice, in black under the box and in white
    /// over it.
    fn left_or_split(&self) -> Option<&[u16]> {
        self.left().or_else(|| {
            let points = self.points.as_deref().filter(|_| !self.layer)?;
            let has = |part: fn(&u16) -> bool| points.iter().any(part);
            (has(|points| *points != 0) && has(|points| *points != ALL)).then_some(points)
        })
    }

    /// The height of the font on the page.
    fn size(&self) -> f32 {
        let at = &self.matrix;
        self.em.abs() * (at.c * at.c + at.d * at.d).sqrt()
    }

    fn spots(&self, glyph: &Glyph) -> [Point; 9] {
        std::array::from_fn(|i| {
            let (x, y) = ((i % 3) as f32, (i / 3) as f32);
            let point = if self.kind.vertical() {
                let along = glyph.pen + glyph.step * (0.2 + 0.3 * y);
                [self.em * 0.2 * (x - 1.0), along]
            } else {
                let along = glyph.pen + glyph.width * (0.2 + 0.3 * x);
                [along, self.kind.rise + self.em * (0.1 + 0.2 * y)]
            };
            on(&self.matrix, point)
        })
    }

    /// The edge of a cell or of the page cuts words anywhere. One that shows
    /// for the most part is read as a whole, with `fill`, or as far as it
    /// shows. A smaller rest says something else, as a 3 does for 38, so it is
    /// left out. A long rest, as of an address, is read as far as it shows.
    fn complete(&self, operands: &[u8], points: &mut [u16], fill: bool) {
        let shows = |points: &u16| points.count_ones() >= ENOUGH;
        if points.iter().all(shows) || !points.iter().any(shows) {
            return;
        }
        for word in self.words(operands) {
            let shown = points[word.clone()].iter().filter(|p| shows(p)).count();
            let most = shown * 2 > word.len();
            if shown >= REST && word.len() - shown >= REST {
                continue;
            }
            if fill || !most {
                points[word].fill(if most { ALL } else { 0 });
            }
        }
    }

    /// The glyphs of each word. One starts after a space or a gap, and at each
    /// letter of a script without spaces or of a font that does not tell its
    /// letters.
    fn words(&self, operands: &[u8]) -> Vec<Range<usize>> {
        let (mut starts, mut signs) = (Vec::new(), Vec::new());
        let (mut end, mut alone) = (0.0, true);
        self.kind.write(operands, |glyph| {
            let parts = |c: char| c.is_whitespace() || !spaced_script(c);
            let text = self.kind.text(&glyph);
            let single = text.as_ref().is_none_or(|text| text.contains(parts));
            let gap = (glyph.pen - end).abs() > 0.3 * self.em.abs();
            starts.push(alone || single || gap);
            signs.push(text.filter(|text| !text.contains(char::is_alphanumeric)));
            (end, alone) = (glyph.pen + glyph.width, single);
        });
        // A row of dots from a word to the next column is no part of the word.
        let mut at = 0;
        for row in signs.chunk_by(|a, b| a.is_some() && a == b) {
            if row.len() > 3 {
                starts[at] = true;
                if let Some(next) = starts.get_mut(at + row.len()) {
                    *next = true;
                }
            }
            at += row.len();
        }
        at = 0;
        let words = starts.chunk_by(|_, next| !next).map(|word| {
            at += word.len();
            at - word.len()..at
        });
        words.collect()
    }

    /// The operator again, without some of its glyphs.
    fn without(&self, operands: &[u8], gone: &[bool]) -> Vec<u8> {
        let mut out = match self.show {
            Show::Here => Vec::new(),
            Show::NextLine => b"T* ".to_vec(),
            Show::Spaced(word, after) => format!("{word} Tw {after} Tc T* ").into_bytes(),
        };
        let start = out.len();
        out.push(b'[');
        // What a way of the pen is as a shift.
        let unit = match self.kind.vertical() {
            true => self.kind.size,
            false => self.kind.size * self.kind.stretch,
        };
        let shift = |way: f32| Some(way * -1000.0 / unit).filter(|by| by.is_finite());
        let mut gone = gone.iter();
        let (mut open, mut empty) = (false, true);
        let (mut gap, mut last) = (0.0, 0.0);
        let end = self.kind.write(operands, |glyph| {
            let hidden = gone.next() == Some(&true);
            if open && (hidden || glyph.first) {
                out.push(b'>');
                open = false;
            }
            gap += glyph.shift;
            last = glyph.pen + glyph.step;
            if hidden {
                gap += shift(glyph.step).unwrap_or(0.0);
                return;
            }
            if !open {
                if gap != 0.0 {
                    out.extend(format!("{gap:.2}").into_bytes());
                    gap = 0.0;
                }
                out.push(b'<');
                (open, empty) = (true, false);
            }
            for byte in glyph.code {
                out.extend(format!("{byte:02X}").into_bytes());
            }
        });
        if open {
            out.push(b'>');
        }
        gap += shift(end - last).unwrap_or(0.0);
        if self.continued && gap != 0.0 {
            out.extend(format!("{gap:.2}").into_bytes());
            empty = false;
        }
        if empty {
            out.truncate(start);
        } else {
            out.extend(b"]TJ");
        }
        out
    }
}

/// A marked sequence that has a replacement text.
struct Replaced {
    frame: usize,
    /// The operands and the operator that open it.
    bytes: Range<usize>,
    id: Option<i64>,
    text: Rc<str>,
    runs: Range<usize>,
    /// The operators that show text, also blanks.
    shows: Range<usize>,
    /// The run of the operator before it, and where its own last one begins.
    before: Option<usize>,
    at: Point,
}

/// An open marked sequence.
struct Sequence {
    hidden: bool,
    replaced: Option<Replaced>,
    /// The operands of `BDC`, and how many runs there were.
    operands: Range<usize>,
    runs: usize,
    /// The first of its pictures whose text the tags tell, and how many had been
    /// judged before that one. Once a picture has asked for it, its number.
    told: Option<(usize, usize)>,
    number: Option<Option<u32>>,
}

/// What a clip leaves of each glyph, and which of its points show.
type Pale = Box<(Option<Vec<u16>>, Vec<u16>)>;

/// A run, its points without and with the ground, the same for text in the
/// colour of its ground, and its core.
type Hidden = (
    usize,
    Option<Vec<u16>>,
    Option<Vec<u16>>,
    Option<Pale>,
    Area,
);

struct Walk<'d> {
    doc: &'d PdfDocument,
    page: Area,
    unit: f32,
    frames: Vec<Frame>,
    /// What the names in each form stand for, and what they stand for in each
    /// object with resources.
    scopes: HashMap<ObjectRef, Rc<Scope>>,
    names: HashMap<ObjectRef, Rc<Names>>,
    inks: Rc<RefCell<Inks>>,
    paints: Vec<Paint>,
    /// Colours of text, the paints looked at for each, and whether one of
    /// these may give the colour.
    met: SmallVec<[(Colour, usize, bool); 8]>,
    /// Strips too thin to be a paint, and which lie in each cell of the page. They
    /// come in when they are asked for, so many of them so far.
    strips: Vec<Strip>,
    hatched: Grid,
    known_strips: usize,
    /// The last line that was drawn alone.
    line: Area,
    /// The letters of some runs as paints, with the number of those under each,
    /// and which of them are those of a run.
    signs: Vec<(usize, Paint)>,
    lettered: HashMap<usize, Range<usize>>,
    /// The paints and the runs that lie in each cell of the page. The runs come
    /// in when they are asked for, `known` of them so far.
    painted: Grid,
    written: Grid,
    runs: Vec<Run>,
    known: usize,
    /// How many operators showed a text so far, where the last one begins, and its
    /// run if it is not blank.
    shows: usize,
    said: (Point, Option<usize>),
    replaced: Vec<Replaced>,
    /// Where the reading of a frame stopped. What follows is left out.
    ends: Vec<(usize, usize)>,
    /// The frames that have lost what viewers skip, how many strings that was, and
    /// whether a string, an array or a dictionary had no end.
    plain: Vec<usize>,
    unread: usize,
    torn: bool,
    notes: Vec<Note>,
    /// The number of the page, its pictures that can show letters, the text that
    /// was told last, and what the objects behind the pictures are like.
    index: u32,
    told: Vec<Told>,
    given: Option<Arc<str>>,
    untold: Cell<bool>,
    stencils: HashMap<ObjectRef, Option<Stencil>>,
    /// How many of these pictures were judged, and those in sequences that show letters
    /// as well.
    judged: usize,
    mixed: Vec<Range<usize>>,
    /// What masks show in so many pixels at most, and how many may still be read.
    shapes: HashMap<(ObjectRef, [u32; 2]), Option<Shapes>>,
    masks: usize,
    /// What a shape as large as the page hid, as it was before, and the part of
    /// the page that pictures have covered since then.
    sheet: Vec<Hidden>,
    scan: Area,
    /// How many runs there were before the first of these pictures.
    began: usize,
    /// The runs in the colour of their ground.
    pale: Vec<usize>,
    /// Whether the document has layers, and which pictures are in one that is
    /// off.
    layers: bool,
    absent: HashMap<ObjectRef, bool>,
    /// Whether there is any picture, and what those are like that text lies on.
    pictured: bool,
    pixels: RefCell<HashMap<Source, Pixels>>,
    /// What the pictures show that are seen through letters or lie under them.
    shown: RefCell<HashMap<ObjectRef, Sight>>,
    /// The bytes that are left for more of them.
    room: Cell<usize>,
    /// The last run, if the next string goes on where it ends.
    last: Option<usize>,
    /// Open sequences of layers that are off.
    off: usize,
    /// Open sequences whose glyphs have a replacement text.
    replacing: usize,
    /// The paths that are drawn or clip: their frames, their places in the content
    /// and their matrices.
    paths: Vec<(usize, Range<usize>, Matrix)>,
    /// Lines that may be letters, if they are asked for. Then no text is noted.
    traced: Option<Traced>,
    /// The place and the number of the strokes of each path that can be seen, if this is asked for.
    strokes: Option<Vec<(Area, usize)>>,
    /// Pixels of pictures that may still be looked at.
    sharp: Cell<usize>,
    /// Comparisons that are left, and the place of what is painted after them.
    patience: Cell<usize>,
    unclear: Area,
}

impl<'d> Walk<'d> {
    fn new(doc: &'d PdfDocument, page: Area, unit: f32) -> Self {
        Self {
            doc,
            page,
            unit,
            frames: Vec::new(),
            scopes: HashMap::new(),
            names: HashMap::new(),
            inks: Rc::default(),
            paints: Vec::new(),
            met: SmallVec::new(),
            strips: Vec::new(),
            hatched: Grid::default(),
            known_strips: 0,
            line: Area::NONE,
            signs: Vec::new(),
            lettered: HashMap::new(),
            painted: Grid::default(),
            written: Grid::default(),
            runs: Vec::new(),
            known: 0,
            shows: 0,
            said: ([0.0; 2], None),
            replaced: Vec::new(),
            ends: Vec::new(),
            plain: Vec::new(),
            unread: 0,
            torn: false,
            notes: Vec::new(),
            index: 0,
            told: Vec::new(),
            judged: 0,
            mixed: Vec::new(),
            given: None,
            untold: Cell::new(false),
            stencils: HashMap::new(),
            shapes: HashMap::new(),
            masks: told::share(doc.page_count().unwrap_or(1)),
            sheet: Vec::new(),
            scan: Area::NONE,
            began: 0,
            pale: Vec::new(),
            layers: doc.catalog().map_or(true, |catalog| {
                let catalog = catalog.as_dict();
                catalog.is_none_or(|catalog| catalog.contains_key("OCProperties"))
            }),
            absent: HashMap::new(),
            pictured: false,
            pixels: RefCell::default(),
            shown: RefCell::default(),
            room: Cell::new(ROOM),
            last: None,
            off: 0,
            replacing: 0,
            paths: Vec::new(),
            traced: None,
            strokes: None,
            sharp: Cell::new((SHARP / doc.page_count().unwrap_or(1).max(1)).max(SHARP_PAGE)),
            patience: Cell::new(PATIENCE),
            unclear: Area::NONE,
        }
    }

    /// Count comparisons. Gives whether some are left.
    fn may(&self, count: usize) -> bool {
        let left = self.patience.get().saturating_sub(count);
        self.patience.set(left);
        left > 0
    }

    fn read(&mut self, frame: usize, state: State, depth: usize) {
        let mut reading = Reading {
            at: 0,
            text: false,
            is_plain: false,
            state,
            saved: Saved::default(),
            sequences: Vec::new(),
            path: None,
            clip: None,
        };
        while let Some(rest) = self.follow(frame, reading, depth) {
            // The next reader gets the stream without this, and without a doubt about it.
            let content = &self.frames[frame].content;
            let plain = plain(content, rest.at, rest.text, self.patience.get_mut());
            self.frames[frame].content = Arc::new(plain.content);
            self.plain.push(frame);
            self.unread += plain.strings;
            self.torn |= plain.torn;
            reading = Reading {
                is_plain: true,
                ..rest
            };
        }
    }

    /// Follow a stream up to its end, or up to something that viewers skip.
    fn follow(&mut self, frame: usize, reading: Reading, depth: usize) -> Option<Reading> {
        let doc = self.doc;
        let Reading {
            at,
            text,
            is_plain,
            mut state,
            mut saved,
            mut sequences,
            mut path,
            mut clip,
        } = reading;
        let content = Arc::clone(&self.frames[frame].content);
        let scope = Rc::clone(&self.frames[frame].scope);
        let data = &content[..];
        let mut scan = Scan::behind(data, at, text);
        // A stream that was cleaned has only pictures with an end.
        let budget = self.patience.get();
        scan.room = (!is_plain).then_some(budget);
        let mut before: &[u8] = b"";
        while let Some((op, operands)) = scan.next() {
            if scan.odd && !is_plain {
                break;
            }
            let args = &data[operands.clone()];
            let bytes = operands.start..scan.at;
            let same = std::mem::replace(&mut before, op) == b"q";
            match op {
                b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" => {
                    path.get_or_insert(operands.start);
                }
                b"q" if saved.is_full() => {
                    // What is painted behind it may cover any text of the page.
                    self.unclear = self.page;
                    self.ends.push((frame, operands.start));
                    break;
                }
                b"q" => saved.save(&state, same),
                b"Q" => state = saved.restore().unwrap_or(state),
                b"cm" => {
                    state.matrix = matrix_of(args).multiply(&state.matrix);
                }
                b"W" => clip = Some(false),
                b"W*" => clip = Some(true),
                b"n" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" => {
                    if let Some(start) = path.take() {
                        let bytes = start..operands.start;
                        let used = self.off == 0 && (op != b"n" || clip.is_some());
                        if used && self.traced.is_none() && self.paths.len() < PATHS {
                            self.paths.push((frame, bytes.clone(), state.matrix));
                        }
                        self.path(&data[bytes], op, clip, &mut state);
                    }
                    clip = None;
                }
                b"sh" if scope.shades(doc, &name(args).unwrap_or_default()) => {
                    let area = vec![corners(state.clip.area)];
                    self.paint(Shape::new(area, false), state.unknown(), &state);
                    self.painted();
                }
                // A number that is not there is 0 to a viewer that goes on.
                b"g" => state.fill = gray(args).unwrap_or(BLACK),
                b"G" => state.stroke = gray(args).unwrap_or(BLACK),
                b"rg" => state.fill = rgb(args).unwrap_or(state.fill),
                b"RG" => state.stroke = rgb(args).unwrap_or(state.stroke),
                b"k" => state.fill = cmyk(args).unwrap_or(state.fill),
                b"K" => state.stroke = cmyk(args).unwrap_or(state.stroke),
                b"cs" => {
                    let may = |count| self.may(count);
                    state.fill_space = scope.space(doc, &name(args).unwrap_or_default(), may);
                    state.fill = self.first_ink(&state.fill_space);
                }
                b"CS" => {
                    let may = |count| self.may(count);
                    state.stroke_space = scope.space(doc, &name(args).unwrap_or_default(), may);
                    state.stroke = self.first_ink(&state.stroke_space);
                }
                b"sc" | b"scn" => state.fill = self.brush(&scope, &state.fill_space, args),
                b"SC" | b"SCN" => state.stroke = self.brush(&scope, &state.stroke_space, args),
                b"gs" => {
                    let look = scope.look(doc, &name(args).unwrap_or_default());
                    state.fill_alpha = look.fill.unwrap_or(state.fill_alpha);
                    state.stroke_alpha = look.stroke.unwrap_or(state.stroke_alpha);
                    state.blend = look.blend.unwrap_or(state.blend);
                    state.masked = look.masked.unwrap_or(state.masked);
                    state.width = look.width.unwrap_or(state.width);
                    if let Some((scope, size)) = look.font {
                        state.kind.select(doc, &scope, "");
                        state.kind.size = size;
                    }
                }
                b"w" => state.width = one(args).unwrap_or(state.width),
                b"d" => state.dashed = all_numbers(args).len() > 1,
                b"BT" => {
                    (state.text, state.line) = (Matrix::identity(), Matrix::identity());
                    self.last = None;
                }
                b"Tf" => {
                    state
                        .kind
                        .select(doc, &scope, &name(args).unwrap_or_default());
                    // Without a size, nothing shows.
                    state.kind.size = one(args).unwrap_or(0.0);
                }
                b"Tc" => state.kind.after = one(args).unwrap_or(0.0),
                b"Tw" => state.kind.word = one(args).unwrap_or(0.0),
                b"Tz" => state.kind.stretch = one(args).map_or(state.kind.stretch, |v| v / 100.0),
                b"TL" => state.leading = one(args).unwrap_or(0.0),
                b"Ts" => state.kind.rise = one(args).unwrap_or(0.0),
                b"Tr" => {
                    // Other numbers are no modes and change nothing.
                    let mode = one(args).unwrap_or(0.0) as i32;
                    if (0..=7).contains(&mode) {
                        state.mode = mode;
                    }
                }
                b"Td" | b"TD" => {
                    if let Some([x, y]) = numbers(args) {
                        if op == b"TD" {
                            state.leading = -y;
                        }
                        state.next_line(x, y);
                    }
                    self.last = None;
                }
                b"Tm" => {
                    state.line = matrix_of(args);
                    state.text = state.line;
                    self.last = None;
                }
                b"T*" => {
                    state.next_line(0.0, -state.leading);
                    self.last = None;
                }
                b"Tj" | b"TJ" => self.show(frame, &mut state, Show::Here, bytes, scan.shown),
                b"'" => {
                    state.next_line(0.0, -state.leading);
                    self.last = None;
                    self.show(frame, &mut state, Show::NextLine, bytes, scan.shown);
                }
                b"\"" => {
                    if let Some([word, after]) = numbers(&data[operands.start..scan.shown]) {
                        (state.kind.word, state.kind.after) = (word, after);
                    }
                    state.next_line(0.0, -state.leading);
                    self.last = None;
                    let show = Show::Spaced(state.kind.word, state.kind.after);
                    self.show(frame, &mut state, show, bytes, scan.shown);
                }
                b"Do" => {
                    let judges = self.traced.is_none() && self.off == 0 && self.replacing == 0;
                    if frame == 0 && !sequences.is_empty() && judges {
                        self.tell(&state, &mut sequences, operands.clone(), scan.at);
                    }
                    self.draw(frame, &state, operands, depth);
                }
                b"ID" => self.picture(&state, Source::Inline(frame, operands.start)),
                b"BMC" => sequences.push(Sequence {
                    hidden: false,
                    replaced: None,
                    operands: 0..0,
                    runs: self.runs.len(),
                    told: None,
                    number: None,
                }),
                b"BDC" => {
                    let found = scope.property(doc, args);
                    self.off += usize::from(found.hidden);
                    self.replacing += usize::from(found.replaced.is_some());
                    let (runs, shows) = (self.runs.len(), self.shows);
                    sequences.push(Sequence {
                        hidden: found.hidden,
                        replaced: found.replaced.map(|text| Replaced {
                            frame,
                            bytes,
                            id: found.id,
                            text,
                            runs: runs..runs,
                            shows: shows..shows,
                            before: self.said.1,
                            at: [0.0; 2],
                        }),
                        operands,
                        runs: self.runs.len(),
                        told: None,
                        number: None,
                    });
                }
                b"EMC" => {
                    if let Some(sequence) = sequences.pop() {
                        self.close(sequence);
                    }
                }
                _ => {}
            }
        }
        if let Some(room) = scan.room {
            self.may(budget - room);
        }
        if scan.odd && !is_plain {
            return Some(Reading {
                at: scan.from,
                text: scan.text,
                is_plain,
                state,
                saved,
                sequences,
                path,
                clip,
            });
        }
        // The end of a stream closes what it left open.
        sequences.into_iter().for_each(|open| self.close(open));
        None
    }

    fn close(&mut self, sequence: Sequence) {
        self.off -= usize::from(sequence.hidden);
        self.end_told(&sequence);
        if let Some(mut replaced) = sequence.replaced {
            self.replacing -= 1;
            (replaced.runs.end, replaced.shows.end) = (self.runs.len(), self.shows);
            replaced.at = self.said.0;
            self.replaced.push(replaced);
        }
    }

    /// The colour that a space starts with (8.6.5.1).
    fn first_ink(&self, space: &Space) -> Ink {
        let Space::Other(object) = space else {
            return match space {
                Space::Pattern(_) => Ink::Unknown,
                _ => BLACK,
            };
        };
        let part = |i: usize| object.as_array().and_then(|parts| parts.get(i));
        let (count, value) = match part(0).and_then(Object::as_name) {
            Some("DeviceN") => {
                let names = part(1).and_then(Object::as_array);
                (names.map_or(1, Vec::len), 1.0)
            }
            Some("Separation") => (1, 1.0),
            Some("Lab") => (3, 0.0),
            _ => (1, 0.0),
        };
        self.mixed_ink(object, SmallVec::from_elem(value, count))
    }

    /// What paints after operands were given: a colour or a pattern.
    fn brush(&self, scope: &Scope, space: &Space, operands: &[u8]) -> Ink {
        let Space::Pattern(under) = space else {
            return self.ink(space, operands);
        };
        let tile = |name: Cow<str>| scope.tile(self.doc, &name, |count| self.may(count));
        match name(operands).map_or(Tile::UNKNOWN, tile) {
            Tile::Own(ink) => ink,
            Tile::Given => match under.as_deref().map(|under| self.ink(under, operands)) {
                Some(Ink::Colour(own)) => Ink::Dots(own),
                Some(Ink::Nothing) => Ink::Nothing,
                _ => Ink::Unknown,
            },
        }
    }

    fn ink(&self, space: &Space, operands: &[u8]) -> Ink {
        let parts = all_numbers(operands);
        let part = |i: usize| parts[i].clamp(0.0, 1.0);
        match (space, parts.len()) {
            (Space::Gray, 1) => Ink::Colour([part(0); 3]),
            (Space::Rgb, 3) => Ink::Colour([part(0), part(1), part(2)]),
            (Space::Cmyk, 4) => from_cmyk(part(0), part(1), part(2), part(3)),
            (Space::Other(object), _) => self.mixed_ink(object, parts),
            _ => Ink::Unknown,
        }
    }

    /// A colour in a space of its own, such as the tint of a spot colour.
    /// The table of its tints can be long, so each colour is looked up once.
    fn mixed_ink(&self, space: &Rc<Object>, components: SmallVec<[f32; 8]>) -> Ink {
        let bits = components.iter().map(|part| part.to_bits()).collect();
        let key = (Rc::as_ptr(space), bits);
        if let Some((_, ink)) = self.inks.borrow().get(&key) {
            return *ink;
        }
        let ink = self.resolved(space, components);
        let mut known = self.inks.borrow_mut();
        if known.len() == INKS {
            known.clear();
        }
        // The space stays as long as its address stands for it.
        known.insert(key, (Rc::clone(space), ink));
        ink
    }

    fn resolved(&self, space: &Object, components: SmallVec<[f32; 8]>) -> Ink {
        let none = |name: &Object| name.as_name() == Some("None");
        let names = space.as_array().and_then(|parts| parts.get(1));
        if names.is_some_and(|names| match names.as_array() {
            Some(names) => !names.is_empty() && names.iter().all(none),
            None => none(names),
        }) {
            return Ink::Nothing;
        }
        let spaces = HashMap::new();
        let context = ResolutionContext::new(self.doc, &spaces);
        let colour = LogicalColor::Spaced { space, components };
        match ColorResolver::new().resolve(&colour, &context, 1.0) {
            Ok(ResolvedColor::Rgba { r, g, b, .. } | ResolvedColor::IccCmyk { r, g, b, .. }) => {
                Ink::Colour([r, g, b])
            }
            Ok(ResolvedColor::Cmyk { c, m, y, k, .. }) => from_cmyk(c, m, y, k),
            _ => Ink::Unknown,
        }
    }

    /// Paint a path, and clip with it afterwards.
    fn path(&mut self, path: &[u8], op: &[u8], clip: Option<bool>, state: &mut State) {
        let fills = matches!(op, b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*");
        let strokes = matches!(op, b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*");
        let width = state.width * state.matrix.stroke_scale();
        let band = strokes && width >= BAND;
        let matrix = state.matrix;
        let inside = |even_odd| {
            let shape = || Shape::new(outline(path, &matrix), even_odd);
            Shape::rectangle(path, &matrix).unwrap_or_else(shape)
        };
        let marks = state.marks();
        if self.off == 0 {
            let seen = self.strokes.is_some() && (fills || strokes);
            let seen = seen.then(|| {
                let marks = &marks[usize::from(!fills)..=usize::from(strokes)];
                self.strokes_seen(path, marks, state)
            });
            if self.traced.is_some() && (fills || strokes) && state.letters.is_empty() {
                let lines = outline(path, &matrix);
                let marks = &marks[usize::from(!fills)..=usize::from(strokes)];
                let lines = lines.iter().map(|line| &line[..]);
                self.trace(lines, marks, !fills, &state.clip);
            }
            if fills {
                self.paint(inside(op.last() == Some(&b'*')), marks[0], state);
            }
            if band {
                let mut lines = outline(path, &matrix);
                if matches!(op, b"s" | b"b" | b"b*") {
                    if let Some(line) = lines.last_mut() {
                        line.push(line[0]);
                    }
                }
                let mark = Mark {
                    partly: state.dashed || marks[1].partly,
                    ..marks[1]
                };
                self.paint(Shape::new(bands(&lines, width), false), mark, state);
            } else if strokes && !state.dashed && path.len() < 80 {
                if let Some(line) = straight(path, &matrix) {
                    self.hatch(line, width, marks[1], state);
                }
            }
            if let (Some(all), Some(Some(new))) = (&mut self.strokes, seen) {
                all.push(new);
            }
            self.painted();
        }
        if let Some(even_odd) = clip.filter(|_| is_begun(path)) {
            state.clip.add(inside(even_odd));
        }
    }

    fn picture(&mut self, state: &State, source: Source) {
        let at = &state.matrix;
        let picture = Picture {
            source,
            place: *at,
            sides: [at.a.hypot(at.b), at.c.hypot(at.d)],
            mixed: state.unknown().is_mixed(),
        };
        let shape = Shape::new(vec![on_square(at)], false);
        self.put(shape, state.unknown(), Some(picture), state);
        self.painted();
    }

    fn paint(&mut self, shape: Shape, mark: Mark, state: &State) {
        let picture = Picture {
            source: Source::Mask,
            place: state.matrix,
            sides: [0.0; 2],
            mixed: true,
        };
        self.put(shape, mark, state.masked.then_some(picture), state);
    }

    fn put(&mut self, mut shape: Shape, mark: Mark, picture: Option<Picture>, state: &State) {
        if self.off > 0 || !mark.paints() {
            return;
        }
        shape.thicken(|strip| self.strip(strip, mark, &state.clip));
        let area = shape.area.common(&state.clip.area);
        if !area.spans(1.0) {
            return;
        }
        let paint = Paint {
            area,
            shape,
            clip: state.clip.clone(),
            mark,
            picture,
        };
        // A small paint costs no more than its own operator.
        let goes_on = self.may(count_cells(self.page, area).saturating_sub(4));
        if !state.letters.is_empty() {
            if self.traced.is_none() {
                self.shine(&paint, state.letters.clone());
            }
            return;
        }
        if self.traced.is_some() {
            // Letters with a shading are a clip that it is painted through.
            if let Some((lines, clip)) = state.clip.filled(&area) {
                self.trace(lines.iter().map(|line| &line[..]), &[mark], false, &clip);
            }
        }
        let hides = paint.opaque().is_some();
        if hides && goes_on {
            self.hide(&paint);
        }
        if !self.may(0) {
            // It may cover text, and text may have its colour.
            if mark.ink != Ink::Unknown {
                self.unclear = self.unclear.join(&area);
            }
            return;
        }
        self.pictured |= paint.picture.is_some();
        for (cell, area) in cells(self.page, area) {
            if hides && paint.covers(&area) {
                self.painted.clear(cell);
            }
            self.painted.add(cell, self.paints.len());
        }
        self.paints.push(paint);
    }

    /// The picture of a paint, if nothing shines through it and it is not too large
    /// for a look at its pixels.
    fn picture_of<'p>(&self, paint: &'p Paint) -> Option<(ObjectRef, &'p Picture)> {
        let picture = paint.picture.as_ref()?;
        let Source::Object(id) = picture.source else {
            return None;
        };
        let count = self.pixels(picture.source).count;
        let [wide, high] = count.filter(|_| self.is_dense(paint))?;
        ((wide * high) as usize <= ROOM / 2).then_some((id, picture))
    }

    /// How many pixels of a picture are kept: two for each point of the page.
    fn kept(picture: &Picture) -> [u32; 2] {
        picture
            .sides
            .map(|side| (2.0 * side + 1.0).min(SIDE) as u32)
    }

    /// Whether a picture was looked at that is no smaller on the page.
    fn is_shown(&self, id: ObjectRef, picture: &Picture) -> bool {
        let [across, down] = Self::kept(picture);
        let shown = self.shown.borrow();
        shown.get(&id).is_some_and(|sight| {
            sight.image.is_none() || across <= sight.size[0] && down <= sight.size[1]
        })
    }

    /// The pixels of a picture. Those of earlier ones go when it needs their room.
    fn look(&self, id: ObjectRef, picture: &Picture) -> Option<Colours> {
        let [wide, high] = self.pixels(picture.source).count?;
        let count = (wide * high) as usize;
        let cost = count * PIXEL;
        if count > self.sharp.get() || cost > self.patience.get() / 2 || !self.may(cost) {
            return None;
        }
        self.sharp.set(self.sharp.get() - count);
        let image = colours(self.doc, id, Self::kept(picture), ROOM).ok()?;
        let bytes = image.bytes();
        if self.room.get() < bytes {
            let mut shown = self.shown.borrow_mut();
            shown.retain(|_, sight| sight.image.is_none());
            self.room.set(ROOM);
        }
        self.room.set(self.room.get().saturating_sub(bytes));
        (!image.size.contains(&0)).then_some(image)
    }

    /// What such a picture shows at a point of the page.
    fn pixel(&self, paint: &Paint, point: Point) -> Option<Colour> {
        let (id, picture) = self.picture_of(paint)?;
        if !self.is_shown(id, picture) {
            let (image, size) = (self.look(id, picture), Self::kept(picture));
            self.shown.borrow_mut().insert(id, Sight { image, size });
        }
        let shown = self.shown.borrow();
        let image = shown[&id].image.as_ref()?;
        let [x, y] = in_unit_square(&picture.place, point);
        // The first row of a picture is the upper one.
        let pick = |along: f32, count: u32| (along * count as f32).clamp(0.0, count as f32 - 1.0);
        let [wide, high] = image.size;
        let pixel = image.at(self.doc, pick(x, wide) as u32, pick(1.0 - y, high) as u32)?;
        Some(pixel.map(|part| f32::from(part) / 255.0))
    }

    /// Letters that clip what is painted show where it stands out. A picture
    /// shows nothing where it is like the one below it: a program that puts all
    /// layers of a page into one leaves such letters of a layer that is covered.
    fn shine(&mut self, paint: &Paint, letters: Range<usize>) {
        for index in letters {
            let run = &self.runs[index];
            if !run.clips || !run.core.meets(&paint.area) {
                continue;
            }
            if !self.may(paint.points() + run.count * GLYPH) {
                return;
            }
            let near = paint.near(&run.core);
            let near = near.as_ref().unwrap_or(paint);
            let (spots, ground) = (self.spots(index), self.ground(&run.core));
            self.may(spots.len() * 9 * near.points());
            let work: usize = ground.paints().map(|below| 1 + below.points()).sum();
            let known = paint.mark.is_told();
            let own = self.picture_of(paint);
            // The same picture at the same place is alike without a look at it.
            let again = |spot| {
                let new = own.filter(|(id, own)| !self.is_shown(*id, own));
                let below = || ground.paints().find(|below| below.holds(spot));
                new.is_some_and(|(id, own)| {
                    let below = below().and_then(|below| self.picture_of(below));
                    below.is_some_and(|(other, below)| id == other && own.place == below.place)
                })
            };
            let shines = |spot| {
                if !near.holds(spot) {
                    return false;
                }
                if !known && own.is_none() {
                    return true;
                }
                if !self.may(work) || again(spot) {
                    return false;
                }
                let under = ground.shade_with(spot, |paint| self.pixel(paint, spot));
                match known {
                    true => under.shows(&paint.mark),
                    false => {
                        let own = self.pixel(paint, spot);
                        own.is_none_or(|own| under.is_far(own, ALIKE))
                    }
                }
            };
            let shines: Vec<_> = spots.iter().map(|spots| bits(spots, shines)).collect();
            if let Some(points) = &mut self.runs[index].points {
                let pairs = points.iter_mut().zip(shines);
                pairs.for_each(|(points, shines)| *points |= shines);
            }
        }
    }

    /// The points that stand for each glyph of a run.
    fn spots(&self, run: usize) -> Vec<[Point; 9]> {
        let run = &self.runs[run];
        let mut spots = Vec::new();
        run.kind
            .write(self.operands(run), |glyph| spots.push(run.spots(&glyph)));
        spots
    }

    /// What a run shows, up to the end of its operator.
    fn operands(&self, run: &Run) -> &[u8] {
        &self.frames[run.frame].content[run.text..run.bytes.end]
    }

    /// Bring the runs since the last call into the grid.
    fn note_runs(&mut self) {
        for (index, run) in self.runs.iter().enumerate().skip(self.known) {
            // Small letters can stand on all of a large one.
            let area = match run.size() > LARGE {
                true => run.core.wider(run.size() / 2.0),
                false => run.core,
            };
            // Text that is not painted cannot be covered.
            let count = || count_cells(self.page, area);
            if !run.layer && self.may(count().saturating_sub(16)) {
                cells(self.page, area).for_each(|(cell, _)| self.written.add(cell, index));
            }
        }
        self.known = self.runs.len();
    }

    /// Take away the points of earlier text that a paint covers.
    fn hide(&mut self, paint: &Paint) {
        self.hide_strokes(paint);
        self.note_runs();
        let mut under: Vec<usize> = Vec::new();
        for (cell, _) in cells(self.page, paint.area) {
            under.extend(self.written.at(cell));
        }
        if !self.may(under.len()) {
            return;
        }
        under.retain(|run| self.runs[*run].core.meets(&paint.area));
        under.sort_unstable();
        under.dedup();
        let sheet = paint.covers(&self.most());
        if sheet {
            self.scan = Area::NONE;
        } else if self.scan.meets(&paint.area) && self.may(self.sheet.len()) {
            // It hides a part of the scan with the text layer of that part.
            self.sheet.retain(|(.., core)| !core.meets(&paint.area));
        }
        for index in under {
            let run = &self.runs[index];
            let core = run.core;
            if sheet {
                let (cut, points) = (run.cut.clone(), run.points.clone());
                self.sheet
                    .push((index, cut, points, run.pale.clone(), core));
            }
            let free = if paint.covers(&core) {
                vec![0; run.count]
            } else {
                if !self.may(paint.points() + run.count * GLYPH) {
                    return;
                }
                let near = paint.near(&core);
                let near = near.as_ref().unwrap_or(paint);
                self.may(run.count * 9 * near.points());
                let spots = self.spots(index);
                let free = |spots| bits(spots, |spot| !near.holds(spot));
                spots.iter().map(free).collect()
            };
            let run = &mut self.runs[index];
            let points = run.points.get_or_insert_with(|| vec![ALL; free.len()]);
            let pale = run.pale.iter_mut().map(|pale| &mut **pale);
            let pale = pale.flat_map(|(cut, points)| cut.iter_mut().chain([points]));
            for points in run.cut.iter_mut().chain([&mut *points]).chain(pale) {
                let pairs = points.iter_mut().zip(&free);
                pairs.for_each(|(points, free)| *points &= free);
            }
            let pale = run.pale.iter().map(|pale| &pale.1);
            let mut left = run.cut.iter().chain([&*points]).chain(pale).flatten();
            if left.all(|points| *points == 0) {
                // Nothing more can happen to it.
                run.core = Area::NONE;
            }
        }
    }

    /// What is painted in an area so far, down to a paint that covers it.
    fn ground(&self, area: &Area) -> Ground<'_> {
        let mut found: Vec<usize> = Vec::new();
        for (cell, _) in cells(self.page, *area) {
            for index in self.painted.at(cell) {
                let paint = &self.paints[index];
                if !self.may(1) {
                    break;
                }
                if paint.meets(area) {
                    found.push(index);
                    if paint.opaque().is_some() && paint.covers(area) {
                        break;
                    }
                }
            }
        }
        found.sort_unstable_by(|a, b| b.cmp(a));
        found.dedup();
        let paints = found.into_iter().map(|index| (index, &self.paints[index]));
        let paints = paints.take_while(|(_, paint)| self.may(paint.points() + 1));
        let near = paints.map(|(index, paint)| (Ground::turn(index), Near::of(paint, area)));
        Ground(near.collect())
    }

    /// The same with what is too thin to hide a letter, and with larger letters.
    fn fine_ground(&self, run: &Run, signs: &[Range<usize>]) -> Ground<'_> {
        let core = &run.core;
        let Ground(mut all) = self.ground(core);
        let mut thin: Vec<usize> = Vec::new();
        for (cell, _) in cells(self.page, *core) {
            thin.extend(self.hatched.at(cell).take_while(|_| self.may(1)));
        }
        thin.sort_unstable();
        thin.dedup();
        for strip in thin.into_iter().map(|index| &self.strips[index]) {
            if strip.clip.area.meets(core) && self.may(strip.clip.points + 1) {
                all.push((
                    Ground::after(strip.above),
                    Near::Part(Box::new(strip.paint(core))),
                ));
            }
        }
        for (above, paint) in signs.iter().cloned().flat_map(|signs| &self.signs[signs]) {
            if paint.meets(core) && self.may(paint.points() + 1) {
                all.push((Ground::after(*above), Near::of(paint, core)));
            }
        }
        // What was drawn later lies above, also after the same paint.
        all.reverse();
        all.sort_by_key(|(turn, _)| Reverse(*turn));
        Ground(all)
    }

    /// `text` is where the string or the array begins in the content.
    fn show(
        &mut self,
        frame: usize,
        state: &mut State,
        show: Show,
        bytes: Range<usize>,
        text: usize,
    ) {
        // What is taken away before this text must leave its room.
        if let Some(last) = self.last {
            self.runs[last].continued = true;
        }
        let content = Arc::clone(&self.frames[frame].content);
        let operands = &content[text..bytes.end];
        let kind = &state.kind;
        let vertical = kind.vertical();
        let extent = kind.extent(operands);
        let Extent {
            low,
            high,
            end,
            count,
            inked,
            ..
        } = extent;
        let matrix = state.text.multiply(&state.matrix);
        let (x, y) = if vertical { (0.0, end) } else { (end, 0.0) };
        state.text = Matrix::translation(x, y).multiply(&state.text);
        if self.off > 0 {
            return;
        }
        self.shows += 1;
        self.said = (on(&matrix, [0.0; 2]), inked.then_some(self.runs.len()));
        if !inked {
            return;
        }
        if self.traced.is_some() {
            if state.mode >= 4 {
                state.letters = 0..1;
            }
            return;
        }
        let em = match kind.drawn {
            Some(_) => kind.height(operands),
            None => kind.size,
        };
        let [x0, y0, x1, y1] = match vertical {
            true => [em * -0.25, low, em * 0.25, high],
            false => [low, kind.rise + em * 0.05, high, kind.rise + em * 0.55],
        };
        let place = |point| on(&matrix, point);
        let core = match matrix.b == 0.0 && matrix.c == 0.0 {
            true => Area::around([[x0, y0], [x1, y1]].map(place)),
            false => Area::around([[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(place)),
        };
        let [fill, stroke] = state.marks();
        // What paints the glyphs (9.3.6).
        let mut marks: SmallVec<[Mark; 2]> = match state.mode {
            0 | 4 => SmallVec::from_slice(&[fill]),
            1 | 5 => SmallVec::from_slice(&[stroke]),
            2 | 6 => SmallVec::from_slice(&[fill, stroke]),
            _ => SmallVec::new(),
        };
        marks.retain(|mark| mark.paints());
        // The outlines of a text layer do not matter. Text that is painted and
        // draws nothing is one too.
        let layer = state.mode < 4 && marks.is_empty();
        let odd = !layer && (extent.odd || !extent.new.is_empty() && self.odd(kind, &extent.new));
        let mut bare = match odd {
            true => self.bare(kind, operands),
            false => None,
        };
        if state.mode < 4 && bare.as_ref().is_some_and(|bare| !bare.contains(&false)) {
            marks.clear();
            bare = None;
        }
        let clips = state.mode >= 4;
        let index = self.runs.len();
        let run = Run {
            frame,
            bytes,
            text,
            show,
            kind: kind.clone(),
            matrix,
            em,
            core,
            count,
            mark: marks.first().copied(),
            above: self.paints.len(),
            clip: None,
            points: None,
            cut: None,
            bare,
            pale: None,
            under: false,
            copy: false,
            layer: marks.is_empty() && !clips,
            clips,
            continued: false,
        };
        let mut clip = None;
        let (points, cut, pale) = if self.too_small(&run) || clips && marks.is_empty() {
            (Some(vec![0; count]), None, None)
        } else {
            let inside = self.may(state.clip.points) && state.clip.covers(&core);
            clip = (!inside).then(|| Box::new(state.clip.clone()));
            let clip = clip.as_deref();
            let faint =
                !marks.is_empty() && self.faint(&marks, &core) && !run.kind.coloured(self.doc);
            let compare = clip.is_some() || faint;
            let found = compare.then(|| self.compare(&run, operands, clip, &marks, faint));
            found.map_or((None, None, None), |(points, cut, pale)| {
                (Some(points), cut, pale)
            })
        };
        if pale.is_some() {
            self.pale.push(index);
        }
        self.runs.push(Run {
            points,
            cut,
            pale,
            clip,
            ..run
        });
        self.last = Some(index);
        if clips {
            let first = match state.letters.is_empty() {
                true => index,
                false => state.letters.start,
            };
            state.letters = first..index + 1;
        }
    }

    /// What a reader sees of the text of a glyph. One that takes too long to look
    /// at shows nothing.
    fn drawn_by(&self, kind: &Type, font: &FontInfo, code: u16, width: usize) -> Shows {
        match font.known_ink.get(code, width) {
            Some(known) => known,
            None if !self.may(LOOK) => Shows::Nothing,
            None => font.shows(code, width, || kind.paints(self.doc, code)),
        }
    }

    /// Whether one of these glyphs shows less than its text.
    fn odd(&self, kind: &Type, glyphs: &[(u16, u8)]) -> bool {
        kind.font.as_deref().is_some_and(|font| {
            let mut glyphs = glyphs.iter();
            glyphs
                .any(|&(code, width)| self.drawn_by(kind, font, code, width.into()) != Shows::Text)
        })
    }

    /// The glyphs whose text no reader sees, if there are any: they draw nothing,
    /// or are too small for what they say. Up to `FEW` letters can be one ligature,
    /// of which only the first glyph draws. No digit is in one, and no sign. Blanks
    /// are as the glyphs before them.
    fn bare(&self, kind: &Type, operands: &[u8]) -> Option<Vec<bool>> {
        let font = kind.font.as_deref()?;
        let mut found = Vec::new();
        // How many letters the last glyph that draws stands for.
        let mut drawn: Option<usize> = None;
        kind.write(operands, |glyph| {
            let shows = self.drawn_by(kind, font, glyph.value, glyph.code.len());
            let text = kind.text(&glyph);
            let count = text.as_ref().map_or(1, |text| letters(text));
            let digit = text.is_some_and(|text| text.contains(char::is_numeric));
            let blank = kind.blank(&glyph);
            // Signs alone say nothing, and many of them stand for a blank.
            if blank || shows == Shows::Nothing && count == 0 {
                drawn = drawn.filter(|_| !blank);
                found.push(None);
                return;
            }
            let rest = drawn.filter(|_| shows == Shows::Nothing && !digit);
            let rest = rest.map(|before| before + count);
            drawn = match shows {
                Shows::Text => Some(count),
                _ => rest.filter(|count| *count <= FEW),
            };
            found.push(Some(drawn.is_none()));
            drawn = drawn.filter(|_| count > 0 && !digit);
        });
        let first = found.iter().flatten().next().copied()?;
        let mut last = first;
        let found = found.into_iter().map(|bare| {
            last = bare.unwrap_or(last);
            last
        });
        let found: Vec<bool> = found.collect();
        found.contains(&true).then_some(found)
    }

    /// Letters no larger than dots, or flat as a line.
    fn too_small(&self, run: &Run) -> bool {
        let m = &run.matrix;
        let em = run.em.abs() * self.unit;
        let stretch = match run.kind.drawn {
            Some(_) => 1.0,
            None => run.kind.stretch.abs(),
        };
        let wide = em * stretch * (m.a * m.a + m.b * m.b).sqrt();
        let high = em * (m.c * m.c + m.d * m.d).sqrt();
        let area = em * em * stretch * (m.a * m.d - m.b * m.c).abs();
        // Also where one of them is no number.
        !(wide >= SMALLEST && high >= SMALLEST && area >= SMALLEST * wide.max(high))
    }

    /// Whether text may have the colour of what lies under it.
    fn faint(&mut self, marks: &[Mark], core: &Area) -> bool {
        marks.iter().all(|mark| {
            let colour = match mark.ink {
                Ink::Colour(colour) if mark.is_told() => colour,
                _ => return false,
            };
            if mark.alpha < 0.99 || mark.blend != Blend::Normal || near(colour, WHITE) {
                return true;
            }
            self.met(colour)
                && cells(self.page, *core).any(|(cell, _)| {
                    self.painted.at(cell).any(|index| {
                        let paint = &self.paints[index];
                        !self.may(1) || paint.may_give(colour) && paint.meets(core)
                    })
                })
        })
    }

    /// Whether any paint so far may give a colour. Most text of a page has
    /// one of few colours.
    fn met(&mut self, colour: Colour) -> bool {
        let known = self.met.iter().position(|(other, ..)| *other == colour);
        let known = known.unwrap_or_else(|| {
            self.met.truncate(7);
            self.met.insert(0, (colour, 0, false));
            0
        });
        let (_, seen, met) = self.met[known];
        if met || !self.may(self.paints.len() - seen) {
            return true;
        }
        let new = &self.paints[seen..];
        let met = new.iter().any(|paint| paint.may_give(colour));
        self.met[known] = (colour, self.paints.len(), met);
        met
    }

    /// The points of each glyph that the clip lets through and that stand out
    /// from what lies under them, what the clip leaves if it cuts any, and both
    /// without the ground if that takes any away.
    fn compare(
        &mut self,
        run: &Run,
        operands: &[u8],
        clip: Option<&Clip>,
        marks: &[Mark],
        faint: bool,
    ) -> (Vec<u16>, Option<Vec<u16>>, Option<Pale>) {
        let work = clip.map_or(0, |clip| clip.points) + run.count * GLYPH;
        if !self.may(work) {
            return (vec![0; run.count], None, None);
        }
        let (mut cut, mut pale) = (None, None);
        let mut found = vec![ALL; run.count];
        let mut spots = Vec::with_capacity(run.count);
        run.kind
            .write(operands, |glyph| spots.push(run.spots(&glyph)));
        if let Some(clip) = clip {
            let near = clip.near(&run.core);
            if self.may(run.count * 9 * near.points) {
                let holds = |spots| bits(spots, |spot| near.holds(spot));
                found = spots.iter().map(holds).collect();
                let whole = run.clips || found.iter().all(|points| *points == ALL);
                cut = (!whole).then(|| found.clone());
                run.complete(operands, &mut found, true);
            }
        }
        if faint {
            let ground = self.ground(&run.core);
            let shows = |under: Shade| marks.iter().any(|mark| under.shows(mark));
            let points: usize = ground.paints().map(|paint| 1 + paint.points()).sum();
            let top = ground.paints().next();
            let top = top.filter(|top| top.covers(&run.core));
            let mut stand_out: Vec<_> = match top.and_then(|top| top.mark.alone()) {
                // One paint under all of the text decides for all of it.
                Some(under) => vec![if shows(under) { ALL } else { 0 }; run.count],
                None if self.may(run.count * 9 * points) => {
                    let shows = |spots| bits(spots, |spot| shows(ground.shade(spot)));
                    spots.iter().map(shows).collect()
                }
                None => Vec::new(),
            };
            let all = |points: &[u16]| points.iter().all(|points| *points == ALL);
            if !all(&stand_out) {
                stand_out = self.look_again(run, &spots, marks, stand_out);
            }
            if !all(&stand_out) {
                pale = (!run.clips).then(|| Box::new((cut.clone(), found.clone())));
                for points in cut.iter_mut().chain([&mut found]) {
                    let pairs = points.iter_mut().zip(&stand_out);
                    pairs.for_each(|(points, stand_out)| *points &= stand_out);
                }
            }
        }
        if !self.may(0) {
            found.fill(0);
            (cut, pale) = (None, None);
        }
        (found, cut, pale)
    }

    /// The points of a text that stand out from all that is under it, also from
    /// larger letters and from strips. Old printer drivers draw a shading as
    /// strips, which leave some of the points free, so a part of them speaks for
    /// all of the text.
    fn look_again(
        &mut self,
        run: &Run,
        spots: &[[Point; 9]],
        marks: &[Mark],
        before: Vec<u16>,
    ) -> Vec<u16> {
        self.note_strips();
        let signs = self.larger(run);
        let ground = self.fine_ground(run, &signs);
        let points: usize = ground.paints().map(|paint| 1 + paint.points()).sum();
        if !self.may(9 * spots.len() * points) {
            return before;
        }
        let shows = |spot| {
            let under = ground.shade(spot);
            marks.iter().any(|mark| under.shows(mark))
        };
        let found: Vec<_> = spots.iter().map(|spots| bits(spots, shows)).collect();
        let count: u32 = found.iter().map(|points| points.count_ones()).sum();
        let striped = ground.paints().any(|paint| !paint.area.spans(1.0));
        match striped && count >= ENOUGH * spots.len() as u32 {
            true => vec![ALL; found.len()],
            false => found,
        }
    }

    /// Bring the strips since the last call into their grid.
    fn note_strips(&mut self) {
        for (index, strip) in self.strips.iter().enumerate().skip(self.known_strips) {
            for (cell, _) in cells(self.page, strip.clip.area) {
                self.hatched.add(cell, index);
            }
        }
        self.known_strips = self.strips.len();
    }

    /// Look at the larger letters near a text, such as the triangle of a warning in
    /// a font of symbols, as paints. Gives those of each.
    fn larger(&mut self, run: &Run) -> Vec<Range<usize>> {
        self.note_runs();
        let mut near: Vec<usize> = Vec::new();
        for (cell, _) in cells(self.page, run.core.wider(LARGE / 2.0)) {
            near.extend(self.written.at(cell).take_while(|_| self.may(1)));
        }
        near.sort_unstable();
        near.dedup();
        near.retain(|sign| {
            let sign = &self.runs[*sign];
            sign.mark.is_some() && sign.size() >= LARGER * run.size()
        });
        let signs = near.into_iter().map(|index| {
            if let Some(known) = self.lettered.get(&index) {
                return known.clone();
            }
            let first = self.signs.len();
            let new = self.painted_letters(index);
            self.signs.extend(new);
            let new = first..self.signs.len();
            self.lettered.insert(index, new.clone());
            new
        });
        signs.collect()
    }

    /// The letters of a run as paints, and how many paints lie under them. One
    /// without an outline in the file may be anywhere in its place.
    fn painted_letters(&self, index: usize) -> Vec<(usize, Paint)> {
        let run = &self.runs[index];
        let (Some(mark), true) = (run.mark, self.may(run.count * GLYPH)) else {
            return Vec::new();
        };
        let clip = || run.clip.as_deref().cloned().unwrap_or(Clip::new(self.page));
        let font = run.kind.font.as_deref().filter(|_| !run.kind.vertical());
        let letter = |glyph: &Glyph| {
            let text = run.kind.text(glyph);
            text.is_some_and(|text| text.contains(char::is_alphanumeric))
        };
        let mut found = Vec::new();
        run.kind.write(self.operands(run), |glyph| {
            if run.kind.blank(&glyph) || found.len() == SIGNS {
                return;
            }
            let place = |[x, y]: Point| {
                let x = glyph.pen + x * run.em * run.kind.stretch;
                on(&run.matrix, [x, run.kind.rise + y * run.em])
            };
            let outline = font.filter(|_| self.may(LOOK));
            let outline = outline.and_then(|font| font.outline(glyph.value, glyph.code.len()));
            let (lines, partly) = match outline {
                Some(lines) => (lines, false),
                // Most of the place of a letter is free.
                None if letter(&glyph) => return,
                None => {
                    let wide = glyph.width / (run.em * run.kind.stretch);
                    (vec![corners(Area([0.0, -0.3, wide, 1.0]))], true)
                }
            };
            let lines = lines
                .into_iter()
                .map(|line| line.into_iter().map(place).collect());
            let shape = Shape::new(lines.collect(), false);
            let clip = clip();
            let paint = Paint {
                area: shape.area.common(&clip.area),
                shape,
                clip,
                mark: Mark {
                    partly: partly || mark.partly,
                    ..mark
                },
                picture: None,
            };
            found.push((run.above, paint));
        });
        found
    }

    /// Lines that lie side by side from one height to another, or from one side
    /// to another, are the strips of a shading.
    fn hatch(&mut self, [a, b]: [Point; 2], width: f32, mark: Mark, state: &State) {
        let across = usize::from(a[1] == b[1]);
        if a[across] != b[across] {
            return;
        }
        let mut area = Area::around([a, b]);
        area.0[across] -= width / 2.0;
        area.0[across + 2] += width / 2.0;
        let last = std::mem::replace(&mut self.line, area);
        let near = |i: usize| (area.0[i] - last.0[i]).abs();
        let moved = near(across);
        if near(1 - across) < 1.0 && near(3 - across) < 1.0 && moved > 0.0 && moved <= width + 0.1 {
            self.strip(area, mark, &state.clip);
        }
    }

    fn strip(&mut self, area: Area, mark: Mark, clip: &Clip) {
        let area = area.common(&clip.area);
        let cells = count_cells(self.page, area);
        if cells > 0 && self.may(cells) {
            self.strips.push(Strip {
                clip: Clip {
                    area,
                    ..clip.clone()
                },
                mark,
                above: self.paints.len(),
            });
        }
    }

    /// The page without its edges.
    fn most(&self) -> Area {
        let [x0, y0, x1, y1] = self.page.0;
        let (w, h) = ((x1 - x0) * 0.05, (y1 - y0) * 0.05);
        Area([x0 + w, y0 + h, x1 - w, y1 - h])
    }

    /// A picture as large as the page is a scan of it. What the page has under
    /// it, and under a sheet that is painted before it, is its text layer. Some
    /// producers write it in white, also under the scan of a cutting that fills
    /// most of its page. The colour of so many letters then says nothing.
    fn uncover(&mut self, state: &State, id: ObjectRef) {
        let none = self.sheet.is_empty() && self.pale.is_empty();
        let mark = state.unknown();
        if none || self.off > 0 || mark.is_mixed() || mark.alpha < 1.0 {
            return;
        }
        let shape = Shape::new(vec![on_square(&state.matrix)], false);
        if !shape.plain || state.clip.cuts.is_some() || self.pixels(Source::Object(id)).masked {
            return;
        }
        // Many scans are painted in strips.
        let new = shape.area.common(&state.clip.area);
        let (Area(a), Area(b)) = (self.scan, new);
        let same = |i: usize| (a[i] - b[i]).abs() < 1.0 && (a[i + 2] - b[i + 2]).abs() < 1.0;
        let touch = |i: usize| a[i] <= b[i + 2] + 1.0 && b[i] <= a[i + 2] + 1.0;
        let goes_on = same(0) && touch(1) || same(1) && touch(0);
        if !goes_on {
            self.began = self.runs.len();
        }
        self.scan = if goes_on { self.scan.join(&new) } else { new };
        if self.scan.covers(&self.most()) {
            for (index, cut, points, pale, core) in std::mem::take(&mut self.sheet) {
                let run = &mut self.runs[index];
                (run.cut, run.points, run.pale, run.core) = (cut, points, pale, core);
            }
        }
        if !self.may(self.pale.len()) {
            return;
        }
        let (mut under, mut letters) = (Vec::new(), 0);
        for &index in &self.pale {
            let run = &mut self.runs[index];
            // The strips before it lie under it.
            let over = if index < self.began { &self.scan } else { &new };
            run.under |= over.covers(&run.core);
            let shows = |pale: &Pale| pale.1.iter().any(|points| *points > 0);
            if run.under && self.scan.covers(&run.core) && run.pale.as_ref().is_some_and(shows) {
                letters += run.count;
                under.push(index);
            }
        }
        if letters < LAYER || 2.0 * self.scan.size() <= self.page.size() {
            return;
        }
        for index in under {
            let run = &mut self.runs[index];
            if let Some((cut, points)) = run.pale.as_deref() {
                (run.cut, run.points) = (cut.clone(), Some(points.clone()));
            }
        }
    }

    fn draw(&mut self, frame: usize, state: &State, operands: Range<usize>, depth: usize) {
        let doc = self.doc;
        let content = Arc::clone(&self.frames[frame].content);
        let scope = Rc::clone(&self.frames[frame].scope);
        let id = name(&content[operands.clone()]).and_then(|name| scope.drawn(doc, &name));
        let Some(id) = id else {
            return;
        };
        if !doc.is_form_xobject(id) {
            if self.layers && self.is_absent(id) {
                return;
            }
            self.uncover(state, id);
            return self.picture(state, Source::Object(id));
        }
        let Ok(form) = doc.shared_object(id) else {
            return;
        };
        let Some(dict) = form.as_dict() else {
            return;
        };
        let hidden = |layer| annotation_is_excluded(layer, doc, doc.default_off());
        if self.off > 0 || dict.get("OC").is_some_and(hidden) {
            return;
        }
        if dict.get("Subtype").and_then(Object::as_name) != Some("Form") {
            return self.picture(state, Source::Object(id));
        }
        if depth < DEPTH {
            let drawn = Drawn::Form(id, frame, operands);
            self.form(id, &form, state.clone(), drawn, Some(scope), depth);
        }
    }

    /// Whether no viewer shows a picture, because its own layer is off.
    fn is_absent(&mut self, id: ObjectRef) -> bool {
        let doc = self.doc;
        *self.absent.entry(id).or_insert_with(|| {
            let picture = doc.load_object(id);
            let picture = picture.as_ref().ok().and_then(Object::as_dict);
            let layer = picture.and_then(|picture| picture.get("OC"));
            layer.is_some_and(|layer| annotation_is_excluded(layer, doc, doc.default_off()))
        })
    }

    /// Follow a form as it is drawn in a state.
    fn form(
        &mut self,
        id: ObjectRef,
        form: &Object,
        mut inner: State,
        drawn: Drawn,
        outer: Option<Rc<Scope>>,
        depth: usize,
    ) {
        let doc = self.doc;
        let (Some(dict), Some(content)) = (form.as_dict(), form_content(doc, form, id)) else {
            return;
        };
        if self.strokes.is_some() && !self.may(content.len()) {
            return;
        }
        if let Some(own) = matrix(doc, form) {
            inner.matrix = own.multiply(&inner.matrix);
        }
        let bounds = entry(doc, form, "BBox").and_then(|bounds| parts(doc, &bounds));
        if let Some(&[x0, y0, x1, y1]) = bounds.as_deref() {
            let sides = corners(Area([x0, y0, x1, y1])).into_iter();
            let line = sides.map(|p| on(&inner.matrix, p)).collect();
            inner.clip.add(Shape::new(vec![line], false));
        }
        // A group is painted as a whole, in the way set around it (11.6.6).
        if dict.contains_key("Group") {
            let Around {
                clear,
                mixed,
                partly,
                ..
            } = inner.around;
            inner.around = Around {
                clear: 1.0 - (1.0 - clear) * inner.fill_alpha,
                mixed: mixed || inner.blend != Blend::Normal,
                partly: partly || inner.masked,
                any: true,
            };
            (inner.fill_alpha, inner.stroke_alpha) = (1.0, 1.0);
            (inner.blend, inner.masked) = (Blend::Normal, false);
        }
        // A form that was drawn before has the same resources at each place.
        let known = self.scopes.get(&id).map(Rc::clone);
        let scope = known.unwrap_or_else(|| {
            let own = dict.get("Resources").and_then(|own| self.names(own));
            let Some(names) = own else {
                return outer.unwrap_or_default();
            };
            let new = Rc::new(Scope { names, outer });
            self.scopes.insert(id, Rc::clone(&new));
            new
        });
        let index = self.frames.len();
        self.frames.push(Frame {
            content,
            scope,
            drawn,
        });
        let last = self.last.take();
        self.read(index, inner, depth + 1);
        self.last = last;
    }

    /// What the names in resources stand for.
    fn names(&mut self, resources: &Object) -> Option<Rc<Names>> {
        let id = resources.as_reference();
        if let Some(known) = id.and_then(|id| self.names.get(&id)) {
            return Some(Rc::clone(known));
        }
        let new = Rc::new(Names::of(resources, self.doc)?);
        if let Some(id) = id {
            self.names.insert(id, Rc::clone(&new));
        }
        Some(new)
    }

    fn pixels(&self, source: Source) -> Pixels {
        let new = || match source {
            Source::Object(id) => {
                let picture = self.doc.load_object(id).ok()?;
                Some(Pixels::new(self.doc, picture.as_dict()?))
            }
            Source::Inline(frame, at) => {
                let entries = Scan::entries(&self.frames[frame].content, at);
                let entries = [b"<<", entries, b">>"].concat();
                let (_, dict) = crate::parser::parse_object(&entries).ok()?;
                Some(Pixels::new(self.doc, dict.as_dict()?))
            }
            Source::Mask => None,
        };
        let mut known = self.pixels.borrow_mut();
        let known = known.entry(source);
        *known.or_insert_with(|| new().unwrap_or_default())
    }

    /// Whether nothing shows through a paint: a colour, or a picture without a mask.
    fn is_dense(&self, paint: &Paint) -> bool {
        let dense = |picture: &Picture| !picture.mixed && !self.pixels(picture.source).masked;
        let picture = paint.picture.as_ref().filter(|_| paint.mark.alpha > 0.99);
        paint.opaque().is_some() || picture.is_some_and(dense)
    }

    /// What a paint is over letters of a size, or nothing if what lies under it
    /// may show through.
    fn over(&self, paint: &Paint, size: f32) -> Option<Seen> {
        let Some(picture) = &paint.picture else {
            return paint.opaque().map(|_| Seen::Cover);
        };
        let count = self.pixels(picture.source).count;
        let fine = |count: [f32; 2]| (0..2).all(|i| picture.sides[i] * PIXELS <= size * count[i]);
        match count.is_none_or(fine) {
            true => (paint.mark.alpha > SAME).then_some(Seen::Picture),
            false => self.is_dense(paint).then_some(Seen::Cover),
        }
    }

    /// Whether a text has letters or digits, or signs that nobody knows.
    fn says(&self, run: &Run) -> bool {
        let mut says = false;
        run.kind.write(self.operands(run), |glyph| {
            let text = run.kind.text(&glyph);
            says |= text.is_none_or(|text| text.contains(char::is_alphanumeric));
        });
        says
    }

    /// Of each glyph of a text that is not painted, whether it is read as the
    /// text layer of a scan, so most of them must lie over a picture. What is
    /// painted over a picture hides its letters. A text layer tells where a word
    /// lies, not where each of its letters does, so the whole word goes.
    fn scanned(&self, run: &Run) -> Vec<bool> {
        let mut found = vec![false; run.count];
        if !self.pictured {
            return found;
        }
        let ground = self.ground(&run.core);
        let seen = |size| -> SmallVec<[(&Paint, Seen); 4]> {
            let paints = ground.paints();
            let seen = paints.filter_map(|paint| Some((paint, self.over(paint, size)?)));
            seen.collect()
        };
        let mut paints = seen(run.size());
        let picture = |(_, seen): &(&Paint, Seen)| *seen == Seen::Picture;
        // A dash or a dot has the size of its ink in some text layers. Signs
        // alone say nothing.
        if !paints.is_empty() && !paints.iter().any(picture) && !self.says(run) {
            paints = seen(f32::MAX);
        }
        if !paints.iter().any(picture) {
            return found;
        }
        let top = paints.first().filter(|top| picture(top));
        if top.is_some_and(|(top, _)| top.covers(&run.core)) {
            found.fill(true);
            return found;
        }
        let at = |point: Point| {
            self.may(paints.len());
            let holds = |paint: &Paint| {
                paint.area.holds(point) && self.may(paint.points()) && paint.holds(point)
            };
            let mut over = paints.iter().filter(|(paint, _)| holds(paint));
            match over.next() {
                Some(top) if picture(top) => Seen::Picture,
                Some(_) if over.any(picture) => Seen::Cover,
                _ => Seen::Nothing,
            }
        };
        // The ink of a dash or a rule lies in one row of the points.
        let flat = |glyph: &Glyph| {
            let dashes = |text: GlyphText| text.chars().all(|c| matches!(c, '-' | '_' | '–' | '—'));
            run.kind.text(glyph).is_some_and(dashes)
        };
        let (mut letters, mut pictured, mut next) = (0, 0, 0);
        run.kind.write(self.operands(run), |glyph| {
            let seen = run.spots(&glyph).map(at);
            let count = |what| seen.iter().filter(|seen| **seen == what).count();
            let most = count(Seen::Picture);
            let shows = most >= MOST || most >= ENOUGH as usize && flat(&glyph);
            let hidden = !shows && count(Seen::Cover) > 0;
            if !hidden && !run.kind.blank(&glyph) {
                letters += 1;
                pictured += usize::from(shows);
            }
            found[next] = !hidden;
            next += 1;
        });
        if pictured == 0 || pictured * 2 < letters || !self.may(0) {
            found.fill(false);
        } else if found.contains(&false) {
            for word in run.words(self.operands(run)) {
                if found[word.clone()].contains(&false) {
                    found[word].fill(false);
                }
            }
        }
        found
    }

    /// The glyphs of each run that do not show, if there are any. `scanned` says
    /// how text that is not painted is read as the text layer of a scan.
    fn missing(
        &self,
        scanned: &[Option<Vec<bool>>],
        traced: Option<&Traced>,
    ) -> Vec<Option<Vec<bool>>> {
        let unread = |read: &Option<Vec<bool>>| read.as_ref().is_some_and(|r| r.contains(&false));
        let unread = (0..scanned.len()).filter(|run| unread(&scanned[*run]));
        let veiled = (0..self.runs.len()).filter(|run| self.veiled(&self.runs[*run]));
        let drawn = traced.map(|traced| {
            let mut drawn = traced.read(self, unread);
            drawn.extend(traced.rims(self, veiled));
            drawn
        });
        let drawn = drawn.unwrap_or_default();
        let missing = self.runs.iter().zip(scanned).enumerate();
        let missing = missing.map(|(index, (run, scanned))| {
            let all = scanned.as_ref().is_none_or(|read| !read.contains(&false));
            if all && run.points.is_none() && run.bare.is_none() {
                return None;
            }
            let drawn = drawn.get(&index);
            let read = |glyph: usize| {
                scanned.as_ref().is_none_or(|read| read[glyph])
                    || drawn.is_some_and(|drawn| drawn[glyph])
            };
            self.gone(run, read, drawn.filter(|_| !run.layer))
        });
        missing.collect()
    }

    /// Whether a text is painted, and some of its letters have the colour of their
    /// ground or lie under something. Their shapes may be drawn there as lines.
    fn veiled(&self, run: &Run) -> bool {
        let hidden = |points: &Vec<u16>| points.iter().any(|points| points.count_ones() < ENOUGH);
        !run.layer
            && !run.clips
            && run.cut.is_none()
            && run.points.as_ref().is_some_and(hidden)
            && !self.too_small(run)
    }

    /// The glyphs of a run that do not show, if there are any. Spaces go with
    /// the word before them. `drawn` are the painted ones whose shapes show.
    fn gone(
        &self,
        run: &Run,
        read: impl Fn(usize) -> bool,
        drawn: Option<&Vec<bool>>,
    ) -> Option<Vec<bool>> {
        let mut blank = Vec::with_capacity(run.count);
        run.kind.write(self.operands(run), |glyph| {
            blank.push(run.kind.blank(&glyph));
        });
        let shows = |i: usize| {
            let points = run.points.as_ref().map_or(ALL, |points| points[i]);
            let bare = run.bare.as_ref().is_some_and(|bare| bare[i]);
            let drawn = drawn.is_some_and(|drawn| drawn[i]);
            drawn || read(i) && !bare && points.count_ones() >= ENOUGH
        };
        let first = blank.iter().position(|blank| !blank)?;
        let mut last = !shows(first);
        let gone: Vec<bool> = (0..blank.len())
            .map(|i| {
                if !blank[i] {
                    last = !shows(i);
                }
                last
            })
            .collect();
        gone.contains(&true).then_some(gone)
    }

    /// Letters can be painted, and again be a window at the same place, so that
    /// the shadow or the light of a picture falls on them. Such painted text is
    /// looked at together with the windows.
    fn join_windows(&mut self) {
        let shows = |run: &&Run| {
            let points = run.points.iter().flatten();
            run.clips && points.max() > Some(&0)
        };
        let windows = self.runs.iter().filter(shows).map(|run| run.core);
        let Some(windows) = windows.reduce(|all, core| all.join(&core)) else {
            return;
        };
        for run in &mut self.runs {
            if !run.clips && !run.layer && run.cut.is_none() && run.core.meets(&windows) {
                let points = run.points.get_or_insert_with(|| vec![ALL; run.count]);
                run.cut = Some(points.clone());
            }
        }
    }

    /// A page that is painted in parts, each through a clip of its own, holds
    /// the text on the border once for each part, or only the letters that the
    /// part meets. What one of the copies shows is seen, so the copies of a
    /// letter are judged together, and one keeps it. Here words are not made
    /// whole: a later paint may hide the rest of them.
    fn join_copies(&mut self) {
        let shows = |points: u16| points.count_ones() >= ENOUGH;
        let left = self.runs.iter().filter_map(Run::left_or_split);
        if left.flatten().all(|points| *points == 0) {
            return;
        }
        self.join_windows();
        let (mut letters, mut places) = (Vec::<Letter>::new(), Grid::default());
        let mut begun = Begun::default();
        // The runs that a clip cuts, and their letters.
        let mut texts = Vec::new();
        for (index, run) in self.runs.iter().enumerate() {
            // A window that nothing is seen through has no letters to give.
            let left = run.left_or_split();
            let left = left.filter(|left| !run.clips || left.iter().any(|points| shows(*points)));
            let Some(cut) = left else {
                continue;
            };
            let reach = 0.05 * run.size();
            // What a note draws is read apart from the page, or not at all.
            let note = |run| self.notes.partition_point(|note| note.runs.start <= run);
            let own = note(index);
            let mut text = Vec::with_capacity(run.count);
            run.kind.write(self.operands(run), |glyph| {
                let spots = run.spots(&glyph);
                let new = Letter {
                    run: index,
                    code: SmallVec::from_slice(glyph.code),
                    text: run.kind.text(&glyph),
                    ends: [spots[0], spots[8]],
                    copies: SmallVec::new(),
                    cut: 0,
                    shown: 0,
                };
                let repeats = |known: &Letter| {
                    let other = &self.runs[known.run];
                    let font = match (&run.kind.font, &other.kind.font) {
                        (Some(font), Some(other)) => font.is(other),
                        _ => false,
                    };
                    let same = font && known.code == new.code;
                    let mut ends = known.ends.iter().zip(&new.ends);
                    (same || known.text.is_some() && known.text == new.text)
                        && run.layer == other.layer
                        && ends.all(|(a, b)| (0..2).all(|i| (a[i] - b[i]).abs() <= reach))
                        && note(known.run) == own
                };
                let [x, y] = spots[4];
                let around = [[x - reach, y - reach], [x + reach, y + reach]];
                let around = || cells(self.page, Area::around(around)).map(|(cell, _)| cell);
                let repeats = |known: &usize| repeats(&letters[*known]);
                let known = match begun.near(new.ends[0], reach) {
                    Some(near) => near
                        .into_iter()
                        .filter(|(cell, _)| around().any(|around| around == *cell))
                        .map(|(_, letter)| letter.0)
                        .take_while(|_| self.may(1))
                        .find(repeats),
                    None => around()
                        .flat_map(|cell| places.at(cell))
                        .take_while(|_| self.may(1))
                        .find(repeats),
                };
                let letter = known.unwrap_or(letters.len());
                if known.is_none() {
                    for (cell, _) in cells(self.page, Area::around([spots[4]])) {
                        begun.add(new.ends[0], cell, letter);
                        places.add(cell, letter);
                    }
                    letters.push(new);
                }
                letters[letter].copies.push((texts.len(), text.len()));
                letters[letter].cut |= cut[text.len()];
                text.push(letter);
            });
            texts.push((index, text));
        }
        if !self.may(letters.len()) {
            return;
        }
        // Whether the clip of a run hides what another one shows. Equal copies
        // stay as they are, but a window is no second text.
        let mut parts = Vec::with_capacity(texts.len());
        for (run, text) in &texts {
            let run = &self.runs[*run];
            let mut points: Vec<u16> = text.iter().map(|letter| letters[*letter].cut).collect();
            let own = run.left_or_split().unwrap_or_default().iter();
            let part = run.clips || own.zip(&points).any(|(own, all)| own != all);
            parts.push(part);
            run.complete(self.operands(run), &mut points, false);
            let own = run.points.iter().flatten();
            for ((letter, points), own) in text.iter().zip(points).zip(own) {
                letters[*letter].shown |= points | own;
            }
        }
        // How much of its word and of all its text each run shows with a letter.
        // The most of both keeps it, so that a word stays in one piece.
        let mut worth: Vec<Vec<(usize, usize, bool)>> = Vec::with_capacity(texts.len());
        for (run, text) in &texts {
            let run = &self.runs[*run];
            let shown = |word: Range<usize>| {
                let word = text[word].iter();
                word.filter(|letter| shows(letters[**letter].shown)).count()
            };
            let all = shown(0..text.len());
            let words = run.words(self.operands(run)).into_iter();
            let words =
                words.flat_map(|word| vec![(shown(word.clone()), all, !run.clips); word.len()]);
            worth.push(words.collect());
        }
        for letter in &letters {
            let part = letter.copies.iter().any(|(text, _)| parts[*text]);
            let copies = letter.copies.iter().rev();
            let best = copies.max_by_key(|(text, place)| worth[*text][*place]);
            for copy in &letter.copies {
                if part || letter.copies.len() == 1 {
                    let points = if best == Some(copy) { letter.shown } else { 0 };
                    if let Some(own) = &mut self.runs[texts[copy.0].0].points {
                        own[copy.1] = points;
                    }
                }
            }
        }
        for ((run, text), part) in texts.iter().zip(&parts) {
            let run = &mut self.runs[*run];
            // What another copy shows is not looked for once more.
            if *part && !run.clips && run.cut.is_none() {
                run.cut.clone_from(&run.points);
            }
            let mut text = text.iter().map(|letter| &letters[*letter]);
            let given = |letter: &Letter| {
                let blank = |text: &GlyphText| text.chars().all(char::is_whitespace);
                shows(letter.shown) || letter.text.as_ref().is_some_and(blank)
            };
            run.copy = text.all(given);
        }
    }

    /// Whether the replacement text of a marked sequence says more than its glyphs
    /// show. One without glyphs is not read.
    fn says_more(
        &self,
        mark: &Replaced,
        missing: &[Option<Vec<bool>>],
        borne: &mut ((usize, usize), usize),
    ) -> bool {
        if mark.shows.is_empty() {
            return false;
        }
        // Many marks can have one text, and stand within each other.
        if !self.may(mark.text.len()) {
            return true;
        }
        let said = letters(&mark.text);
        if said == 0 {
            return false;
        }
        if said < FEW && mark.shows.len() == 1 && self.goes_on(mark, said, missing, borne) {
            return false;
        }
        let glyphs = self.glyphs(&self.runs[mark.runs.clone()]);
        glyphs.is_none_or(|glyphs| glyphs.say_less_than(&mark.text))
    }

    /// What some runs show, if that can be told.
    fn glyphs(&self, runs: &[Run]) -> Option<Glyphs> {
        let count = || runs.iter().map(|run| run.count).sum();
        if !self.may(runs.len()) || !self.may(count()) {
            return None;
        }
        let mut glyphs = Glyphs::default();
        for run in runs {
            run.kind.write(self.operands(run), |glyph| {
                let text = run.kind.text(&glyph);
                let (code, width) = (glyph.value, glyph.code.len());
                if text.as_ref().is_some_and(|text| letters(text) > 0) {
                    glyphs.count += 1;
                } else if run.kind.font.as_ref().is_none_or(|font| {
                    self.may(LOOK)
                        && font.has_shape(code, width, || run.kind.paints(self.doc, code))
                }) {
                    glyphs.count += 1;
                    glyphs.other += 1;
                }
                glyphs
                    .text
                    .extend(text.iter().flat_map(|text| text.chars()));
            });
        }
        Some(glyphs)
    }

    /// Whether a mark stands at the letter that is drawn before it, as the rest of a
    /// ligature does, and the dot of a letter. Signs that are no letter may stand
    /// between them, as the stroke that joins two Arabic letters does. A letter
    /// and all that it has `borne` say no more than a ligature can.
    fn goes_on(
        &self,
        mark: &Replaced,
        said: usize,
        missing: &[Option<Vec<bool>>],
        borne: &mut ((usize, usize), usize),
    ) -> bool {
        let before = mark.before.into_iter().flat_map(|last| (0..=last).rev());
        for index in before.take(FEW) {
            let run = &self.runs[index];
            if !self.may(run.count) {
                return false;
            }
            let gone = missing[index].as_ref();
            let (mut last, mut next) = (None, 0);
            run.kind.write(self.operands(run), |glyph| {
                let count = run.kind.text(&glyph).map_or(0, |text| letters(&text));
                if count > 0 {
                    let seen = gone.is_none_or(|gone| gone.get(next) == Some(&false));
                    last = Some((next, count, seen.then(|| run.spots(&glyph))));
                }
                next += 1;
            });
            let Some((place, count, spots)) = last else {
                continue;
            };
            let letter = (index, place);
            let said = said + if borne.0 == letter { borne.1 } else { 0 };
            let near = run.em.abs() * NEXT;
            let near = near * (run.matrix.c.powi(2) + run.matrix.d.powi(2)).sqrt();
            let goes_on = spots.is_some_and(|spots| {
                let Area([x0, y0, x1, y1]) = Area::around(spots);
                let area = Area([x0 - near, y0 - near, x1 + near, y1 + near]);
                count + said <= FEW && area.holds(mark.at)
            });
            if goes_on {
                *borne = (letter, said);
            }
            return goes_on;
        }
        false
    }

    fn finish(
        mut self,
        scanned: &[Option<Vec<bool>>],
        traced: Option<&Traced>,
    ) -> Option<ShownPage> {
        for run in &mut self.runs {
            if !run.layer && run.core.meets(&self.unclear) {
                run.points = Some(vec![0; run.count]);
                run.cut = None;
            }
        }
        self.join_copies();
        let mut missing = self.missing(scanned, traced);
        for note in self.notes.iter().filter(|note| note.whole) {
            let gone =
                |gone: &Option<Vec<bool>>| gone.as_ref().is_some_and(|gone| !gone.contains(&false));
            let missing = &mut missing[note.runs.clone()];
            if !missing.iter().all(gone) {
                missing.fill(None);
            }
        }
        let (told, written) = self.written(&mut missing).unzip();
        // A replacement text would still say what its glyphs did.
        let mut borne = ((0, 0), 0);
        let marks = self.replaced.iter().filter_map(|mark| {
            let gone = missing[mark.runs.clone()].iter().any(Option::is_some);
            (gone || self.says_more(mark, &missing, &mut borne)).then_some((mark, gone))
        });
        let marks: Vec<_> = marks.collect();
        let gone = |note: &Note| missing[note.runs.clone()].iter().any(Option::is_some);
        let apart = self.notes.iter().filter(|note| note.apart && !gone(note));
        let apart = apart.count();
        let whole = self.ends.is_empty() && self.plain.is_empty();
        let whole = whole && missing.iter().flatten().count() == 0;
        let hides = !(marks.is_empty() && apart == 0 && whole);
        let untold = self.untold.get();
        if !hides && told.is_none() && !untold {
            return None;
        }
        let pairs = self.runs.iter().zip(&missing);
        let withheld = pairs.filter(|(run, gone)| gone.is_some() && !run.copy);
        let withheld = withheld.count() + marks.iter().filter(|(_, gone)| !gone).count();
        let withheld = withheld + apart + self.unread;
        // What to write in place of parts of each frame.
        let mut cuts: Vec<Vec<(Range<usize>, Vec<u8>)>> = vec![Vec::new(); self.frames.len()];
        // Before a change that begins at the same place.
        cuts[0].extend(written.into_iter().flatten());
        for (run, gone) in self.runs.iter().zip(&missing) {
            if let Some(gone) = gone {
                let text = run.without(self.operands(run), gone);
                cuts[run.frame].push((run.bytes.clone(), text));
            }
        }
        for (frame, end) in &self.ends {
            cuts[*frame].push((*end..self.frames[*frame].content.len(), Vec::new()));
        }
        // These are written as they are now.
        for frame in &self.plain {
            cuts[*frame].push((0..0, Vec::new()));
        }
        for (mark, _) in marks {
            let content = &self.frames[mark.frame].content;
            let mut text = tag(&content[mark.bytes.clone()]).to_vec();
            text.extend(match mark.id {
                Some(id) => format!(" <</MCID {id}>> BDC").into_bytes(),
                None => b" BMC".to_vec(),
            });
            cuts[mark.frame].push((mark.bytes.clone(), text));
        }
        // A form can have any number of notes, and each of them a frame.
        let mut changed = vec![false; self.frames.len()];
        let ends = self.ends.iter().map(|end| end.0);
        for frame in ends.chain(self.plain.iter().copied()) {
            changed[frame] = true;
        }
        let cut = |note: &Note| note.frame.is_some_and(|frame| changed[frame]);
        let notes = self.notes.iter();
        let notes = notes.filter(|note| note.apart || gone(note) || cut(note));
        let notes = Vec::from_iter(notes);
        let mut whole = vec![false; self.frames.len()];
        for frame in notes.iter().filter_map(|note| note.frame) {
            whole[frame] = true;
        }
        let mut looks: HashMap<usize, ShownForm> = HashMap::new();
        let mut forms: Vec<Vec<ShownForm>> = Vec::new();
        forms.resize_with(self.frames.len(), Vec::new);
        // A form comes after the frame that draws it.
        for (index, frame) in self.frames.iter().enumerate().rev() {
            let mut changes = std::mem::take(&mut cuts[index]);
            if changes.is_empty() && index > 0 && !whole[index] {
                continue;
            }
            changes.sort_by_key(|(range, _)| range.start);
            let mut content = Vec::with_capacity(frame.content.len());
            let mut at = 0;
            for (range, text) in changes {
                content.extend_from_slice(&frame.content[at..range.start]);
                content.push(b' ');
                content.extend(text);
                content.push(b' ');
                at = range.end;
            }
            content.extend_from_slice(&frame.content[at..]);
            let inner = std::mem::take(&mut forms[index]);
            let (source, parent, operands) = match frame.drawn.clone() {
                Drawn::Form(source, parent, operands) => (source, parent, operands),
                Drawn::Note(source) => {
                    let look = ShownForm {
                        name: new_name(source, &content),
                        source,
                        content,
                        forms: inner,
                    };
                    looks.insert(index, look);
                    continue;
                }
                Drawn::Made => continue,
                Drawn::Page => {
                    let mut look = |note: &Note| looks.remove(&note.frame?);
                    let notes = notes.into_iter().map(|note| (note.index, look(note)));
                    return Some(ShownPage {
                        content,
                        forms: inner,
                        notes: notes.collect(),
                        told,
                        untold,
                        hides,
                        withheld,
                        unclear: !self.may(0)
                            || !self.ends.is_empty()
                            || traced.is_some_and(|traced| traced.unclear),
                        torn: self.torn,
                    });
                }
            };
            let around = &self.frames[parent].scope;
            let taken = |name: &String| around.drawn(self.doc, name).is_some();
            let mut name = new_name(source, &content);
            while taken(&name) {
                name.push('x');
            }
            cuts[parent].push((operands, format!("/{name}").into_bytes()));
            forms[parent].push(ShownForm {
                name,
                source,
                content,
                forms: inner,
            });
        }
        None
    }
}

/// A name for a form with new content. The content names the forms that it
/// draws, so it tells all of it.
fn new_name(source: ObjectRef, content: &[u8]) -> String {
    let mut hash = std::hash::DefaultHasher::new();
    source.hash(&mut hash);
    content.hash(&mut hash);
    let first = hash.finish();
    hash.write_u8(1);
    format!("Shown{first:016x}{:016x}", hash.finish())
}

/// A point of the page in the unit square of a picture.
fn in_unit_square(m: &Matrix, [x, y]: Point) -> Point {
    let (x, y, size) = (x - m.e, y - m.f, m.a * m.d - m.b * m.c);
    [(m.d * x - m.c * y) / size, (m.a * y - m.b * x) / size]
}

/// The points of a glyph for which something holds.
fn bits(spots: &[Point; 9], mut holds: impl FnMut(Point) -> bool) -> u16 {
    let spots = spots.iter().enumerate();
    spots.fold(0, |bits, (i, spot)| bits | u16::from(holds(*spot)) << i)
}
