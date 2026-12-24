//! Exact ordinary o200k counts for the workbook and table readers. The
//! vocabulary is compiled into the programs that request this feature.
mod o200k;
mod o200k_tables;
use o200k_tables::{LETTER, LOWER, NUMBER, SPACE, UPPER};
// Bound stored text independently of the input. A miss is always measured,
// including when a document has filled the cache. Longer pieces share their own room.
const KEY: usize = 96;
/// A register of companies or places has some twenty thousand different words.
const ENTRIES: usize = 1 << 16;
/// Made for short texts, and seeded anew in each process.
type HashMap<K, V> = std::collections::HashMap<K, V, foldhash::fast::RandomState>;

/// The pieces that were measured last. A passage is measured several times while it is made, so its
/// words come back soon if they do at all.
#[derive(Default)]
struct Recent {
    now: HashMap<Box<str>, u32>,
    bytes: usize,
    /// Those before the last time that there was no more room. One that is asked for stays.
    before: HashMap<Box<str>, u32>,
}

impl Recent {
    const ENTRIES: usize = 1 << 13;
    const BYTES: usize = 1 << 20;

    fn get(&mut self, piece: &str) -> Option<u32> {
        if let Some(&count) = self.now.get(piece) {
            return Some(count);
        }
        let (piece, count) = self.before.remove_entry(piece)?;
        self.put(piece, count);
        Some(count)
    }

    fn put(&mut self, piece: Box<str>, count: u32) {
        if piece.len() > Self::BYTES / 8 {
            return;
        }
        if self.now.len() == Self::ENTRIES || self.bytes + piece.len() > Self::BYTES {
            std::mem::swap(&mut self.now, &mut self.before);
            self.now.clear();
            self.bytes = 0;
        }
        self.bytes += piece.len();
        self.now.insert(piece, count);
    }
}

/// Bounded cache shared by the measurements of one document.
#[derive(Default)]
pub struct Counter {
    counts: HashMap<Box<str>, u32>,
    /// Those that find no room there.
    recent: Recent,
    retained: usize,
}
impl Counter {
    /// Whether there is room for another long piece.
    fn charge(&mut self, text: &str) -> bool {
        let fits = text.len() <= (32 << 20) - self.retained;
        self.retained += if fits { text.len() } else { 0 };
        fits
    }

    pub fn tokens(&mut self, text: &str) -> usize {
        let (mut at, mut total) = (0, 0);
        while at < text.len() {
            let (end, count) = self.next(text, at);
            (at, total) = (end, total + count);
        }
        total
    }

    /// The end of the piece that starts here, or of all digits, and its tokens.
    pub fn next(&mut self, text: &str, at: usize) -> (usize, usize) {
        let mut end = at;
        while text.as_bytes().get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        // The o200k vocabulary has every one-, two- and three-digit ASCII number. Its numeric
        // pattern takes three at a time. Digits of other scripts join those before them.
        if end > at && kind(text, end).0 & NUMBER == 0 {
            return (end, (end - at).div_ceil(3));
        }
        let end = boundary(text, at);
        if end - at == 1 {
            return (end, 1);
        }
        let piece = &text[at..end];
        let known = self.counts.get(piece).copied();
        if let Some(count) = known.or_else(|| self.recent.get(piece)) {
            return (end, count as usize);
        }
        let count = o200k::count(piece.as_bytes());
        if self.counts.len() < ENTRIES && (piece.len() <= KEY || self.charge(piece)) {
            self.counts.insert(piece.into(), count as u32);
        } else {
            self.recent.put(piece.into(), count as u32);
        }
        (end, count)
    }
}

/// The tokens of a text, without a cache.
pub fn ordinary(text: &str) -> usize {
    let mut count = 0;
    pieces(text, |piece| count += o200k::count(piece));
    count
}

/// The ends of the tokens of a text, in order.
pub fn ends(text: &str, mut end: impl FnMut(usize)) {
    let mut start = 0;
    pieces(text, |piece| {
        o200k::ends(piece, |at| end(start + at));
        start += piece.len();
    })
}

fn pieces(text: &str, mut each: impl FnMut(&[u8])) {
    let mut at = 0;
    while at < text.len() {
        let end = boundary(text, at);
        each(&text.as_bytes()[at..end]);
        at = end;
    }
}

// The table of kinds below knows of each character what the pattern of o200k asks about it. One
// without any kind is a sign.
/// Behind the text.
const END: u8 = 32;

const ASCII: [u8; 128] = {
    let mut kinds = [0; 128];
    let mut at = 0;
    while at < 128 {
        kinds[at] = match at as u8 {
            b'A'..=b'Z' => UPPER | LETTER,
            b'a'..=b'z' => LOWER | LETTER,
            b'0'..=b'9' => NUMBER,
            b' ' | b'\t'..=b'\r' => SPACE,
            _ => 0,
        };
        at += 1;
    }
    kinds
};

/// The kind of the character at a place, and its length.
#[inline(always)]
fn kind(text: &str, at: usize) -> (u8, usize) {
    match text.as_bytes().get(at) {
        Some(&byte) if byte.is_ascii() => (ASCII[usize::from(byte)], 1),
        Some(_) => wide(text, at),
        None => (END, 0),
    }
}

#[inline(never)]
fn wide(text: &str, at: usize) -> (u8, usize) {
    // Each 256 characters share a page.
    static PAGES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pages"));
    static PLACES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/places"));
    let c = text[at..].chars().next().expect("a character");
    let page = usize::from(PLACES[c as usize >> 8]);
    (PAGES[page << 8 | c as usize & 255], c.len_utf8())
}

/// The end of the characters from here on that all have one of these kinds.
fn run(text: &str, mut at: usize, kinds: u8) -> usize {
    loop {
        match kind(text, at) {
            (kind, size) if kind & kinds != 0 => at += size,
            _ => return at,
        }
    }
}

/// The end of a word that starts here, capitals and then small letters, and that of its capitals.
/// Letters without case and combining marks stand for both.
fn word(text: &str, from: usize) -> (Option<usize>, usize) {
    let (mut at, mut both) = (from, None);
    loop {
        let (kind, size) = kind(text, at);
        if kind & UPPER == 0 {
            break;
        }
        at += size;
        if kind & LOWER != 0 {
            both = Some(at);
        }
    }
    let end = run(text, at, LOWER);
    // Without small letters the capitals give back what they took, up to one that can stand for both.
    (if end > at { Some(end) } else { both }, at)
}

/// The end of the match of tiktoken-rs's O200K_BASE_PAT_STR that starts here. Order matters: a
/// single punctuation mark can start a word, whereas a run of marks belongs together.
fn boundary(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    let line = |at: usize| matches!(bytes.get(at), Some(b'\r' | b'\n'));
    let (first, size) = kind(text, at);
    if first & NUMBER != 0 {
        return (1..3).fold(at + size, |end, _| match kind(text, end) {
            (kind, size) if kind & NUMBER != 0 => end + size,
            _ => end,
        });
    }
    if !line(at) {
        // Anything but a letter can stand before a word. A mark is also a word of its own, and that
        // goes before capitals alone.
        let start = if first & LETTER == 0 { at + size } else { at };
        let (whole, capitals) = word(text, start);
        let mark = start > at && first & UPPER != 0;
        let end = whole.unwrap_or(if mark { start } else { capitals });
        if end > start || mark {
            return end + suffix(&bytes[end..]);
        }
    }
    let start = at + usize::from(bytes[at] == b' ');
    let mut end = start;
    loop {
        match kind(text, end) {
            (kind, size) if kind & (SPACE | LETTER | NUMBER | END) == 0 => end += size,
            _ => break,
        }
    }
    if end > start {
        while line(end) || bytes.get(end) == Some(&b'/') {
            end += 1;
        }
        return end;
    }
    // A whitespace run ends at its last line break. Otherwise it leaves
    // one space for the following word when the run has more than one.
    let end = run(text, at, SPACE);
    let space = &text[at..end];
    if let Some(last) = space.rfind(['\r', '\n']) {
        return at + last + 1;
    }
    let last = space.chars().next_back().map_or(0, char::len_utf8);
    if end < text.len() && end - at > last {
        end - last
    } else {
        end
    }
}

/// Length of `'s`, `'t`, `'re`, `'ve`, `'m`, `'ll` or `'d` in any case at the start of a text.
fn suffix(text: &[u8]) -> usize {
    let Some(rest) = text.strip_prefix(b"'") else {
        return 0;
    };
    // Without regard to case the long s is an s.
    let ends = ["s", "t", "re", "ve", "m", "ll", "d", "\u{17f}"];
    let end = ends.iter().find(|end| {
        (rest.get(..end.len())).is_some_and(|b| b.eq_ignore_ascii_case(end.as_bytes()))
    });
    end.map_or(0, |end| 1 + end.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiktoken_rs::o200k_base_singleton;
    #[test]
    fn words_without_a_place_for_good_are_remembered_for_a_while() {
        let mut counter = Counter::default();
        // Letters alone are one piece.
        let word = |mut at: usize| {
            let mut word = String::from("q");
            for _ in 0..5 {
                word.push((b'a' + (at % 26) as u8) as char);
                at /= 26;
            }
            word
        };
        let known = |counter: &Counter, word: String| {
            let recent = &counter.recent;
            [&counter.counts, &recent.now, &recent.before]
                .map(|words| words.contains_key(word.as_str()))
        };
        let last = ENTRIES + 3 * Recent::ENTRIES;
        for at in 0..=last {
            // The first one that found no place is asked for again and again.
            for word in [word(at), word(at), word(at.min(ENTRIES))] {
                assert_eq!(counter.tokens(&word), ordinary(&word));
            }
        }
        assert_eq!(counter.counts.len(), ENTRIES);
        assert_eq!(known(&counter, word(0)), [true, false, false]);
        assert_eq!(known(&counter, word(ENTRIES)), [false, true, false]);
        assert_eq!(known(&counter, word(ENTRIES + 1)), [false; 3]);
        assert_eq!(known(&counter, word(last)), [false, true, false]);
        let recent = &mut counter.recent;
        assert!(recent.now.len().max(recent.before.len()) <= Recent::ENTRIES);
        // Long ones do not fill it either, and one that is too long finds no place.
        for (at, times, found) in (0..200)
            .map(|at| (at, 3000, Some(7)))
            .chain([(0, 30_000, None)])
        {
            let long = word(at).repeat(times);
            assert_eq!(recent.get(&long), None);
            recent.put(long.as_str().into(), 7);
            assert_eq!(recent.get(&long), found);
            assert!(recent.bytes <= Recent::BYTES);
        }
    }

    #[test]
    fn each_token_of_the_vocabulary_is_one_and_in_the_order_of_the_ranks() {
        let encoder = o200k_base_singleton();
        let mut last = 0;
        for rank in 0..199_998 {
            let token = encoder.decode_bytes(&[rank]).unwrap();
            assert_eq!(o200k::count(&token), 1);
            let place = o200k::place(&token);
            assert!(place > last && place != o200k::NONE, "{token:?}");
            last = place;
        }
        assert!(encoder.decode_bytes(&[199_998]).is_err());
        assert_eq!(o200k::place(b""), o200k::NONE);
        assert_eq!(o200k::place(b"\xff\xfe\xfd"), o200k::NONE);
    }
}
