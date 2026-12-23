//! The pictures that a caller gets, for a reader of their own: as OCR would get them, each one once,
//! with all places that show it. The text has a sign at each of these places.
use crate::{
    picture,
    pictures::{self, png},
    services::{Scope, Session, reading::Place},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use doctwill_core::{
    Builder, Kind, Limits, Picture, PicturePlace, Result, Source, plain::sign, sha256,
};
use image::RgbImage;
use std::collections::HashMap;

/// So many digits of the digest name a picture. Among a million pictures no two share them.
const DIGITS: usize = 12;
const START: &str = "img-";
/// Why OCR does not get a picture whose words the text has already. It can get it at another place.
pub(crate) const SAID: &str = "the text has what it shows";

/// A picture among those of the file, and its page in a picture file with several.
pub(crate) type Given = (usize, Option<usize>);

#[derive(Default)]
pub(crate) struct Handed {
    pictures: Vec<Picture>,
    /// The digests of their pixels.
    digests: Vec<String>,
    /// Where each stands among them, by its id.
    known: HashMap<String, usize>,
    /// What each file inside of the document gave, by the digest of its bytes.
    pub(crate) files: HashMap<String, Vec<Given>>,
    /// What was given since somebody last looked.
    pub(crate) given: Vec<Given>,
    /// Where the signs go that the reader puts into a text of its own, such as that of a cell.
    pub(crate) aside: Option<Vec<String>>,
    /// What somebody wrote about the picture in hand. Its sign takes these words. Where there is no
    /// sign they are left, and the reader writes them as it does without the pictures.
    pub(crate) words: Option<String>,
    /// Whether the picture in hand has left its sign.
    pub(crate) signed: bool,
    /// Whether the caller has given a text for it, which stands for the words that a drawing tells itself.
    pub(crate) told: bool,
    /// Pictures whose text the caller gives, while the reader has not come to the place for such texts.
    pub(crate) later: Option<Vec<(Given, Source)>>,
    /// How many pictures nobody gets, as with OCR, and the first of their places, each with the reason.
    pub(crate) left: (usize, Vec<String>),
}

/// The id of the picture whose pixels have this digest.
pub(crate) fn named_by(digest: &str) -> String {
    format!("{START}{}", &digest[..DIGITS])
}

/// The id of a picture before the caller gets it, and whether OCR would get it, so that it has a sign.
/// `all` counts small ones in.
pub(crate) fn named(bytes: &[u8], limits: &Limits, all: bool) -> Option<(String, bool)> {
    let page = pictures::decode(bytes, limits).ok()?.next()?.ok()?;
    let image = picture::standard(page.image, page.turn);
    let id = named_by(&picture::digest(&image));
    Some((id, crate::media::idle(&image, all).is_none()))
}

impl Handed {
    /// Forgets the pictures of an attempt that is begun again.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

impl Session<'_> {
    /// Keeps a standard picture for the caller and puts its sign where it stands. `skip` says why OCR
    /// would not get it. False where a limit leaves no room for it.
    pub(crate) fn hand(
        &mut self,
        out: &mut Builder,
        image: &RgbImage,
        place: &Place,
        skip: Option<&str>,
    ) -> Result<bool> {
        let digest = picture::digest(image);
        let id = named_by(&digest);
        let index = match self.handed.known.get(&id) {
            Some(&index) => {
                self.count();
                index
            }
            None => {
                // Who only gives texts gets no pictures.
                let mut file = Vec::new();
                if self.options.extract_images {
                    file = png::fit(image, place.png.clone(), out.limits.max_media_bytes)?;
                    if !self.room(out, file.len(), &place.source) {
                        return Ok(false);
                    }
                }
                self.handed.digests.push(digest);
                self.handed.pictures.push(Picture {
                    id: id.clone(),
                    source: place.source.clone(),
                    media_type: "image/png".into(),
                    data: STANDARD.encode(&file),
                    sha256: sha256(&file),
                    width: image.width(),
                    height: image.height(),
                    object: place.object.into(),
                    places: Vec::new(),
                    skip: skip.map(str::to_owned),
                });
                let index = self.handed.pictures.len() - 1;
                self.handed.known.insert(id, index);
                index
            }
        };
        if skip.is_none() {
            self.handed.pictures[index].skip = None;
        }
        self.show(out, (index, place.frame), &place.source)?;
        Ok(true)
    }

    /// Whether the text has the words of the picture in hand already: those of a chart, or of a page that
    /// was scanned with its text.
    pub(crate) fn said(&self) -> bool {
        self.scope == Scope::Pages && self.services.scope != Scope::Pages
    }

    /// One more place of a picture that the caller gets.
    pub(crate) fn show(
        &mut self,
        out: &mut Builder,
        (index, frame): Given,
        source: &Source,
    ) -> Result<()> {
        self.handed.given.push((index, frame));
        let said = self.said();
        let picture = &mut self.handed.pictures[index];
        if !said && picture.skip.as_deref() == Some(SAID) {
            picture.skip = None;
        }
        let signed =
            picture.skip.is_none() && self.options.extract_images && !self.options.image_references;
        self.handed.signed = signed;
        let words = match signed {
            true => self.handed.words.take(),
            false => self.handed.words.clone(),
        };
        picture.places.push(PicturePlace {
            source: source.clone(),
            block: None,
            frame,
            bbox_pt: None,
            alt: words.clone(),
            caption: None,
        });
        if signed {
            let words = words.as_deref().unwrap_or_default();
            if let Some(aside) = &mut self.handed.aside {
                aside.push(sign(&picture.id, words));
            } else {
                let id = picture.id.clone();
                out.figure(&id, words, source.clone())?;
            }
        } else if self.options.image_references {
            let text = format!("[Image {} × {}]", picture.width, picture.height);
            out.block(&text, Kind::Image, source.clone(), None)?;
        }
        self.tell((index, frame), source, out)
    }

    /// What the caller has read in a picture stands where the picture does.
    fn tell(&mut self, given: Given, source: &Source, out: &mut Builder) -> Result<()> {
        let (index, frame) = given;
        let digest = &self.handed.digests[index];
        let Some(answer) = self.given_text(digest).filter(|_| !self.ocr()) else {
            return Ok(());
        };
        if let Some(later) = &mut self.handed.later {
            later.push((given, source.clone()));
            return Ok(());
        }
        let picture = &self.handed.pictures[index];
        let object = match picture.object.as_str() {
            "page" => "page",
            "file" => "file",
            _ => "picture",
        };
        let place = Place {
            object,
            frame,
            ..Place::picture(source.clone())
        };
        let look = (picture.width, picture.height, digest.clone());
        self.supplied(out, &answer, look, &place)?;
        self.handed.told = true;
        Ok(())
    }

    /// Writes the texts that waited for their place.
    pub(crate) fn tell_later(&mut self, out: &mut Builder) -> Result<()> {
        for (given, source) in self.handed.later.take().unwrap_or_default() {
            self.tell(given, &source, out)?;
        }
        Ok(())
    }

    /// Whether the picture behind `key` came before. Then it has one more place now, and nobody has to
    /// decode it again.
    pub(crate) fn came(&mut self, out: &mut Builder, key: &str, source: &Source) -> Result<bool> {
        if !self.hands() {
            return Ok(self.repeated(out, key, source));
        }
        let known = self.handed.files.get(key).filter(|_| !self.ocr());
        let Some(known) = known.cloned() else {
            self.handed.given.clear();
            return Ok(false);
        };
        for given in known {
            self.count();
            self.show(out, given, source)?;
        }
        Ok(true)
    }

    /// Keeps what the picture behind `key` gave: its reading, the first one from `start` on, or what the
    /// caller gets.
    pub(crate) fn remember(&mut self, out: &Builder, key: Option<String>, start: usize) {
        let Some(key) = key else {
            return;
        };
        if self.hands() {
            if !self.ocr() && !self.handed.given.is_empty() {
                let given = self.handed.given.clone();
                self.handed.files.insert(key, given);
            }
        } else if let Some(reading) = out.doc.readings.get(start)
            && !reading.sha256.is_empty()
        {
            let first = reading.same_as.unwrap_or(start);
            self.originals.insert(key, first);
        }
    }

    /// Once all of the text is written: gives the pictures to the document, with the block and the box
    /// of each place. A picture whose sign is not in the text stood in a part that does not show.
    pub(crate) fn hand_over(&mut self, out: &mut Builder) {
        let Handed {
            mut pictures,
            known,
            ..
        } = std::mem::take(&mut self.handed);
        if pictures.is_empty() || !self.options.extract_images {
            return;
        }
        let doc = &mut out.doc;
        // The text of a workbook that is read for passages is written later.
        if !self.options.image_references && self.book.is_none() {
            let boxes = doc.metadata.fields.get("block_boxes");
            let mut found: Vec<Vec<PicturePlace>> = vec![Vec::new(); pictures.len()];
            for at in memchr::memmem::find_iter(doc.content.as_bytes(), b"](img-") {
                let id = at + 2..at + 2 + START.len() + DIGITS;
                let ends = doc
                    .content
                    .get(id.end..)
                    .is_some_and(|rest| rest.starts_with(".png)"));
                let index = doc
                    .content
                    .get(id)
                    .filter(|_| ends)
                    .and_then(|id| known.get(id));
                let block = doc.blocks.partition_point(|block| block.end <= at);
                let shown = doc.blocks.get(block).filter(|block| block.start <= at);
                let (Some(&index), Some(shown)) = (index, shown) else {
                    continue;
                };
                // The signs of a picture stand in the text in the order in which it was met.
                let of = pictures[index].places.get(found[index].len());
                found[index].push(PicturePlace {
                    source: shown.source.clone(),
                    block: Some(block),
                    frame: of.and_then(|place| place.frame),
                    bbox_pt: boxes.and_then(|all| all.get(block.to_string())).cloned(),
                    alt: of.and_then(|place| place.alt.clone()),
                    caption: None,
                });
            }
            for (picture, found) in pictures.iter_mut().zip(found) {
                if picture.skip.is_none() {
                    picture.places = found;
                }
            }
        }
        pictures.retain_mut(|picture| {
            let first = picture.places.first().map(|place| place.source.clone());
            first.is_some_and(|source| {
                picture.source = source;
                true
            })
        });
        doc.images = pictures;
    }
}
