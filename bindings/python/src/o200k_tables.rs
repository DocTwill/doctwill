//! What the tables of the vocabulary and of the characters are made with (`build.rs`) and read with.

/// `[\p{Lu}\p{Lt}\p{Lm}\p{Lo}\p{M}]`: the first part of a word in the pattern of o200k.
pub(crate) const UPPER: u8 = 1;
/// `[\p{Ll}\p{Lm}\p{Lo}\p{M}]`: the second part.
pub(crate) const LOWER: u8 = 2;
pub(crate) const LETTER: u8 = 4;
pub(crate) const NUMBER: u8 = 8;
pub(crate) const SPACE: u8 = 16;

/// Three slots of five are taken.
pub(crate) const SLOTS: usize = 5 << 16;
/// The part of a slot that holds the place of a token. The rest is a piece of its hash.
pub(crate) const OFFSET: u32 = (1 << 21) - 1;

pub(crate) fn slot(hash: u64) -> usize {
    (((hash >> 32) * SLOTS as u64) >> 32) as usize
}

pub(crate) fn tag(hash: u64) -> u32 {
    (hash as u32) & !OFFSET
}

/// The tables are read on another machine than the one that made them, so nothing here depends on
/// the order of bytes in a word.
pub(crate) fn hash(text: &[u8]) -> u64 {
    let short = |at: usize| u64::from(u32::from_le_bytes(text[at..][..4].try_into().unwrap()));
    let long = |at: usize| u64::from_le_bytes(text[at..][..8].try_into().unwrap());
    let n = text.len();
    let (a, b) = match n {
        0 => (0, 0),
        1..4 => (
            u64::from(text[0]) | u64::from(text[n / 2]) << 8 | u64::from(text[n - 1]) << 16,
            0,
        ),
        4..=8 => (short(0), short(n - 4)),
        _ => {
            let (mut a, mut at) = (0, 0);
            while n - at > 16 {
                a = fold(a ^ long(at), long(at + 8));
                at += 16;
            }
            // The last sixteen bytes, or two words that overlap.
            (a ^ long(n.saturating_sub(16)), long(n - 8))
        }
    };
    fold(a ^ n as u64, b)
}

fn fold(a: u64, b: u64) -> u64 {
    let product = u128::from(a ^ 0x9e37_79b9_7f4a_7c15) * u128::from(b ^ 0xe703_7ed1_a0b4_28db);
    product as u64 ^ (product >> 64) as u64
}
