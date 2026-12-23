//! Which pictures of a PDF page a title names.
//!
//! The pictures of a page come behind its text, so only their places tell. A title stands right below
//! its picture, or right above it in a document that prints most titles there, and it names all parts
//! of a picture. A drawing of lines is no picture here, so the title below one has none: it does not
//! get the next picture instead. A narrow title can stand beside its picture.
use doctwill_core::{
    Document, Kind, Source,
    titles::{Named, numbered, title},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How far a title can stand from its picture, in points, and how far the white edge of a picture can
/// reach into the title.
const APART: f64 = 80.;
const EDGE: f64 = 18.;
/// The smaller side of the smallest picture with a title. What is smaller is a sign or a rule.
const SMALL: f64 = 12.;
/// The gap between the stripes of one picture, and between the parts of a figure.
const TOUCH: f64 = 2.;
const PARTS: f64 = 24.;
/// So many letters are running text. Fewer can stand between a picture and its title: "(a) in spring".
const RUNNING: usize = 60;
/// The gap to the second paragraph of a title, such as its translation, and the most letters of that one.
const LINE: f64 = 8.;
const SECOND: usize = 200;
/// No picture has room above a title that stands so near to the top of its page.
const TOP: f64 = 100.;
/// How exactly a title beside a picture begins or ends at its height.
const LEVEL: f64 = 12.;
/// A picture at the same place of so many pages is a logo or a background, unless most of them have a
/// title beside it.
const PAGES: usize = 3;
/// How often places are compared in one document.
const PAIRS: usize = 1 << 24;

/// The place of a block in points from the top left corner of its page.
#[derive(Clone, Copy, Debug)]
struct Area {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Area {
    fn of(sides: &Value) -> Option<Self> {
        let side = |at: usize| sides.get(at).and_then(Value::as_f64);
        Some(Self {
            left: side(0)?,
            top: side(1)?,
            right: side(2)?,
            bottom: side(3)?,
        })
    }

    fn with(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// How much of their widths two places share. Below zero it is the gap between them.
    fn wide(&self, other: &Self) -> f64 {
        self.right.min(other.right) - self.left.max(other.left)
    }

    /// The same for their heights.
    fn high(&self, other: &Self) -> f64 {
        self.bottom.min(other.bottom) - self.top.max(other.top)
    }

    fn touches(&self, other: &Self, gap: f64) -> bool {
        self.wide(other) >= -gap && self.high(other) >= -gap
    }

    fn middle(&self) -> f64 {
        0.5 * (self.top + self.bottom)
    }

    fn centre(&self) -> f64 {
        0.5 * (self.left + self.right)
    }

    /// A place that is the same on several pages.
    fn key(&self) -> [i64; 4] {
        [self.left, self.top, self.right, self.bottom].map(|side| side.round() as i64)
    }
}

/// On which side of its picture a title stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Below,
    Above,
}

impl Side {
    /// The gap between a picture and a title on this side of it, if the title can belong to it.
    fn gap(self, picture: &Area, title: &Area) -> Option<f64> {
        let (gap, past) = match self {
            Self::Below => (
                title.top - picture.bottom,
                title.middle() > picture.middle(),
            ),
            Self::Above => (
                picture.top - title.bottom,
                title.middle() < picture.middle(),
            ),
        };
        (past && picture.wide(title) > 0. && (-EDGE..=APART).contains(&gap)).then_some(gap)
    }

    /// Whether a text stands between a picture and a title.
    fn parts(self, picture: &Area, title: &Area, text: &Area) -> bool {
        let (from, to) = match self {
            Self::Below => (picture.bottom, title.top),
            Self::Above => (title.bottom, picture.top),
        };
        text.wide(picture) > 0.
            && text.wide(title) > 0.
            && (from - TOUCH..=to + TOUCH).contains(&text.middle())
    }

    fn other(self) -> Self {
        match self {
            Self::Below => Self::Above,
            Self::Above => Self::Below,
        }
    }
}

struct Text {
    block: usize,
    area: Area,
    /// The title of a picture.
    title: bool,
    /// A heading, a table or a title. Neither they nor running text stand within a figure.
    head: bool,
    letters: usize,
}

impl Text {
    fn runs(&self) -> bool {
        self.head || self.letters >= RUNNING
    }
}

/// Pictures that touch each other: the stripes into which a program has cut one.
struct Picture {
    area: Area,
    parts: Vec<(usize, Area)>,
}

#[derive(Default)]
struct Page {
    pictures: Vec<(usize, Area)>,
    texts: Vec<Text>,
    /// Pictures that many pages have.
    logos: Vec<Area>,
}

/// The picture on each side of a title.
type Sides = [Option<usize>; 2];

/// The pictures of a PDF that have a title, each with its title, as blocks of the document.
pub fn picture_titles(doc: &Document) -> Vec<(usize, usize)> {
    within(doc, PAIRS)
}

/// The same with no more comparisons than are `left`.
fn within(doc: &Document, mut left: usize) -> Vec<(usize, usize)> {
    let mut pages = pages(doc);
    // What stands at the same place of many pages has a title on most of them, or on none.
    let mut places: HashMap<[i64; 4], BTreeSet<usize>> = HashMap::new();
    for (page, all) in &pages {
        for (_, area) in &all.pictures {
            places.entry(area.key()).or_default().insert(*page);
        }
    }
    places.retain(|_, pages| pages.len() >= PAGES);
    pages.retain(|_, page| page.texts.iter().any(|text| text.title));
    if !places.is_empty() {
        let mut named: HashMap<[i64; 4], BTreeSet<usize>> = HashMap::new();
        for (page, all) in &pages {
            let pictures = all.joined(&mut left);
            for (_, sides) in all.titles(&pictures, &mut left) {
                for (_, area) in (sides.into_iter().flatten()).flat_map(|at| &pictures[at].parts) {
                    named.entry(area.key()).or_default().insert(*page);
                }
            }
        }
        places.retain(|key, pages| 2 * named.get(key).map_or(0, BTreeSet::len) < pages.len());
        for page in pages.values_mut() {
            let logos = page
                .pictures
                .extract_if(.., |(_, area)| places.contains_key(&area.key()));
            page.logos = logos.map(|(_, area)| area).collect();
        }
    }
    let found: Vec<_> = pages
        .values()
        .map(|page| {
            let pictures = page.joined(&mut left);
            let titles = page.titles(&pictures, &mut left);
            (page, pictures, titles)
        })
        .collect();
    let only = |side: usize| {
        let titles = found.iter().flat_map(|(_, _, titles)| titles);
        titles
            .filter(|(_, sides)| sides[side].is_some() && sides[1 - side].is_none())
            .count()
    };
    let (below, above) = (only(Side::Below as usize), only(Side::Above as usize));
    let side = match above > 1 && above > below {
        true => Side::Above,
        false => Side::Below,
    };
    let mut pairs: Vec<_> = found
        .iter()
        .flat_map(|(page, pictures, titles)| page.pairs(pictures, titles, side, &mut left))
        .collect();
    pairs.sort_unstable();
    pairs
}

/// The pages that have pictures.
fn pages(doc: &Document) -> BTreeMap<usize, Page> {
    let mut pages: BTreeMap<usize, Page> = BTreeMap::new();
    let boxes = doc.metadata.fields.get("block_boxes");
    let area = |at: usize| boxes?.get(at.to_string()).and_then(Area::of);
    let page = |at: usize| match doc.blocks[at].source {
        Source::Page { page } => Some(page),
        _ => None,
    };
    // A picture that was read stands in the text by its words, each with the place of the picture.
    let figure = |at: usize| {
        let reading = doc.readings.get(doc.blocks[at].reading?)?;
        (reading.object == "picture").then_some(reading.start_block)
    };
    let images = (0..doc.blocks.len())
        .filter(|&at| doc.blocks[at].kind == Kind::Image || figure(at) == Some(at));
    for at in images {
        if let Some((page, area)) = page(at).zip(area(at)) {
            pages.entry(page).or_default().pictures.push((at, area));
        }
    }
    if pages.is_empty() {
        return pages;
    }
    for (at, block) in doc.blocks.iter().enumerate() {
        let words = matches!(block.kind, Kind::Text | Kind::Heading | Kind::Caption);
        if !words && block.kind != Kind::Table || figure(at).is_some() {
            continue;
        }
        let Some(page) = page(at).and_then(|page| pages.get_mut(&page)) else {
            continue;
        };
        let text = doc.block_text(block).unwrap_or_default();
        let text = text.trim_start_matches('#');
        let named = titled(text).filter(|_| words);
        let letters = text.chars().filter(|c| c.is_alphabetic());
        page.texts.extend(area(at).map(|area| Text {
            block: at,
            area,
            title: matches!(named, Some(Named::Picture | Named::Either)),
            head: block.kind != Kind::Text || named.is_some(),
            letters: letters.take(SECOND).count(),
        }));
    }
    pages
}

/// What a title numbers. The letters of the first parts can follow its number, "Fig. 2 a, b Growth of the
/// plants", and a figure can go on: "Figure 9, continued".
fn titled(text: &str) -> Option<Named> {
    if let Some((named, _)) = title(text) {
        return Some(named);
    }
    let (named, rest) = numbered(text)?;
    let words = |text: &'_ str| {
        text.trim_start_matches(|c: char| !c.is_alphanumeric())
            .len()
    };
    let mut next = &rest[rest.len() - words(rest)..];
    let more = next
        .get(..4)
        .is_some_and(|word| word.eq_ignore_ascii_case("cont"));
    if more && next.chars().nth(SMALL as usize).is_none() {
        return Some(named);
    }
    let mut parts = false;
    while !rest.starts_with([',', ')']) {
        let mut signs = next.chars();
        let (first, second) = (signs.next()?, signs.next()?);
        if parts && first.is_uppercase() {
            return Some(named);
        }
        if !first.is_ascii_lowercase() || second.is_alphanumeric() {
            return None;
        }
        parts = true;
        next = &next[1..];
        next = &next[next.len() - words(next)..];
    }
    None
}

impl Page {
    /// The pictures of the page as they are seen: stripes together, and none that lies behind a title.
    fn joined(&self, left: &mut usize) -> Vec<Picture> {
        let titles: Vec<_> = self.texts.iter().filter(|text| text.title).collect();
        let behind = |picture: &Area| {
            titles.iter().any(|title| {
                picture.wide(&title.area) > 0.
                    && title.area.top - picture.top > -EDGE
                    && picture.bottom - title.area.bottom > -EDGE
                    && title.area.top - picture.bottom < -EDGE
                    && picture.top - title.area.bottom < -EDGE
            })
        };
        if !spend(left, titles.len() * self.pictures.len()) {
            return Vec::new();
        }
        let mut pictures: Vec<_> = self.pictures.iter().filter(|p| !behind(&p.1)).collect();
        pictures.sort_by(|a, b| a.1.top.total_cmp(&b.1.top));
        let mut group: Vec<usize> = (0..pictures.len()).collect();
        fn first(group: &mut [usize], mut at: usize) -> usize {
            while group[at] != at {
                group[at] = group[group[at]];
                at = group[at];
            }
            at
        }
        for (i, (_, upper)) in pictures.iter().enumerate() {
            let near = pictures[i + 1..].iter();
            let near = near.take_while(|(_, lower)| lower.top <= upper.bottom + TOUCH);
            for (n, (_, lower)) in near.enumerate() {
                if !spend(left, 1) {
                    return Vec::new();
                }
                if upper.touches(lower, TOUCH) {
                    let (a, b) = (first(&mut group, i), first(&mut group, i + 1 + n));
                    group[a.max(b)] = a.min(b);
                }
            }
        }
        let mut joined: BTreeMap<usize, Picture> = BTreeMap::new();
        for (i, &&(block, area)) in pictures.iter().enumerate() {
            let picture = joined.entry(first(&mut group, i)).or_insert(Picture {
                area,
                parts: Vec::new(),
            });
            picture.area = picture.area.with(area);
            picture.parts.push((block, area));
        }
        let seen = |area: &Area| (area.right - area.left).min(area.bottom - area.top) >= SMALL;
        (joined.into_values())
            .filter(|picture| seen(&picture.area))
            .collect()
    }

    /// The titles of the page, each with the next picture on both sides if no text parts them.
    fn titles(&self, pictures: &[Picture], left: &mut usize) -> Vec<(&Text, Sides)> {
        let titles = self.texts.iter().filter(|text| text.title);
        titles
            .map_while(|title| {
                spend(left, 2 * (pictures.len() + self.texts.len())).then(|| {
                    let next = |side: Side| {
                        let near = pictures.iter().enumerate();
                        let near = near.filter_map(|(at, picture)| {
                            Some((side.gap(&picture.area, &title.area)?.max(0.), at))
                        });
                        let (_, at) = near.min_by(|a, b| {
                            let wide = |at: usize| pictures[at].area.wide(&title.area);
                            a.0.total_cmp(&b.0)
                                .then_with(|| wide(b.1).total_cmp(&wide(a.1)))
                        })?;
                        let picture = &pictures[at].area;
                        let second = |text: &Text| {
                            side == Side::Above
                                && !text.head
                                && text.letters < SECOND
                                && text.area.top - title.area.bottom <= LINE
                        };
                        let free = self.texts.iter().all(|text| {
                            !text.runs()
                                || text.block == title.block
                                || second(text)
                                || !side.parts(picture, &title.area, &text.area)
                        });
                        free.then_some(at)
                    };
                    (title, [next(Side::Below), next(Side::Above)])
                })
            })
            .collect()
    }

    /// The pictures of the page that have a title, with it. Most titles of the document stand on one side
    /// of their pictures. One that has text or nothing there has its picture on the other.
    fn pairs(
        &self,
        pictures: &[Picture],
        titles: &[(&Text, Sides)],
        side: Side,
        left: &mut usize,
    ) -> Vec<(usize, usize)> {
        let mut named: BTreeMap<usize, Vec<(&Text, Option<Side>)>> = BTreeMap::new();
        for (title, sides) in titles {
            if let Some(at) = sides[side as usize] {
                named.entry(at).or_default().push((title, Some(side)));
            }
        }
        for (title, sides) in titles {
            let free = sides[side as usize].is_none();
            let next = sides[side.other() as usize].filter(|at| free && !named.contains_key(at));
            let texts = self.texts.iter().filter(|text| text.runs() && !text.title);
            let mut texts = texts.map(|text| &text.area).chain(&self.logos);
            let text = |area: &Area| side.gap(area, &title.area).is_some_and(|gap| gap <= PARTS);
            let top = side == Side::Below && title.area.top <= TOP;
            if let Some(at) = next.filter(|_| top || texts.any(text)) {
                named.insert(at, vec![(title, Some(side.other()))]);
            }
        }
        for (title, sides) in titles {
            if *sides != [None, None] || !spend(left, pictures.len()) {
                continue;
            }
            let area = &title.area;
            let beside = pictures.iter().enumerate().filter_map(|(at, picture)| {
                let gap = -picture.area.wide(area);
                let level = (area.top - picture.area.top).abs() <= LEVEL
                    || (area.bottom - picture.area.bottom).abs() <= LEVEL;
                let narrow = area.right - area.left < picture.area.right - picture.area.left;
                ((0. ..=PARTS).contains(&gap) && level && narrow && !named.contains_key(&at))
                    .then_some((gap, at))
            });
            if let Some((_, at)) = beside.min_by(|a, b| a.0.total_cmp(&b.0)) {
                named.insert(at, vec![(title, None)]);
            }
        }
        let mut pairs = Vec::new();
        let mut taken: Vec<bool> = (0..pictures.len())
            .map(|at| named.contains_key(&at))
            .collect();
        for (at, titles) in named {
            // Pictures side by side without a gap can have a title each.
            for (block, area) in &pictures[at].parts {
                let title = titles
                    .iter()
                    .max_by(|a, b| area.wide(&a.0.area).total_cmp(&area.wide(&b.0.area)));
                pairs.extend(title.map(|(title, _)| (*block, title.block)));
            }
            if let [(title, Some(side))] = titles[..] {
                for more in parts(pictures, at, &title.area, side, &taken, left) {
                    taken[more] = true;
                    let blocks = pictures[more].parts.iter();
                    pairs.extend(blocks.map(|(block, _)| (*block, title.block)));
                }
            }
        }
        pairs
    }
}

/// The other parts of a figure: the pictures close to it on the same side of its title. A title is as wide
/// as its figure or stands in the middle, so what neither shares its width nor stands above or below a
/// part belongs to it only if the title is then in the middle of all.
fn parts(
    pictures: &[Picture],
    first: usize,
    title: &Area,
    side: Side,
    taken: &[bool],
    left: &mut usize,
) -> Vec<usize> {
    let before = |area: &Area| match side {
        Side::Below => area.middle() < title.top,
        Side::Above => area.middle() > title.bottom,
    };
    let grown = |all: bool, left: &mut usize| {
        let mut found = vec![first];
        let mut known = taken.to_vec();
        let mut next = 0;
        while let Some(&part) = found.get(next) {
            next += 1;
            if !spend(left, pictures.len()) {
                return Vec::new();
            }
            let part = &pictures[part].area;
            for (at, picture) in pictures.iter().enumerate() {
                let area = &picture.area;
                let narrow = (area.right - area.left).min(part.right - part.left);
                if !known[at]
                    && before(area)
                    && area.touches(part, PARTS)
                    && (all || area.wide(title) > 0. || 2. * area.wide(part) >= narrow)
                {
                    known[at] = true;
                    found.push(at);
                }
            }
        }
        found
    };
    let whole = |found: &[usize]| {
        let areas = found.iter().map(|&at| pictures[at].area);
        areas.reduce(Area::with).map(|area| {
            let off = (area.centre() - title.centre()).abs();
            off <= 0.05 * (area.right - area.left)
        })
    };
    let all = grown(true, left);
    let mut found = match whole(&all) {
        Some(true) => all,
        _ => grown(false, left),
    };
    found.retain(|&at| at != first);
    found
}

/// Whether so many more comparisons are allowed.
fn spend(left: &mut usize, count: usize) -> bool {
    match left.checked_sub(count) {
        Some(rest) => {
            *left = rest;
            true
        }
        None => {
            *left = 0;
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Format, Limits};
    use serde_json::{Map, json};

    const PROSE: &str = "The plants were kept in one house and each of them had its own pot of soil that we weighed twice a week.";

    /// Pages of blocks, each a text or `None` for a picture, with its place.
    fn read(pages: &[&[(Option<&str>, [i32; 4])]]) -> Vec<(usize, usize)> {
        picture_titles(&document(pages))
    }

    fn document(pages: &[&[(Option<&str>, [i32; 4])]]) -> Document {
        let path = std::path::Path::new("a.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Limits::default()).unwrap();
        let mut boxes = Map::new();
        for (page, blocks) in pages.iter().enumerate() {
            for (text, place) in *blocks {
                boxes.insert(out.doc.blocks.len().to_string(), json!(place));
                let kind = match text {
                    Some(text) if text.starts_with('#') => Kind::Heading,
                    Some(_) => Kind::Text,
                    None => Kind::Image,
                };
                let source = Source::Page { page: page + 1 };
                out.block(text.unwrap_or("[Image 90 × 90]"), kind, source, None)
                    .unwrap();
            }
        }
        out.field("block_boxes", Value::Object(boxes));
        out.doc
    }

    #[test]
    fn a_title_belongs_to_the_picture_above_it() {
        let page: &[_] = &[
            (Some("Figure 1. Growth of the plants"), [50, 310, 300, 322]),
            (Some(PROSE), [50, 330, 300, 380]),
            (Some("Figure 2 shows the second week."), [50, 390, 300, 402]),
            (Some("Figure 2. The second week"), [50, 610, 300, 622]),
            (None, [50, 100, 300, 300]),
            (None, [50, 405, 300, 605]),
        ];
        assert_eq!(read(&[page]), [(4, 0), (5, 3)]);
    }

    #[test]
    fn a_title_above_its_picture_needs_text_above_it_or_others_like_it() {
        let above = (Some("Fig. 3: Leaves"), [50, 210, 300, 222]);
        let picture = (None, [50, 230, 300, 400]);
        // It can be the title of a drawing that is no picture.
        assert_eq!(read(&[&[above, picture]]), []);
        let text = (Some(PROSE), [50, 150, 300, 200]);
        assert_eq!(read(&[&[above, picture, text]]), [(1, 0)]);
        assert_eq!(
            read(&[&[above, picture], &[above, picture]]),
            [(1, 0), (3, 2)]
        );
    }

    #[test]
    fn the_words_of_a_picture_that_was_read_stand_for_it() {
        let place = [50, 100, 300, 300];
        let mut doc = document(&[&[
            (Some(PROSE), [50, 20, 300, 60]),
            (Some("Figure 1. Growth of the plants"), [50, 310, 300, 322]),
            (Some("**Figure 7: a title in the picture**"), place),
            (Some(PROSE), place),
        ]]);
        assert_eq!(picture_titles(&doc), []);
        let reading = |object: &str| {
            json!({"source": {"type": "page", "page": 1}, "object": object, "start_block": 2,
                "end_block": 4, "status": "read", "provider": "p", "model": "m", "width": 9,
                "height": 9, "sha256": ""})
        };
        doc.blocks[2].reading = Some(0);
        doc.blocks[3].reading = Some(0);
        doc.readings = vec![serde_json::from_value(reading("picture")).unwrap()];
        assert_eq!(picture_titles(&doc), [(2, 1)]);
        // A page that was read as a whole is no picture on it.
        doc.readings = vec![serde_json::from_value(reading("page")).unwrap()];
        assert_eq!(picture_titles(&doc), []);
    }

    #[test]
    fn text_parts_a_picture_from_a_title() {
        let title = (Some("Figure 1. Growth"), [50, 340, 300, 352]);
        let picture = (None, [50, 100, 300, 300]);
        let label = (Some("(a) in spring"), [50, 310, 300, 320]);
        assert_eq!(read(&[&[title, label, picture]]), [(2, 0)]);
        let text = (Some(PROSE), [50, 305, 300, 335]);
        assert_eq!(read(&[&[title, text, picture]]), []);
        // The text of the other column does not.
        let beside = (Some(PROSE), [320, 305, 550, 335]);
        assert_eq!(read(&[&[title, beside, picture]]), [(2, 0)]);
    }

    #[test]
    fn a_title_names_all_parts_of_a_figure() {
        let wide = (
            Some("Figure 1. Growth in all four beds of the garden"),
            [50, 340, 500, 352],
        );
        let (one, two) = ((None, [50, 200, 260, 330]), (None, [280, 200, 500, 330]));
        let (three, four) = ((None, [50, 60, 260, 190]), (None, [280, 60, 500, 190]));
        let all = [(1, 0), (2, 0), (3, 0), (4, 0)];
        assert_eq!(read(&[&[wide, one, two, three, four]]), all);
        // A short title in the middle of three.
        let short = (Some("Figure 1. Growth"), [240, 340, 310, 352]);
        let row = [
            [50, 200, 210, 330],
            [220, 200, 330, 330],
            [340, 200, 500, 330],
        ]
        .map(|p| (None, p));
        assert_eq!(read(&[&[short, row[0], row[1], row[2]]]), all[..3]);
        // The picture of the other column has a title that nothing told.
        let left = (Some("Figure 1. Growth in the beds"), [50, 340, 260, 352]);
        assert_eq!(read(&[&[left, one, two]]), [(1, 0)]);
        // The stripes of one picture.
        let stripes: Vec<_> = (0..20)
            .map(|n| (None, [50, 100 + 5 * n, 300, 105 + 5 * n]))
            .collect();
        let title = (Some("Figure 1. Growth"), [50, 210, 300, 222]);
        let page: Vec<_> = [title].into_iter().chain(stripes).collect();
        assert_eq!(read(&[&page]).len(), 20);
    }

    #[test]
    fn a_title_can_have_a_second_paragraph_or_stand_beside_its_picture() {
        let text = (Some(PROSE), [50, 100, 300, 200]);
        let title = (Some("Rys. 3. Ludność w miastach"), [50, 212, 300, 224]);
        let other = "Age of the people in the towns of Poland and in the villages around them in 2010 and 2060";
        let second = (Some(other), [50, 226, 300, 250]);
        let picture = (None, [50, 260, 300, 400]);
        assert_eq!(read(&[&[text, title, second, picture]]), [(3, 1)]);
        let beside = (Some("Figure 1. Growth of the plants"), [50, 262, 180, 300]);
        let picture = (None, [190, 260, 500, 400]);
        assert_eq!(read(&[&[beside, picture]]), [(1, 0)]);
        let lower = (None, [190, 200, 500, 400]);
        assert_eq!(read(&[&[beside, lower]]), []);
    }

    #[test]
    fn a_title_at_the_top_of_a_page_has_its_picture_below() {
        let title = (Some("*Figure 9, continued.*"), [50, 70, 300, 82]);
        let picture = (None, [50, 90, 300, 400]);
        assert_eq!(read(&[&[title, picture]]), [(1, 0)]);
        let lower = (Some("Figure 9, continued."), [50, 170, 300, 182]);
        let below = (None, [50, 190, 300, 400]);
        assert_eq!(read(&[&[lower, below]]), []);
        // Above it stands what all pages have.
        let banner = (None, [0, 40, 600, 160]);
        let other: &[_] = &[(Some(PROSE), [50, 200, 300, 230]), banner];
        assert_eq!(read(&[&[lower, below, banner], other, other]), [(1, 0)]);
    }

    #[test]
    fn a_title_can_be_set_as_a_heading() {
        let title = (Some("## Figure 6 Half of the plants"), [50, 71, 300, 83]);
        let picture = (None, [50, 98, 300, 328]);
        let next = (Some("## Figure 7 All plants"), [50, 362, 300, 388]);
        let last = (None, [50, 403, 300, 664]);
        let page: &[_] = &[title, next, picture, last];
        assert_eq!(read(&[page, page]), [(2, 0), (3, 1), (6, 4), (7, 5)]);
    }

    #[test]
    fn a_title_can_name_the_parts_of_its_figure() {
        for title in [
            "**Fig. 2 a** Illustration of the plants",
            "Fig. 2 a, b Growth in both years",
            "**Figure 3** (a–c) Growth",
            "Figure 9 (continued)",
            "Fig. 2 | Growth",
        ] {
            assert!(titled(title).is_some(), "{title}");
        }
        for sentence in [
            "Figure 2 a shows the plants",
            "Figure 2, a Dutch picture, hangs in the hall",
            "**Figure 2** shows Dutch plants",
            "Figure 9 contains more of what we saw",
            "Figure 2 a",
        ] {
            assert!(titled(sentence).is_none(), "{sentence}");
        }
    }

    #[test]
    fn a_logo_and_a_background_have_no_title() {
        let title = (Some("Figure 1. Growth"), [50, 90, 300, 102]);
        let logo = (None, [50, 20, 120, 60]);
        let other: &[_] = &[(Some(PROSE), [50, 90, 300, 130]), logo];
        assert_eq!(read(&[&[title, logo], other, other]), []);
        // The place of the pictures in a report that is the same on every page.
        assert_eq!(read(&[&[title, logo], &[title, logo], other]).len(), 2);
        let sheet = (None, [0, 0, 600, 800]);
        let picture = (None, [50, 300, 300, 500]);
        let below = (Some("Figure 1. Growth"), [50, 510, 300, 522]);
        assert_eq!(read(&[&[below, sheet, picture]]), [(2, 0)]);
    }

    #[test]
    fn a_file_cannot_make_it_slow() {
        let title = (Some("Figure 1. Growth"), [50, 700, 300, 712]);
        // With few comparisons, so that the bound counts for both sizes.
        let time = |of: &dyn Fn(i32) -> (usize, i32)| {
            let docs = |count: i32| {
                let (titles, pictures) = of(count);
                let dots = (0..pictures).map(|n| (None, [50 + n % 7, 100 + n % 5, 300, 690]));
                let dots: Vec<_> = std::iter::repeat_n(title, titles).chain(dots).collect();
                // One below the other, and each on a page of its own.
                let rows = (0..pictures).map(|n| (None, [50, 20 * n, 300, 20 * n + 13]));
                let rows: Vec<_> = std::iter::repeat_n(title, titles).chain(rows).collect();
                let pages: Vec<_> = rows.chunks(2).collect();
                [document(&[&dots]), document(&[&rows]), document(&pages)]
            };
            let sizes = [(2_500, docs(2_500)), (10_000, docs(10_000))];
            for kind in 0..3 {
                let growth = crate::effort::growth(2_500, |count| {
                    let docs = &sizes
                        .iter()
                        .find(|(of, _)| *of as usize == count)
                        .unwrap()
                        .1;
                    within(&docs[kind], 1 << 16);
                });
                assert!(growth < 10.0, "{growth} {kind} {:?}", of(1));
            }
        };
        time(&|count| (40, count));
        time(&|count| (3, 4 * count));
        time(&|count| (4 * count as usize, 3));
    }
}
