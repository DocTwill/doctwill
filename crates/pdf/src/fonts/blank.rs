//! Proof that an unmapped glyph draws nothing. A missing program, an
//! invalid index or an outline we cannot parse is not such proof.
use super::font_dict::{Encoding, FontInfo};
use crate::{document::PdfDocument, object::Object};
use std::collections::HashMap;
use ttf_parser::{GlyphId, RawFace, Tag};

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

// Only the parser's empty-box result counts. Errors in a charstring
// cannot prove the glyph blank.
struct Probe;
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
impl ttf_parser::OutlineBuilder for Probe {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {}
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
    fn close(&mut self) {}
}

impl FontInfo {
    // Control bytes in a simple font may just separate or terminate
    // strings. Only an actual marked glyph makes a missing letter.
    fn low_slot_has_ink(&self, byte: u8) -> bool {
        let Some(data) = self.embedded_font_data.as_deref() else {
            return false;
        };
        if let Some(table) = cff(data) {
            return table
                .glyph_index(byte)
                .is_some_and(|gid| gid.0 != 0 && table.outline(gid, &mut Probe).is_ok());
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
            let cid = if let Some(mapping) = &self.code_to_cid {
                mapping.cid_for_width(cid, width)?
            } else if matches!(&self.encoding, Encoding::Identity) {
                cid
            } else {
                return None;
            };
            self.cid_gid(cid)?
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
        let blank = if let Some(table) = cff(data) {
            matches!(
                table.outline(GlyphId(gid), &mut Probe),
                Err(ttf_parser::CFFError::ZeroBBox)
            )
        } else {
            empty_glyf(data, gid)?
        };
        blank.then(|| self.blank_advance(cid, width))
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
