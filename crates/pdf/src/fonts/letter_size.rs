//! The size of the letters of a Type 3 font.
//!
//! Tf sets a size, and FontMatrix says what the numbers of a glyph mean in it (ISO 32000-1,
//! 9.6.5). For most Type 3 fonts that size is the one of the letters. Some converters from
//! PostScript give the bitmaps of a printer in its dots and set the size 1, and the text
//! matrix makes 0.12 points of a dot: one letter is 40 em wide then. Every rule that measures
//! a gap or a heading by the size needs the real one, and the widths of the letters tell it.
//!
//! Added by DocTwill.
use super::font_dict::{FontInfo, Std14Flags};

/// Letters of any face are half to twice as wide as those of Times. A font of which they are
/// this many times as wide has another size than Tf says.
const ODD: f32 = 4.0;

const TIMES: Std14Flags = Std14Flags {
    is_times: true,
    is_courier: false,
    is_bold: false,
    is_bold_italic: false,
    is_helvetica: false,
    is_italic: false,
};

impl FontInfo {
    /// How many times as large as the size of Tf the letters are: 1 but for the fonts above.
    pub(crate) fn letter_scale(&self) -> f32 {
        if self.subtype != "Type3" {
            return 1.0;
        }
        *self.letter_scale_memo.get_or_init(|| self.told_scale())
    }

    /// A glyph space unit in the size of the letters.
    pub(crate) fn letter_unit(&self) -> f32 {
        self.font_matrix_a / self.letter_scale()
    }

    fn told_scale(&self) -> f32 {
        let (Some(widths), Some(first)) = (&self.widths, self.first_char) else {
            return 1.0;
        };
        let letters = self.get_byte_to_char_table();
        let unit = 1000.0 * self.font_matrix_a.abs();
        // Beside letters and digits, what the widths of a font say if it names no letters.
        let (mut known, mut all) = (Vec::new(), Vec::new());
        for (code, width) in (first..256).zip(widths) {
            let width = width * unit;
            if !width.is_finite() || width <= 0.0 {
                continue;
            }
            all.push(width / 500.0);
            let letter = letters[code as usize];
            if letter.is_alphanumeric() {
                let usual = self.std14_unicode_width(TIMES, true, false, letter);
                known.extend(usual.map(|usual| width / usual));
            }
        }
        let mut told = if known.len() >= 3 { known } else { all };
        if told.is_empty() {
            return 1.0;
        }
        let middle = told.len() / 2;
        let scale = *told.select_nth_unstable_by(middle, f32::total_cmp).1;
        if scale >= ODD {
            scale
        } else {
            1.0
        }
    }
}
