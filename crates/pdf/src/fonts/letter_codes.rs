//! Letters that a file names by their codes in a font of signs.
//!
//! The glyphs of Symbol and Wingdings have the codes U+F020 to U+F0FF, and some programs
//! write such a code for the letters of any other font: U+F061 for "a". It shows nothing
//! outside of the font, and nobody can read the page. The letter is the one 0xF000 below if
//! the font is one for text, and the widths of its glyphs tell that: in all such fonts "i"
//! is narrow and "m" wide. Signs, notes and letters in another order have other widths.
//!
//! Added by DocTwill.
use super::font_dict::{standard_encoding_lookup, FontInfo, Std14Flags};

/// So many letters and digits tell something by their widths.
const LEAST: usize = 12;
/// How closely the widths follow those of Helvetica or of Times, where 1 is exactly. Of
/// 3,000 fonts for text 89 % reach this, and none of them if its letters change places.
const ALIKE: f32 = 0.9;

const FACES: [Std14Flags; 2] = [face(false), face(true)];

const fn face(is_times: bool) -> Std14Flags {
    Std14Flags {
        is_times,
        is_courier: false,
        is_bold: false,
        is_bold_italic: false,
        is_helvetica: !is_times,
        is_italic: false,
    }
}

/// What Windows has at this code of a font of signs in a font for text.
fn letter(sign: char) -> Option<String> {
    let byte = u8::try_from(u32::from(sign).checked_sub(0xF000)?).ok()?;
    standard_encoding_lookup("WinAnsiEncoding", byte)
}

impl FontInfo {
    /// The letter of this font that its table gives as a code of a font of signs.
    pub(super) fn letter_at(&self, sign: char) -> Option<String> {
        let known = || {
            *self
                .letter_codes_memo
                .get_or_init(|| self.has_letter_widths())
        };
        letter(sign).filter(|_| known())
    }

    fn has_letter_widths(&self) -> bool {
        let Some(table) = self.to_unicode.as_ref().and_then(|table| table.get()) else {
            return false;
        };
        let glyphs = table.sign_codes().filter_map(|(code, sign)| {
            let letter = letter(sign)?.chars().next()?;
            let width = self.get_glyph_width(u16::try_from(code).ok()?);
            let tells = letter.is_ascii_alphanumeric() && width.is_finite() && width > 0.0;
            tells.then_some((letter, width))
        });
        let mut glyphs: Vec<(char, f32)> = glyphs.collect();
        glyphs.sort_by_key(|glyph| glyph.0);
        glyphs.dedup_by_key(|glyph| glyph.0);
        let alike = |face: Std14Flags| {
            let usual = |c: char| self.std14_unicode_width(face, face.is_times, false, c);
            let pairs = glyphs
                .iter()
                .filter_map(|(c, width)| Some((*width, usual(*c)?)));
            alike(&pairs.collect::<Vec<_>>()) >= ALIKE
        };
        glyphs.len() >= LEAST && FACES.into_iter().any(alike)
    }
}

/// How closely the numbers of these pairs follow each other: their correlation. It is no
/// number if one side has the same everywhere.
fn alike(pairs: &[(f32, f32)]) -> f32 {
    let count = pairs.len() as f32;
    let sum = |of: &dyn Fn(&(f32, f32)) -> f32| pairs.iter().map(of).sum::<f32>();
    let (a, b) = (sum(&|pair| pair.0) / count, sum(&|pair| pair.1) / count);
    let both = sum(&|pair| (pair.0 - a) * (pair.1 - b));
    let own = sum(&|pair| (pair.0 - a).powi(2)) * sum(&|pair| (pair.1 - b).powi(2));
    both / own.sqrt()
}
