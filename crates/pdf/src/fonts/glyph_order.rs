// Added by DocTwill to pdf_oxide 0.3.78.
//! The characters of a font that only numbers its glyphs.
//!
//! Many programs put a font into a file without saying which glyph is which
//! character. There is no ToUnicode, and a glyph has a number instead of a name:
//! a name such as C84. The number is rarely arbitrary. In nearly every font the glyphs stand in the order of the
//! characters, so that one shift leads from the number to the character. It is 0
//! where the number is the code of the character, and 29 in the fonts of Windows.
//!
//! Which shift it is, and whether there is one, is a guess, and wrong letters are
//! worse than none. So the glyphs must prove it by their form. A guess counts if
//! nearly all glyphs have the edges of the characters that it gives them, and if
//! their widths go with the widths of common fonts. Without that the glyphs stay
//! without a character, and so does a glyph that does not fit its own one,
//! whatever the others prove.
use super::character_order::{ascii, ADOBE, WINDOWS};
use super::font_dict::FontInfo;
use super::glyph_likeness::{heights, is_like, is_same, likeness};
use super::shown_glyphs::{shown_glyphs, Numbering, Shown, NUMBERINGS};
use std::collections::HashMap;

/// Glyphs that must fit their characters. One fits by chance in one of two or
/// three cases, so ten do once in some thousands, before their widths count.
/// With five of them one font in ten was read wrongly, with twenty the fonts of
/// titles would stay without letters.
pub(super) const LEAST: usize = 10;

/// How much the widths must go with those of a common font (correlation), and
/// for a shift that is rare. A wrong guess has 0 on average and seldom more than
/// 0.6, a right one 0.9 and more except for handwriting.
const ALIKE: f32 = 0.8;
const VERY_ALIKE: f32 = 0.9;

/// The part of the glyphs that a guess must give a character. A font with an
/// order of its own can have a few capitals where they fit by chance, and its
/// other letters far away. A font that is there as a whole has many glyphs
/// besides letters, but then more than forty letters fit.
const SHARE: f32 = 0.4;
const MANY: usize = 40;

/// All shifts for a number, the usual ones first. Between the start of the font
/// and the blank other makers put none to six glyphs.
const SHIFTS: [i32; 9] = [WINDOWS, 0, ADOBE, 30, 28, 27, 32, 26, 25];

/// What a guess makes of the glyphs.
pub(super) struct Reading {
    /// The glyphs that fit their characters, and those that do not.
    pub text: Vec<(u16, char)>,
    misfits: Vec<(u16, char)>,
    alike: Option<f32>,
    /// The part of the glyphs that it gives a character, without those that have
    /// one of another script already.
    pub share: f32,
}

impl Reading {
    /// Read the glyphs by a guess: the character for a number.
    pub fn new(
        glyphs: &[Shown],
        numbering: Numbering,
        guess: &dyn Fn(u32) -> Option<char>,
    ) -> Option<Self> {
        let guessed = glyphs.iter().filter_map(|glyph| {
            let c = guess(glyph.numbers[numbering as usize]?)?;
            Some((glyph, c))
        });
        let guessed: Vec<_> = guessed.collect();
        if guessed.len() < LEAST {
            return None;
        }
        let is_open = |glyph: &&Shown| glyph.known.is_none_or(|c| c.is_ascii());
        let open = glyphs.iter().filter(is_open).count();
        let read: Vec<_> = guessed.iter().map(|(glyph, c)| (*c, glyph.form)).collect();
        let heights = heights(&read)?;
        let (right, wrong): (Vec<_>, Vec<_>) =
            guessed.iter().partition(|(glyph, c)| match glyph.known {
                Some(known) => is_same(known, *c),
                None => is_like(*c, glyph.form, heights) != Some(false),
            });
        let keys =
            |read: Vec<(&Shown, char)>| read.iter().map(|(glyph, c)| (glyph.key, *c)).collect();
        Some(Self {
            alike: likeness(&read),
            share: guessed.len() as f32 / open.max(1) as f32,
            text: keys(right),
            misfits: keys(wrong),
        })
    }

    /// Whether the glyphs prove the guess: `more` of them than usual must fit,
    /// and at most this part of a hundred may not.
    pub fn is_proven(&self, more: usize, misfits: usize, alike: f32) -> bool {
        let fits = self.text.len();
        if fits < LEAST + more
            || 100 * self.misfits.len() > misfits * (fits + self.misfits.len())
            || self.share < SHARE && fits < MANY
        {
            return false;
        }
        match self.alike {
            Some(found) => found >= alike,
            // All letters of a typewriter have one width. More must fit.
            None => alike == ALIKE && 2 * fits >= 3 * LEAST && 20 * self.misfits.len() <= fits,
        }
    }

    pub fn rank(&self) -> f32 {
        self.text.len() as f32 - 3. * self.misfits.len() as f32 + self.alike.unwrap_or(0.)
    }
}

/// The order of the glyphs of a font, proven by their forms.
#[derive(Clone, Debug)]
pub(super) struct GlyphOrder {
    text: HashMap<u16, char>,
}

impl GlyphOrder {
    fn new(font: &FontInfo) -> Option<Self> {
        let glyphs = shown_glyphs(font)?;
        if glyphs.len() < LEAST {
            return None;
        }
        let mut proven = proven(&glyphs).into_iter();
        let (shift, best) = proven.next()?;
        let mut latin: HashMap<u16, char> = best.text.iter().copied().collect();
        // Two guesses that both hold and differ prove nothing.
        let mut others = proven.flat_map(|(_, other)| other.text);
        if others.any(|(key, c)| latin.get(&key).is_some_and(|known| *known != c)) {
            return None;
        }
        // The name of a glyph says more than its form, which a maker is free to
        // draw.
        if latin.len() >= 2 * LEAST && 20 * best.misfits.len() <= latin.len() {
            latin.extend(best.misfits);
        }
        // All figures look alike. In a rare order they can stand one place off the
        // letters, but not if a sign beside them stands right.
        let is_beside = |c: &char| matches!(c, '!'..='/' | ':' | ';');
        if !matches!(shift, 0 | WINDOWS | ADOBE) && !latin.values().any(is_beside) {
            latin.retain(|_, c| !c.is_ascii_digit());
        }
        Some(Self { text: latin })
    }
}

/// The guesses for the characters from `!` to `~` that the glyphs prove, the best
/// one first.
fn proven(glyphs: &[Shown]) -> Vec<(i32, Reading)> {
    let mut proven = Vec::new();
    for numbering in NUMBERINGS {
        for shift in SHIFTS {
            let guess = |number: u32| ascii(number, shift);
            let Some(reading) = Reading::new(glyphs, numbering, &guess) else {
                continue;
            };
            let is_proven = match shift {
                0 | WINDOWS => reading.is_proven(0, 10, ALIKE),
                _ => reading.is_proven(2, 3, VERY_ALIKE),
            };
            if is_proven {
                proven.push((shift, reading));
            }
        }
    }
    proven.sort_by(|a, b| b.1.rank().total_cmp(&a.1.rank()));
    proven
}

impl FontInfo {
    /// The text of a glyph by its place in a proven order. For use only after
    /// the usual ways and the proof of a blank have failed.
    pub(super) fn text_by_order(&self, code: u32) -> Option<String> {
        if self.tex_slots.is_some() || is_pictures(&self.base_font) {
            return None;
        }
        let order = self.glyph_order.get_or_init(|| GlyphOrder::new(self));
        let text = &order.as_ref()?.text;
        text.get(&u16::try_from(code).ok()?).map(char::to_string)
    }

    /// The character that the file itself tells for a byte.
    pub(super) fn told_character(&self, key: u16) -> Option<char> {
        let text = self.char_to_unicode_uncached(key.into(), 0)?;
        let mut characters = text.chars();
        let c = characters.next().filter(|_| characters.next().is_none())?;
        (!is_none(c)).then_some(c)
    }
}

/// Whether a character says nothing: a control character, or one for private use.
fn is_none(c: char) -> bool {
    c.is_control() || matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{fff0}'..='\u{ffff}')
}

/// Whether the name of a font says that it has signs in the place of letters.
/// Greek letters and arrows can have the edges of the letters that they replace.
fn is_pictures(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let mut parts = [
        "symbol", "dingbat", "wingding", "webding", "marlett", "mtextra",
    ]
    .iter();
    parts.any(|part| name.contains(part))
}
