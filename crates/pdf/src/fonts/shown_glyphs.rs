// Added by DocTwill to pdf_oxide 0.3.78.
//! The glyphs that a font shows: their forms, and the numbers that they have.
use super::cff_encoding::cff_table;
use super::font_dict::{CIDToGIDMap, FontInfo};
use super::glyph_likeness::Form;
use super::glyph_order::LEAST;
use super::outline_edges::{Outlines, Path, LOOK};
use super::tex::slot_of;
use crate::{document::PdfDocument, object::Object};
use std::collections::{BTreeMap, HashMap};
use ttf_parser::{cff, Face, GlyphId};

/// Glyphs of a font that are looked at. The letters come first in the order of
/// Windows, and the Cyrillic ones of its common fonts end at 649.
const MOST: usize = 1024;

/// Where the number of a glyph comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Numbering {
    /// Its place in the font program, which a CID-keyed one tells as the CID.
    Place,
    /// The code by which the page shows it.
    Code,
    /// Its name, with a decimal number.
    Decimal,
    /// Its name, with a hexadecimal number.
    Hexadecimal,
}

pub(super) const NUMBERINGS: [Numbering; 4] = [
    Numbering::Place,
    Numbering::Decimal,
    Numbering::Hexadecimal,
    Numbering::Code,
];

/// A glyph of the font, by the CID or the byte that shows it.
pub(super) struct Shown {
    pub key: u16,
    pub form: Form,
    /// The character that the file itself tells.
    pub known: Option<char>,
    pub numbers: [Option<u32>; 4],
}

/// The number in the name of a glyph, such as 84 in C84, and the letters before
/// it, which are the same for the whole font.
fn number_in(name: &str, radix: u32) -> Option<(&str, u32)> {
    let digits = name
        .bytes()
        .rev()
        .take_while(|b| char::from(*b).is_digit(radix))
        .count();
    let (before, number) = name.split_at_checked(name.len() - digits)?;
    let plain = before.len() <= 3 && before.bytes().all(|b| b.is_ascii_alphabetic());
    let number = u32::from_str_radix(number, radix).ok()?;
    (plain && number <= 0xffff).then_some((before, number))
}

/// Whether a name can be a number of its glyph and nothing else.
pub(super) fn is_numbered(name: &str) -> bool {
    name.bytes().any(|byte| byte.is_ascii_digit()) && number_in(name, 16).is_some()
}

/// Keep only the numbers behind the letters that most names begin with.
fn common_numbers<'a>(names: &[Option<&'a str>], radix: u32) -> Vec<Option<u32>> {
    let found: Vec<Option<(&'a str, u32)>> = names
        .iter()
        .map(|name| number_in((*name)?, radix))
        .collect();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (before, _) in found.iter().flatten() {
        *counts.entry(before).or_default() += 1;
    }
    let common = counts.into_iter().max_by_key(|(_, count)| *count);
    let common = common.map(|(before, _)| before);
    let number = |found: Option<(&str, u32)>| {
        found
            .filter(|(before, _)| Some(*before) == common)
            .map(|(_, number)| number)
    };
    found.into_iter().map(number).collect()
}

/// The forms of the glyphs of a Type 3 font that only numbers them, by the box
/// that a procedure tells before it draws (ISO 32000-1, table 113).
pub(super) fn drawn_forms(
    doc: &PdfDocument,
    dict: &HashMap<String, Object>,
    names: &HashMap<u8, String>,
    widths: &Option<Vec<f32>>,
    first: Option<u32>,
) -> HashMap<u8, Form> {
    if names.values().filter(|name| is_numbered(name)).count() < LEAST {
        return HashMap::new();
    }
    forms(doc, dict, names.iter().collect(), widths, first)
}

/// Whether a Type 3 font that names its glyphs by their slots holds TeX's letters for formulas: a dot
/// or a comma stands on the line in the slot of the colon or of the semicolon. Both signs of a text
/// are higher than wide, and a font of symbols has a broad sign or a large one there.
pub(super) fn is_of_formulas(
    doc: &PdfDocument,
    dict: &HashMap<String, Object>,
    names: &HashMap<u8, String>,
    widths: &Option<Vec<f32>>,
    first: Option<u32>,
) -> bool {
    let marks = names
        .iter()
        .filter(|(_, name)| matches!(slot_of(name), Some(b':' | b';')));
    let forms = forms(doc, dict, marks.collect(), widths, first);
    forms.values().any(|form| {
        let is_low = |width: f32| form.high < 0.7 * width && form.low > -width;
        form.width.is_some_and(is_low) && form.slim < 1.5
    })
}

/// The boxes that the procedures of these glyphs tell.
fn forms(
    doc: &PdfDocument,
    dict: &HashMap<String, Object>,
    mut names: Vec<(&u8, &String)>,
    widths: &Option<Vec<f32>>,
    first: Option<u32>,
) -> HashMap<u8, Form> {
    if names.is_empty() {
        return HashMap::new();
    }
    let resolve = |object: &Object| match object.as_reference() {
        Some(id) => doc.load_object(id).ok(),
        None => Some(object.clone()),
    };
    let procedures = dict.get("CharProcs").and_then(resolve);
    let Some(procedures) = procedures.as_ref().and_then(Object::as_dict) else {
        return HashMap::new();
    };
    let number = |object: &Object| {
        let whole = || object.as_integer().map(|number| number as f64);
        object.as_real().or_else(whole).map(|number| number as f32)
    };
    // Some fonts are drawn from the top down.
    let matrix = dict.get("FontMatrix").and_then(resolve);
    let up = matrix.as_ref().and_then(Object::as_array);
    let up = up.and_then(|matrix| number(matrix.get(3)?)).unwrap_or(1.);
    let form = |code: u8, name: &str| {
        let id = procedures.get(name)?.as_reference()?;
        // Many fonts can share a long procedure.
        doc.glyph_steps.take(LOOK)?;
        let object = doc.load_object(id).ok()?;
        let bytes = doc.decode_stream_with_encryption(&object, id).ok()?;
        doc.glyph_steps.take(bytes.len() / 8)?;
        let mut parts = bytes
            .split(u8::is_ascii_whitespace)
            .filter(|part| !part.is_empty());
        let mut box_of = [0f32; 6];
        for value in &mut box_of {
            *value = std::str::from_utf8(parts.next()?).ok()?.parse().ok()?;
        }
        let [_, _, left, one, right, other] = box_of.map(|value| value * up.signum());
        let (low, high) = (one.min(other), one.max(other));
        let place = usize::try_from(u32::from(code).checked_sub(first?)?).ok()?;
        let width = *widths.as_ref()?.get(place)?;
        let width = Some(width);
        (parts.next()? == b"d1" && low < high).then_some(Form {
            width,
            low,
            high,
            slim: (right - left).abs() / (high - low),
            mark: None,
            lines: None,
        })
    };
    // In the order of the codes, so that the steps end at the same glyph every time.
    names.sort_unstable();
    names
        .into_iter()
        .filter_map(|(&code, name)| Some((code, form(code, name)?)))
        .collect()
}

/// A glyph before its numbers are known.
struct Found {
    key: u16,
    place: Option<u16>,
    form: Form,
    name: Option<String>,
}

/// The glyphs with ink that a font shows, each with its form and its numbers. `all` are
/// also those for codes that only the font program knows.
pub(super) fn shown_glyphs(font: &FontInfo, all: bool) -> Option<Vec<Shown>> {
    let program = font.embedded_font_data.as_deref().map(Vec::as_slice);
    let outlines = program.and_then(|program| Outlines::new(program, &font.glyph_steps));
    let found = match font.subtype == "Type0" {
        true => of_cids(font, outlines?),
        false => of_bytes(font, outlines, all),
    };
    let names: Vec<Option<&str>> = found.iter().map(|glyph| glyph.name.as_deref()).collect();
    let decimal = common_numbers(&names, 10);
    let hexadecimal = common_numbers(&names, 16);
    // In a CID-keyed program the CID is the number that the glyph had before.
    let is_keyed = font.cid_font_type.as_deref() == Some("CIDFontType0");
    let numbers = decimal.into_iter().zip(hexadecimal);
    let shown = found.iter().zip(numbers).map(|(glyph, (dec, hex))| {
        let code = Some(u32::from(glyph.key));
        let place = if is_keyed {
            code
        } else {
            glyph.place.map(u32::from)
        };
        Shown {
            key: glyph.key,
            form: glyph.form,
            known: font.told_character(glyph.key),
            numbers: [place, code, dec, hex],
        }
    });
    Some(shown.collect())
}

/// The glyphs of a font with codes of one byte.
fn of_bytes(font: &FontInfo, mut outlines: Option<Outlines>, all: bool) -> Vec<Found> {
    let program = font.embedded_font_data.as_deref().map(Vec::as_slice);
    let face = program.and_then(|program| Face::parse(program, 0).ok());
    let names = program.and_then(cff_table).and_then(cff::Table::parse);
    let found = (0..=u8::MAX)
        .filter(|byte| font.lists_width(*byte) && (all || !font.program_codes.contains(byte)))
        .filter_map(|byte| {
            let key = u16::from(byte);
            let name = font.diff_glyph_names.get(&byte).cloned();
            let Some(outlines) = &mut outlines else {
                let form = *font.drawn_glyphs.get(&byte)?;
                return Some(Found {
                    key,
                    place: None,
                    form,
                    name,
                });
            };
            let place = font.place_of_byte(byte, face.as_ref())?;
            let form = Form::new(&outlines.ink(place)?, Some(font.width_for_code(key, 1)));
            let of_cff = || names.as_ref()?.glyph_name(GlyphId(place));
            let of_program = || of_cff().or_else(|| font.embedded_glyph_name(place));
            let name = name.or_else(|| of_program().map(str::to_owned));
            Some(Found {
                key,
                place: Some(place),
                form,
                name,
            })
        });
    found.collect()
}

/// The glyphs of a composite font. The widths in the file do not name them all,
/// but the program has them.
fn of_cids(font: &FontInfo, mut outlines: Outlines) -> Vec<Found> {
    let cids: Vec<u16> = match (&font.cff_cid_to_gid, &font.cid_to_gid_map) {
        (Some(places), _) => {
            let mut cids: Vec<u16> = places.keys().copied().collect();
            cids.sort_unstable();
            cids
        }
        (_, Some(CIDToGIDMap::Explicit(places))) => (0..=u16::MAX).take(places.len()).collect(),
        _ => (1..outlines.count()).collect(),
    };
    let found = cids.into_iter().filter_map(|cid| {
        let place = font.glyph_place(cid).filter(|place| *place != 0)?;
        let ink = outlines.ink(place)?;
        let width = font.told_width(cid).or_else(|| outlines.width(place));
        let form = Form::new(&ink, width);
        Some(Found {
            key: cid,
            place: Some(place),
            form,
            name: None,
        })
    });
    found.take(MOST).collect()
}

impl FontInfo {
    /// The place of a byte in the font program.
    fn place_of_byte(&self, byte: u8, face: Option<&Face>) -> Option<u16> {
        let place = if let Some(places) = &self.cff_gid_map {
            places.get(&byte).copied()
        } else {
            let cmap = self.truetype_cmap();
            let place = cmap.and_then(|cmap| cmap.code_to_gid(byte.into()));
            place.or_else(|| Some(face?.glyph_index(char::from(byte))?.0))
        };
        place.filter(|place| *place != 0)
    }

    /// The closed lines of the glyph of a CID or a byte and its width, both in em.
    pub(super) fn path_of(&self, key: u16, outlines: &mut Outlines) -> Option<(Path, f32)> {
        let place = self.place_of(key)?;
        let width = if self.subtype == "Type0" {
            self.told_width(key).or_else(|| outlines.width(place))?
        } else {
            self.width_for_code(key, 1)
        };
        Some((outlines.path(place)?, width / 1000.))
    }

    /// The place of the glyph of a CID or a byte in the font program.
    pub(super) fn place_of(&self, key: u16) -> Option<u16> {
        if self.subtype == "Type0" {
            return self.glyph_place(key).filter(|place| *place != 0);
        }
        let byte = u8::try_from(key).ok()?;
        // The program is opened again only where no table tells the place.
        self.place_of_byte(byte, None).or_else(|| {
            if self.cff_gid_map.is_some() {
                return None;
            }
            let face = Face::parse(self.embedded_font_data.as_deref()?, 0).ok()?;
            self.place_of_byte(byte, Some(&face))
        })
    }

    /// The CIDs or the bytes that can show a glyph of the font program.
    pub(super) fn keys(&self, outlines: &Outlines) -> std::ops::Range<u16> {
        match self.subtype == "Type0" {
            true => 1..outlines.count(),
            false => 0..256,
        }
    }

    /// The width that the file tells for a CID.
    fn told_width(&self, cid: u16) -> Option<f32> {
        let listed = self.cid_widths.as_ref().and_then(|widths| widths.get(&cid));
        listed.copied()
    }

    /// Whether a byte is one of those that the file gives a width.
    fn lists_width(&self, byte: u8) -> bool {
        let Some(widths) = &self.widths else {
            return true;
        };
        let place = self
            .first_char
            .and_then(|first| u32::from(byte).checked_sub(first));
        let width = place.and_then(|place| widths.get(place as usize));
        width.is_some_and(|width| *width > 0.)
    }

    /// The place of a CID in the font program. In a program that is not
    /// CID-keyed the two are the same (ISO 32000-1, 9.7.4.2).
    pub(super) fn glyph_place(&self, cid: u16) -> Option<u16> {
        match (self.cid_font_type.as_deref(), &self.cff_cid_to_gid) {
            (Some("CIDFontType0"), None) => Some(cid),
            _ => self.cid_gid(cid),
        }
    }
}
