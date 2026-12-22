// Added by DocTwill to pdf_oxide 0.3.78.
//! The orders in which the makers of fonts put the characters.

/// The place of the letters in the order of Windows: behind three glyphs for no
/// character stand the blank, `!` and all others up to `~`.
pub(super) const WINDOWS: i32 = 29;

/// The place in the order of Adobe, where one glyph stands before the blank.
pub(super) const ADOBE: i32 = 31;

/// The letters, figures and signs from `!` to `~` behind a shift.
pub(super) fn ascii(number: u32, shift: i32) -> Option<char> {
    let code = u32::try_from(i64::from(number) + i64::from(shift)).ok()?;
    char::from_u32(code).filter(char::is_ascii_graphic)
}
