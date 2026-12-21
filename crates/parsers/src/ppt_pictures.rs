//! The pictures that a deck of the binary PowerPoint format hides. office_oxide puts the picture
//! of every shape on the slide of the shape and does not look at whether the shape shows: a shape
//! is hidden by its own flag `fHidden` or by a group around it ([MS-ODRAW] 2.3.4.44), and the
//! Office reader leaves out hidden slides whole. Here a picture that does not show is taken off its
//! slide, so it is never read, extracted or sent, and it counts as `pictures`, a hidden group once.
//! One picture can stand in many places: it is read where it shows.
use doctwill_core::Builder;
use office_oxide::{cfb::CfbReader, ir::Element, ppt::PptDocument};
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
};

const SLIDE: u16 = 0x03EE;
const SLIDE_SHOW_INFO: u16 = 0x03F9;
const BSTORE: u16 = 0xF001;
const GROUP: u16 = 0xF003;
const SHAPE: u16 = 0xF004;
const FBSE: u16 = 0xF007;
const FSP: u16 = 0xF00A;
const CHILD_ANCHOR: u16 = 0xF00F;
const CLIENT_ANCHOR: u16 = 0xF010;
const DRAWING: u16 = 0x040C;
const DG_CONTAINER: u16 = 0xF002;
/// The property tables of a shape: primary, secondary and tertiary.
const PROPERTIES: [u16; 3] = [0xF00B, 0xF121, 0xF122];
/// Crop properties ([MS-ODRAW] §2.3.23.1–4): top, bottom, left, right (16.16 fixed point).
const CROP_TOP: u16 = 0x0100;
const CROP_RIGHT: u16 = 0x0103;
/// The picture of a shape and the picture that fills it ([MS-ODRAW] `pib`, `fillBlip`).
const PIB: u16 = 0x0104;
const FILL: u16 = 0x0186;
/// The flags of a group or shape, and `fHidden` together with the bit that says it is set.
const FLAGS: u16 = 0x03BF;
const HIDDEN: u32 = 0x0002_0002;
/// `OfficeArtFSP.grfPersistent` bit 2 (`fPatriarch`, [MS-ODRAW] §2.2.40).
const PATRIARCH: u8 = 0x04;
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
    cropped: HashSet<usize>,
    bstore_live: HashMap<usize, usize>,
    bstore_all: HashMap<usize, Vec<usize>>,
    has_bstore: bool,
    drawing_complete: bool,
}

impl Shapes {
    /// The shapes of a deck. A file whose main stream cannot be read hides nothing that this can tell.
    pub(crate) fn read(deck: bool, bytes: &[u8]) -> Self {
        match deck.then(|| streams(bytes)).flatten() {
            Some((main, pics)) => walk_with_pictures(&main, &picture_slots(&pics)),
            None => Self::default(),
        }
    }

    /// Digests of pictures that some shape crops or draws at zero size, or that no walked shape
    /// names. `None` when a drawing container was truncated so cropping cannot be ruled out.
    pub(crate) fn cut(&self, deck: Option<&PptDocument>) -> Option<HashSet<String>> {
        if !self.drawing_complete {
            return None;
        }
        let deck = deck?;
        let mut digests = HashSet::new();
        let (named_slots, cropped_slots) = if self.has_bstore {
            let mut named = HashSet::new();
            for &fbse_idx in &self.named {
                if let Some(&slot) = self.bstore_live.get(&fbse_idx) {
                    named.insert(slot);
                }
            }
            let mut cropped = HashSet::new();
            for &fbse_idx in &self.cropped {
                if let Some(slots) = self.bstore_all.get(&fbse_idx) {
                    cropped.extend(slots.iter().copied());
                }
            }
            (named, cropped)
        } else {
            (self.named.clone(), self.cropped.clone())
        };
        for image in deck.images() {
            if cropped_slots.contains(&image.index) || !named_slots.contains(&image.index) {
                digests.insert(doctwill_core::sha256(&image.data));
            }
        }
        Some(digests)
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
        Unseen {
            slides: self.masks(refs, images.len(), &unseen),
            leftovers: (unseen.iter())
                .filter_map(|&index| images.get(index))
                .map(|image| image.data.clone())
                .collect(),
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

/// What the slides of a deck hide, as office_oxide put them.
#[derive(Default)]
pub(crate) struct Unseen {
    /// For each slide in the order of the deck, what hides each picture of its shapes.
    slides: Vec<Vec<Option<Hide>>>,
    /// The pictures that no shape which shows names, by their bytes. office_oxide puts those that
    /// no slide names after the pictures of the last slide.
    leftovers: HashSet<Vec<u8>>,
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
            let hide = match mask.get(at) {
                Some(hide) => *hide,
                None => self.leftovers.contains(data).then_some(Hide::Picture),
            };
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

/// The main stream and optional Pictures stream of the deck, as office_oxide reads them.
fn streams(bytes: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut file = CfbReader::new(Cursor::new(bytes)).ok()?;
    let (main, pics) =
        if let Ok(main) = file.open_stream_by_path("PP97_DUALSTORAGE/PowerPoint Document") {
            let pics = file
                .open_stream_by_path("PP97_DUALSTORAGE/Pictures")
                .or_else(|_| file.open_stream("Pictures"))
                .unwrap_or_default();
            (main, pics)
        } else {
            let main = file.open_stream("PowerPoint Document").ok()?;
            let pics = file.open_stream("Pictures").unwrap_or_default();
            (main, pics)
        };
    Some((main, pics))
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
fn record(data: &[u8], at: usize) -> Option<(u16, u16, u16, &[u8], usize)> {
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
fn properties<'a>(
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

/// What a shape says of itself: the pictures it names, whether its own flag hides it, and whether
/// it is the shape of a group.
pub(crate) fn shape(body: &[u8]) -> (Vec<usize>, bool, bool) {
    let group = (records(body).find(|record| record.2 == FSP))
        .and_then(|record| record.3.get(4).copied())
        .is_some_and(|flags| flags & 1 == 1);
    let tables = records(body).filter(|record| PROPERTIES.contains(&record.2));
    let (mut pictures, mut hidden) = (Vec::new(), false);
    for (property, complex, value) in properties(tables) {
        if [PIB, FILL].contains(&property) && !complex && value != 0 {
            pictures.push(value as usize - 1);
        } else if property == FLAGS {
            hidden = value & HIDDEN == HIDDEN;
        }
    }
    (pictures, hidden, group)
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

/// Whether the shape of a group, its first shape, hides it.
fn group_hidden(body: &[u8]) -> bool {
    records(body)
        .find(|record| record.2 == SHAPE)
        .is_some_and(|record| matches!(shape(record.3), (_, true, true)))
}

/// Whether a shape has positive crop on any edge ([MS-ODRAW] §2.3.23.1–4).
pub(crate) fn shape_cropped(body: &[u8]) -> bool {
    let tables = records(body).filter(|record| PROPERTIES.contains(&record.2));
    properties(tables).any(|(property, complex, value)| {
        (CROP_TOP..=CROP_RIGHT).contains(&property) && !complex && (value as i32) > 0
    })
}

/// Whether a non-patriarch shape's anchor has zero or negative width or height.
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
                if right <= left || bottom <= top {
                    return true;
                }
            }
            CLIENT_ANCHOR if data.len() == 16 => {
                let top = i32::from_le_bytes(data[0..4].try_into().unwrap());
                let left = i32::from_le_bytes(data[4..8].try_into().unwrap());
                let right = i32::from_le_bytes(data[8..12].try_into().unwrap());
                let bottom = i32::from_le_bytes(data[12..16].try_into().unwrap());
                if right <= left || bottom <= top {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether the shape of a group draws the group at zero width or height.
fn group_zero_size(body: &[u8]) -> bool {
    records(body)
        .find(|record| record.2 == SHAPE)
        .is_some_and(|record| shape_zero_size(record.3))
}

struct Frame<'a> {
    data: &'a [u8],
    at: usize,
    /// The hidden group or slide that hides what it holds.
    hidden: Option<usize>,
    /// The slide it stands on, by its place among the slides of the stream.
    slide: Option<usize>,
    /// Whether an enclosing group draws at zero size.
    zero_size: bool,
    /// Whether this container holds drawing shapes whose truncation must fail closed.
    drawing: bool,
}

/// Each record is read once, however deep it stands. Slides, groups and shapes are known by their
/// type, and other records are opened when they hold records, as office_oxide walks them.
#[cfg(test)]
fn walk(stream: &[u8]) -> Shapes {
    walk_with_pictures(stream, &HashMap::new())
}

fn walk_with_pictures(stream: &[u8], pic_slots: &HashMap<u32, usize>) -> Shapes {
    let mut shapes = Shapes {
        drawing_complete: true,
        ..Shapes::default()
    };
    let mut units = 0;
    let mut stack = vec![Frame {
        data: stream,
        at: 0,
        hidden: None,
        slide: None,
        zero_size: false,
        drawing: false,
    }];
    while let Some(top) = stack.last_mut() {
        let Some((version, _, kind, body, next)) = record(top.data, top.at) else {
            if top.drawing && top.at < top.data.len() {
                shapes.drawing_complete = false;
            }
            stack.pop();
            continue;
        };
        if top.drawing {
            let declared = u32::from_le_bytes([
                top.data[top.at + 4],
                top.data[top.at + 5],
                top.data[top.at + 6],
                top.data[top.at + 7],
            ]) as usize;
            if (top.at + 8)
                .checked_add(declared)
                .is_none_or(|end| end > top.data.len())
            {
                shapes.drawing_complete = false;
            }
        }
        top.at = next;
        let (hidden, slide, zero_size, drawing) =
            (top.hidden, top.slide, top.zero_size, top.drawing);
        let (hidden, slide, zero_size, drawing) = match kind {
            BSTORE => {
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
                            let size =
                                u32::from_le_bytes([entry[20], entry[21], entry[22], entry[23]]);
                            let fo_delay =
                                u32::from_le_bytes([entry[28], entry[29], entry[30], entry[31]]);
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
                continue;
            }
            SLIDE => {
                shapes.slides.push(Vec::new());
                let hides = slide_hidden(body).then_some(SLIDE_HIDES);
                (hidden.or(hides), Some(shapes.slides.len() - 1), false, true)
            }
            DRAWING | DG_CONTAINER => (hidden, slide, zero_size, true),
            GROUP => {
                let own = group_hidden(body);
                let zero = zero_size || group_zero_size(body);
                (
                    hidden.or_else(|| own.then(|| unit(&mut units))),
                    slide,
                    zero,
                    true,
                )
            }
            SHAPE => {
                let (pictures, own, _) = shape(body);
                let hides = hidden.or_else(|| own.then(|| unit(&mut units)));
                let clipped = zero_size || shape_zero_size(body) || shape_cropped(body);
                for picture in pictures {
                    shapes.named.insert(picture);
                    if hides.is_none() {
                        shapes.shown.insert(picture);
                    }
                    if clipped {
                        shapes.cropped.insert(picture);
                    }
                }
                if let (Some(slide), Some(picture)) = (slide, pib(body)) {
                    shapes.slides[slide].push((picture, hides));
                }
                continue;
            }
            _ if version == 0xF => (hidden, slide, zero_size, drawing),
            _ => continue,
        };
        stack.push(Frame {
            data: body,
            at: 0,
            hidden,
            slide,
            zero_size,
            drawing,
        });
    }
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
