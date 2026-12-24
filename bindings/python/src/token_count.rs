//! Count the ordinary o200k tokens of structured text. A table or an evidence
//! packet repeats the same words and punctuation around different numbers.
//! Cache the counts of complete regex matches for this document or table only.
//! BPE never merges across those boundaries. The vocabulary measures each
//! unfamiliar piece.
use super::{
    json_size, o200k,
    o200k_tables::{LETTER, LOWER, NUMBER, SPACE, UPPER},
};
use pyo3::{
    prelude::*,
    types::{PyDict, PyList, PyString},
};
use std::hash::BuildHasher;

// Bound stored text independently of the input. A miss is always measured,
// including when a document has filled the cache. Longer pieces share their own room.
const KEY: usize = 96;
/// A register of companies or places has some twenty thousand different words.
const ENTRIES: usize = 1 << 16;
/// The JSON of a longer packet is not kept.
const ROOM: usize = 1 << 20;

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

/// The tokens of whole rows and other lines. A row is measured while its table is cut, and again when
/// the passages of the document are joined. The text of all rows of a large workbook would take more
/// memory than its cells do. Two hashes with seeds of their own stand for it: no two rows share 128 bits.
#[derive(Default)]
struct Rows {
    counts: HashMap<[u64; 2], u32>,
    seeds: [foldhash::quality::RandomState; 2],
}

impl Rows {
    /// So many take up to 26 MB.
    const ENTRIES: usize = 1 << 19;

    fn key(&self, row: &str) -> [u64; 2] {
        self.seeds.each_ref().map(|seed| seed.hash_one(row))
    }

    fn get(&self, key: [u64; 2]) -> Option<usize> {
        self.counts.get(&key).map(|&count| count as usize)
    }

    fn put(&mut self, key: [u64; 2], count: usize) {
        if self.counts.len() < Self::ENTRIES
            && let Ok(count) = u32::try_from(count)
        {
            self.counts.insert(key, count);
        }
    }
}

#[derive(Default)]
#[pyclass(module = "doctwill._native", name = "_TokenCounter")]
pub(super) struct Counter {
    counts: HashMap<Box<str>, u32>,
    /// Those that find no room there.
    recent: Recent,
    rows: Rows,
    retained: usize,
    /// The JSON of a packet that was measured. The next one is often the same with a few more words.
    last: Measured,
    /// Room for the JSON of the next one.
    json: String,
    /// Whether the last packet was so long that the bytes of the next one will hardly prove that it fits.
    long: bool,
}

/// A text, and places between two pieces of it with the number of tokens before them.
#[derive(Default)]
struct Measured {
    text: String,
    marks: Vec<(usize, usize)>,
}

/// So many bytes at least lie between two of those places.
const APART: usize = 64;

impl Measured {
    /// The places in the start that this text has in common with another one, as far as both have the same
    /// pieces before them.
    fn start(&self, text: &str) -> &[(usize, usize)] {
        let (ours, theirs) = (self.text.as_bytes(), text.as_bytes());
        let (parts, _) = ours.as_chunks::<32>();
        let both = parts.iter().zip(theirs.as_chunks::<32>().0);
        let mut until = 32 * both.take_while(|(a, b)| a == b).count();
        let both = ours[until..].iter().zip(&theirs[until..]);
        until += both.take_while(|(a, b)| a == b).count();
        let settled = |mark: &(usize, usize)| settled(text, mark.0, until);
        let kept = self.marks.iter().rposition(settled);
        &self.marks[..kept.map_or(0, |last| last + 1)]
    }

    /// The places in the end that this text has in common with another one, where they stand in that one.
    /// How a text goes on from such a place depends on nothing before it.
    fn end(&self, text: &str) -> impl Iterator<Item = (usize, usize)> {
        let (ours, theirs) = (self.text.as_bytes(), text.as_bytes());
        let (_, parts) = ours.as_rchunks::<32>();
        let both = parts
            .iter()
            .rev()
            .zip(theirs.as_rchunks::<32>().1.iter().rev());
        let mut same = 32 * both.take_while(|(a, b)| a == b).count();
        let both = ours[..ours.len() - same].iter().rev();
        let both = both.zip(theirs[..theirs.len() - same].iter().rev());
        same += both.take_while(|(a, b)| a == b).count();
        let (old, new) = (ours.len(), theirs.len());
        let first = self.marks.partition_point(|mark| old - mark.0 > same);
        let marks = self.marks[first..].iter();
        marks.map(move |&(at, tokens)| (at + new - old, tokens))
    }
}

#[pymethods]
impl Counter {
    #[new]
    fn new() -> Self {
        Self::default()
    }

    fn __call__(&mut self, py: Python<'_>, text: &str) -> PyResult<usize> {
        crate::stream::text(py, text, || {
            self.known(text).unwrap_or_else(|| self.tokens(text))
        })
    }

    /// Whether the text fits.
    fn proves_fit(&mut self, py: Python<'_>, text: &str, limit: usize) -> PyResult<bool> {
        self.fits(py, text, limit)
    }

    fn fits(&mut self, py: Python<'_>, text: &str, limit: usize) -> PyResult<bool> {
        crate::stream::text(py, text, || self.within(text, limit))
    }

    /// Upper bound on the tokens added by replacing the empty array in
    /// a worksheet packet with its plain cells. Other shapes go through
    /// the ordinary JSON counter. The two ends of this array touch only
    /// the punctuation after "cells" and before "context_nodes".
    #[staticmethod]
    fn cell_bound(cells: &Bound<'_, PyList>) -> Option<usize> {
        // Count the entire punctuation runs at the two edges in bytes:
        // at most 5 before the first key and 6 before the next packet key.
        let mut total = 11usize;
        for item in cells {
            let row = item.cast_exact::<PyDict>().ok()?;
            if row.is_empty() {
                return None;
            }
            for (key, value) in row {
                let key = key.cast_exact::<PyString>().ok()?.to_str().ok()?;
                if !matches!(key, "cell" | "value" | "field") {
                    return None;
                }
                let value = value.cast_exact::<PyString>().ok()?.to_str().ok()?;
                let bytes = value.as_bytes();
                if !bytes.first()?.is_ascii_alphanumeric()
                    || !bytes.last()?.is_ascii_alphanumeric()
                    || bytes.iter().any(|&b| b < 32 || matches!(b, b'"' | b'\\'))
                {
                    return None;
                }
                // With a letter or digit at each end of the string the
                // punctuation stays separate. A key, its colon and the
                // separator between fields (or cells) cost one token each.
                let digits = bytes
                    .iter()
                    .rev()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                let cost = if digits > 1
                    && (digits == bytes.len() || bytes[bytes.len() - digits - 1].is_ascii())
                {
                    bytes.len() - digits + digits.div_ceil(3)
                } else {
                    bytes.len()
                };
                total = total.checked_add(3 + cost)?;
            }
        }
        Some(total)
    }

    /// Whether the JSON of a packet fits. Nothing where only the Python encoder can write it.
    fn fits_json(&mut self, packet: &Bound<'_, PyDict>, limit: usize) -> PyResult<Option<bool>> {
        if !self.long && json_size::_fits_bytes(packet, limit) {
            return Ok(Some(true));
        }
        let mut text = std::mem::take(&mut self.json);
        if json_size::packet(packet, &mut text).is_none() {
            self.keep(text);
            return Ok(None);
        }
        Ok(Some(crate::stream::detach(packet.py(), || {
            self.json_within(text, limit)
        })?))
    }

    /// The tokens of each line of a text, and one for each line break.
    fn lines(&mut self, py: Python<'_>, text: &str) -> PyResult<usize> {
        crate::stream::text(py, text, || {
            text.split('\n')
                .map(|line| 1 + self.line(line))
                .sum::<usize>()
                - 1
        })
    }
}

impl Counter {
    /// Whether the text has no more tokens than this. A large program can be far beyond a budget,
    /// and most packets are far below it, so the count ends where the answer is certain.
    fn within(&mut self, text: &str, limit: usize) -> bool {
        // No token is shorter than a byte.
        if text.len() <= limit {
            return true;
        }
        let (mut at, mut total) = (0, 0);
        while total <= limit && total + (text.len() - at) > limit {
            let (end, count) = self.next(text, at);
            (at, total) = (end, total + count);
        }
        total <= limit
    }

    /// The same for the JSON of a packet. What it has in common with the last one is not counted again.
    fn json_within(&mut self, text: String, limit: usize) -> bool {
        let short = text.len() <= limit;
        self.long = text.len() > limit / 2;
        if short {
            self.keep(text);
            return true;
        }
        let last = std::mem::take(&mut self.last);
        let mut marks = last.start(&text).to_vec();
        let mut ends = last.end(&text).peekable();
        let (mut at, mut total) = marks.last().copied().unwrap_or_default();
        while total <= limit && total + (text.len() - at) > limit {
            while ends.next_if(|mark| mark.0 < at).is_some() {}
            if let Some((_, before)) = ends.next_if(|mark| mark.0 == at) {
                marks.extend(ends.by_ref().map(|(at, n)| (at, total + n - before)));
                (at, total) = marks.last().copied().unwrap_or_default().max((at, total));
                continue;
            }
            let (end, count) = self.next(&text, at);
            (at, total) = (end, total + count);
            if at >= marks.last().map_or(0, |mark| mark.0) + APART {
                marks.push((at, total));
            }
        }
        drop(ends);
        self.keep(last.text);
        if text.capacity() <= ROOM {
            self.last = Measured { text, marks };
        }
        total <= limit
    }

    /// Keep the room for the next packet, but not that of a huge one.
    fn keep(&mut self, mut room: String) {
        if room.capacity() <= ROOM {
            room.clear();
            self.json = room;
        }
    }

    /// The tokens of a row that was measured before.
    fn known(&self, text: &str) -> Option<usize> {
        let row = !text.contains('\n');
        row.then(|| self.rows.get(self.rows.key(text))).flatten()
    }

    /// A row measured while cutting a table will be measured again when
    /// checking whether two passages fit together. Retain exact matches
    /// only. Never reuse a whole-row count for a fragment, or across a
    /// line break where ingestion charges one token regardless of BPE.
    pub(super) fn table(&mut self, text: &str) -> usize {
        let key = (!text.contains('\n')).then(|| self.rows.key(text));
        if let Some(n) = key.and_then(|key| self.rows.get(key)) {
            return n;
        }
        let n = self.tokens(text);
        if let Some(key) = key {
            self.rows.put(key, n);
        }
        n
    }

    /// The same for a line of a passage. A short one is counted as soon as it is found.
    fn line(&mut self, text: &str) -> usize {
        if text.len() < 32 {
            return self.tokens(text);
        }
        let key = self.rows.key(text);
        if let Some(n) = self.rows.get(key) {
            return n;
        }
        let n = self.tokens(text);
        self.rows.put(key, n);
        n
    }

    /// Whether there is room for another long piece.
    fn charge(&mut self, text: &str) -> bool {
        let fits = text.len() <= (32 << 20) - self.retained;
        self.retained += if fits { text.len() } else { 0 };
        fits
    }

    pub(super) fn tokens(&mut self, text: &str) -> usize {
        let (mut at, mut total) = (0, 0);
        while at < text.len() {
            let (end, count) = self.next(text, at);
            (at, total) = (end, total + count);
        }
        total
    }

    /// The end of the piece that starts here, or of all digits, and its tokens.
    fn next(&mut self, text: &str, at: usize) -> (usize, usize) {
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
pub(super) fn ordinary(text: &str) -> usize {
    let mut count = 0;
    pieces(text, |piece| count += o200k::count(piece));
    count
}

/// The ends of the tokens of a text, in order.
pub(super) fn ends(text: &str, mut end: impl FnMut(usize)) {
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

/// Whether the pieces before a place between two of them are the same in any other text that goes the same
/// way until the second place. In white space and in letters, where a piece ends can depend on all of
/// them that follow, up to the next sign or number, and there on three more characters for `'re`.
fn settled(text: &str, at: usize, until: usize) -> bool {
    let sign = |b: &u8| b.is_ascii_graphic() && !b.is_ascii_alphabetic();
    at + 4 < until && text.as_bytes()[at..until - 4].iter().any(sign)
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

    /// The tokenizer itself says the same, token for token.
    fn alike(text: &str) {
        let encoder = o200k_base_singleton();
        let tokens = encoder._decode_native_and_split(encoder.encode_ordinary(text));
        let mut found = Vec::new();
        ends(text, |end| found.push(end));
        let mut end = 0;
        let expected: Vec<_> = tokens
            .map(|token| {
                end += token.len();
                end
            })
            .collect();
        assert_eq!(found, expected, "{text:?}");
        assert_eq!(ordinary(text), expected.len(), "{text:?}");
        assert_eq!(Counter::default().tokens(text), expected.len());
    }

    /// Numbers that are the same in each run.
    fn numbers(mut state: u64) -> impl FnMut(usize) -> usize {
        move |below| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 33) as usize % below
        }
    }

    #[test]
    fn what_a_text_has_in_common_with_the_last_one_changes_no_count() {
        // Letters of both cases around one without case: only what follows all of them says where the
        // first piece ends.
        let mut counter = Counter::default();
        let long = "ABC\u{4e2d}DEFGHIJKLMNOPQRSTUVWXYZ".repeat(3);
        for text in [format!("{long} 1, 2, 3"), format!("{long}q 1, 2, 3")] {
            let tokens = ordinary(&text);
            assert!(!counter.json_within(text.clone(), tokens - 1));
            assert!(counter.json_within(text, tokens));
        }
        let parts = [
            "ABC\u{4e2d}",
            "DEFGHIJKLMNOP",
            "q",
            " ",
            "  ",
            "\n",
            "'re",
            "'",
            "l",
            "\u{17f}",
            "1234",
            "\u{ff17}",
            "!",
            "/",
            "\u{301}",
            "\u{2028}",
            "word",
            "\":\"",
            "\u{e9}",
            "\u{a9}",
            "unbelievable",
            "................................",
        ];
        let mut number = numbers(29);
        let mut chosen: Vec<&str> = Vec::new();
        for _ in 0..30_000 {
            // Some words are taken out of the last text, and others put in their place.
            let a = number(chosen.len() + 1);
            let b = a + number(3.min(chosen.len() - a) + 1);
            let more =
                (0..number(if chosen.len() > 40 { 2 } else { 5 })).map(|_| parts[number(22)]);
            let more: Vec<_> = more.collect();
            chosen.splice(a..b, more);
            let text = chosen.concat();
            let tokens = ordinary(&text);
            for limit in [tokens / 2, tokens.saturating_sub(1), tokens] {
                let found = counter.json_within(text.clone(), limit);
                assert_eq!(found, tokens <= limit, "{text:?} {limit}");
            }
        }
    }

    #[test]
    fn the_rows_of_a_long_table_are_counted_once() {
        let mut counter = Counter::default();
        let row = |n: usize| format!("| Station {n} | north of the river | {} |", n % 7);
        const ROWS: usize = 70_000;
        for n in 0..ROWS {
            let row = row(n);
            assert_eq!(counter.known(&row), None);
            let count = counter.table(&row);
            assert_eq!(counter.known(&row), Some(count));
        }
        for n in [0, 1, ROWS / 2, ROWS - 1] {
            let row = row(n);
            assert_eq!(counter.line(&row), ordinary(&row));
            // A part of a row, or two rows, have a count of their own.
            for other in [&row[1..], &format!("{row}\n{row}")] {
                assert_eq!(counter.known(other), None);
                assert_eq!(counter.table(other), ordinary(other));
            }
        }
        assert_eq!(counter.rows.counts.len(), ROWS + 4);
        // More rows than there is room for are counted each time.
        for n in 0..Rows::ENTRIES as u64 {
            counter.rows.put([n, n], 3);
        }
        assert_eq!(counter.rows.counts.len(), Rows::ENTRIES);
        let row = row(ROWS);
        assert_eq!(counter.line(&row), ordinary(&row));
        assert_eq!(counter.known(&row), None);
    }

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

    #[test]
    fn characters_of_every_block_are_cut_and_counted_alike() {
        let around = [
            ["", ""],
            ["a", "b"],
            ["A", "B"],
            [" ", "x"],
            ["7", "8"],
            ["!", "\r\n/"],
            ["\u{a0}", "\u{301}Q"],
            ["DZ\u{1c5}", "q's"],
        ];
        for code in (0..=char::MAX as u32).step_by(29) {
            let Some(c) = char::from_u32(code) else {
                continue;
            };
            let [before, behind] = around[code as usize % around.len()];
            alike(&format!("{before}{c}{behind}"));
        }
    }

    #[test]
    fn random_texts_and_long_pieces_are_counted_alike() {
        let mut next = numbers(0x2545_f491_4f6c_dd1d);
        let pieces: Vec<&str> = "a Z ' s , . - _ / < > | = 0 1 9 é É ß ŞŞ ı ǅ ʰ ª д Ж α 水 槽 表 あ 한 ² Ⅲ ٣ 👩 🔧 … — \
            the ing tion Pump VALVE 're 'LL 'ſ ================ ---------- aaaa ABAB http:// 12345"
            .split(' ')
            .chain([" ", "  ", "\t", "\n", "\r\n", "\u{a0}", "\u{2028}", "\u{301}", "\u{200d}", "\u{fe0f}"])
            .collect();
        for _ in 0..12_000 {
            let n = next(30) + 1;
            let text: String = (0..n).map(|_| pieces[next(pieces.len())]).collect();
            alike(&text);
        }
        // One piece each, on both sides of the length from which pairs wait in a queue.
        for n in (1..140).chain([255, 256, 257, 1000, 4097]) {
            let letters: String = (0..n).map(|_| (b'a' + next(26) as u8) as char).collect();
            let signs: String = (0..n).map(|_| ['-', '=', '*', '#', '"'][next(5)]).collect();
            let few: String = (0..n).map(|_| ['a', 'b'][next(2)]).collect();
            let wide: String = (0..n).map(|_| ['水', '槽', '表', 'の'][next(4)]).collect();
            for text in [
                letters,
                signs,
                few,
                wide,
                "=".repeat(n),
                " ".repeat(n),
                "ha".repeat(n),
            ] {
                alike(&text);
            }
        }
    }

    #[test]
    fn padding_and_every_possible_tail_match_the_encoder() {
        // At a million blanks the regular expression of the reference encoder gives up.
        // Compare shorter runs with all possible remainders, including before another piece.
        for space in [" ", "\t", "\u{a0}", "\u{3000}"] {
            for n in 384..=512 {
                let padding = space.repeat(n);
                alike(&padding);
                alike(&format!("水{padding}West"));
            }
            let padding = space.repeat(2000);
            alike(&format!("a{padding}\n"));
            alike(&format!("1{padding}\t{padding}2"));
        }
    }
}
