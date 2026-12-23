// Added by DocTwill to pdf_oxide 0.3.78.
//! Text in a font that the file does not have, or that cannot be read.
//!
//! Its strings are read as ASCII, which is what most fonts with codes of one byte say. The codes of a
//! composite font are numbers of glyphs with two bytes: `october` in Times New Roman became `RFWREHU`.
//! Some programs, such as mPDF, write the characters themselves in two bytes.
use super::FontInfo;
use crate::content::operators::{Operator, TextElement};
use crate::{document::PdfDocument, error::Result, object::Object};

/// The strings that an operator shows.
pub fn strings(op: &Operator) -> Vec<&[u8]> {
    match op {
        Operator::Tj { text } | Operator::Quote { text } | Operator::DoubleQuote { text, .. } => {
            vec![text]
        }
        Operator::TJ { array } => {
            let strings = array.iter().filter_map(|part| match part {
                TextElement::String(text) => Some(text.as_slice()),
                TextElement::Offset(_) => None,
            });
            strings.collect()
        }
        _ => vec![],
    }
}

/// What the codes of two bytes on a page are, by how often each of them stands there.
#[derive(Default)]
pub struct Codes {
    all: usize,
    /// Control characters in Unicode. The blank, the figures and the points are there in the
    /// order in which most fonts have their glyphs.
    low: usize,
    blanks: usize,
    /// The small letters in Unicode, and those in the order of most fonts.
    letters: usize,
    glyphs: usize,
}

impl Codes {
    pub fn add(&mut self, text: &[u8]) {
        let (pairs, []) = text.as_chunks::<2>() else {
            return;
        };
        for pair in pairs {
            let code = u16::from_be_bytes(*pair);
            self.all += 1;
            self.low += usize::from(code < 32);
            self.blanks += usize::from(code == 32);
            self.letters += usize::from(matches!(code, 97..=122 | 0x3b1..=0x3c9 | 0x430..=0x44f));
            self.glyphs += usize::from(matches!(code, 68..=93));
        }
    }

    /// Whether the codes are the characters themselves. A page of capitals has blanks at least.
    pub fn are_characters(&self) -> bool {
        50 * self.low <= self.all && (self.letters > self.glyphs || 20 * self.blanks > self.all)
    }
}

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

/// A font with codes of two bytes. It tells no letter, or that the codes are `characters`.
pub fn stand_in(name: &str, characters: bool, doc: &PdfDocument) -> Result<FontInfo> {
    let entry = |key: &str, value| (key.to_owned(), value);
    let named = |key, value: &str| entry(key, Object::Name(value.to_owned()));
    let font = |entries: Vec<_>| {
        let own = [named("Type", "Font"), named("BaseFont", name)];
        Object::Dictionary(own.into_iter().chain(entries).collect())
    };
    let width = entry("DW", Object::Integer(500));
    let glyphs = font(vec![named("Subtype", "CIDFontType2"), width]);
    let mut entries = vec![
        named("Subtype", "Type0"),
        named("Encoding", "Identity-H"),
        entry("DescendantFonts", Object::Array(vec![glyphs])),
    ];
    entries.extend(characters.then(|| named("ToUnicode", "Identity-H")));
    let font = font(entries);
    FontInfo::from_dict(&font, doc)
}
