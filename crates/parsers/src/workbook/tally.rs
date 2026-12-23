//! Counts the units of a limit, such as tokens, word by word.
//!
//! A passage grows line by line, and tables repeat their words. So each word is measured once and
//! the sum stands for the text. The borders are places where the tokenizers of language models
//! always cut: before a space, and on both sides of a number. Inside of a word they can need more
//! tokens for the whole than for its parts, so that a word stays whole. Where that is not possible,
//! [`Tally::total`] says that the sum proves nothing.
use super::Count;
use std::{cell::RefCell, rc::Rc};

/// The longest piece that is measured at once, so that no input makes a tokenizer slow.
const PIECE: usize = 192;
/// Bytes of a word that the cache can hold.
const KEY: usize = 30;
const SLOTS: usize = 1 << 14;

/// The bytes of a word, and behind them its count and its length: so it is compared and hashed as
/// four numbers, without a loop over its bytes.
#[derive(Clone, Copy)]
#[repr(align(32))]
struct Slot([u64; 4]);

/// Where the count stands in the last number.
const COUNT: u32 = 48;

impl Slot {
    /// A word of at most [`KEY`] bytes, without its count.
    fn new(word: &[u8]) -> Self {
        let size = word.len();
        let mut numbers = [0; 4];
        let (parts, rest) = word.as_chunks::<8>();
        for (number, part) in numbers.iter_mut().zip(parts) {
            *number = u64::from_le_bytes(*part);
        }
        // The last bytes, together with some that stand before them, where there are any.
        numbers[parts.len()] = if let (1.., Some(end)) = (rest.len(), word.last_chunk::<8>()) {
            u64::from_le_bytes(*end) >> (64 - 8 * rest.len())
        } else if let (Some(start), Some(end)) = (rest.first_chunk::<4>(), rest.last_chunk::<4>()) {
            let end = u64::from(u32::from_le_bytes(*end));
            u64::from(u32::from_le_bytes(*start)) | end << (8 * (rest.len() - 4))
        } else {
            let bytes = rest.iter().rev();
            bytes.fold(0, |number, &b| number << 8 | u64::from(b))
        };
        numbers[3] |= (size as u64) << 56;
        Self(numbers)
    }

    /// Words of one hash only push each other out.
    fn hash(&self) -> usize {
        let [a, b, c, d] = self.0;
        let sum = a
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .wrapping_add(b.wrapping_mul(0xc2b2_ae3d_27d4_eb4f))
            .wrapping_add(c.wrapping_mul(0x1656_67b1_9e37_79f9))
            .wrapping_add(d.wrapping_mul(0xff51_afd7_ed55_8ccd));
        ((sum ^ (sum >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 48) as usize
    }

    /// Whether this is the slot of a word, whatever its count.
    fn holds(&self, word: &Self) -> bool {
        let ([a, b, c, d], [e, f, g, h]) = (self.0, word.0);
        (a ^ e) | (b ^ f) | (c ^ g) | ((d ^ h) & !(0xff << COUNT)) == 0
    }

    fn count(&self) -> usize {
        (self.0[3] >> COUNT) as usize & 0xff
    }
}

/// The words that were measured. Most workbooks have few, so there are slots only for those.
#[derive(Default)]
struct Words {
    /// For each hash the place of its slot, counted from one, or none.
    places: Vec<u16>,
    slots: Vec<Slot>,
}

impl Words {
    fn count(&mut self, word: &str, measure: &Count<'_>) -> usize {
        if self.places.is_empty() {
            self.places = vec![0; SLOTS];
        }
        let mut own = Slot::new(word.as_bytes());
        let place = &mut self.places[own.hash() % SLOTS];
        let slot = usize::from(*place).checked_sub(1);
        if let Some(slot) = slot.map(|slot| &self.slots[slot])
            && slot.holds(&own)
        {
            return slot.count();
        }
        own.0[3] |= (measure(word).min(255) as u64) << COUNT;
        match slot {
            Some(slot) => self.slots[slot] = own,
            None => {
                self.slots.push(own);
                *place = self.slots.len() as u16;
            }
        }
        own.count()
    }
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t'..=b'\r')
}

fn is_line_end(b: u8) -> bool {
    matches!(b, b'\n' | b'\r')
}

/// Part of a word: no space and no digit.
fn is_word(b: u8) -> bool {
    const WORD: [bool; 256] = {
        let (mut word, mut b) = ([true; 256], 0);
        while b < 256 {
            word[b] = !matches!(b as u8, b' ' | b'\t'..=b'\r' | b'0'..=b'9');
            b += 1;
        }
        word
    };
    WORD[usize::from(b)]
}

pub(super) struct Tally<'m> {
    measure: Rc<Count<'m>>,
    words: RefCell<Words>,
    digits: [usize; 3],
}

impl<'m> Tally<'m> {
    pub fn new(measure: Rc<Count<'m>>) -> Self {
        Self {
            words: RefCell::default(),
            // Tokenizers take digits in groups of three, and all groups of one length alike.
            digits: ["7", "42", "365"].map(|digits| measure(digits).max(1)),
            measure,
        }
    }

    fn word(&self, word: &str) -> usize {
        if word.len() > KEY {
            return (self.measure)(word);
        }
        self.words.borrow_mut().count(word, &*self.measure)
    }

    /// Goes through the pieces of a text with the start, the end and the count of each one, until
    /// told to stop. Says whether the text as a whole never counts more than these pieces.
    fn walk(&self, text: &str, visit: &mut dyn FnMut(usize, usize, usize) -> bool) -> bool {
        let bytes = text.as_bytes();
        let (mut at, mut sure) = (0, true);
        // Digits of other scripts join those beside them.
        let digit_before = |at: usize| {
            at > 0
                && bytes[at - 1] >= 0x80
                && text[..at].chars().next_back().is_some_and(char::is_numeric)
        };
        let digit_after = |at: usize| {
            bytes.get(at).is_some_and(|&b| b >= 0x80)
                && text[at..].chars().next().is_some_and(char::is_numeric)
        };
        while at < bytes.len() {
            let start = at;
            let next = |at: usize| bytes.get(at).copied().unwrap_or(b' ');
            if bytes[at].is_ascii_digit() {
                while at < start + 3 && next(at).is_ascii_digit() {
                    at += 1;
                }
                sure &= !digit_before(start) && !digit_after(at);
                if !visit(start, at, self.digits[at - start - 1]) {
                    return sure;
                }
                continue;
            }
            // One space belongs to the word after it, but not to a number.
            at += 1;
            if is_space(bytes[start]) && !(bytes[start] == b' ' && is_word(next(at))) {
                if !visit(start, at, self.word(&text[start..at])) {
                    return sure;
                }
                continue;
            }
            let most = start + PIECE;
            while at < bytes.len() && at < most && is_word(bytes[at]) {
                at += 1;
            }
            while !text.is_char_boundary(at) {
                at += 1;
            }
            if at >= most && at < bytes.len() && is_word(bytes[at]) {
                sure = false;
            } else {
                if bytes[at - 1] >= 0x80 {
                    // Spaces of other kinds join those beside them.
                    let mut back = text[..at].chars().rev().map(char::is_whitespace);
                    let (last, before) = (back.next(), back.next());
                    sure &= last != Some(true)
                        || (before != Some(true) && (at == bytes.len() || !is_space(next(at))));
                }
                // The end of a line can join the mark before it, and a slash after it.
                while at < bytes.len() && at < most && is_line_end(bytes[at]) {
                    at += 1;
                }
                sure &= !(is_line_end(bytes[at - 1]) && matches!(next(at), b'/' | b'\n' | b'\r'));
            }
            if !visit(start, at, self.word(&text[start..at])) {
                return sure;
            }
        }
        sure
    }

    /// The sum over the text, and whether it is proven to be no less than the real count.
    pub fn total(&self, text: &str) -> (usize, bool) {
        let mut sum = 0;
        let sure = self.walk(text, &mut |_, _, count| {
            sum += count;
            true
        });
        (sum, sure)
    }

    pub fn count(&self, text: &str) -> usize {
        self.total(text).0
    }

    /// When deciding whether to join units, a prefix can rule out a
    /// stretch. Use the same sum as count(), stopping at the first excess.
    pub fn fits(&self, text: &str, limit: usize) -> bool {
        self.up_to(text, limit) <= limit
    }

    /// The same sum, or the first one above the limit.
    pub fn up_to(&self, text: &str, limit: usize) -> usize {
        let mut sum = 0;
        self.walk(text, &mut |_, _, count| {
            sum += count;
            sum <= limit
        });
        sum
    }

    /// How many bytes of the text have at most this count.
    pub fn reach(&self, text: &str, room: usize) -> usize {
        let (mut sum, mut end, mut over) = (0, 0, None);
        self.walk(text, &mut |start, at, count| {
            if sum + count <= room {
                (sum, end) = (sum + count, at);
                return true;
            }
            over = Some((start, at));
            false
        });
        // A long word without a place to break, as in Chinese, goes as far as it fits.
        if let Some((start, at)) = over
            && (end == 0 || at - start > KEY)
        {
            let word = &text[start..at];
            let borders: Vec<_> = word.char_indices().map(|(i, _)| i).skip(1).collect();
            let fits = borders.partition_point(|&i| (self.measure)(&word[..i]) <= room - sum);
            if fits > 0 {
                end = start + borders[fits - 1];
            }
        }
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn counts_words_once_and_numbers_by_groups() {
        let calls = Cell::new(0);
        // A tokenizer with words of four bytes.
        let measure = |text: &str| {
            calls.set(calls.get() + 1);
            text.len().div_ceil(4)
        };
        let tally = Tally::new(Rc::new(&measure));
        let before = calls.get();
        let line = "North | 1234567 | North";
        // North 2, ` |` 1, space 1, 123 456 7, ` |` 1, ` North` 2
        assert_eq!(tally.total(line), (2 + 1 + 1 + 3 + 1 + 2, true));
        assert_eq!(calls.get() - before, 4);
        assert_eq!(tally.count(line), 10);
        assert_eq!(calls.get() - before, 4);
        assert!(tally.count(line) >= measure(line));
    }

    #[test]
    fn words_that_take_each_others_place_keep_their_own_counts() {
        // Every word has a count of its own, and more words than places come back again and again.
        let measure = |word: &str| {
            word.bytes()
                .fold(7, |sum, b| (sum * 31 + usize::from(b)) % 251)
        };
        let tally = Tally::new(Rc::new(&measure));
        let words: Vec<_> = (0..3 * SLOTS)
            .map(|n| {
                format!(" w{}", "xyz".repeat(n % 9)) + &(n * 7919).to_string().replace('1', "é")
            })
            .collect();
        for word in words.iter().chain(words.iter().step_by(3)).chain(&words) {
            assert_eq!(tally.word(word), measure(word), "{word}");
        }
        assert!(tally.words.borrow().slots.len() > SLOTS * 3 / 4);
    }

    #[test]
    fn a_slot_holds_one_word_only() {
        // Words of every length, and those that differ from them in one byte, in the last place or in
        // zeros at the end.
        let mut words: Vec<Vec<u8>> = vec![Vec::new()];
        for size in 1..=KEY {
            let word: Vec<u8> = (0..size).map(|at| b'a' + at as u8 % 26).collect();
            for at in 0..size {
                let mut other = word.clone();
                other[at] ^= 0x80;
                words.push(other);
            }
            words.push(vec![0; size]);
            words.push(word);
        }
        for (at, word) in words.iter().enumerate() {
            let mut slot = Slot::new(word);
            assert_eq!(slot.count(), 0);
            slot.0[3] |= 255 << COUNT;
            assert_eq!(slot.count(), 255);
            for (other, word) in words.iter().enumerate() {
                assert_eq!(slot.holds(&Slot::new(word)), at == other, "{word:?}");
            }
        }
    }

    #[test]
    fn a_full_unit_does_not_measure_the_remaining_rows() {
        let calls = Cell::new(0);
        let measure = |s: &str| {
            calls.set(calls.get() + 1);
            s.len()
        };
        let tally = Tally::new(Rc::new(&measure));
        let before = calls.get();
        assert!(!tally.fits("wide header\nmany more rows", 3));
        assert_eq!(calls.get() - before, 1);
        for text in ["", "a 42", " 名称\n12.500", "A\n\nB", &"z".repeat(512)] {
            let n = tally.count(text);
            for limit in [0, n.saturating_sub(1), n, n + 1] {
                assert_eq!(tally.fits(text, limit), n <= limit);
            }
        }
    }

    /// Counts as a tokenizer does that cuts text into words with the space before them, digits in
    /// threes and marks with the line ends behind them, and that takes no word as cheap as the sum
    /// of its parts.
    fn strict(text: &str) -> usize {
        let kind = |c: char| match c {
            c if c.is_whitespace() => 0,
            c if c.is_numeric() => 1,
            _ => 2,
        };
        let chars: Vec<_> = text.chars().collect();
        let (mut i, mut count) = (0, 0);
        while i < chars.len() {
            let start = i;
            let mut own = kind(chars[i]);
            i += 1;
            if own == 0 && chars[start] == ' ' && i < chars.len() && kind(chars[i]) == 2 {
                own = 2;
                i += 1;
            }
            while i < chars.len() && kind(chars[i]) == own && (own != 1 || i - start < 3) {
                i += 1;
            }
            let line = chars[start..i].iter().rposition(|&c| c == '\n');
            if let Some(line) = line.filter(|_| own == 0) {
                i = start + line + 1;
            } else if own == 0 && i < chars.len() && i - start > 1 {
                // The last space goes with what follows.
                i -= 1;
            }
            while own == 2 && i < chars.len() && matches!(chars[i], '\n' | '/') {
                i += 1;
            }
            let size = i - start;
            count += if own == 2 { size * size } else { 1 };
        }
        count
    }

    #[test]
    fn a_sum_that_is_sure_is_never_too_small() {
        let parts = [
            "a", "Bc", " ", "  ", "\n", "1", "234", "²", "(", ").", "/", "表格", "\u{a0}", "…",
            " |", "é", "\u{3000}",
        ];
        let tally = Tally::new(Rc::new(strict));
        let (mut seed, mut sure, mut unsure) = (7u32, 0, 0);
        for _ in 0..20_000 {
            let mut text = String::new();
            for _ in 0..8 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                text.push_str(parts[(seed >> 16) as usize % parts.len()]);
            }
            let (count, proven) = tally.total(&text);
            match proven {
                true => {
                    assert!(strict(&text) <= count, "{text:?}");
                    sure += 1;
                }
                false => unsure += 1,
            }
        }
        assert!(sure > unsure && unsure > 0, "{sure} {unsure}");
        assert!(!tally.total("12²3").1);
        assert!(!tally.total(&"x".repeat(PIECE + 1)).1);
        assert!(tally.total("Nørrebro №5 › 1\u{a0}200 (a/b)\nNext").1);
    }

    #[test]
    fn reach_stops_between_characters() {
        let tally = Tally::new(Rc::new(|text: &str| text.chars().count()));
        let text = "表格 表格 12";
        for room in 0..=text.chars().count() {
            let end = tally.reach(text, room);
            assert!(text.is_char_boundary(end));
            assert!(text[..end].chars().count() <= room);
        }
        assert_eq!(tally.reach(text, 100), text.len());
        // A text without spaces fills the room as well.
        let long = "表".repeat(1000);
        assert_eq!(tally.reach(&long, 40), 40 * "表".len());
    }

    #[test]
    fn long_words_are_measured_in_parts() {
        let longest = Cell::new(0);
        let measure = |text: &str| {
            longest.set(longest.get().max(text.len()));
            text.len()
        };
        let tally = Tally::new(Rc::new(&measure));
        assert_eq!(tally.total(&"ä".repeat(20_000)), (40_000, false));
        assert!(longest.get() <= PIECE + 4);
    }
}
