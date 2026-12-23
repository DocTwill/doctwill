// Added by DocTwill to pdf_oxide 0.3.78.
//! Text in a font that the file does not have, or that cannot be read.
//!
//! Its strings are read as ASCII, which is what most fonts with codes of one byte say. The codes of a
//! composite font are numbers of glyphs with two bytes: `october` in Times New Roman became `RFWREHU`.
use super::FontInfo;
use crate::{document::PdfDocument, error::Result, object::Object};

/// Whether the strings that an operator shows without a font consist of codes of two bytes: at least
/// half of the first bytes are control characters, which no text has. Fonts have few glyphs whose
/// number is above 8,191. TeX has ligatures at some of these places, so that a few codes are a proof
/// only with first bytes up to 8.
pub fn numbers<'a>(strings: impl Iterator<Item = &'a [u8]>) -> bool {
    let (mut codes, mut few, mut many) = (0, 0, 0);
    for text in strings {
        let (pairs, []) = text.as_chunks::<2>() else {
            return false;
        };
        for [first, _] in pairs {
            codes += 1;
            few += usize::from(*first <= 8);
            many += usize::from(matches!(first, 0..=8 | 11 | 12 | 14..=31));
        }
    }
    let proof = if codes < 4 { few } else { many };
    codes > 0 && proof * 2 >= codes
}

/// A font with codes of two bytes that tells no letter.
pub fn stand_in(name: &str, doc: &PdfDocument) -> Result<FontInfo> {
    let entry = |key: &str, value| (key.to_owned(), value);
    let named = |key, value: &str| entry(key, Object::Name(value.to_owned()));
    let font = |entries: Vec<_>| {
        let own = [named("Type", "Font"), named("BaseFont", name)];
        Object::Dictionary(own.into_iter().chain(entries).collect())
    };
    let width = entry("DW", Object::Integer(500));
    let glyphs = font(vec![named("Subtype", "CIDFontType2"), width]);
    let font = font(vec![
        named("Subtype", "Type0"),
        named("Encoding", "Identity-H"),
        entry("DescendantFonts", Object::Array(vec![glyphs])),
    ]);
    FontInfo::from_dict(&font, doc)
}
