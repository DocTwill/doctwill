//! Proof that an unmapped glyph draws nothing. A missing program, an
//! invalid index or an outline we cannot parse is not such proof.
use super::cff_encoding::{cff_table, glyph_program};
use super::font_dict::{Encoding, FontInfo};
use crate::{document::PdfDocument, object::Object, text::bidi::rtl_letter};
use std::collections::HashMap;
use ttf_parser::{RawFace, Tag};

/// TrueType 'loca' stores offsets into 'glyf'. Two equal successive
/// offsets represent an empty glyph, including a space in a subset.
fn empty_glyf(data: &[u8], gid: u16) -> Option<bool> {
    let face = RawFace::parse(data, 0).ok()?;
    let table = |name| face.table(Tag::from_bytes(name));
    let number = |bytes: &[u8]| u16::from_be_bytes([bytes[0], bytes[1]]);
    let count = number(table(b"maxp")?.get(4..6)?);
    if gid >= count {
        return None;
    }
    let len = match number(table(b"head")?.get(50..52)?) {
        0 => 2,
        1 => 4,
        _ => return None,
    };
    let loca = table(b"loca")?;
    let start = usize::from(gid) * len;
    let pair = loca.get(start..start + 2 * len)?;
    let (a, b) = pair.split_at(len);
    let offset = if len == 2 {
        usize::from(number(a)) * 2
    } else {
        u32::from_be_bytes(a.try_into().ok()?) as usize
    };
    Some(a == b && offset <= table(b"glyf")?.len())
}

/// The part of a font that a file needs has fewer glyphs than this.
const PART: usize = 2000;

/// The longest program of a blank. It tells the width and perhaps some stems.
const LONGEST: usize = 128;

/// Whether the program of a CFF glyph draws nothing: it has numbers, stems and moves alone.
/// Subroutines are not followed, since a blank needs none and they can call others without end.
fn draws_nothing(program: &[u8]) -> bool {
    let (mut at, mut numbers) = (0, 0);
    while let Some(&byte) = program.get(at).filter(|_| at < LONGEST) {
        // The bytes that belong to a number.
        at += match byte {
            28 => 3,
            247..=254 => 2,
            255 => 5,
            _ => 1,
        };
        match byte {
            28 | 32..=255 => numbers += 1,
            1 | 3 | 18 | 23 | 4 | 21 | 22 => numbers = 0,
            // With four numbers, the end shows a letter and its accent.
            14 => return numbers < 4,
            _ => return false,
        }
    }
    false
}

fn cff(data: &[u8]) -> Option<ttf_parser::cff::Table<'_>> {
    let bytes = if data.first() == Some(&1) {
        data
    } else {
        RawFace::parse(data, 0)
            .ok()?
            .table(Tag::from_bytes(b"CFF "))?
    };
    ttf_parser::cff::Table::parse(bytes)
}

impl FontInfo {
    // Control bytes in a simple font may just separate or terminate
    // strings. Only an actual marked glyph makes a missing letter.
    fn low_slot_has_ink(&self, byte: u8) -> bool {
        let Some(data) = self.embedded_font_data.as_deref() else {
            return false;
        };
        if let Some(table) = cff(data) {
            let glyph = table.glyph_index(byte).filter(|glyph| glyph.0 != 0);
            let program = glyph.and_then(|glyph| glyph_program(cff_table(data)?, glyph.0));
            return program.is_some_and(|program| !draws_nothing(program));
        }
        if self.is_truetype_font {
            let gid = self
                .truetype_cmap()
                .and_then(|m| m.code_to_gid(byte.into()))
                .or_else(|| {
                    ttf_parser::Face::parse(data, 0)
                        .ok()?
                        .glyph_index(char::from(byte))
                        .map(|g| g.0)
                });
            return gid.is_some_and(|id| id != 0 && empty_glyf(data, id) == Some(false));
        }
        self.type1_low_slots & (1u32 << byte) != 0
    }

    fn blank_advance(&self, code: u16, width: usize) -> String {
        if self.width_for_code(code, width) == 0.0 {
            String::new()
        } else {
            " ".to_owned()
        }
    }

    /// For use only after the normal mapping cascade has failed.
    pub(crate) fn blank_text(&self, code: u32) -> Option<String> {
        self.blank_for_width(code, 0)
    }

    pub(crate) fn blank_for_width(&self, code: u32, width: usize) -> Option<String> {
        if self.subtype != "Type0" {
            let byte = u8::try_from(code).ok()?;
            if byte < 32 && self.subtype != "Type3" && !self.diff_glyph_names.contains_key(&byte) {
                if self.low_slot_has_ink(byte) {
                    return None;
                }
                return Some(if byte.is_ascii_whitespace() {
                    self.blank_advance(byte.into(), width)
                } else {
                    String::new()
                });
            }
            if self.subtype == "Type3" {
                return self
                    .blank_procedures
                    .contains(&byte)
                    .then(|| self.blank_advance(byte.into(), width));
            }
        }
        let data = self.embedded_font_data.as_deref()?;
        let cid = u16::try_from(code).ok()?;
        let gid = if self.subtype == "Type0" {
            self.glyph_by_place(cid, width)?
        } else if self.is_truetype_font {
            self.truetype_cmap()?.code_to_gid(cid)?
        } else {
            let byte = cid as u8;
            let table = cff(data)?;
            if let Some(name) = self.diff_glyph_names.get(&byte) {
                table.glyph_index_by_name(name)?.0
            } else {
                table.glyph_index(byte)?.0
            }
        };
        // Glyph 0 stands for any glyph that is missing. It proves a blank only
        // where the file itself gives the code that name, as Ghostscript 8 does
        // with the blank: then no other glyph was meant.
        let named = |byte| self.diff_glyph_names.get(&byte).map(String::as_str);
        if gid == 0 && (self.subtype == "Type0" || named(cid as u8) != Some(".notdef")) {
            return None;
        }
        let blank = match cff_table(data) {
            Some(cff) => glyph_program(cff, gid).is_some_and(draws_nothing),
            None => empty_glyf(data, gid)?,
        };
        blank.then(|| self.blank_advance(cid, width))
    }

    fn glyph_by_place(&self, code: u16, width: usize) -> Option<u16> {
        let cid = match (&self.code_to_cid, &self.encoding) {
            (Some(mapping), _) => mapping.cid_for_width(code, width)?,
            (None, Encoding::Identity) => code,
            _ => return None,
        };
        self.glyph_place(cid)
    }

    /// Modified by DocTwill: whether a glyph that the table of the file calls a blank is an
    /// accent on the letter before it: it has ink, and moves nothing. For an "o" and its two
    /// dots Word writes "ö" for the "o" and a blank for the dots.
    ///
    /// In Thai and Lao such a glyph is the first half of the vowel "ำ", see `vowel_signs`. In
    /// a script that goes to the left it can stand on either side of its letter.
    pub(crate) fn is_accent(&self, code: u32, width: usize) -> bool {
        let other =
            |c: char| matches!(c, '\u{e32}' | '\u{e33}' | '\u{eb2}' | '\u{eb3}') || rtl_letter(c);
        let table = self.to_unicode.as_ref().and_then(|table| table.get());
        let is_drawn = |code: u16| {
            let data = self.embedded_font_data.as_deref()?;
            let gid = self.glyph_by_place(code, width)?;
            match cff_table(data) {
                Some(cff) => glyph_program(cff, gid).map(|program| !draws_nothing(program)),
                None => empty_glyf(data, gid).map(|empty| !empty),
            }
        };
        let code = u16::try_from(code).ok();
        let code = code.filter(|_| self.subtype == "Type0");
        let code = code.filter(|code| self.width_for_code(*code, width) == 0.0);
        code.and_then(is_drawn) == Some(true)
            && table.is_some_and(|table| table.len() < PART && !table.has(other))
    }
}

/// Type 3 procedures consisting solely of a width declaration (d0/d1)
/// contain no paths or images to mark the page.
pub(super) fn empty_procedures(
    doc: &PdfDocument,
    procedures: &Object,
    names: &HashMap<u8, String>,
) -> Vec<u8> {
    let resolved = procedures
        .as_reference()
        .and_then(|id| doc.load_object(id).ok());
    let Some(procs) = resolved.as_ref().unwrap_or(procedures).as_dict() else {
        return Vec::new();
    };
    names
        .iter()
        .filter_map(|(&code, name)| {
            if super::character_mapper::glyph_name_to_unicode(name).is_some() {
                return None;
            }
            let id = procs.get(name)?.as_reference()?;
            let object = doc.load_object(id).ok()?;
            // There are at most six PDF real operands and one operator.
            // Avoid decoding image-bearing or large drawing procedures here.
            if !matches!(&object, Object::Stream { data,.. } if data.len() <= 512) {
                return None;
            }
            let bytes = doc.decode_stream_with_encryption(&object, id).ok()?;
            let mut parts = bytes
                .split(u8::is_ascii_whitespace)
                .filter(|s| !s.is_empty());
            let n = match parts.next_back()? {
                b"d0" => 2,
                b"d1" => 6,
                _ => return None,
            };
            for _ in 0..n {
                std::str::from_utf8(parts.next()?)
                    .ok()?
                    .parse::<f32>()
                    .ok()?;
            }
            parts.next().is_none().then_some(code)
        })
        .collect()
}
