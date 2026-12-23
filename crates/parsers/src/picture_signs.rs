//! Where a picture stands that says something, on the pages of a file whose text does not say it.
//!
//! Of a slide whose flow chart is one picture the text has the title and nothing else, and whoever reads
//! that text does not know that something is missing. A sign tells it, at the place of the picture. Logos,
//! bars and grounds are pictures too. A small picture, and one that stands on half of the pages, says
//! nothing about any of them.
//!
//! Any format whose pictures have a size on a page can ask here. It counts its pages, and the pictures on
//! them, before it writes the first one.
use crate::without_text::ranges;
use doctwill_core::{Document, Kind, Source};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The least share of a page that a picture with content takes. Below it stand logos, icons and
/// portraits: of 20 such pictures of slides one had content, of 20 between this and twice as much 11.
pub(crate) const LEAST: f64 = 0.03;
/// On how many pages the same picture stands at least that is an ornament of the file. It also stands
/// on half of all pages: a map that three slides explain is no ornament.
const ORNAMENT: usize = 3;

/// A file by its checksum and its length.
pub(crate) type File = (u32, u64);

#[derive(Clone, Copy)]
pub(crate) struct Picture {
    /// What its page calls it.
    pub id: u32,
    /// How much of the page it takes, from 0 to 1.
    pub share: f64,
    pub file: Option<File>,
    /// What the page has below it is surely dark.
    pub dark: bool,
}

/// What stands for a picture in the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sign {
    /// It has a place, and its description if somebody wrote one.
    Place,
    /// The description of an ornament stood on an earlier page.
    Said,
    Nothing,
}

#[derive(Default)]
pub(crate) struct Signs {
    /// The pictures of each page by what the page calls them.
    pages: Vec<HashMap<u32, Picture>>,
    ornaments: HashSet<File>,
    said: HashSet<String>,
    /// The page in hand and the files that have a sign on it.
    here: (usize, HashSet<File>),
}

impl Signs {
    /// The pictures of each page, and `None` for a page that does not show.
    pub fn new(pages: impl IntoIterator<Item = Option<Vec<Picture>>>) -> Self {
        let mut signs = Self::default();
        let mut stands: HashMap<File, usize> = HashMap::new();
        let mut shown = 0;
        for page in pages {
            shown += usize::from(page.is_some());
            let page = page.unwrap_or_default();
            let files: HashSet<File> = page.iter().filter_map(|picture| picture.file).collect();
            for file in files {
                *stands.entry(file).or_default() += 1;
            }
            let mut known: HashMap<u32, Picture> = HashMap::new();
            for picture in page {
                // Of two with one name the larger one counts.
                let place = known.entry(picture.id).or_insert(picture);
                let dark = place.dark && picture.dark;
                if picture.share > place.share {
                    *place = picture;
                }
                place.dark = dark;
            }
            signs.pages.push(known);
        }
        let half = shown.div_ceil(2);
        let often = stands
            .into_iter()
            .filter(|(_, pages)| *pages >= ORNAMENT.max(half));
        signs.ornaments = often.map(|(file, _)| file).collect();
        signs
    }

    /// Whether the picture `id` of a page surely stands on a dark ground.
    pub fn dark(&self, page: usize, id: Option<u32>) -> bool {
        let known = id.and_then(|id| self.pages.get(page)?.get(&id));
        known.is_some_and(|picture| picture.dark)
    }

    /// What stands for the picture `id` of a page. A picture whose size nobody knows is told only by its
    /// description. A file that stands twice on a page is one picture.
    pub fn of(&mut self, page: usize, id: Option<u32>, description: Option<&str>) -> Sign {
        if self.here.0 != page {
            self.here = (page, HashSet::new());
        }
        let known = id.and_then(|id| self.pages.get(page)?.get(&id));
        let file = known.and_then(|picture| picture.file);
        if let Some(words) = description {
            if file.is_some_and(|file| self.ornaments.contains(&file))
                && !self.said.insert(words.to_owned())
            {
                return Sign::Said;
            }
            self.here.1.extend(file);
            return Sign::Place;
        }
        let ornament = file.is_some_and(|file| self.ornaments.contains(&file));
        let large = known.is_some_and(|picture| picture.share >= LEAST);
        match large && !ornament && file.is_none_or(|file| self.here.1.insert(file)) {
            true => Sign::Place,
            false => Sign::Nothing,
        }
    }
}

/// The pages with text whose pictures have a sign and no description, for a reader who does not see the
/// signs. A page without text has a notice of its own.
pub fn unread(doc: &Document) -> Option<String> {
    let aside = doc.aside();
    let mut found: BTreeMap<(&str, usize), [bool; 2]> = BTreeMap::new();
    for (at, block) in doc.blocks.iter().enumerate() {
        let page = match block.source {
            Source::Page { page } => ("page", page),
            Source::Slide { slide } => ("slide", slide),
            _ => continue,
        };
        let words = doc.unescaped.get(&at);
        let bare = block.kind == Kind::Image && words.is_some_and(String::is_empty);
        if bare || !aside.contains(&at) {
            found.entry(page).or_default()[usize::from(bare)] = true;
        }
    }
    let pages = found.iter().filter(|(_, found)| **found == [true; 2]);
    let pages: Vec<(&str, usize)> = pages.map(|(page, _)| *page).collect();
    let (unit, _) = pages.first()?;
    let plural = if pages.len() > 1 { "s" } else { "" };
    let numbers: Vec<usize> = pages.iter().map(|(_, number)| *number).collect();
    let numbers = ranges(&numbers);
    Some(format!(
        "Pictures on {unit}{plural} {numbers} were not read. OCR may be required."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(id: u32, share: f64, file: u32) -> Picture {
        Picture {
            id,
            share,
            file: Some((file, 1)),
            dark: false,
        }
    }

    #[test]
    fn a_picture_with_content_has_a_place_and_an_ornament_has_none() {
        // A logo on every page, a map on three of eight, and a chart of its own.
        let pages = (0..9).map(|page| {
            let mut pictures = vec![picture(1, 0.05, 1)];
            if page < 3 {
                pictures.push(picture(2, 0.4, 2));
            }
            if page == 5 {
                pictures.extend([picture(3, 0.03, 3), picture(4, 0.029, 4)]);
                pictures.extend([picture(5, 0.5, 5), picture(6, 0.5, 5)]);
                pictures.extend([picture(7, 0.2, 7), picture(7, 0.01, 8)]);
            }
            (page < 8).then_some(pictures)
        });
        let mut signs = Signs::new(pages);
        assert_eq!(signs.of(0, Some(1), None), Sign::Nothing);
        assert_eq!(signs.of(0, Some(2), None), Sign::Place);
        assert_eq!(signs.of(2, Some(2), None), Sign::Place);
        assert_eq!(signs.of(5, Some(3), None), Sign::Place);
        assert_eq!(signs.of(5, Some(4), None), Sign::Nothing);
        // The same file twice on a page.
        assert_eq!(signs.of(5, Some(5), None), Sign::Place);
        assert_eq!(signs.of(5, Some(6), None), Sign::Nothing);
        assert_eq!(signs.of(5, Some(7), None), Sign::Place);
        // Nobody knows how large these are.
        assert_eq!(signs.of(5, Some(9), None), Sign::Nothing);
        assert_eq!(signs.of(5, None, None), Sign::Nothing);
        assert_eq!(signs.of(8, Some(1), None), Sign::Nothing);
        assert_eq!(signs.of(9, Some(1), None), Sign::Nothing);
    }

    #[test]
    fn the_description_of_an_ornament_is_said_once() {
        let logos = || Some(vec![picture(1, 0.01, 1), picture(2, 0.01, 2)]);
        let mut signs = Signs::new((0..4).map(|_| logos()));
        assert_eq!(signs.of(0, Some(1), Some("Logo")), Sign::Place);
        assert_eq!(signs.of(1, Some(1), Some("Logo")), Sign::Said);
        assert_eq!(
            signs.of(1, Some(2), Some("Name of the sponsor")),
            Sign::Place
        );
        // A small picture of one page keeps what somebody wrote about it, and so does an unknown one.
        let mut signs = Signs::new([Some(vec![picture(1, 0.01, 1)])]);
        assert_eq!(signs.of(0, Some(1), Some("A pump")), Sign::Place);
        assert_eq!(signs.of(0, None, Some("A valve")), Sign::Place);
    }
}
