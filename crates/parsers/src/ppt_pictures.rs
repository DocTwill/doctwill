//! The pictures of a deck of the binary PowerPoint format, each on the slides that show it.
//!
//! A shape names its picture by a number in the list of the document, whose entries say where the
//! picture stands in the `Pictures` stream ([MS-ODRAW] 2.2.20, 2.2.32). office_oxide takes the number
//! for a place in that stream, which is another picture in many decks, and puts every picture that no
//! slide names on the last slide: those that fill a shape, those of the masters, and those that an
//! earlier save left behind. Here each slide gets the pictures that its shapes name, and no others.
//! Those of the masters come once for the whole deck, as their text does.
//!
//! A shape is hidden by its own flag `fHidden` or by a group around it ([MS-ODRAW] 2.3.4.44), and the
//! Office reader leaves out hidden slides whole. A picture that does not show is never read, extracted
//! or sent, and it counts as `pictures`, a hidden group once. One picture can stand in many places: it
//! is read where it shows.
use crate::office_cut::{Crop, Cut, both};
use crate::ppt_hidden::{
    COLOR_SCHEME, Covered, Page, Place, TEXT_BYTES, TEXT_CHARS, UNREAD, speaks, whole, worded,
};
use crate::ppt_tables::{read_i32, read_u32};
use bytes::Bytes;
use doctwill_core::Builder;
use office_oxide::{
    cfb::{CfbReader, blip::BlipFormat},
    ir::{Element, Image, ImageFormat, Section},
    ppt::{PptDocument, PptImage, images::extract_images},
};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    io::{Cursor, Read, Seek},
};

const DOCUMENT: u16 = 0x03E8;
const DOCUMENT_ATOM: u16 = 0x03E9;
const SLIDE: u16 = 0x03EE;
const SLIDE_ATOM: u16 = 0x03EF;
const NOTES: u16 = 0x03F0;
const SLIDE_PERSIST_ATOM: u16 = 0x03F3;
pub(crate) const MAIN_MASTER: u16 = 0x03F8;
const SLIDE_SHOW_INFO: u16 = 0x03F9;
const HANDOUT: u16 = 0x0FC9;
const SLIDE_LIST_WITH_TEXT: u16 = 0x0FF0;
const USER_EDIT_ATOM: u16 = 0x0FF5;
const CURRENT_USER_ATOM: u16 = 0x0FF6;
const ENCRYPTED: u32 = 0xF3D1_C4DF;
const PERSIST_DIRECTORY_ATOM: u16 = 0x1772;
pub(crate) const BSTORE: u16 = 0xF001;
pub(crate) const GROUP: u16 = 0xF003;
pub(crate) const SHAPE: u16 = 0xF004;
pub(crate) const FBSE: u16 = 0xF007;
/// The records that hold a picture ([MS-ODRAW] 2.2.23).
const PICTURES: [u16; 8] = [
    0xF01A, 0xF01B, 0xF01C, 0xF01D, 0xF01E, 0xF01F, 0xF029, 0xF02A,
];
pub(crate) const FSP: u16 = 0xF00A;
pub(crate) const CHILD_ANCHOR: u16 = 0xF00F;
pub(crate) const CLIENT_ANCHOR: u16 = 0xF010;
pub(crate) const GROUP_SPACE: u16 = 0xF009;
pub(crate) const DRAWING: u16 = 0x040C;
pub(crate) const DG_CONTAINER: u16 = 0xF002;
const MAX_EDIT_CHAIN: usize = 4096;
/// How many masters office_oxide follows from one to the next.
pub(crate) const MAX_MASTER_CHAIN: usize = 8;
/// The property tables of a shape: primary, secondary and tertiary.
const PRIMARY: u16 = 0xF00B;
const SECONDARY: u16 = 0xF121;
const TERTIARY: u16 = 0xF122;
/// Crop properties ([MS-ODRAW] §2.3.23.1–4): top, bottom, left, right (16.16 fixed point).
const CROP_TOP: u16 = 0x0100;
const CROP_RIGHT: u16 = 0x0103;
/// The picture of a shape and the picture that fills it ([MS-ODRAW] `pib`, `fillBlip`).
const PIB: u16 = 0x0104;
const FILL: u16 = 0x0186;
/// What fills a shape ([MS-ODRAW] `fillType`): a texture and a picture, among others.
const FILL_TYPE: u16 = 0x0180;
/// How much of what stands behind the fill it hides, and the value of one that hides all.
const FILL_OPACITY: u16 = 0x0182;
const OPAQUE: u32 = 0x0001_0000;
const PICTURE_FILLS: [u32; 2] = [2, 3];
/// The flags of a fill: `fFilled`, and the bit that says it is set.
pub(crate) const FILL_FLAGS: u16 = 0x01BF;
pub(crate) const FILLED: u32 = 0x0000_0010;
pub(crate) const USES_FILLED: u32 = 0x0010_0000;
/// The flags of a group or shape, and `fHidden` together with the bit that says it is set.
pub(crate) const FLAGS: u16 = 0x03BF;
pub(crate) const HIDDEN: u32 = 0x0002_0002;
const USES_HIDDEN: u32 = 0x0002_0000;
/// `OfficeArtFSP.grfPersistent` bits 2 and 3 (`fPatriarch`, `fDeleted`, [MS-ODRAW] §2.2.40).
pub(crate) const PATRIARCH: u8 = 0x04;
/// `OfficeArtFSP.fBackground`, in its second byte: the shape is the background of its slide.
pub(crate) const BACKGROUND: u8 = 0x04;
/// What a slide shows of its master ([MS-PPT] 2.5.10 `slideFlags`): its shapes, its background.
pub(crate) const MASTER_OBJECTS: u16 = 0x0001;
pub(crate) const MASTER_BACKGROUND: u16 = 0x0004;
/// The type of a shape that shows a picture in a rectangle ([MS-ODRAW] `msosptPictureFrame`).
const PICTURE_FRAME: u16 = 75;
const DELETED: u8 = 0x08;
/// What hides the shapes of a hidden slide, which the Office reader leaves out whole.
const SLIDE_HIDES: usize = usize::MAX;

#[cfg(test)]
thread_local! {
    /// The places of slides of the stream looked at to make the masks, for the test that counts them.
    static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Why a picture is taken off a slide: a hidden shape or group, which counts once; or, where the
/// shapes of the slide cannot be told, because no shape that shows names the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hide {
    Unit(usize),
    Picture,
}

/// A picture that a shape names, and the hidden shape or group that hides it.
type Named = (usize, Option<usize>);

/// For every slide of the stream, the pictures of its shapes in their order, with the hidden shape
/// or group that hides each; and the pictures that some shape names, and some shape that shows.
#[derive(Default)]
pub(crate) struct Shapes {
    slides: Vec<Vec<Named>>,
    /// The pictures that fill the shapes of every slide, and its background.
    fills: Vec<Vec<Named>>,
    /// The pictures on the masters that some slide shows.
    masters: Vec<Named>,
    /// Whether the background of the slide or master shows whose shapes are read.
    ground: bool,
    named: HashSet<usize>,
    shown: HashSet<usize>,
    cropped: HashMap<usize, Option<Crop>>,
    bstore_live: HashMap<usize, usize>,
    bstore_all: HashMap<usize, Vec<usize>>,
    has_bstore: bool,
    /// Whether no program saved the deck: it names neither its document nor its slides.
    unsaved: bool,
    drawing_complete: bool,
    /// The pictures that office_oxide does not find, and whether it looks into another storage.
    own: Vec<PptImage>,
    apart: bool,
    /// All that it does find, unless one of them is damaged or beyond a limit: it says so itself.
    whole: Option<Vec<PptImage>>,
    /// The length of their stream.
    length: usize,
    pub(crate) covered: Covered,
}

/// What holds the place of the picture of a shape among the elements of its slide until it is known
/// whether the picture shows: a picture without a file that has its place among those of the slide for
/// its width. `object` is the name of the embedded object that the picture stands for, which then has a
/// height too, and `words` is what somebody wrote about the picture.
pub(crate) fn mark(place: usize, object: Option<Element>, words: Option<String>) -> Element {
    let named = object.is_some();
    let mut own = object.unwrap_or_else(|| Element::Image(Image::default()));
    if let Element::Image(image) = &mut own {
        image.pixel_width = u32::try_from(place).ok();
        image.pixel_height = named.then_some(0);
        image.alt_text = image.alt_text.take().or(words);
    }
    own
}

/// A picture of a slide, and its place among those of the shapes of the slide if it is one of them.
type Own<'a> = (Option<u32>, &'a PptImage);

/// The pictures of each slide, and behind the last slide those of the masters.
#[derive(Default)]
pub(crate) struct Placed<'a>(Vec<Vec<Own<'a>>>);

impl Placed<'_> {
    /// Put the pictures of a slide to their [marks](mark), and those without one behind its text, before
    /// what stands for an embedded object. The name of an object stands before its picture if `apart`
    /// says so of it, or is its description. Gives the place of each picture among those of the shapes.
    pub(crate) fn put(
        &self,
        slide: usize,
        elements: &mut Vec<Element>,
        apart: impl Fn(&str) -> bool,
    ) -> Vec<Option<u32>> {
        let fill = |image: &mut Image, own: &PptImage| {
            image.data = Some(own.data.clone());
            image.format = ImageFormat::from_blip(&own.format);
        };
        let own = self.0.get(slide).map_or(&[][..], Vec::as_slice);
        // Those of the shapes stand before the others, in the order of their places.
        let named = own.partition_point(|own| own.0.is_some());
        let mut left = vec![true; own.len()];
        let mut places = Vec::with_capacity(elements.len() + own.len());
        for mut element in std::mem::take(elements) {
            let mut place = None;
            if let Element::Image(image) = &mut element
                && let Some(marked) = image.pixel_width.take_if(|_| image.data.is_none())
            {
                let found = own[..named].binary_search_by_key(&Some(marked), |own| own.0);
                let found = found.ok().filter(|&at| std::mem::take(&mut left[at]));
                if image.pixel_height.take().is_some()
                    && image.alt_text.as_deref().is_some_and(&apart)
                {
                    places.push(None);
                    elements.push(Element::Image(std::mem::take(image)));
                }
                if let Some(at) = found {
                    fill(image, own[at].1);
                    place = Some(marked);
                } else if image.alt_text.is_none() {
                    continue;
                }
            }
            places.push(place);
            elements.push(element);
        }
        let behind = (elements.iter().rev())
            .take_while(|element| matches!(element, Element::Image(_) | Element::Endnote(_)))
            .count();
        let start = elements.len() - behind;
        let own = || own.iter().zip(&left).filter(|own| *own.1).map(|own| own.0);
        places.splice(start..start, own().map(|own| own.0));
        let pictures = own().map(|(_, own)| {
            let mut image = Image::default();
            fill(&mut image, own);
            Element::Image(image)
        });
        elements.splice(start..start, pictures);
        places
    }
}

impl Shapes {
    /// The shapes of a deck. A file whose main stream cannot be read hides nothing that this can tell.
    /// Nothing else needs the pictures, which can be most of the file, so they are let go here.
    pub(crate) fn read(deck: Option<&mut DeckStreams>) -> Self {
        let Some(deck) = deck else {
            return Self::default();
        };
        let pics = std::mem::take(&mut deck.pics);
        let whole = (!deck.apart).then(|| unpacked(&pics)).flatten();
        let mut stored = Stored::read(&pics, deck.apart);
        let walked = stored.count;
        let current_user = deck.current_user.as_deref();
        let mut shapes = walk_with_pictures(&deck.main, &mut stored, current_user);
        shapes.own = extract_images(&stored.missed);
        for image in &mut shapes.own {
            image.index += walked;
        }
        (shapes.apart, shapes.whole, shapes.length) = (deck.apart, whole, pics.len());
        shapes
    }

    /// The pictures of the file that can be read.
    fn images<'a>(&'a self, deck: &'a PptDocument) -> impl Iterator<Item = &'a PptImage> {
        let shared = match &self.whole {
            Some(whole) => whole,
            None if self.apart => &[][..],
            None => deck.images(),
        };
        shared.iter().chain(&self.own)
    }

    /// The deck for office_oxide, which unpacks all pictures and copies each of them up to three times.
    /// Where they are read already, their stream is empty for it. Those of a deck without slides get a
    /// section there.
    pub(crate) fn without(&self, file: Bytes) -> Bare {
        let places = match self.whole.is_some() && !self.slides.is_empty() {
            true => lengths(&file, self.length),
            false => Vec::new(),
        };
        let file = Cursor::new(file);
        Bare { file, places }
    }

    /// The metafiles that some shape that shows them crops or draws at zero/sub-point size, or that
    /// no live visible slide/active master shape shows. `None` when drawing or persist structures
    /// were truncated so visibility/cropping cannot be ruled out.
    pub(crate) fn cut(&self, deck: Option<&PptDocument>) -> Option<Cut> {
        if !self.drawing_complete {
            return None;
        }
        let deck = deck?;
        let mut found = Cut::default();
        let (shown_slots, cropped_slots) = if self.has_bstore {
            let mut shown = HashSet::new();
            for &fbse_idx in &self.shown {
                if let Some(&slot) = self.bstore_live.get(&fbse_idx) {
                    shown.insert(slot);
                }
            }
            let mut cropped = HashMap::new();
            for (fbse_idx, &crop) in &self.cropped {
                for &slot in self.bstore_all.get(fbse_idx).into_iter().flatten() {
                    cut_off(&mut cropped, slot, crop);
                }
            }
            (shown, cropped)
        } else {
            (self.shown.clone(), self.cropped.clone())
        };
        for image in self.images(deck) {
            let crop = if shown_slots.contains(&image.index) {
                cropped_slots.get(&image.index).copied()
            } else {
                Some(None)
            };
            if let Some(crop) = crop
                && crate::pictures::may_say(&image.data)
            {
                found.add(doctwill_core::sha256(&image.data), crop);
            }
        }
        Some(found)
    }

    /// The picture that a number means, if the file says so for certain and it can be read.
    fn find<'a>(
        &self,
        number: usize,
        images: &HashMap<usize, &'a PptImage>,
    ) -> Option<&'a PptImage> {
        let slot = if self.has_bstore {
            // Older saves may have lists of their own, which must agree.
            let slots = self.bstore_all.get(&number)?;
            (slots.iter().all(|slot| slot == &slots[0])).then_some(slots[0])?
        } else {
            // Without a list the numbers mean nothing, but for a deck that no program saved.
            self.unsaved.then_some(number)?
        };
        images.get(&slot).copied()
    }

    /// Which pictures stand on which slide. What office_oxide placed is taken off, the pictures that
    /// the file hides are counted, and those that cannot be placed for certain are reported. A
    /// picture that no shape names was deleted, and nothing is said of it.
    pub(crate) fn place<'a>(
        &'a self,
        out: &mut Builder,
        deck: Option<&'a PptDocument>,
        sections: &mut Vec<Section>,
    ) -> Placed<'a> {
        let Some(deck) = deck else {
            return Placed::default();
        };
        for section in sections.iter_mut() {
            (section.elements).retain(|e| !matches!(e, Element::Image(i) if i.data.is_some()));
        }
        let refs = || deck.slides.iter().map(|slide| slide.image_refs.as_slice());
        // Whether the slides of the stream are those of the deck, one by one.
        let same = refs().len() == self.slides.len()
            && (refs().zip(&self.slides))
                .all(|(deck, own)| deck.iter().eq(own.iter().map(|named| &named.0)));
        let unseen: HashSet<usize> = self.named.difference(&self.shown).copied().collect();
        let masks = if same {
            let hide = |&(_, unit): &Named| unit.map(Hide::Unit);
            (self.slides.iter())
                .map(|slide| slide.iter().map(hide).collect())
                .collect()
        } else {
            self.masks(refs(), &unseen)
        };
        let mut hidden = 0;
        // The pictures of each slide, those of its shapes with their places.
        let mut numbers: Vec<Vec<(Option<u32>, usize)>> = Vec::new();
        for (index, (slide, mask)) in deck.slides.iter().zip(&masks).enumerate() {
            let (mut here, mut units) = (Vec::new(), HashSet::new());
            if slide.hidden {
                numbers.push(here);
                continue;
            }
            for (place, (&number, hide)) in (0..).zip(slide.image_refs.iter().zip(mask)) {
                match hide {
                    Some(Hide::Unit(unit)) => drop(units.insert(*unit)),
                    Some(Hide::Picture) => hidden += 1,
                    None => here.push((Some(place), number)),
                }
            }
            if same {
                let mut before = here.iter().map(|own| own.1).collect();
                once(&self.fills[index], &mut before, &mut here, &mut units);
            }
            hidden += units.len();
            numbers.push(here);
        }
        // What stands on a master is on every slide that follows it.
        let (mut here, mut units) = (Vec::new(), HashSet::new());
        let mut before = numbers.iter().flatten().map(|own| own.1).collect();
        once(&self.masters, &mut before, &mut here, &mut units);
        hidden += units.len();
        if !here.is_empty() && sections.len() == deck.slides.len() {
            sections.push(Section::default());
        }
        numbers.push(here);

        let images: HashMap<usize, &PptImage> = (self.images(deck))
            .map(|image| (image.index, image))
            .collect();
        let mut lost = HashSet::new();
        let mut find = |number| {
            let found = self.find(number, &images);
            if found.is_none() {
                lost.insert(number);
            }
            found
        };
        let placed: Vec<Vec<Own>> = (numbers.into_iter())
            .map(|numbers| {
                let numbers = numbers.into_iter();
                numbers
                    .filter_map(|(place, number)| Some((place, find(number)?)))
                    .collect()
            })
            .collect();
        let mut loose = 0;
        if !(same && self.drawing_complete) {
            // A shape that cannot be read may show a picture that no other shape shows.
            let unseen = (unseen.iter()).filter_map(|&number| self.find(number, &images));
            let told: HashSet<usize> = (placed.iter().flatten().map(|own| own.1).chain(unseen))
                .map(|image| image.index)
                .collect();
            loose = images.len() - told.len();
        }
        crate::visibility::left_out(out, "pictures", hidden);
        let said = |n: usize, one: &str, many: &str| match n {
            1 => format!("Left out a picture: {one}."),
            _ => format!("Left out {n} pictures: {many}."),
        };
        if !lost.is_empty() {
            out.field("incomplete", true);
            out.warn(said(
                lost.len(),
                "a shape names it, but it cannot be read",
                "shapes name them, but they cannot be read",
            ));
        }
        if loose > 0 {
            out.field("incomplete", true);
            out.warn(said(
                loose,
                "the file does not say for certain on which slide it stands",
                "the file does not say for certain on which slides they stand",
            ));
        }
        Placed(placed)
    }

    /// The slides of the stream with the same pictures as a slide of office_oxide are that slide, or
    /// copies of it that an earlier save left behind, or slides like it. A picture is taken off only
    /// where all of them hide it; where none has those pictures, only if no shape that shows names it.
    /// The mask depends on the pictures of a slide alone, so it is made once for each list of
    /// pictures: many slides with the same pictures cost no more than one each.
    fn masks<'a>(
        &self,
        decks: impl Iterator<Item = &'a [usize]>,
        unseen: &HashSet<usize>,
    ) -> Vec<Vec<Option<Hide>>> {
        let refs: Vec<Vec<usize>> = (self.slides.iter())
            .map(|slide| slide.iter().map(|&(index, _)| index).collect())
            .collect();
        let mut alike: HashMap<&[usize], Vec<usize>> = HashMap::new();
        for (at, key) in refs.iter().enumerate() {
            alike.entry(key.as_slice()).or_default().push(at);
        }
        let mut made: HashMap<&[usize], Vec<Option<Hide>>> = HashMap::new();
        decks
            .map(|deck| {
                (made.entry(deck))
                    .or_insert_with(|| {
                        let candidates = alike.get(deck).map(Vec::as_slice).unwrap_or_default();
                        self.mask(deck, candidates, unseen)
                    })
                    .clone()
            })
            .collect()
    }

    /// What hides each picture of a slide with these pictures, the slides of the stream that
    /// have them being `candidates`.
    fn mask(
        &self,
        deck: &[usize],
        candidates: &[usize],
        unseen: &HashSet<usize>,
    ) -> Vec<Option<Hide>> {
        let hide = |place: usize, index: usize| match candidates {
            [] => unseen.contains(&index).then_some(Hide::Picture),
            [first, ..] => (candidates.iter())
                .all(|&slide| {
                    #[cfg(test)]
                    LOOKED.set(LOOKED.get() + 1);
                    self.slides[slide][place].1.is_some()
                })
                .then(|| self.slides[*first][place].1.map(Hide::Unit))
                .flatten(),
        };
        (deck.iter().enumerate())
            .map(|(place, &index)| hide(place, index))
            .collect()
    }
}

/// Add to `here` each picture that is not among those `before`, and to `units` what hides one.
fn once(
    named: &[Named],
    before: &mut HashSet<usize>,
    here: &mut Vec<(Option<u32>, usize)>,
    units: &mut HashSet<usize>,
) {
    for &(number, hides) in named {
        match hides {
            Some(unit) => drop(units.insert(unit)),
            None if before.insert(number) => here.push((None, number)),
            None => {}
        }
    }
}

pub(crate) struct DeckStreams {
    pub(crate) main: Vec<u8>,
    pics: Vec<u8>,
    /// Whether office_oxide does not find these pictures.
    apart: bool,
    pub(crate) current_user: Option<Vec<u8>>,
}

impl DeckStreams {
    /// Whether `CurrentUserAtom.headerToken` says that the records are encrypted.
    pub(crate) fn encrypted(&self) -> bool {
        (self.current_user.iter()).any(|user| {
            user.get(2..4) == Some(&CURRENT_USER_ATOM.to_le_bytes())
                && user.get(12..16) == Some(&ENCRYPTED.to_le_bytes())
        })
    }
}

/// A file that shows zeros at the eight bytes from each of the `places` on, which go up.
pub(crate) struct Bare {
    file: Cursor<Bytes>,
    places: Vec<u64>,
}

impl Read for Bare {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let start = self.file.position();
        let count = self.file.read(out)?;
        let end = start + count as u64;
        let first = self.places.partition_point(|&place| place + 8 <= start);
        for &place in self.places[first..]
            .iter()
            .take_while(|&&place| place < end)
        {
            let zeros = place.max(start) - start..(place + 8).min(end) - start;
            out[zeros.start as usize..zeros.end as usize].fill(0);
        }
        Ok(count)
    }
}

impl Seek for Bare {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.file.seek(to)
    }
}

/// Where a compound file says that a `Pictures` stream has this length ([MS-CFB] 2.6.1). Many decks have old
/// copies of their directory in sectors that are free now, and nobody reads those.
fn lengths(file: &[u8], length: usize) -> Vec<u64> {
    const NAME: &[u8; 18] = b"P\0i\0c\0t\0u\0r\0e\0s\0\0\0";
    const LENGTH: usize = 120;
    let own = |entry: &[u8; 128]| {
        // The length of the name and the kind of the entry, a stream, stand behind the name.
        let stream = entry.starts_with(NAME) && entry[64..67] == [18, 0, 2];
        let size = entry[LENGTH..].first_chunk().copied();
        stream && size.map(u32::from_le_bytes) == u32::try_from(length).ok()
    };
    // Sectors begin at multiples of 512 bytes.
    let entries = file.as_chunks::<128>().0.iter().enumerate();
    let own = entries.filter(|(_, entry)| own(entry));
    own.map(|(at, _)| (at * 128 + LENGTH) as u64).collect()
}

/// Unpacks a zlib stream in one step into room of the size that the file gives. None if the stream is
/// damaged or longer, or if nothing packed like that is so much larger.
pub(crate) fn inflated(packed: &[u8], size: usize) -> Option<Vec<u8>> {
    let size = Some(size).filter(|&size| size <= packed.len().saturating_mul(1000))?;
    let mut out = vec![0; size];
    let mut inflate = libdeflater::Decompressor::new();
    let size = inflate.zlib_decompress(packed, &mut out).ok()?;
    out.truncate(size);
    Some(out)
}

/// All pictures of a `Pictures` stream with their places, as `office_oxide::cfb::blip` has them. None where
/// it would leave one out for a limit or for damage, and where that is not sure.
fn unpacked(pics: &[u8]) -> Option<Vec<PptImage>> {
    /// Far below what it unpacks for one deck.
    const MOST: usize = 64 << 20;
    /// Its header for a metafile, and where that says how the rest is packed ([MS-ODRAW] 2.2.31)
    const HEADER: usize = 34;
    const PACKED: usize = 32;
    let mut left = MOST;
    let mut picture =
        |instance: u16, kind: u16, body: &[u8]| -> Option<Option<(BlipFormat, Vec<u8>)>> {
            let format = match kind {
                0xF01A => BlipFormat::Emf,
                0xF01B => BlipFormat::Wmf,
                0xF01C => BlipFormat::Pict,
                0xF01D | 0xF02A => BlipFormat::Jpeg,
                0xF01E => BlipFormat::Png,
                0xF01F => BlipFormat::Dib,
                0xF029 => BlipFormat::Tiff,
                _ => return Some(None),
            };
            let digests = 16 * (1 + usize::from(instance & 1));
            let data = if matches!(kind, 0xF01A..=0xF01C) {
                let Some((header, data)) = body
                    .get(digests..)
                    .and_then(|own| own.split_at_checked(HEADER))
                else {
                    return Some(None);
                };
                match header[PACKED] {
                    0 => {
                        let size = u32::from_le_bytes(*header.first_chunk()?) as usize;
                        left = left.checked_sub(size)?;
                        inflated(data, size)?
                    }
                    0xFE => data.to_vec(),
                    _ => return Some(None),
                }
            } else {
                // A tag stands behind the digests.
                body.get(digests + 1..).unwrap_or_default().to_vec()
            };
            Some((!data.is_empty()).then_some((format, data)))
        };
    let (mut found, mut at, mut index) = (Vec::new(), 0, 0);
    while let Some((version, instance, kind, body, next)) = record(pics, at) {
        let own = match kind {
            // The entry of a list, which can hold its picture behind its name ([MS-ODRAW] 2.2.32)
            FBSE => {
                let name = body.get(33).filter(|_| body.len() >= 36);
                let inner = name.and_then(|&name| record(body, 36 + usize::from(name)));
                inner.map(|(_, instance, kind, body, _)| picture(instance, kind, body))
            }
            _ => Some(picture(instance, kind, body)),
        };
        let own = own.unwrap_or(Some(None))?;
        if own.is_none() && kind != FBSE && version == 0xF {
            at += 8;
            continue;
        }
        found.extend(own.map(|(format, data)| PptImage {
            format,
            data,
            index,
        }));
        index += 1;
        at = next;
    }
    Some(found)
}

/// The main stream, optional Pictures stream, and optional Current User stream of the deck. The second one
/// can be most of the file: it is empty here unless somebody wants the `pictures`.
pub(crate) fn streams(
    file: &mut CfbReader<impl Read + Seek>,
    pictures: bool,
) -> Option<DeckStreams> {
    if let Ok(main) = file.open_stream_by_path("PP97_DUALSTORAGE/PowerPoint Document") {
        let own = pictures.then(|| file.open_stream_by_path("PP97_DUALSTORAGE/Pictures").ok());
        let root = pictures.then(|| file.open_stream("Pictures").ok());
        let (own, root) = (own.flatten(), root.flatten());
        let apart = own.is_some() && own != root;
        let current_user = file
            .open_stream_by_path("PP97_DUALSTORAGE/Current User")
            .or_else(|_| file.open_stream("Current User"))
            .ok();
        return Some(DeckStreams {
            main,
            pics: own.or(root).unwrap_or_default(),
            apart,
            current_user,
        });
    }
    Some(DeckStreams {
        main: file.open_stream("PowerPoint Document").ok()?,
        pics: match pictures {
            true => file.open_stream("Pictures").unwrap_or_default(),
            false => Vec::new(),
        },
        apart: false,
        current_user: file.open_stream("Current User").ok(),
    })
}

/// The pictures of the `Pictures` stream.
#[derive(Default)]
struct Stored<'a> {
    pics: &'a [u8],
    /// The place of each record as office_oxide counts them
    /// (`office_oxide::cfb::blip::extract_blip_images`), by where it begins.
    slots: HashMap<usize, usize>,
    /// The pictures that entries of the list name and office_oxide does not come to, one behind the
    /// other. Their places follow those of the others.
    missed: Vec<u8>,
    /// How many records have a place.
    count: usize,
}

impl<'a> Stored<'a> {
    fn read(pics: &'a [u8], apart: bool) -> Self {
        let mut stored = Self {
            pics,
            ..Self::default()
        };
        let mut pos = 0;
        while !apart && let Some((version, _, kind, body, next)) = record(pics, pos) {
            // A picture has a digest and a tag at least.
            if PICTURES.contains(&kind) && body.len() > 16 {
                stored.slots.insert(pos, stored.count);
            } else if version == 0xF && kind != FBSE {
                pos += 8;
                continue;
            }
            stored.count += 1;
            pos = next;
        }
        stored
    }

    /// The place of the picture that an entry of the list names: a picture begins there, and it has
    /// the size or the digest that the entry says.
    fn slot(&mut self, offset: u32, size: u32, digest: &[u8]) -> Option<usize> {
        let offset = offset as usize;
        let (_, instance, _, body, next) =
            record(self.pics, offset).filter(|record| PICTURES.contains(&record.2))?;
        // A picture that was made smaller has the digest of the first one, too.
        let mut digests = (body.as_chunks::<16>().0.iter()).take(1 + usize::from(instance & 1));
        if next - offset != size as usize && !digests.any(|own| own == digest) {
            return None;
        }
        if let Some(&slot) = self.slots.get(&offset) {
            return Some(slot);
        }
        // Pictures that lie in one another are not read again and again.
        let bytes = &self.pics[offset..next];
        if self.missed.len() + bytes.len() > self.pics.len() {
            return None;
        }
        self.missed.extend_from_slice(bytes);
        self.slots.insert(offset, self.count);
        self.count += 1;
        Some(self.count - 1)
    }
}

/// A record: its version, instance, type and body, and where the next one begins. A body that
/// claims more than its container holds ends with it, as office_oxide reads it.
pub(crate) fn record(data: &[u8], at: usize) -> Option<(u16, u16, u16, &[u8], usize)> {
    let head = data.get(at..at.checked_add(8)?)?;
    let word = u16::from_le_bytes([head[0], head[1]]);
    let kind = u16::from_le_bytes([head[2], head[3]]);
    let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    let end = (at + 8).saturating_add(length).min(data.len());
    Some((word & 0xF, word >> 4, kind, &data[at + 8..end], end))
}

pub(crate) fn records(data: &[u8]) -> impl Iterator<Item = (u16, u16, u16, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let (version, instance, kind, body, next) = record(data, at)?;
        at = next;
        Some((version, instance, kind, body))
    })
}

/// Whether a record holds properties of a shape. Every reader of a shape asks each of its records.
#[inline]
pub(crate) fn is_table(kind: u16) -> bool {
    matches!(kind, PRIMARY | SECONDARY | TERTIARY)
}

/// The property tables of a shape.
pub(crate) fn tables(shape: &[u8]) -> impl Iterator<Item = (u16, u16, u16, &[u8])> {
    records(shape).filter(|record| is_table(record.2))
}

/// The entries of property tables: the property, whether its value stands elsewhere, the value.
pub(crate) fn properties<'a>(
    tables: impl Iterator<Item = (u16, u16, u16, &'a [u8])>,
) -> impl Iterator<Item = (u16, bool, u32)> {
    tables.flat_map(|(_, instance, _, data)| {
        (data.as_chunks::<6>().0.iter().take(usize::from(instance))).map(|entry| {
            let id = u16::from_le_bytes([entry[0], entry[1]]);
            let value = u32::from_le_bytes([entry[2], entry[3], entry[4], entry[5]]);
            (id & 0x3FFF, id & 0x8000 != 0, value)
        })
    })
}

/// What a shape says of itself: the pictures it names, whether its own flags hide it, and whether
/// it is the shape of a group.
pub(crate) fn shape(body: &[u8]) -> (Vec<usize>, bool, bool) {
    let kind = (records(body).find(|record| record.2 == FSP))
        .and_then(|record| record.3.get(4).copied())
        .unwrap_or_default();
    let tables = tables(body);
    let (mut pictures, mut hidden) = (Vec::new(), false);
    for (property, complex, value) in properties(tables) {
        if [PIB, FILL].contains(&property) && !complex && value != 0 {
            pictures.push(value as usize - 1);
        } else if property == FLAGS && !complex && value & USES_HIDDEN != 0 {
            // A later table without that bit leaves the word of an earlier one.
            hidden = value & HIDDEN == HIDDEN;
        }
    }
    (pictures, hidden || kind & DELETED != 0, kind & 1 == 1)
}

/// The picture that office_oxide puts on the slide of a shape: the first `pib` of its first
/// primary table, counted from one.
pub(crate) fn pib(body: &[u8]) -> Option<usize> {
    let table = records(body).find(|record| record.2 == PRIMARY);
    let (_, _, value) =
        properties(table.into_iter()).find(|&(id, complex, _)| id == PIB && !complex)?;
    (value as usize).checked_sub(1)
}

/// What somebody wrote about a shape ([MS-ODRAW] 2.3.4.17, `wzDescription`).
pub(crate) fn description(body: &[u8]) -> Option<String> {
    const DESCRIPTION: u16 = 0x0381;
    let mut tables = tables(body);
    tables.find_map(|(version, count, kind, data)| {
        // What a complex property holds stands behind all entries of its table, in their order.
        let mut held = data.get(6 * usize::from(count)..)?;
        let entries = properties(std::iter::once((version, count, kind, data)));
        for (id, _, length) in entries.filter(|own| own.1) {
            let (own, rest) = held.split_at_checked(length as usize)?;
            if id == DESCRIPTION {
                let units = own.as_chunks::<2>().0.iter();
                let units: Vec<u16> = units.map(|unit| u16::from_le_bytes(*unit)).collect();
                let words = String::from_utf16_lossy(&units);
                return Some(words.trim_end_matches('\0').to_owned());
            }
            held = rest;
        }
        None
    })
}

/// The picture that fills a shape, counted from one, and whether the shape is the background of its
/// slide. Patterns are none.
pub(crate) fn fill(body: &[u8]) -> Option<(usize, bool)> {
    let flags = (records(body).find(|record| record.2 == FSP))
        .and_then(|record| record.3.get(4..6))
        .unwrap_or(&[0, 0]);
    let tables = tables(body);
    let (mut picture, mut kind, mut filled) = (0, 0, true);
    for (property, complex, value) in properties(tables) {
        match property {
            FILL if !complex => picture = value as usize,
            FILL_TYPE if !complex => kind = value,
            FILL_FLAGS if !complex && value & USES_FILLED != 0 => filled = value & FILLED != 0,
            _ => {}
        }
    }
    let shows = filled && PICTURE_FILLS.contains(&kind) && flags[0] & 1 == 0;
    let picture = picture.checked_sub(1).filter(|_| shows)?;
    Some((picture, flags[1] & BACKGROUND != 0))
}

/// Whether a shape hides what stands wholly behind it, by a picture or by its fill. One that does not say
/// whether it is filled counts as such, unless it is `held` by a place of the master.
pub(crate) fn covers(body: &[u8], held: bool) -> bool {
    let tables = tables(body);
    let (mut filled, mut opaque, mut picture) = (!held, true, false);
    for (property, complex, value) in properties(tables) {
        match property {
            PIB if !complex => picture |= value != 0,
            FILL_OPACITY if !complex => opaque = value >= OPAQUE,
            FILL_FLAGS if !complex && value & USES_FILLED != 0 => filled = value & FILLED != 0,
            _ => {}
        }
    }
    filled && opaque || picture
}

/// Whether a slide is hidden, as its `SlideShowSlideInfoAtom` says ([MS-PPT] 2.13.24).
fn slide_hidden(body: &[u8]) -> bool {
    records(body)
        .find_map(|(_, _, kind, data)| (kind == SLIDE_SHOW_INFO).then(|| data.get(10)).flatten())
        .is_some_and(|flags| flags & 0x04 != 0)
}

/// The records of a shape, and those behind them that are none of it: a shape holds no other, so where
/// the length of one is damaged its neighbours seem to stand in it.
fn apart(shape: &[u8]) -> (&[u8], &[u8]) {
    let mut at = 0;
    while let Some((_, _, kind, _, next)) = record(shape, at) {
        if matches!(kind, SHAPE | GROUP) {
            return shape.split_at(at);
        }
        at = next;
    }
    (shape, &[])
}

/// Whether the shape of a group, its first shape, hides it.
fn group_hidden(body: &[u8]) -> bool {
    records(body)
        .find(|record| record.2 == SHAPE)
        .is_some_and(|record| matches!(shape(record.3), (_, true, true)))
}

/// What a shape cuts off its picture on any edge ([MS-ODRAW] §2.3.23.1–4). `None` inside when
/// the shape is no plain frame of a picture, which may hide more.
fn shape_crop(body: &[u8]) -> Option<Option<Crop>> {
    let tables = tables(body);
    let mut crop = Crop::default();
    for (property, complex, value) in properties(tables) {
        if (CROP_TOP..=CROP_RIGHT).contains(&property) && !complex && (value as i32) > 0 {
            // Top, bottom, left, right, in parts of 65536.
            let side = &mut crop[[1, 3, 0, 2][usize::from(property - CROP_TOP)]];
            *side = side.max(value as i32 as f32 / 65536.);
        }
    }
    if crop == Crop::default() {
        return None;
    }
    let frame = records(body).any(|record| record.2 == FSP && record.1 == PICTURE_FRAME);
    Some(frame.then_some(crop))
}

/// Whether a shape cuts anything off its picture.
pub(crate) fn shape_cropped(body: &[u8]) -> bool {
    shape_crop(body).is_some()
}

/// One more shape cuts a picture.
fn cut_off(pictures: &mut HashMap<usize, Option<Crop>>, picture: usize, crop: Option<Crop>) {
    (pictures.entry(picture).and_modify(|c| *c = both(*c, crop))).or_insert(crop);
}

/// The sides of a shape on its slide from its anchor: left, top, right and bottom. The short form holds
/// 16 bits for each. LibreOffice writes it for every group and cuts what is larger, as for a table that
/// is higher than seven slides. Then the `space` in which the members of the group count tells its size.
pub(crate) fn sides_on_slide(anchor: &[u8], space: Option<&[u8]>) -> Option<[i32; 4]> {
    let long = |data: &[u8], at: usize| {
        let four = data.get(4 * at..4 * at + 4)?;
        Some(i32::from_le_bytes(four.try_into().ok()?))
    };
    if anchor.len() >= 16 {
        return Some([
            long(anchor, 1)?,
            long(anchor, 0)?,
            long(anchor, 2)?,
            long(anchor, 3)?,
        ]);
    }
    let short = |at: usize| {
        let two = anchor.get(2 * at..2 * at + 2)?;
        Some(i16::from_le_bytes(two.try_into().ok()?))
    };
    let end = |from: i16, to: i16, axis: usize| {
        let own = space.and_then(|space| long(space, axis + 2)?.checked_sub(long(space, axis)?));
        // The two differ by a unit or so: 8 of them are a point.
        let off = |own: i32| (own as i16).wrapping_sub(to.wrapping_sub(from));
        let own = own.filter(|&own| own > i16::MAX.into() && off(own).unsigned_abs() <= 8);
        own.map_or(to.into(), |own| i32::from(from).saturating_add(own))
    };
    let [top, left, right, bottom] = [short(0)?, short(1)?, short(2)?, short(3)?];
    Some([
        left.into(),
        top.into(),
        end(left, right, 0),
        end(top, bottom, 1),
    ])
}

/// Whether a non-patriarch shape's anchor has zero, negative, or sub-point (< 1 pt = 8 master units) width or height.
pub(crate) fn shape_zero_size(body: &[u8]) -> bool {
    let patriarch = records(body)
        .find(|record| record.2 == FSP)
        .and_then(|record| record.3.get(4).copied())
        .is_some_and(|flags| flags & PATRIARCH != 0);
    if patriarch {
        return false;
    }
    for (_, _, kind, data) in records(body) {
        match kind {
            CHILD_ANCHOR if data.len() == 16 => {
                let left = i32::from_le_bytes(data[0..4].try_into().unwrap());
                let top = i32::from_le_bytes(data[4..8].try_into().unwrap());
                let right = i32::from_le_bytes(data[8..12].try_into().unwrap());
                let bottom = i32::from_le_bytes(data[12..16].try_into().unwrap());
                if right <= left || bottom <= top {
                    return true;
                }
            }
            CLIENT_ANCHOR if matches!(data.len(), 8 | 16) => {
                let space = records(body).find(|record| record.2 == GROUP_SPACE);
                let sides = sides_on_slide(data, space.map(|record| record.3));
                if let Some([left, top, right, bottom]) = sides
                    && (right.saturating_sub(left) < 8 || bottom.saturating_sub(top) < 8)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether a shape carries a `ClientAnchor` (`0xF010`) or `ChildAnchor` (`0xF00F`).
fn shape_has_anchor(body: &[u8]) -> bool {
    records(body).any(|record| matches!(record.2, CHILD_ANCHOR | CLIENT_ANCHOR))
}

/// Whether the shape of a group draws the group at zero width or height.
fn group_zero_size(body: &[u8]) -> bool {
    records(body)
        .find(|record| record.2 == SHAPE)
        .is_some_and(|record| shape_zero_size(record.3))
}

/// `masterIdRef` that a slide or title master follows for `what`: its shapes or its background.
/// `[MS-PPT] §2.5.2`: `geom`(4)@0, `rgPlaceholderTypes`(8)@4, `masterIdRef`(4)@12, `notesIdRef`(4)@16, `slideFlags`(2)@20.
pub(crate) fn slide_master_ref(body: &[u8], what: u16) -> Option<u32> {
    let (_, _, _, data) = records(body).find(|r| r.2 == SLIDE_ATOM)?;
    if data.len() < 22 {
        return None;
    }
    let master_id = u32::from_le_bytes(data[12..16].try_into().ok()?);
    let flags = u16::from_le_bytes(data[20..22].try_into().ok()?);
    (flags & what != 0 && master_id != 0).then_some(master_id)
}

fn user_edit_at(stream: &[u8], off: usize) -> Option<(u32, u32, u32)> {
    let (ver, _, kind, body, next) = record(stream, off)?;
    let declared = u32::from_le_bytes(stream.get(off + 4..off + 8)?.try_into().ok()?) as usize;
    if kind != USER_EDIT_ATOM || ver == 0xF || off + 8 + declared > stream.len() || next <= off {
        return None;
    }
    if body.len() < 20 {
        return None;
    }
    let last_edit = u32::from_le_bytes(body[8..12].try_into().ok()?);
    let persist_off = u32::from_le_bytes(body[12..16].try_into().ok()?);
    let doc_pid = u32::from_le_bytes(body[16..20].try_into().ok()?);
    Some((last_edit, persist_off, doc_pid))
}

fn current_user_edit_offset(current_user: &[u8]) -> Option<usize> {
    let (ver, _, kind, body, _) = record(current_user, 0)?;
    if kind != CURRENT_USER_ATOM || ver == 0xF || body.len() < 12 {
        return None;
    }
    Some(u32::from_le_bytes(body[8..12].try_into().ok()?) as usize)
}

fn find_latest_user_edit(stream: &[u8]) -> Option<usize> {
    let mut at = 0usize;
    let mut latest = None;
    while let Some((ver, _, kind, _, next)) = record(stream, at) {
        if kind == USER_EDIT_ATOM && ver != 0xF {
            latest = Some(at);
        }
        if next <= at {
            break;
        }
        at = next;
    }
    latest
}

/// Resolve `[MS-PPT] §2.1.2` PersistDirectory from `Current User` / `UserEditAtom` chain.
/// Returns `Some((persist_map, doc_pid, chain_complete))`, or `None` when no `UserEditAtom` exists.
fn parse_persist_dir(
    stream: &[u8],
    current_user: Option<&[u8]>,
) -> Option<(HashMap<u32, usize>, u32, bool)> {
    let start = current_user
        .and_then(current_user_edit_offset)
        .filter(|&off| user_edit_at(stream, off).is_some())
        .or_else(|| find_latest_user_edit(stream))?;
    let mut map = HashMap::new();
    let mut seen = HashSet::new();
    let mut doc_pid = None;
    let mut cur = Some(start);
    let mut complete = true;
    for _ in 0..MAX_EDIT_CHAIN {
        let Some(off) = cur else {
            break;
        };
        if !seen.insert(off) {
            complete = false;
            break;
        }
        let Some((last_edit, persist_off, dpid)) = user_edit_at(stream, off) else {
            complete = false;
            break;
        };
        if doc_pid.is_none() {
            doc_pid = Some(dpid);
        }
        let p_off = persist_off as usize;
        let Some((ver, _, kind, body, _)) = record(stream, p_off) else {
            complete = false;
            break;
        };
        let declared = stream
            .get(p_off + 4..p_off + 8)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map(u32::from_le_bytes)
            .unwrap_or(u32::MAX) as usize;
        if kind != PERSIST_DIRECTORY_ATOM || ver == 0xF || p_off + 8 + declared > stream.len() {
            complete = false;
            break;
        }
        let mut pos = 0usize;
        while pos + 4 <= body.len() {
            let word = u32::from_le_bytes(body[pos..pos + 4].try_into().unwrap());
            let pid = word & 0x000F_FFFF;
            let count = (word >> 20) as usize;
            pos += 4;
            for i in 0..count {
                let Some(chunk) = body.get(pos..pos + 4) else {
                    complete = false;
                    break;
                };
                let entry_off = u32::from_le_bytes(chunk.try_into().unwrap()) as usize;
                map.entry(pid.wrapping_add(i as u32)).or_insert(entry_off);
                pos += 4;
            }
        }
        cur = (last_edit != 0).then_some(last_edit as usize);
    }
    Some((map, doc_pid.unwrap_or(1), complete))
}

fn parse_bstore(shapes: &mut Shapes, body: &[u8], stored: &mut Stored) {
    shapes.has_bstore = true;
    let mut live = HashMap::new();
    let mut at = 0usize;
    let mut fbse_idx = 0usize;
    while at < body.len() {
        let Some(head) = body.get(at..at + 8) else {
            shapes.drawing_complete = false;
            break;
        };
        let rec_type = u16::from_le_bytes([head[2], head[3]]);
        let rec_len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let Some(end) = (at + 8)
            .checked_add(rec_len)
            .filter(|&end| end <= body.len())
        else {
            shapes.drawing_complete = false;
            break;
        };
        let entry = &body[at + 8..end];
        if rec_type == FBSE {
            if entry.len() >= 36 {
                let size = u32::from_le_bytes([entry[20], entry[21], entry[22], entry[23]]);
                let fo_delay = u32::from_le_bytes([entry[28], entry[29], entry[30], entry[31]]);
                if size > 0
                    && let Some(slot) = stored.slot(fo_delay, size, &entry[2..18])
                {
                    live.insert(fbse_idx, slot);
                    shapes.bstore_all.entry(fbse_idx).or_default().push(slot);
                }
            }
            fbse_idx += 1;
        }
        at = end;
    }
    shapes.bstore_live = live;
}

/// The version, type and body of a record that the persist directory names, and whether the stream
/// ends before it does.
fn named_record(stream: &[u8], off: usize) -> Option<(u16, u16, &[u8], bool)> {
    let (version, _, kind, body, _) = record(stream, off)?;
    let length = u32::from_le_bytes(stream[off + 4..off + 8].try_into().ok()?);
    Some((version, kind, body, length as usize != body.len()))
}

struct Frame<'a> {
    data: &'a [u8],
    /// Where the data stand in the stream.
    base: usize,
    at: usize,
    /// The group that hides its words: a hidden one, or one whose flags cannot be read.
    covers: Option<usize>,
    /// The group that stands beside the slide with its words.
    aside: Option<usize>,
    /// The hidden group or slide that hides what it holds.
    hidden: Option<usize>,
    /// The slide it stands on, by its place among the slides of the stream.
    slide: Option<usize>,
    /// Whether an enclosing group draws at zero size.
    zero_size: bool,
    /// Whether this container holds drawing shapes whose truncation must fail closed.
    drawing: bool,
    /// Whether visible shapes inside this container may enter `shapes.shown`.
    allow_shown: bool,
}

struct WalkCtx<'a> {
    /// A page of notes in the last save, not a master or an earlier version.
    notes: bool,
    hidden: Option<usize>,
    slide: Option<usize>,
    drawing: bool,
    allow_shown: bool,
    /// A slide, master or notes page, if its dimensions are known.
    page: Option<Page<'a>>,
}

fn walk_container(
    shapes: &mut Shapes,
    units: &mut usize,
    stored: &mut Stored,
    data: &[u8],
    base: usize,
    ctx: WalkCtx<'_>,
) {
    let page = ctx.page.as_ref();
    let mut stack = vec![Frame {
        data,
        base,
        at: 0,
        covers: None,
        aside: None,
        hidden: ctx.hidden,
        slide: ctx.slide,
        zero_size: false,
        drawing: ctx.drawing,
        allow_shown: ctx.allow_shown,
    }];
    while let Some(top) = stack.last_mut() {
        let Some((version, _, kind, body, next)) = record(top.data, top.at) else {
            if top.drawing && top.at < top.data.len() {
                shapes.drawing_complete = false;
            }
            stack.pop();
            continue;
        };
        let declared = u32::from_le_bytes([
            top.data[top.at + 4],
            top.data[top.at + 5],
            top.data[top.at + 6],
            top.data[top.at + 7],
        ]) as usize;
        let cut = declared != body.len();
        if top.drawing && cut {
            shapes.drawing_complete = false;
        }
        let own_range = top.base + top.at..top.base + next;
        let (base, mut covers, mut aside) = (own_range.start + 8, top.covers, top.aside);
        top.at = next;
        let (hidden, slide, zero_size, drawing, allow_shown) = (
            top.hidden,
            top.slide,
            top.zero_size,
            top.drawing,
            top.allow_shown,
        );
        let (hidden, slide, zero_size, drawing, allow_shown) = match kind {
            BSTORE => {
                parse_bstore(shapes, body, stored);
                continue;
            }
            SLIDE => {
                shapes.slides.push(Vec::new());
                shapes.fills.push(Vec::new());
                shapes.ground = slide_master_ref(body, MASTER_BACKGROUND).is_none();
                let hides = slide_hidden(body).then_some(SLIDE_HIDES);
                let next_hidden = hidden.or(hides);
                (
                    next_hidden,
                    Some(shapes.slides.len() - 1),
                    false,
                    true,
                    next_hidden.is_none(),
                )
            }
            NOTES | HANDOUT => (Some(SLIDE_HIDES), None, false, true, false),
            DRAWING | DG_CONTAINER => (hidden, slide, zero_size, true, allow_shown),
            GROUP => {
                let own = group_hidden(body);
                let zero = zero_size || group_zero_size(body);
                let hides = hidden.or_else(|| own.then(|| unit(units)));
                let head = records(body).find(|record| record.2 == SHAPE);
                let unread = head
                    .is_some_and(|record| !whole(apart(record.3).0))
                    .then_some(UNREAD);
                covers = covers.or(if own { hides } else { unread });
                if aside.is_none() {
                    let beside = |page: &Page<'_>| head.is_some_and(|head| page.beside(head.3));
                    aside = page.is_some_and(beside).then(|| unit(units));
                }
                (hides, slide, zero, true, allow_shown)
            }
            SHAPE => {
                let (body, neighbours) = apart(body);
                let (pictures, own, _) = shape(body);
                let hides = hidden.or_else(|| own.then(|| unit(units)));
                let cut = cut && neighbours.is_empty();
                let unread = (cut || !whole(body)).then_some(UNREAD);
                let mut covered = covers.or(if own { hides } else { unread });
                // An object beside the slide keeps its sign.
                if covered.is_none() && hidden.is_none() && worded(body) {
                    let beside = |page: &Page<'_>| page.beside(body);
                    let own = || page.is_some_and(beside).then(|| unit(units));
                    covered = aside.or_else(own);
                }
                if let Some(unit) = covered {
                    let place = match (allow_shown && hidden != Some(SLIDE_HIDES), slide) {
                        (true, Some(_)) => Place::Slide,
                        (true, None) => Place::Master,
                        _ => Place::Aside,
                    };
                    (shapes.covered).hide(body, base, unit, covers.is_some(), place);
                } else if ctx.notes {
                    shapes.covered.note(body, base, page);
                }
                let none = zero_size || !shape_has_anchor(body) || shape_zero_size(body);
                let crop = if none { Some(None) } else { shape_crop(body) };
                let shows = allow_shown && hides.is_none();
                for picture in pictures {
                    shapes.named.insert(picture);
                    if shows {
                        shapes.shown.insert(picture);
                    }
                    // A hidden slide, or an old version of one, takes nothing from the others.
                    if let Some(crop) = crop.filter(|_| shows) {
                        cut_off(&mut shapes.cropped, picture, crop);
                    }
                }
                let fill = fill(body).and_then(|(picture, ground)| match ground {
                    true => shapes.ground.then_some((picture, None)),
                    false => (allow_shown && !none).then_some((picture, hides)),
                });
                let picture = pib(body).map(|picture| (picture, hides));
                if let Some(slide) = slide {
                    shapes.slides[slide].extend(picture);
                    shapes.fills[slide].extend(fill);
                } else {
                    let picture = picture.filter(|_| allow_shown);
                    shapes.masters.extend(picture.into_iter().chain(fill));
                }
                if !neighbours.is_empty() {
                    stack.push(Frame {
                        data: neighbours,
                        base: base + body.len(),
                        at: 0,
                        covers,
                        aside,
                        hidden,
                        slide,
                        zero_size,
                        drawing,
                        allow_shown,
                    });
                }
                continue;
            }
            _ if version == 0xF => (hidden, slide, zero_size, drawing, allow_shown),
            COLOR_SCHEME if slide.is_some() && !body.is_empty() => {
                shapes.covered.scheme.get_or_insert(own_range);
                continue;
            }
            _ => continue,
        };
        stack.push(Frame {
            data: body,
            base,
            at: 0,
            covers,
            aside,
            hidden,
            slide,
            zero_size,
            drawing,
            allow_shown,
        });
    }
}

/// Each record is read once, however deep it stands. Slides, groups and shapes are known by their
/// type, and other records are opened when they hold records, as office_oxide walks them.
#[cfg(test)]
fn walk(stream: &[u8]) -> Shapes {
    walk_with_pictures(stream, &mut Stored::default(), None)
}

/// Several master IDs in a damaged directory can resolve to one and
/// the same stored master. The shared reader revisits all its shapes
/// for every ID. Use the first ID only when all mappings are unambiguous
/// and no entry supplies a separate outline.
fn master_aliases(
    entries: &[(u32, u32)],
    place: impl Fn(u32) -> Option<usize>,
) -> HashMap<u32, u32> {
    let (mut names, mut original, mut aliases) = (HashMap::new(), HashMap::new(), HashMap::new());
    for &(pid, id) in entries {
        let Some(offset) = place(pid) else {
            return HashMap::new();
        };
        if id == 0
            || names
                .insert(id, offset)
                .is_some_and(|before| before != offset)
        {
            return HashMap::new();
        }
        let first = *original.entry(offset).or_insert(id);
        if first != id {
            aliases.insert(id, first);
        }
    }
    aliases
}

/// Record the location of a reference for the existing private reader
/// copy. No record is moved, and every visibility flag stays in place.
fn point_to_master(covered: &mut Covered, aliases: &HashMap<u32, u32>, body: &[u8], base: usize) {
    if aliases.is_empty() {
        return;
    }
    let mut at = 0;
    while let Some((_, _, kind, atom, end)) = record(body, at) {
        if kind == SLIDE_ATOM {
            if atom.len() >= 22
                && let Some(first) = read_u32(atom, 12).and_then(|id| aliases.get(&id)).copied()
            {
                covered.masters.push((base + at + 8 + 12, first));
            }
            return;
        }
        at = end;
    }
}

fn walk_with_pictures(stream: &[u8], stored: &mut Stored, current_user: Option<&[u8]>) -> Shapes {
    let mut shapes = Shapes {
        drawing_complete: true,
        ..Shapes::default()
    };
    let mut units = 0;

    let directory = parse_persist_dir(stream, current_user);
    let saved = current_user.is_some() || directory.is_some();
    shapes.unsaved = !saved;
    if let Some((persist, doc_pid, chain_ok)) = directory
        && let Some(&doc_off) = persist.get(&doc_pid)
        && let Some((0xF, DOCUMENT, doc_body, cut)) = named_record(stream, doc_off)
    {
        shapes.drawing_complete = chain_ok && !cut;
        // The slides, and whether the outline has a text of each.
        let mut live_slides: Vec<(u32, bool)> = Vec::new();
        let mut live_masters: Vec<(u32, u32)> = Vec::new();
        let mut separate = false;
        let mut live_notes: Vec<u32> = Vec::new();

        // Walk DocumentContainer for DrawingGroup->BStoreContainer and SlideListWithText lists.
        let mut doc_stack = vec![doc_body];
        while let Some(buf) = doc_stack.pop() {
            for (cver, cinst, ckind, cbody) in records(buf) {
                match ckind {
                    BSTORE => parse_bstore(&mut shapes, cbody, stored),
                    SLIDE_LIST_WITH_TEXT => {
                        for (_, _, rkind, rbody) in records(cbody) {
                            separate |= cinst == 1
                                && (rkind != SLIDE_PERSIST_ATOM
                                    || rbody.len() != 20
                                    || rbody.get(8..12) != Some(&[0; 4]));
                            if matches!(rkind, TEXT_CHARS | TEXT_BYTES)
                                && cinst == 0
                                && let Some((_, outline)) = live_slides.last_mut()
                            {
                                *outline |= !rbody.is_empty();
                            }
                            if rkind == SLIDE_PERSIST_ATOM && rbody.len() >= 16 {
                                let pid = u32::from_le_bytes(rbody[0..4].try_into().unwrap());
                                let sid = u32::from_le_bytes(rbody[12..16].try_into().unwrap());
                                match cinst {
                                    0 => live_slides.push((pid, false)),
                                    1 => live_masters.push((pid, sid)),
                                    2 => live_notes.push(pid),
                                    _ => {}
                                }
                            }
                        }
                    }
                    _ if cver == 0xF => doc_stack.push(cbody),
                    _ => {}
                }
            }
        }

        // The parts of a deck stand apart. One that begins within another is left out, as office_oxide
        // does it, so that nothing is read again for each of many.
        let pids = live_slides.iter().map(|entry| entry.0);
        let pids = pids.chain(live_masters.iter().map(|entry| entry.0));
        let mut parts: Vec<(usize, usize)> = (pids.chain(live_notes.iter().copied()))
            .filter_map(|pid| {
                let &off = persist.get(&pid)?;
                Some((off, off + 8 + named_record(stream, off)?.2.len()))
            })
            .collect();
        parts.sort_unstable_by_key(|&(from, to)| (from, Reverse(to)));
        parts.dedup_by_key(|part| part.0);
        let (named, mut end) = (parts.len(), 0);
        parts.retain(|&(from, to)| {
            let apart = from >= end;
            end = if apart { to } else { end };
            apart
        });
        let part = |pid: u32| {
            let &off = persist.get(&pid)?;
            parts.binary_search_by_key(&off, |part| part.0).ok()?;
            Some((off, named_record(stream, off)?))
        };

        let atom = records(doc_body).find(|record| record.2 == DOCUMENT_ATOM);
        let size = atom.and_then(|atom| Some([read_i32(atom.3, 0)?, read_i32(atom.3, 4)?]));
        let size = size.filter(|size| size.iter().all(|side| *side > 0));

        let aliases = if chain_ok
            && !cut
            && !separate
            && live_masters.len() > 1
            && parts.len() == named
            && named < live_slides.len() + live_masters.len() + live_notes.len()
            && current_user.is_some_and(|user| {
                user.get(12..16) != Some(&ENCRYPTED.to_le_bytes())
                    && current_user_edit_offset(user)
                        .and_then(|at| user_edit_at(stream, at))
                        .is_some()
            })
            && parts
                .iter()
                .all(|&(from, to)| to <= doc_off || from >= doc_off + 8 + doc_body.len())
        {
            // A title master has the same record type as a slide.
            // Do not recycle a live slide or notes page as a master.
            let mut occupied = HashSet::from([doc_off]);
            let mut pages = live_slides
                .iter()
                .map(|&(pid, _)| (pid, SLIDE))
                .chain(live_notes.iter().map(|&pid| (pid, NOTES)));
            let complete = pages.all(|(pid,kind)| {
                matches!(part(pid), Some((at,(0xF,found,_,false))) if found == kind && occupied.insert(at))
            });
            if complete {
                master_aliases(&live_masters, |pid| match part(pid)? {
                    (at, (0xF, MAIN_MASTER | SLIDE, _, false)) if !occupied.contains(&at) => {
                        Some(at)
                    }
                    _ => None,
                })
            } else {
                HashMap::new()
            }
        } else {
            HashMap::new()
        };
        let master = |id| aliases.get(&id).copied().unwrap_or(id);
        let mut live_offsets = HashSet::new();
        live_offsets.insert(doc_off);
        // The masters whose shapes a slide shows, and those whose background.
        let (mut active_masters, mut grounds) = (HashSet::new(), HashSet::new());

        // 1. Live slides (SlideListWithText instance 0).
        shapes.covered.complete = !live_slides.is_empty() && parts.len() == named;
        for &(pid, outline) in &live_slides {
            let Some((off, (0xF, SLIDE, sbody, cut))) = part(pid) else {
                shapes.drawing_complete = false;
                shapes.covered.complete = false;
                continue;
            };
            // An entry that names the slide of an earlier one is none: office_oxide leaves it out.
            if !live_offsets.insert(off) {
                continue;
            }
            shapes.drawing_complete &= !cut;
            shapes.covered.spoken = shapes.covered.spoken || speaks(sbody, outline);
            shapes.slides.push(Vec::new());
            shapes.fills.push(Vec::new());
            let idx = shapes.slides.len() - 1;
            let hides = slide_hidden(sbody).then_some(SLIDE_HIDES);
            point_to_master(&mut shapes.covered, &aliases, sbody, off + 8);
            let ground = slide_master_ref(sbody, MASTER_BACKGROUND).map(master);
            shapes.ground = ground.is_none();
            if hides.is_none() {
                active_masters.extend(slide_master_ref(sbody, MASTER_OBJECTS).map(master));
                grounds.extend(ground);
            }
            walk_container(
                &mut shapes,
                &mut units,
                stored,
                sbody,
                off + 8,
                WalkCtx {
                    notes: false,
                    hidden: hides,
                    slide: Some(idx),
                    drawing: true,
                    allow_shown: true,
                    page: size.map(|size| Page::new(sbody, size)),
                },
            );
        }

        // Expand active masters transitively through title masters following a main master.
        for (followed, what) in [
            (&mut active_masters, MASTER_OBJECTS),
            (&mut grounds, MASTER_BACKGROUND),
        ] {
            for _ in 0..MAX_MASTER_CHAIN {
                let before = followed.len();
                for &(pid, sid) in &live_masters {
                    if !followed.contains(&sid) {
                        continue;
                    }
                    if let Some(&off) = persist.get(&pid)
                        && let Some((_, _, mbody, _)) = named_record(stream, off)
                    {
                        followed.extend(slide_master_ref(mbody, what).map(master));
                    }
                }
                if followed.len() == before {
                    break;
                }
            }
        }

        // 2. Live masters (SlideListWithText instance 1): visible only if referenced by a visible slide.
        for &(pid, sid) in &live_masters {
            let Some((off, (0xF, MAIN_MASTER | SLIDE, mbody, cut))) = part(pid) else {
                shapes.drawing_complete = false;
                continue;
            };
            if !live_offsets.insert(off) {
                continue;
            }
            shapes.drawing_complete &= !cut;
            point_to_master(&mut shapes.covered, &aliases, mbody, off + 8);
            let active = active_masters.contains(&sid);
            shapes.ground =
                grounds.contains(&sid) && slide_master_ref(mbody, MASTER_BACKGROUND).is_none();
            let hides = (!active).then_some(SLIDE_HIDES);
            walk_container(
                &mut shapes,
                &mut units,
                stored,
                mbody,
                off + 8,
                WalkCtx {
                    notes: false,
                    hidden: hides,
                    slide: None,
                    drawing: true,
                    allow_shown: active,
                    page: size.map(|size| Page::new(mbody, size)),
                },
            );
        }

        shapes.ground = false;

        // 3. Live notes (SlideListWithText instance 2): never shown on slides.
        // DocumentAtom gives the size of the notes page after that of the slide.
        let notes_size = atom.and_then(|atom| Some([read_i32(atom.3, 8)?, read_i32(atom.3, 12)?]));
        let notes_size = notes_size.filter(|size| size.iter().all(|side| *side > 0));
        for &pid in &live_notes {
            if let Some((off, (0xF, NOTES, nbody, _))) = part(pid)
                && live_offsets.insert(off)
            {
                walk_container(
                    &mut shapes,
                    &mut units,
                    stored,
                    nbody,
                    off + 8,
                    WalkCtx {
                        notes: true,
                        hidden: Some(SLIDE_HIDES),
                        slide: None,
                        drawing: true,
                        allow_shown: false,
                        page: notes_size.map(|size| Page::new(nbody, size)),
                    },
                );
            }
        }

        // 4. Non-live / stale incremental-save containers and handouts: collect into `named` ONLY
        //    so any picture referenced only by stale slides/notes/handouts is stripped from leftovers.
        let mut at = 0usize;
        while let Some((rver, _, rkind, rbody, next)) = record(stream, at) {
            if !live_offsets.contains(&at)
                && rver == 0xF
                && matches!(rkind, SLIDE | MAIN_MASTER | NOTES | HANDOUT)
            {
                walk_container(
                    &mut shapes,
                    &mut units,
                    stored,
                    rbody,
                    at + 8,
                    WalkCtx {
                        notes: false,
                        hidden: Some(SLIDE_HIDES),
                        slide: None,
                        drawing: false,
                        allow_shown: false,
                        page: None,
                    },
                );
            }
            if next <= at {
                break;
            }
            at = next;
        }
        return shapes;
    }

    // A deck that was saved names its document. Where it cannot be found, nobody can tell what shows.
    shapes.drawing_complete = !saved;
    walk_container(
        &mut shapes,
        &mut units,
        stored,
        stream,
        0,
        WalkCtx {
            notes: false,
            hidden: None,
            slide: None,
            drawing: false,
            allow_shown: false,
            page: None,
        },
    );
    shapes
}

fn unit(units: &mut usize) -> usize {
    *units += 1;
    *units
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_master_offsets_and_logical_ids_must_agree() {
        let names = [(1, 10), (2, 11), (3, 12), (4, 13)];
        let single = master_aliases(&names, |pid| Some((pid / 3) as usize));
        assert_eq!(single.get(&11), Some(&10));
        assert_eq!(single.get(&13), Some(&12));
        assert_eq!(single.len(), 2);
        assert!(master_aliases(&[(1, 10), (1, 11), (2, 10)], |pid| Some(pid as usize)).is_empty());
        assert!(master_aliases(&names, |pid| (pid < 4).then_some(1)).is_empty());
    }

    fn header(kind: u16, length: usize, instance: u16, version: u16) -> Vec<u8> {
        let mut out = (version | instance << 4).to_le_bytes().to_vec();
        out.extend(kind.to_le_bytes());
        out.extend((length as u32).to_le_bytes());
        out
    }

    fn record(kind: u16, body: &[u8], instance: u16, version: u16) -> Vec<u8> {
        [header(kind, body.len(), instance, version), body.to_vec()].concat()
    }

    fn container(kind: u16, children: &[Vec<u8>]) -> Vec<u8> {
        record(kind, &children.concat(), 0, 0xF)
    }

    fn picture(pib: u32, flags: Option<u32>, group: bool) -> Vec<u8> {
        let mut properties = vec![(0x4104u16, pib)];
        properties.extend(flags.map(|flags| (FLAGS, flags)));
        let table: Vec<u8> = (properties.iter())
            .flat_map(|(id, value)| [id.to_le_bytes().as_slice(), &value.to_le_bytes()].concat())
            .collect();
        let fsp = [7u32.to_le_bytes(), u32::from(group).to_le_bytes()].concat();
        container(
            SHAPE,
            &[
                record(FSP, &fsp, 75, 2),
                record(0xF00B, &table, properties.len() as u16, 3),
            ],
        )
    }

    /// Numbers that are the same in each run.
    fn dice() -> impl FnMut(usize) -> usize {
        let mut seed = 5_u64;
        move |most| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005);
            seed = seed.wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % most
        }
    }

    /// A record with a picture. A metafile is packed in one of the `ways` in which a file can say so,
    /// rightly or not.
    fn stored(kind: u16, second: bool, data: &[u8], way: usize) -> Vec<u8> {
        let mut body = vec![7; if second { 32 } else { 16 }];
        if !matches!(kind, 0xF01A..=0xF01C) {
            body.push(0xFF);
            return record(kind, &[&body, data].concat(), u16::from(second), 0);
        }
        let level = libdeflater::CompressionLvl::fastest();
        let mut packer = libdeflater::Compressor::new(level);
        let mut packed = vec![0; packer.zlib_compress_bound(data.len())];
        let size = packer.zlib_compress(data, &mut packed).unwrap();
        packed.truncate(size);
        let says = match way {
            1 => data.len() / 2,
            2 => data.len() + 9,
            3 => 40 << 20,
            _ => data.len(),
        };
        match way {
            4 => packed.truncate(size / 2),
            5 => packed[size / 2] ^= 0x55,
            6 => packed.extend(b"more"),
            _ => {}
        }
        body.extend((says as u32).to_le_bytes());
        body.extend([0; 28]);
        body.extend([[0, 0xFE, 3][way.saturating_sub(6)], 0xFE]);
        body.extend(if way == 7 { data } else { &packed });
        record(kind, &body, u16::from(second), 0)
    }

    /// Our own walk has the same pictures in the same places as the shared reader, or none at all where
    /// that one leaves out a picture that is there.
    #[test]
    fn pictures_are_those_of_the_shared_reader() {
        let mut dice = dice();
        let mut whole = [0; 2];
        for _ in 0..6000 {
            let ways = [1, 9][dice(2)];
            let mut stream = Vec::new();
            for _ in 0..dice(6) {
                let kind = PICTURES[dice(PICTURES.len())];
                let data: Vec<u8> = (0..dice(400)).map(|n| (n * n % 251) as u8).collect();
                let own = stored(kind, dice(3) == 0, &data, dice(ways));
                stream.extend(match dice(9) {
                    0 => record(FBSE, &[vec![0; 36], own].concat(), 0, 2),
                    1 => {
                        let mut entry = vec![0; 36];
                        entry[33] = 6;
                        record(FBSE, &[entry, vec![0; 6], own].concat(), 0, 2)
                    }
                    2 => record(FBSE, &vec![0; dice(50)], 0, 2),
                    3 => container(BSTORE, &[own.clone(), own]),
                    4 => record(0xF999, &own, 0, 0),
                    5 => record(kind, &own, 0, 0xF),
                    _ => own,
                });
            }
            if dice(4) == 0 {
                stream.truncate(dice(stream.len() + 1));
            }
            let own = unpacked(&stream);
            whole[usize::from(own.is_some())] += 1;
            let told = |pictures: Vec<PptImage>| {
                let pictures = pictures.into_iter();
                let told = pictures.map(|picture| (picture.format, picture.data, picture.index));
                told.collect::<Vec<_>>()
            };
            if let Some(own) = own {
                assert_eq!(told(own), told(extract_images(&stream)));
            }
        }
        assert!(whole.iter().all(|&count| count > 1000), "{whole:?}");
    }

    #[test]
    fn a_stream_is_unpacked_in_one_step_or_not_at_all() {
        let data: Vec<u8> = (0..9000).map(|n| (n / 7) as u8).collect();
        // A metafile has 34 bytes behind the eight of its record and the sixteen of its digest.
        let packed = &stored(0xF01A, false, &data, 0)[8 + 16 + 34..];
        for (packed, size, whole) in [
            (packed, data.len(), true),
            (packed, data.len() + 1, true),
            (packed, data.len() - 1, false),
            (packed, packed.len() * 1001, false),
            (packed, u32::MAX as usize, false),
            (&packed[..packed.len() - 5], data.len(), false),
            (&packed[1..], data.len(), false),
            (&[], 0, false),
        ] {
            assert_eq!(inflated(packed, size), whole.then(|| data.clone()));
        }
    }

    #[test]
    fn the_shared_reader_gets_a_deck_without_its_pictures() {
        use std::io::{SeekFrom, Write};
        let pictures = stored(0xF01E, false, &[5; 9000], 0);
        let deck = |embedded: &[u8]| {
            let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
            for (name, data) in [
                ("PowerPoint Document", embedded),
                ("Pictures", &pictures),
                ("Current User", b"user"),
            ] {
                file.create_stream(name).unwrap().write_all(data).unwrap();
            }
            file.into_inner().into_inner()
        };
        let opened = |shapes: &Shapes, file: &[u8]| {
            let file = shapes.without(file.to_vec().into());
            let mut file = CfbReader::new(file).unwrap();
            ["PowerPoint Document", "Pictures", "Current User"]
                .map(|name| file.open_stream(name).unwrap())
        };
        let shapes = |file: &[u8]| {
            let mut file = CfbReader::new(Cursor::new(file)).unwrap();
            Shapes::read(streams(&mut file, true).as_mut())
        };
        let main = record(DOCUMENT, &[3; 6000], 0, 0xF);
        let file = deck(&main);
        let mut own = shapes(&file);
        assert_eq!(own.whole.as_ref().unwrap()[0].data, [5; 9000]);
        // Without a slide the pictures stay.
        let mut expected = [main, pictures.clone(), b"user".to_vec()];
        assert_eq!(opened(&own, &file), expected);
        own.slides.push(Vec::new());
        expected[1].clear();
        assert_eq!(opened(&own, &file), expected);
        // An earlier save can leave its directory behind.
        let place = lengths(&file, pictures.len())[0] as usize;
        let old = &file[place - 120..place + 8];
        let mut two = [&file[..], old, &[0; 128], old, &[0; 128]].concat();
        two[file.len() + 256 + 120] += 1;
        assert_eq!(opened(&own, &two), expected);
        let places = [place, file.len() + 120].map(|place| place as u64);
        assert_eq!(lengths(&two, pictures.len()), places);
        let whole = own.whole.take();
        expected[1] = pictures;
        assert_eq!(opened(&own, &two), expected);
        own.whole = whole;
        // Pieces of any size from any place show the same.
        let mut plain = file.clone();
        plain[place..place + 8].fill(0);
        let mut bare = own.without(file.into());
        let mut dice = dice();
        for _ in 0..5000 {
            let start = place - 40 + dice(80);
            let mut part = vec![1; 1 + dice(60)];
            bare.seek(SeekFrom::Start(start as u64)).unwrap();
            bare.read_exact(&mut part).unwrap();
            assert_eq!(part, plain[start..start + part.len()]);
        }
        let mut all = Vec::new();
        bare.seek(SeekFrom::Start(0)).unwrap();
        bare.read_to_end(&mut all).unwrap();
        assert!(all == plain);
    }

    #[test]
    fn a_second_table_does_not_show_a_hidden_shape() {
        let table = |kind, flags: u32| {
            let entry = [&FLAGS.to_le_bytes()[..], &flags.to_le_bytes()].concat();
            record(kind, &entry, 1, 3)
        };
        let hides = |flags: [u32; 2]| {
            shape(&[table(PRIMARY, flags[0]), table(TERTIARY, flags[1])].concat()).1
        };
        assert!(hides([HIDDEN, 1 << 31]) && hides([1 << 31, HIDDEN]));
        assert!(!hides([2, 1 << 31]) && !hides([HIDDEN - 2, 1 << 31]));
    }

    fn slide(shapes: &[Vec<u8>], hidden: bool) -> Vec<u8> {
        let mut info = vec![0u8; 16];
        info[10] = if hidden { 4 } else { 1 };
        let mut children = vec![record(SLIDE_SHOW_INFO, &info, 0, 0)];
        children.extend_from_slice(shapes);
        container(SLIDE, &children)
    }

    fn group(flags: Option<u32>, shapes: &[Vec<u8>]) -> Vec<u8> {
        let mut children = vec![picture(0, flags, true)];
        children.extend_from_slice(shapes);
        container(GROUP, &children)
    }

    #[test]
    fn a_shape_or_group_hides_the_pictures_it_holds_and_a_group_is_one() {
        let inner = group(Some(HIDDEN), &[picture(4, None, false)]);
        let first = slide(
            &[
                picture(1, None, false),
                picture(2, Some(HIDDEN), false),
                group(Some(HIDDEN), &[picture(3, None, false), inner]),
                // Without the bit that says it is set, or without its value, the flag hides nothing.
                group(Some(0x0002), &[picture(5, Some(0x0002_0000), false)]),
                picture(6, Some(HIDDEN), false),
            ],
            false,
        );
        let second = slide(&[picture(6, None, false)], false);
        let hidden = slide(&[picture(7, None, false)], true);
        let shapes = walk(&[first, second, hidden].concat());
        let units: Vec<Vec<_>> = (shapes.slides.iter())
            .map(|slide| {
                slide
                    .iter()
                    .map(|&(index, unit)| (index + 1, unit))
                    .collect()
            })
            .collect();
        assert_eq!(
            units,
            [
                vec![
                    (1, None),
                    (2, Some(1)),
                    (3, Some(2)),
                    (4, Some(2)),
                    (5, None),
                    (6, Some(3))
                ],
                vec![(6, None)],
                vec![(7, Some(SLIDE_HIDES))],
            ]
        );
        let mut unseen: Vec<_> = (shapes.named.difference(&shapes.shown))
            .map(|index| index + 1)
            .collect();
        unseen.sort();
        assert_eq!(unseen, [2, 3, 4, 7]);
    }

    #[test]
    fn a_picture_is_taken_off_only_where_every_slide_with_its_pictures_hides_it() {
        let shapes = walk(
            &[
                slide(
                    &[picture(1, Some(HIDDEN), false), picture(2, None, false)],
                    false,
                ),
                // The same pictures in the same order: a copy of the slide, or a slide like it.
                slide(
                    &[
                        picture(1, Some(HIDDEN), false),
                        picture(2, Some(HIDDEN), false),
                    ],
                    false,
                ),
                slide(&[picture(3, Some(HIDDEN), false)], false),
            ]
            .concat(),
        );
        let unseen = shapes.named.difference(&shapes.shown).copied().collect();
        let decks: [&[usize]; 4] = [&[0, 1], &[2], &[2, 3], &[9]];
        let masks = shapes.masks(decks.into_iter(), &unseen);
        assert_eq!(
            masks,
            [
                vec![Some(Hide::Unit(1)), None],
                vec![Some(Hide::Unit(4))],
                // No slide of the stream has these pictures: one that nothing shows is taken off.
                vec![Some(Hide::Picture), None],
                vec![None],
            ]
        );
    }

    #[test]
    fn slides_with_the_same_pictures_are_looked_at_once() {
        // Twenty thousand slides that hide the same picture, in the stream and in office_oxide's
        // deck: each place of each slide of the stream is looked at once, not once for every slide
        // of the deck with the same pictures.
        let slides = 20_000;
        let shapes = Shapes {
            slides: vec![vec![(0, Some(1))]; slides],
            named: HashSet::from([0]),
            shown: HashSet::new(),
            ..Shapes::default()
        };
        let decks = vec![[0usize]; slides];
        LOOKED.set(0);
        let masks = shapes.masks(decks.iter().map(<[usize; 1]>::as_slice), &HashSet::new());
        assert_eq!(LOOKED.get(), slides);
        assert_eq!(masks.len(), slides);
        assert!(masks.iter().all(|mask| mask == &[Some(Hide::Unit(1))]));
    }

    #[test]
    fn pictures_that_lie_in_one_another_are_copied_once() {
        // Ten thousand records that each hold all that follow, and a list with an entry for each.
        let (count, tail) = (10_000, [7u8; 64]);
        let mut pics = Vec::new();
        for at in 0..count {
            pics.extend(header(
                PICTURES[4],
                8 * (count - at - 1) + tail.len(),
                0x6E0,
                0,
            ));
        }
        pics.extend(tail);
        let mut stored = Stored::read(&pics, false);
        let slots: Vec<_> = (0..count)
            .map(|at| stored.slot(8 * at as u32, (pics.len() - 8 * at) as u32, &[1; 16]))
            .collect();
        // The first one is where a walk through the stream comes to.
        assert_eq!(slots[..3], [Some(0), Some(1), None]);
        assert_eq!(slots.iter().flatten().count(), 2);
        assert_eq!(stored.missed.len(), pics.len() - 8);
        // Neither the size nor the digest, no picture, behind the stream.
        for (offset, size) in [
            (0, 9),
            (pics.len() - 60, 60),
            (pics.len(), 0),
            (usize::MAX, 9),
        ] {
            assert_eq!(stored.slot(offset as u32, size, &[1; 16]), None);
        }
        assert_eq!(stored.slot(0, 9, &pics[8..24]), Some(0));
    }

    #[test]
    fn a_deep_or_cut_drawing_is_read_once_without_a_limit_on_depth() {
        // Ten thousand hidden groups, one in the other, around one picture.
        let (head, inner) = (picture(0, Some(HIDDEN), true), picture(9, None, false));
        let mut lengths = Vec::new();
        let mut length = inner.len();
        for _ in 0..10_000 {
            length += head.len();
            lengths.push(length);
            length += 8;
        }
        let mut nested = Vec::new();
        for &length in lengths.iter().rev() {
            nested.extend(header(GROUP, length, 0, 0xF));
            nested.extend(&head);
        }
        nested.extend(&inner);
        let shapes = walk(&slide(std::slice::from_ref(&nested), false));
        assert_eq!(shapes.slides, [vec![(8, Some(1))]]);
        assert!(shapes.shown.is_empty());
        for end in [0, 7, 8, 9, nested.len() / 2, nested.len() - 1] {
            let shapes = walk(&slide(&[nested[..end].to_vec()], false));
            assert!(shapes.shown.is_empty());
        }
    }
}
