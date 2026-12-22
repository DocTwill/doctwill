// Added by DocTwill to pdf_oxide 0.3.78.
//! What the codes of a font stand for, once somebody has asked.
//!
//! Each glyph of a page is asked for several times. A map behind a lock, which
//! gave a new copy of the text each time, took a thirtieth of the time of a
//! PDF. Nearly every code stands for one character, and a number says which.
use std::ops::Deref;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;

/// The codes that differ only in their last byte. A character is written as
/// the number after its own.
type Block = OnceLock<Box<[AtomicU32; 256]>>;

/// Nobody has asked yet.
const NEW: u32 = 0;
/// The code has no text.
const NONE: u32 = u32::MAX;
/// The text is not one character.
const OTHER: u32 = u32::MAX - 1;

#[derive(Debug, Default)]
pub struct KnownTexts {
    /// Codes below 256: those that nobody knows the width of, and those of one byte.
    short: [Block; 2],
    /// Codes of two bytes, by their first one.
    long: OnceLock<Box<[Block; 256]>>,
}

impl KnownTexts {
    /// The text of a code of `width` bytes. `ask` finds it, always the same.
    pub(crate) fn text(
        &self,
        code: u32,
        width: usize,
        ask: impl FnOnce() -> Option<String>,
    ) -> Option<GlyphText> {
        let [.., first, last] = code.to_be_bytes();
        let block = match width {
            0 | 1 if code < 1 << 8 => &self.short[width],
            2 if code < 1 << 16 => {
                let blocks = || Box::new(std::array::from_fn(|_| Block::new()));
                &self.long.get_or_init(blocks)[usize::from(first)]
            }
            _ => return ask().map(GlyphText::Other),
        };
        let block = block.get_or_init(|| Box::new([const { AtomicU32::new(NEW) }; 256]));
        let known = &block[usize::from(last)];
        match known.load(Relaxed) {
            NEW | OTHER => {}
            NONE => return None,
            next => return char::from_u32(next - 1).map(GlyphText::one),
        }
        let text = ask();
        let mut chars = text.as_deref().unwrap_or_default().chars();
        let found = match (&text, chars.next(), chars.next()) {
            (None, ..) => NONE,
            (_, Some(c), None) => u32::from(c) + 1,
            _ => OTHER,
        };
        known.store(found, Relaxed);
        text.map(GlyphText::Other)
    }
}

/// The text of a glyph.
#[derive(Clone, Debug)]
pub(crate) enum GlyphText {
    /// One character in UTF-8, and its length.
    One([u8; 4], usize),
    Other(String),
}

impl GlyphText {
    fn one(c: char) -> Self {
        let mut bytes = [0; 4];
        let length = c.encode_utf8(&mut bytes).len();
        Self::One(bytes, length)
    }
}

impl PartialEq for GlyphText {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Deref for GlyphText {
    type Target = str;

    fn deref(&self) -> &str {
        match self {
            Self::One(bytes, length) => std::str::from_utf8(&bytes[..*length]).unwrap_or_default(),
            Self::Other(text) => text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_text_is_the_text_that_was_found() {
        let known = KnownTexts::default();
        let texts = [
            None,
            Some(""),
            Some("\0"),
            Some("a"),
            Some("\u{e9}"),
            Some("\u{4e00}"),
            Some("\u{10ffff}"),
            Some("ffi"),
            Some("e\u{301}"),
        ];
        // One code has another text for each width.
        for _ in 0..3 {
            for (width, limit) in [(0, 1u32 << 17), (1, 300), (2, 1 << 17), (3, 1 << 17)] {
                for code in (0..limit).step_by(37) {
                    let text = texts[(code as usize + width) % texts.len()];
                    let found = known.text(code, width, || text.map(str::to_owned));
                    assert_eq!(found.as_deref(), text, "{code} {width}");
                }
            }
        }
        // Nobody asks a second time for one character, or for none.
        for code in [0, 37, 74, 111] {
            let text = texts[(code as usize + 1) % texts.len()];
            let found = known.text(code, 1, || Some("again".to_owned()));
            let one = text.is_none_or(|text| text.chars().count() == 1);
            assert_eq!(found.as_deref(), if one { text } else { Some("again") });
        }
    }
}
