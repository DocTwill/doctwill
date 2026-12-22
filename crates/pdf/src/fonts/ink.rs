// Added by DocTwill to pdf_oxide 0.3.78.
//! What the glyphs of a font show of the text that they stand for.
//!
//! A font can have letters without an outline, and a dot that stands for a
//! sentence. No reader of the page sees such a text, and every program that
//! asks the font reads it.
use super::cff_encoding::{cff_table, parse_cff_gid_mapping};
use super::cff_glyph::{CffPlaces, Draws};
use super::font_dict::{standard_encoding_lookup, Encoding, FontInfo};
use super::outline_edges::Outlines;
use super::truetype_cmap::mac_roman_to_unicode;
use crate::replacement::is_small;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;
use ttf_parser::{Face, PlatformId, RawFace, Tag};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// The parts of a composed glyph that are looked at. An accented letter has two
/// or three, and a part can be composed again.
const PARTS: usize = 64;

/// What is no larger, against the height of the font, is no letter: a quarter
/// of a point in a font of twelve. The dot of an i is four times as large.
const TINY: f32 = 0.02;

/// The width that each of several letters in one glyph needs, against the height
/// of the font. The narrowest ones take 0.08, a dot has 0.1 for all. Such a
/// glyph must be twice as high, which a dash is not.
const ROOM: f32 = 0.06;

/// The most letters of a ligature that has a code for each of them, as "ffi".
/// Only the first of its glyphs draws. A letter that the font lacks is taken for
/// the rest of one, too.
pub(crate) const FEW: usize = 3;

/// What a reader sees of the text of a glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shows {
    /// All of it, as far as the font tells.
    Text,
    /// The glyph draws nothing.
    Nothing,
    /// The glyph is too narrow for so many letters.
    Less,
}

/// What was found for each code, two bits each and 0 for nothing yet. Codes of
/// one byte and codes of two are different ones.
#[derive(Debug, Default)]
pub struct KnownInk {
    short: [AtomicU64; 8],
    long: OnceLock<Box<[AtomicU64]>>,
    places: OnceLock<Option<CffPlaces>>,
    /// The glyphs by the encoding inside a CFF program.
    built_in: OnceLock<HashMap<u8, u16>>,
}

impl KnownInk {
    fn bits(&self, code: u16, width: usize) -> (&AtomicU64, u16) {
        let words = match width {
            2 => {
                let new = || std::iter::repeat_with(AtomicU64::default).take(1 << 11);
                &self.long.get_or_init(|| new().collect())[..]
            }
            _ => &self.short[..],
        };
        (
            &words[usize::from(code >> 5) % words.len()],
            (code & 31) * 2,
        )
    }

    pub(crate) fn get(&self, code: u16, width: usize) -> Option<Shows> {
        let (word, at) = self.bits(code, width);
        match word.load(Relaxed) >> at & 3 {
            0 => None,
            1 => Some(Shows::Text),
            2 => Some(Shows::Nothing),
            _ => Some(Shows::Less),
        }
    }

    fn set(&self, code: u16, width: usize, shows: Shows) {
        let bits = match shows {
            Shows::Text => 1,
            Shows::Nothing => 2,
            Shows::Less => 3,
        };
        let (word, at) = self.bits(code, width);
        word.fetch_or(bits << at, Relaxed);
    }

    /// Whether the glyph for a code of one byte is known to show its text.
    pub(crate) fn plain(&self, byte: u8) -> bool {
        self.short[usize::from(byte >> 5)].load(Relaxed) >> ((byte & 31) * 2) & 3 == 1
    }
}

fn number(bytes: &[u8], at: usize) -> Option<u16> {
    let pair = bytes.get(at..at + 2)?;
    Some(u16::from_be_bytes([pair[0], pair[1]]))
}

fn side(bytes: &[u8], at: usize) -> Option<f32> {
    let edge = |at| number(bytes, at).map(|edge| f32::from(edge as i16));
    Some(edge(at + 4)? - edge(at)?)
}

/// Where a TrueType program has its glyphs.
struct Glyphs<'a> {
    /// Numbers of four bytes or of two.
    places: &'a [u8],
    long: bool,
    data: &'a [u8],
    em: f32,
}

impl<'a> Glyphs<'a> {
    fn new(program: &'a [u8]) -> Option<Self> {
        let face = RawFace::parse(program, 0).ok()?;
        let table = |name| face.table(Tag::from_bytes(name));
        let head = table(b"head")?;
        let long = match number(head, 50)? {
            0 => false,
            1 => true,
            _ => return None,
        };
        let count = usize::from(number(table(b"maxp")?, 4)?);
        Some(Self {
            places: table(b"loca")?.get(..(count + 1) * if long { 4 } else { 2 })?,
            long,
            data: table(b"glyf")?,
            em: f32::from(number(head, 18)?).max(1.0),
        })
    }

    /// The data of a glyph, which has none if it draws nothing.
    fn get(&self, glyph: u16) -> Option<&[u8]> {
        let place = |at: usize| match self.long {
            true => {
                let bytes = self.places.get(at * 4..at * 4 + 4)?;
                Some(u32::from_be_bytes(bytes.try_into().ok()?) as usize)
            }
            false => Some(usize::from(number(self.places, at * 2)?) * 2),
        };
        let at = usize::from(glyph);
        self.data.get(place(at)?..place(at + 1)?)
    }

    /// What a glyph draws. No answer for one that is damaged.
    fn draws(&self, glyph: u16, left: &mut usize) -> Option<Draws> {
        let data = self.get(glyph)?;
        let contours = match data {
            [] => 0,
            _ => number(data, 0)? as i16,
        };
        if contours == 0 {
            return Some(Draws::Nothing);
        }
        if contours > 0 {
            let large = side(data, 2)?.max(side(data, 4)?) >= TINY * self.em;
            return Some(if large { Draws::Ink } else { Draws::Little });
        }
        // It is made of others: flags, a glyph, where it is put, and up to four
        // numbers that turn and stretch it.
        let (mut at, mut found) = (10, Draws::Nothing);
        loop {
            *left = left.checked_sub(1)?;
            let (flags, part) = (number(data, at)?, number(data, at + 2)?);
            at += if flags & 0x1 != 0 { 8 } else { 6 };
            let turns = match flags {
                _ if flags & 0x8 != 0 => 1,
                _ if flags & 0x40 != 0 => 2,
                _ if flags & 0x80 != 0 => 4,
                _ => 0,
            };
            let turn = |i| Some(f32::from(number(data, at + 2 * i)? as i16) / 16384.0);
            let flat = |i| turn(i).is_some_and(|turn| turn.abs() < TINY);
            if turns == 0 || !(0..turns).all(flat) {
                match self.draws(part, left) {
                    Some(Draws::Ink) => return Some(Draws::Ink),
                    Some(Draws::Little) => found = Draws::Little,
                    _ => {}
                }
            }
            at += 2 * turns;
            if flags & 0x20 == 0 {
                return Some(found);
            }
        }
    }
}

impl FontInfo {
    /// What a reader sees of the text of a code. A font that draws its glyphs
    /// by content streams is asked whether the one for the code `paints`.
    pub(crate) fn shows(
        &self,
        code: u16,
        width: usize,
        paints: impl FnOnce() -> Option<bool>,
    ) -> Shows {
        self.known_ink.get(code, width).unwrap_or_else(|| {
            let found = self.find_shows(code, width, paints);
            self.known_ink.set(code, width, found);
            found
        })
    }

    fn find_shows(&self, code: u16, width: usize, paints: impl FnOnce() -> Option<bool>) -> Shows {
        let text = self.glyph_text(code.into(), width);
        let Some(text) = text.filter(|text| !text.chars().all(char::is_whitespace)) else {
            return Shows::Text;
        };
        let count = letters(&text);
        let inked = match self.subtype.as_str() {
            "Type3" => paints(),
            _ => self.inked(code, width),
        };
        match inked {
            Some(false) => Shows::Nothing,
            _ if count > 1 && !self.has_room(code, width, count) => Shows::Less,
            _ => Shows::Text,
        }
    }

    /// Whether the glyph for a code draws more than a dot. A glyph that is not
    /// there or that cannot be read draws nothing. Viewers find the glyph of a
    /// simple font in several ways, and any that they may take can do so.
    fn inked(&self, code: u16, width: usize) -> Option<bool> {
        let program = self.embedded_font_data.as_deref()?;
        let cff = cff_table(program);
        let places = cff.and_then(|cff| {
            let places = self.known_ink.places.get_or_init(|| CffPlaces::new(cff));
            Some((cff, places.as_ref()?))
        });
        let glyphs = match cff {
            None => Some(Glyphs::new(program)?),
            Some(_) => None,
        };
        if places.is_none() && glyphs.is_none() {
            return None;
        }
        let inked = |glyph: u16| {
            let found = match (places, &glyphs) {
                (Some((cff, places)), _) => {
                    let least = (TINY / places.unit).min(1e6) as i32;
                    places.draws(cff, glyph, least)
                }
                (_, glyphs) => glyphs.as_ref()?.draws(glyph, &mut { PARTS }),
            };
            match found? {
                Draws::Nothing => Some(false),
                Draws::Ink => Some(true),
                Draws::Little => {
                    let [wide, high] = self.ink_size(glyph)?;
                    Some(wide.max(high) >= TINY)
                }
            }
        };
        let inked = |glyph| inked(glyph).unwrap_or(false);
        match self.subtype.as_str() {
            "Type0" => self.composite_glyph(code, width).map(inked),
            _ => Some(self.simple_glyphs(u8::try_from(code).ok()?)?.any(inked)),
        }
    }

    /// The width and the height of what a glyph draws, against the height of
    /// the font.
    fn ink_size(&self, glyph: u16) -> Option<[f32; 2]> {
        let program = self.embedded_font_data.as_deref()?;
        let size = Outlines::new(program)?.size(glyph)?;
        let unit = match self.known_ink.places.get() {
            Some(places) => places.as_ref()?.unit,
            None => 1.0 / Glyphs::new(program)?.em,
        };
        Some(size.map(|side| side * unit))
    }

    /// Whether a glyph that says no letter is as large as one. Its sign tells where
    /// nothing else does.
    pub(crate) fn has_shape(
        &self,
        code: u16,
        width: usize,
        paints: impl FnOnce() -> Option<bool>,
    ) -> bool {
        let drawn = self.subtype == "Type3";
        let inked = if drawn {
            paints()
        } else {
            self.inked(code, width)
        };
        match inked {
            Some(false) => false,
            Some(true) if !drawn => self.has_room(code, width, 1),
            _ => {
                let text = self.glyph_text(code.into(), width);
                text.is_none_or(|text| !text.chars().all(is_small))
            }
        }
    }

    /// Whether the glyph for a code is large enough for a number of letters.
    fn has_room(&self, code: u16, width: usize, count: usize) -> bool {
        let byte = u8::try_from(code).ok().filter(|_| width != 2);
        let own = self.embedded_font_data.is_some() || self.subtype == "Type3";
        let sign = byte.filter(|_| !own);
        if let Some(sign) = sign.and_then(|byte| self.encoded_letter(byte)) {
            // Without a program of its own, a font shows the sign of its encoding.
            return letters(&sign.nfkc().to_string()) >= count;
        }
        let glyph = match byte.filter(|_| self.subtype != "Type0") {
            Some(byte) => self
                .simple_glyphs(byte)
                .and_then(|mut glyphs| glyphs.next()),
            None => self.composite_glyph(code, width),
        };
        let least = ROOM * count as f32;
        match glyph.and_then(|glyph| self.ink_size(glyph)) {
            Some([wide, high]) => wide >= least && high >= 2.0 * ROOM,
            // The advance of a dot is wider than its ink.
            None => (self.width_for_code(code, width) * self.font_matrix_a).abs() >= 2.0 * least,
        }
    }

    /// The glyph for a code of a composite font, where that is sure. One that is
    /// missing is glyph 0 (9.7.6.3).
    fn composite_glyph(&self, code: u16, width: usize) -> Option<u16> {
        let cid = match &self.code_to_cid {
            Some(map) => map.cid_for_width(code, width)?,
            None if width == 2 && matches!(self.encoding, Encoding::Identity) => code,
            None => return None,
        };
        let missing = match self.cid_font_type.as_deref()? {
            // A program that is not keyed by CIDs has its glyphs by them (9.7.4.2).
            "CIDFontType0" if self.cff_cid_to_gid.is_none() => return Some(cid),
            "CIDFontType0" => Some(0),
            _ => self.cid_to_gid_map.as_ref().map(|_| 0),
        };
        self.cid_gid(cid).or(missing)
    }

    /// The letter that the encoding of a simple font has for a code.
    fn encoded_letter(&self, byte: u8) -> Option<char> {
        match &self.encoding {
            Encoding::Custom(letters) => letters.get(&byte).copied(),
            Encoding::Standard(name) => standard_encoding_lookup(name, byte)?.chars().next(),
            Encoding::Identity => None,
        }
    }

    /// The glyphs that viewers may take for a code of a simple font (9.6.6.4). No
    /// answer where nothing tells them.
    fn simple_glyphs(&self, byte: u8) -> Option<impl Iterator<Item = u16> + '_> {
        let program = self.embedded_font_data.as_deref()?;
        let by_name = self.cff_gid_map.as_ref().map(|map| {
            // A name that the program does not have leaves its own encoding.
            let built_in = || parse_cff_gid_mapping(program).unwrap_or_default();
            let built_in = || self.known_ink.built_in.get_or_init(built_in).get(&byte);
            map.get(&byte).or_else(built_in).copied()
        });
        let face = match by_name {
            Some(_) => None,
            None if self.is_truetype_font => Some(Face::parse(program, 0).ok()?),
            None => return None,
        };
        // By the code itself first, which finds most of them. In a table of the
        // Macintosh, the letter that the encoding names has a code of its own.
        let tables = face.as_ref().and_then(|face| face.tables().cmap);
        let tables = tables.into_iter().flat_map(|table| table.subtables);
        let letter = self.encoded_letter(byte);
        let codes = [0, 0xf000, 0xf100, 0xf200].map(|page| page + u32::from(byte));
        let by_code = tables.take(PARTS).flat_map(move |table| {
            let old = letter.filter(|_| table.platform_id == PlatformId::Macintosh);
            let old = old.and_then(|letter| {
                let mut codes = 128..=255;
                codes.find(|code| mac_roman_to_unicode(*code) == letter)
            });
            let letter = old.map(u32::from).or(letter.map(u32::from));
            let codes = codes.into_iter().chain(letter);
            codes.filter_map(move |code| table.glyph_index(code))
        });
        let named = move || {
            let name = self.diff_glyph_names.get(&byte)?;
            face?.glyph_index_by_name(name)
        };
        let named = std::iter::once_with(named).flatten();
        let found = by_code.chain(named).map(|glyph| glyph.0);
        let found = by_name.flatten().into_iter().chain(found);
        Some(found.filter(|glyph| *glyph != 0))
    }
}

/// How many letters and digits a text has. A vowel sign or a point stands with
/// the letter before it.
pub(crate) fn letters(text: &str) -> usize {
    let letter = |c: &char| c.is_alphanumeric() && !is_combining_mark(*c);
    text.chars().filter(letter).count()
}
