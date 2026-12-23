//! Whether a character is a letter or a digit, for texts that are asked often.
//!
//! The standard library looks for a character behind U+00A9 in the runs of its
//! table, which takes some hundred steps. The text of a page is asked in about
//! thirty places, one after the other, and it uses a few hundred characters. So
//! the answers of the standard library are kept, for 64 neighbours at a time.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Blocks of 64 characters, up to U+FFFF. What lies above is rare.
const BLOCKS: usize = 1 << 10;

/// The answers to one question. A bit in the first table says yes, one in the
/// second says no, and none in both that the block was not asked about yet.
/// Each bit is true by itself, so the order of the writes does not matter.
struct Kept {
    yes: [AtomicU64; BLOCKS],
    no: [AtomicU64; BLOCKS],
    ask: fn(char) -> bool,
}

impl Kept {
    const fn new(ask: fn(char) -> bool) -> Self {
        Self {
            yes: [const { AtomicU64::new(0) }; BLOCKS],
            no: [const { AtomicU64::new(0) }; BLOCKS],
            ask,
        }
    }

    #[inline]
    fn get(&self, c: char) -> bool {
        let (block, bit) = (c as usize >> 6, 1 << (c as u32 & 63));
        let Some(yes) = self.yes.get(block) else {
            return (self.ask)(c);
        };
        if yes.load(Relaxed) & bit != 0 {
            return true;
        }
        self.no[block].load(Relaxed) & bit == 0 && self.look(c)
    }

    /// Ask for the whole block of a character.
    #[cold]
    fn look(&self, c: char) -> bool {
        let block = c as u32 >> 6;
        let one = |at: u32| char::from_u32(block << 6 | at).is_some_and(self.ask);
        let yes = (0..64).fold(0, |all, at| all | u64::from(one(at)) << at);
        self.yes[block as usize].store(yes, Relaxed);
        self.no[block as usize].store(!yes, Relaxed);
        (self.ask)(c)
    }
}

static LETTERS: Kept = Kept::new(char::is_alphabetic);
static NUMBERS: Kept = Kept::new(char::is_numeric);

// By value like those of `char`, so that `char::is_letter` can stand for a pattern.
#[allow(clippy::wrong_self_convention)]
pub trait Letter {
    /// The same as [`char::is_alphabetic`].
    fn is_letter(self) -> bool;
    /// The same as [`char::is_alphanumeric`].
    fn is_letter_or_digit(self) -> bool;
}

impl Letter for char {
    #[inline]
    fn is_letter(self) -> bool {
        if self.is_ascii() {
            self.is_ascii_alphabetic()
        } else {
            LETTERS.get(self)
        }
    }

    #[inline]
    fn is_letter_or_digit(self) -> bool {
        if self.is_ascii() {
            self.is_ascii_alphanumeric()
        } else {
            LETTERS.get(self) || NUMBERS.get(self)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character twice: for the first of a block the table is empty.
    #[test]
    fn every_character_gets_the_answer_of_the_standard_library() {
        for _ in 0..2 {
            for c in '\0'..=char::MAX {
                assert_eq!(c.is_letter(), c.is_alphabetic(), "{c:?}");
                assert_eq!(c.is_letter_or_digit(), c.is_alphanumeric(), "{c:?}");
            }
        }
    }
}
