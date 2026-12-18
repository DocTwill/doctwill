//! Codes of a bare CFF program that its own widths prove to be ASCII.
//!
//! A CFF program names its glyphs through its charset; a Top DICT without the
//! charset operator falls back to the predefined ISOAdobe names (CFF spec,
//! Top DICT defaults). A program that lists a custom encoding of its own but
//! leaves the charset out has thus written down which codes it uses, not what
//! the glyphs are called: its glyphs come in the order of its codes, and the
//! default names then say `five` for the glyph shown for `A`. Where the font
//! dictionary gives neither an encoding nor a ToUnicode map, the widths it
//! lists for each code are the file's only other word on the glyphs. They prove
//! ASCII when letters of known proportions fit the codes of those letters and
//! do not fit the codes the default names give them. Codes from 0x80 up have no
//! such proof and are told as glyphs without a character.

use std::collections::HashMap;

/// A narrow letter (`i j l . ,`) is at most this share of `n`. Text faces give
/// 0.40 (Helvetica's `i`) to 0.58 (Verdana's period); a monospaced face gives
/// 1.0. Half of it (0.375) would refuse Helvetica, double of it accepts a
/// monospaced face, so it sits between the widest narrow letter and 1.0.
const NARROW: f32 = 0.75;

/// A wide letter (`m M W`) is at least this share of `n`. Text faces give 1.36
/// (Verdana's `M`) to 1.9 (Times' `W`). Halfway to 1.0 (1.125) still parts them
/// from `n`; 1.5, double the margin, would refuse Helvetica's `m`.
const WIDE: f32 = 1.25;

/// Width tests that must hold, among: each narrow letter, each wide letter, and
/// the digits as one (they share one width in text faces). One narrow and one
/// wide letter fit a wrong reading by chance about once in 25 (a quarter of a
/// Latin face is narrow, a sixth wide); four tests about once in a thousand.
/// Two would let such chance through; eight would refuse a short subset.
const TESTS: usize = 4;

/// Whether the widths of the codes `code_of` gives each letter fit a Latin
/// text face: `n` known, each narrow letter narrow, each wide letter wide, the
/// digits of one width, and enough of these tested.
fn fits(code_of: impl Fn(char) -> Option<u8>, width: &impl Fn(u8) -> Option<f32>) -> bool {
    let w = |c: char| {
        code_of(c)
            .and_then(width)
            .filter(|w| w.is_finite() && *w > 0.0)
    };
    let Some(n) = w('n') else {
        return false;
    };
    let mut narrow = 0;
    for c in ['i', 'j', 'l', '.', ','] {
        match w(c) {
            Some(x) if x > NARROW * n => return false,
            Some(_) => narrow += 1,
            None => {}
        }
    }
    let mut wide = 0;
    for c in ['m', 'M', 'W'] {
        match w(c) {
            Some(x) if x < WIDE * n => return false,
            Some(_) => wide += 1,
            None => {}
        }
    }
    let digits: Vec<f32> = ('0'..='9').filter_map(w).collect();
    let mut one = 0;
    if digits.len() >= 2 {
        if digits.iter().any(|d| (d - digits[0]).abs() > 0.5) {
            return false;
        }
        one = 1;
    }
    narrow > 0 && wide > 0 && narrow + wide + one >= TESTS
}

/// The character StandardEncoding gives a printable ASCII code.
fn standard(code: u8) -> char {
    match code {
        0x27 => '\u{2019}',
        0x60 => '\u{2018}',
        _ => code as char,
    }
}

/// Whether the default names contradict the standard reading of most of the
/// printable ASCII codes the program lists. A face named rightly agrees at
/// nearly every code; a program numbered anew disagrees at nearly every code.
/// More than half parts the two; a quarter would let a face with a few
/// misplaced names be read anew, all of them would refuse a face whose space
/// or one letter happens to fall into place.
pub fn contradicted(codes: &[u8], names: &HashMap<u8, char>) -> bool {
    let printable: Vec<u8> = codes
        .iter()
        .copied()
        .filter(|c| (0x21..=0x7E).contains(c))
        .collect();
    let against = printable
        .iter()
        .filter(|&&c| {
            names
                .get(&c)
                .is_none_or(|&n| n != c as char && n != standard(c))
        })
        .count();
    !printable.is_empty() && 2 * against > printable.len()
}

/// ASCII for the codes 0x20 to 0x7E that `codes` lists, when the widths prove
/// it: most printable codes read by `names` (the program's default names)
/// contradict the standard reading, the widths fit ASCII and do not fit the
/// names. Codes outside that range are unproven: they read U+FFFD, which the
/// reader leaves out and counts as glyphs without a Unicode mapping, instead of
/// the default name the glyph number would give them. `None` keeps the names.
pub fn ascii_by_widths(
    codes: &[u8],
    names: &HashMap<u8, char>,
    width: impl Fn(u8) -> Option<f32>,
) -> Option<HashMap<u8, char>> {
    if !contradicted(codes, names) {
        return None;
    }
    let ascii = |c: char| u8::try_from(c).ok().filter(|code| codes.contains(code));
    let named = |c: char| {
        codes
            .iter()
            .copied()
            .find(|code| names.get(code) == Some(&c))
    };
    if !fits(ascii, &width) || fits(named, &width) {
        return None;
    }
    Some(
        codes
            .iter()
            .map(|&c| match c {
                0x20..=0x7E => (c, c as char),
                _ => (c, char::REPLACEMENT_CHARACTER),
            })
            .collect(),
    )
}
