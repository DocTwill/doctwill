//! The pictures that a deck of the binary PowerPoint format hides. office_oxide puts the picture
//! of every shape on the slide of the shape and does not look at whether the shape shows: a shape
//! is hidden by its own flag `fHidden` or by a group around it ([MS-ODRAW] 2.3.4.44), and the
//! Office reader leaves out hidden slides whole. Here a picture that does not show is taken off its
//! slide, so it is never read, extracted or sent, and it counts as `pictures`, a hidden group once.
//! One picture can stand in many places: it is read where it shows.
use crate::office_cut::{Crop, Cut, both};
use crate::ppt_hidden::{
    COLOR_SCHEME, Covered, Place, TEXT_BYTES, TEXT_CHARS, UNREAD, speaks, whole,
};
use doctwill_core::Builder;
use office_oxide::{
    cfb::CfbReader,
    ir::Element,
    ppt::{PptDocument, PptImage},
};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    io::{Read, Seek},
};

const DOCUMENT: u16 = 0x03E8;
const SLIDE: u16 = 0x03EE;
const SLIDE_ATOM: u16 = 0x03EF;
const NOTES: u16 = 0x03F0;
const SLIDE_PERSIST_ATOM: u16 = 0x03F3;
const MAIN_MASTER: u16 = 0x03F8;
const SLIDE_SHOW_INFO: u16 = 0x03F9;
const HANDOUT: u16 = 0x0FC9;
const SLIDE_LIST_WITH_TEXT: u16 = 0x0FF0;
const USER_EDIT_ATOM: u16 = 0x0FF5;
const CURRENT_USER_ATOM: u16 = 0x0FF6;
const ENCRYPTED: u32 = 0xF3D1_C4DF;
const PERSIST_DIRECTORY_ATOM: u16 = 0x1772;
const BSTORE: u16 = 0xF001;
pub(crate) const GROUP: u16 = 0xF003;
pub(crate) const SHAPE: u16 = 0xF004;
const FBSE: u16 = 0xF007;
pub(crate) const FSP: u16 = 0xF00A;
const CHILD_ANCHOR: u16 = 0xF00F;
const CLIENT_ANCHOR: u16 = 0xF010;
const DRAWING: u16 = 0x040C;
const DG_CONTAINER: u16 = 0xF002;
const MAX_EDIT_CHAIN: usize = 4096;
/// How many masters office_oxide follows from one to the next.
const MAX_MASTER_CHAIN: usize = 8;
/// The property tables of a shape: primary, secondary and tertiary.
pub(crate) const PROPERTIES: [u16; 3] = [0xF00B, 0xF121, 0xF122];
/// Crop properties ([MS-ODRAW] §2.3.23.1–4): top, bottom, left, right (16.16 fixed point).
const CROP_TOP: u16 = 0x0100;
const CROP_RIGHT: u16 = 0x0103;
/// The picture of a shape and the picture that fills it ([MS-ODRAW] `pib`, `fillBlip`).
const PIB: u16 = 0x0104;
const FILL: u16 = 0x0186;
/// The flags of a group or shape, and `fHidden` together with the bit that says it is set.
pub(crate) const FLAGS: u16 = 0x03BF;
pub(crate) const HIDDEN: u32 = 0x0002_0002;
const USES_HIDDEN: u32 = 0x0002_0000;
/// `OfficeArtFSP.grfPersistent` bits 2 and 3 (`fPatriarch`, `fDeleted`, [MS-ODRAW] §2.2.40).
const PATRIARCH: u8 = 0x04;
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

/// For every slide of the stream, the pictures of its shapes in their order, with the hidden shape
/// or group that hides each; and the pictures that some shape names, and some shape that shows.
#[derive(Default)]
pub(crate) struct Shapes {
    slides: Vec<Vec<(usize, Option<usize>)>>,
    named: HashSet<usize>,
    shown: HashSet<usize>,
    cropped: HashMap<usize, Option<Crop>>,
    bstore_live: HashMap<usize, usize>,
    bstore_all: HashMap<usize, Vec<usize>>,
    has_bstore: bool,
    drawing_complete: bool,
    pub(crate) covered: Covered,
}

impl Shapes {
    /// The shapes of a deck. A file whose main stream cannot be read hides nothing that this can tell.
    /// Nothing else needs the pictures, which can be most of the file, so they are let go here.
    pub(crate) fn read(deck: Option<&mut DeckStreams>) -> Self {
        let Some(deck) = deck else {
            return Self::default();
        };
        let slots = picture_slots(&std::mem::take(&mut deck.pics));
        walk_with_pictures(&deck.main, &slots, deck.current_user.as_deref())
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
        for image in deck.images() {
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

    /// What hides each picture that office_oxide put on each slide.
    pub(crate) fn place(self, deck: Option<&PptDocument>) -> Unseen {
        let unseen: HashSet<usize> = self.named.difference(&self.shown).copied().collect();
        let hides = self.slides.iter().flatten().any(|(_, unit)| unit.is_some());
        let Some(deck) = deck.filter(|_| hides || !unseen.is_empty()) else {
            return Unseen::default();
        };
        let images = deck.images();
        let refs = deck.slides.iter().map(|slide| slide.image_refs.as_slice());
        let mut leftover_indices = HashSet::new();
        let mut shown_slots = HashSet::new();
        if self.has_bstore {
            for &fbse_idx in &self.shown {
                if let Some(&slot) = self.bstore_live.get(&fbse_idx) {
                    shown_slots.insert(slot);
                }
            }
            for &fbse_idx in &unseen {
                if let Some(slots) = self.bstore_all.get(&fbse_idx) {
                    for &slot in slots {
                        if !shown_slots.contains(&slot) {
                            leftover_indices.insert(slot);
                        }
                    }
                } else if !shown_slots.contains(&fbse_idx) {
                    leftover_indices.insert(fbse_idx);
                }
            }
        } else {
            leftover_indices = unseen.clone();
            shown_slots.clone_from(&self.shown);
        }
        // Without a list, a shape names its picture by its place among those that can be read.
        let numbered = |(place, image)| {
            let image: &PptImage = image;
            (
                if self.has_bstore { image.index } else { place },
                &image.data,
            )
        };
        let mut leftovers = Leftovers::default();
        for (number, data) in images.iter().enumerate().map(numbered) {
            if leftover_indices.contains(&number) {
                leftovers.add(data);
            }
        }
        // The file may hold a picture twice, and one of them may show.
        for (number, data) in images.iter().enumerate().map(numbered) {
            if shown_slots.contains(&number) {
                leftovers.remove(data);
            }
        }
        Unseen {
            slides: self.masks(refs, images.len(), &unseen),
            leftovers,
        }
    }

    /// office_oxide gives each slide the pictures of its shapes, in their order, and does not say
    /// which slide of the stream it read: the slides of the stream with the same pictures are that
    /// slide, or copies of it that an earlier save left behind, or slides like it. A picture is
    /// taken off only where all of them hide it; where none has those pictures, only if no shape
    /// that shows names it. office_oxide leaves out a picture that is not in the file. The mask
    /// depends on the pictures of a slide alone, so it is made once for each list of pictures:
    /// many slides with the same pictures cost no more than one each.
    fn masks<'a>(
        &self,
        decks: impl Iterator<Item = &'a [usize]>,
        images: usize,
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
                        self.mask(deck, candidates, images, unseen)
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
        images: usize,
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
            .filter(|&(_, &index)| index < images)
            .map(|(place, &index)| hide(place, index))
            .collect()
    }
}

/// Pictures by their bytes. They are kept by length, so that only a picture as long as one of them
/// is looked at.
#[derive(Default)]
struct Leftovers(HashMap<usize, HashSet<Vec<u8>>>);

impl Leftovers {
    fn add(&mut self, data: &[u8]) {
        let alike = self.0.entry(data.len()).or_default();
        alike.insert(data.to_vec());
    }
    fn remove(&mut self, data: &[u8]) {
        if let Some(alike) = self.0.get_mut(&data.len()) {
            alike.remove(data);
        }
    }
    fn contains(&self, data: &[u8]) -> bool {
        (self.0.get(&data.len())).is_some_and(|alike| alike.contains(data))
    }
    fn is_empty(&self) -> bool {
        self.0.values().all(HashSet::is_empty)
    }
}

/// What the slides of a deck hide, as office_oxide put them.
#[derive(Default)]
pub(crate) struct Unseen {
    /// For each slide in the order of the deck, what hides each picture of its shapes.
    slides: Vec<Vec<Option<Hide>>>,
    /// The pictures that no shape which shows names. office_oxide puts those that no slide names
    /// after the pictures of the last slide, and it takes the place of a picture in the list of
    /// the document for its place in the `Pictures` stream: where the two differ, any of them can
    /// stand on a slide that shows another one.
    leftovers: Leftovers,
}

impl Unseen {
    /// Take the pictures that do not show off a slide, and count them.
    pub(crate) fn strip(&self, out: &mut Builder, slide: usize, elements: &mut Vec<Element>) {
        let mask = self
            .slides
            .get(slide)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if mask.iter().all(Option::is_none) && self.leftovers.is_empty() {
            return;
        }
        // office_oxide puts the pictures of the shapes of a slide after its text, in the order of
        // the shapes; a slide that holds fewer is not as this was told.
        let pictures = (elements.iter())
            .filter(|element| matches!(element, Element::Image(image) if image.data.is_some()))
            .count();
        let mask = if pictures >= mask.len() { mask } else { &[] };
        let (mut at, mut units, mut alone) = (0, HashSet::new(), 0);
        elements.retain(|element| {
            let Element::Image(image) = element else {
                return true;
            };
            let Some(data) = &image.data else {
                return true;
            };
            let mask = mask.get(at).copied().flatten();
            let hide = mask.or_else(|| self.leftovers.contains(data).then_some(Hide::Picture));
            at += 1;
            match hide {
                Some(Hide::Unit(unit)) => {
                    units.insert(unit);
                    false
                }
                Some(Hide::Picture) => {
                    alone += 1;
                    false
                }
                None => true,
            }
        });
        crate::visibility::left_out(out, "pictures", units.len() + alone);
    }
}

pub(crate) struct DeckStreams {
    pub(crate) main: Vec<u8>,
    pics: Vec<u8>,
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

/// The main stream, optional Pictures stream, and optional Current User stream of the deck.
pub(crate) fn streams(file: &mut CfbReader<impl Read + Seek>) -> Option<DeckStreams> {
    let (main, pics, current_user) =
        if let Ok(main) = file.open_stream_by_path("PP97_DUALSTORAGE/PowerPoint Document") {
            let pics = file
                .open_stream_by_path("PP97_DUALSTORAGE/Pictures")
                .or_else(|_| file.open_stream("Pictures"))
                .unwrap_or_default();
            let current_user = file
                .open_stream_by_path("PP97_DUALSTORAGE/Current User")
                .or_else(|_| file.open_stream("Current User"))
                .ok();
            (main, pics, current_user)
        } else {
            let main = file.open_stream("PowerPoint Document").ok()?;
            let pics = file.open_stream("Pictures").unwrap_or_default();
            let current_user = file.open_stream("Current User").ok();
            (main, pics, current_user)
        };
    Some(DeckStreams {
        main,
        pics,
        current_user,
    })
}

/// Map each BLIP byte offset in the `Pictures` stream to its 0-based `BlipImage::index`,
/// matching `office_oxide::cfb::blip::extract_blip_images`.
fn picture_slots(pics: &[u8]) -> HashMap<u32, usize> {
    let mut offsets = HashMap::new();
    let mut pos = 0usize;
    let mut slot = 0usize;
    while pos + 8 <= pics.len() {
        let ver_inst = u16::from_le_bytes([pics[pos], pics[pos + 1]]);
        let rec_type = u16::from_le_bytes([pics[pos + 2], pics[pos + 3]]);
        let rec_len =
            u32::from_le_bytes([pics[pos + 4], pics[pos + 5], pics[pos + 6], pics[pos + 7]])
                as usize;
        let ver = ver_inst & 0x0F;
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(rec_len).min(pics.len());
        if rec_type == FBSE {
            slot += 1;
            pos = data_end;
        } else if matches!(rec_type, 0xF01A..=0xF01F | 0xF029 | 0xF02A) {
            if let Ok(off) = u32::try_from(pos) {
                offsets.insert(off, slot);
            }
            slot += 1;
            pos = data_end;
        } else if ver == 0x0F {
            pos = data_start;
        } else {
            slot += 1;
            pos = data_end;
        }
    }
    offsets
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
    let tables = records(body).filter(|record| PROPERTIES.contains(&record.2));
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
fn pib(body: &[u8]) -> Option<usize> {
    let table = records(body).find(|record| record.2 == PROPERTIES[0]);
    let (_, _, value) =
        properties(table.into_iter()).find(|&(id, complex, _)| id == PIB && !complex)?;
    (value as usize).checked_sub(1)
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
    let tables = records(body).filter(|record| PROPERTIES.contains(&record.2));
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
            CLIENT_ANCHOR if data.len() == 8 => {
                let top = i16::from_le_bytes([data[0], data[1]]);
                let left = i16::from_le_bytes([data[2], data[3]]);
                let right = i16::from_le_bytes([data[4], data[5]]);
                let bottom = i16::from_le_bytes([data[6], data[7]]);
                if right.saturating_sub(left) < 8 || bottom.saturating_sub(top) < 8 {
                    return true;
                }
            }
            CLIENT_ANCHOR if data.len() == 16 => {
                let top = i32::from_le_bytes(data[0..4].try_into().unwrap());
                let left = i32::from_le_bytes(data[4..8].try_into().unwrap());
                let right = i32::from_le_bytes(data[8..12].try_into().unwrap());
                let bottom = i32::from_le_bytes(data[12..16].try_into().unwrap());
                if right.saturating_sub(left) < 8 || bottom.saturating_sub(top) < 8 {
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

/// `masterIdRef` that a slide or title master follows when `fMasterObjects` (`flags & 1`) is set.
/// `[MS-PPT] §2.5.2`: `geom`(4)@0, `rgPlaceholderTypes`(8)@4, `masterIdRef`(4)@12, `notesIdRef`(4)@16, `slideFlags`(2)@20.
fn slide_master_ref(body: &[u8]) -> Option<u32> {
    let (_, _, _, data) = records(body).find(|r| r.2 == SLIDE_ATOM)?;
    if data.len() < 22 {
        return None;
    }
    let master_id = u32::from_le_bytes(data[12..16].try_into().ok()?);
    let flags = u16::from_le_bytes(data[20..22].try_into().ok()?);
    (flags & 0x0001 != 0 && master_id != 0).then_some(master_id)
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

fn parse_bstore(shapes: &mut Shapes, body: &[u8], pic_slots: &HashMap<u32, usize>) {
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
                    && let Some(&slot) = pic_slots.get(&fo_delay)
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

struct WalkCtx {
    hidden: Option<usize>,
    slide: Option<usize>,
    drawing: bool,
    allow_shown: bool,
}

fn walk_container(
    shapes: &mut Shapes,
    units: &mut usize,
    pic_slots: &HashMap<u32, usize>,
    data: &[u8],
    base: usize,
    ctx: WalkCtx,
) {
    let mut stack = vec![Frame {
        data,
        base,
        at: 0,
        covers: None,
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
        let (base, mut covers) = (own_range.start + 8, top.covers);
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
                parse_bstore(shapes, body, pic_slots);
                continue;
            }
            SLIDE => {
                shapes.slides.push(Vec::new());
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
                (hides, slide, zero, true, allow_shown)
            }
            SHAPE => {
                let (body, neighbours) = apart(body);
                let (pictures, own, _) = shape(body);
                let hides = hidden.or_else(|| own.then(|| unit(units)));
                let cut = cut && neighbours.is_empty();
                let unread = (cut || !whole(body)).then_some(UNREAD);
                if let Some(unit) = covers.or(if own { hides } else { unread }) {
                    let place = match (allow_shown && hidden != Some(SLIDE_HIDES), slide) {
                        (true, Some(_)) => Place::Slide,
                        (true, None) => Place::Master,
                        _ => Place::Aside,
                    };
                    (shapes.covered).hide(body, base, unit, covers.is_some(), place);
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
                if let (Some(slide), Some(picture)) = (slide, pib(body)) {
                    shapes.slides[slide].push((picture, hides));
                }
                if !neighbours.is_empty() {
                    stack.push(Frame {
                        data: neighbours,
                        base: base + body.len(),
                        at: 0,
                        covers,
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
    walk_with_pictures(stream, &HashMap::new(), None)
}

fn walk_with_pictures(
    stream: &[u8],
    pic_slots: &HashMap<u32, usize>,
    current_user: Option<&[u8]>,
) -> Shapes {
    let mut shapes = Shapes {
        drawing_complete: true,
        ..Shapes::default()
    };
    let mut units = 0;

    let directory = parse_persist_dir(stream, current_user);
    let saved = current_user.is_some() || directory.is_some();
    if let Some((persist, doc_pid, chain_ok)) = directory
        && let Some(&doc_off) = persist.get(&doc_pid)
        && let Some((0xF, DOCUMENT, doc_body, cut)) = named_record(stream, doc_off)
    {
        shapes.drawing_complete = chain_ok && !cut;
        // The slides, and whether the outline has a text of each.
        let mut live_slides: Vec<(u32, bool)> = Vec::new();
        let mut live_masters: Vec<(u32, u32)> = Vec::new();
        let mut live_notes: Vec<u32> = Vec::new();

        // Walk DocumentContainer for DrawingGroup->BStoreContainer and SlideListWithText lists.
        let mut doc_stack = vec![doc_body];
        while let Some(buf) = doc_stack.pop() {
            for (cver, cinst, ckind, cbody) in records(buf) {
                match ckind {
                    BSTORE => parse_bstore(&mut shapes, cbody, pic_slots),
                    SLIDE_LIST_WITH_TEXT => {
                        for (_, _, rkind, rbody) in records(cbody) {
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

        let mut live_offsets = HashSet::new();
        live_offsets.insert(doc_off);
        let mut active_masters = HashSet::new();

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
            let idx = shapes.slides.len() - 1;
            let hides = slide_hidden(sbody).then_some(SLIDE_HIDES);
            if hides.is_none()
                && let Some(mid) = slide_master_ref(sbody)
            {
                active_masters.insert(mid);
            }
            walk_container(
                &mut shapes,
                &mut units,
                pic_slots,
                sbody,
                off + 8,
                WalkCtx {
                    hidden: hides,
                    slide: Some(idx),
                    drawing: true,
                    allow_shown: true,
                },
            );
        }

        // Expand active masters transitively through title masters following a main master.
        for _ in 0..MAX_MASTER_CHAIN {
            let before = active_masters.len();
            for &(pid, sid) in &live_masters {
                if !active_masters.contains(&sid) {
                    continue;
                }
                if let Some(&off) = persist.get(&pid)
                    && let Some((_, _, mbody, _)) = named_record(stream, off)
                    && let Some(parent_mid) = slide_master_ref(mbody)
                {
                    active_masters.insert(parent_mid);
                }
            }
            if active_masters.len() == before {
                break;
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
            let active = active_masters.contains(&sid);
            let hides = (!active).then_some(SLIDE_HIDES);
            walk_container(
                &mut shapes,
                &mut units,
                pic_slots,
                mbody,
                off + 8,
                WalkCtx {
                    hidden: hides,
                    slide: None,
                    drawing: true,
                    allow_shown: active,
                },
            );
        }

        // 3. Live notes (SlideListWithText instance 2): never shown on slides.
        for &pid in &live_notes {
            if let Some((off, (0xF, NOTES, nbody, _))) = part(pid)
                && live_offsets.insert(off)
            {
                walk_container(
                    &mut shapes,
                    &mut units,
                    pic_slots,
                    nbody,
                    off + 8,
                    WalkCtx {
                        hidden: Some(SLIDE_HIDES),
                        slide: None,
                        drawing: true,
                        allow_shown: false,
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
                    pic_slots,
                    rbody,
                    at + 8,
                    WalkCtx {
                        hidden: Some(SLIDE_HIDES),
                        slide: None,
                        drawing: false,
                        allow_shown: false,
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
        pic_slots,
        stream,
        0,
        WalkCtx {
            hidden: None,
            slide: None,
            drawing: false,
            allow_shown: false,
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

    #[test]
    fn a_second_table_does_not_show_a_hidden_shape() {
        let table = |kind, flags: u32| {
            let entry = [&FLAGS.to_le_bytes()[..], &flags.to_le_bytes()].concat();
            record(kind, &entry, 1, 3)
        };
        let hides = |flags: [u32; 2]| {
            shape(
                &[
                    table(PROPERTIES[0], flags[0]),
                    table(PROPERTIES[2], flags[1]),
                ]
                .concat(),
            )
            .1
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
        let masks = shapes.masks(decks.into_iter(), 4, &unseen);
        assert_eq!(
            masks,
            [
                vec![Some(Hide::Unit(1)), None],
                vec![Some(Hide::Unit(4))],
                // No slide of the stream has these pictures: one that nothing shows is taken off.
                vec![Some(Hide::Picture), None],
                // office_oxide leaves out a picture that is not in the file.
                vec![],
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
        let masks = shapes.masks(decks.iter().map(<[usize; 1]>::as_slice), 1, &HashSet::new());
        assert_eq!(LOOKED.get(), slides);
        assert_eq!(masks.len(), slides);
        assert!(masks.iter().all(|mask| mask == &[Some(Hide::Unit(1))]));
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
