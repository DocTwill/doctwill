//! The operators of a content stream and their operands (ISO 32000-1, 7.8.2).
use crate::content::inline_data;
use crate::content::parser::{
    parse_float_fast, parse_hex_string_fast, parse_literal_string_fast, skip_hex_string_raw,
    skip_literal_string_raw, skip_name_raw, BYTE_CLASS, SCAN_ALPHA, SCAN_ANGLE, SCAN_PAREN,
    SCAN_PERCENT, SCAN_SKIP, SCAN_SLASH,
};
use crate::lexer::name_text;
use smallvec::SmallVec;
use std::borrow::Cow;
use std::ops::Range;

/// Strings without an end after which a stream counts as broken. To look for
/// each of them reads the stream to its end.
const BROKEN: usize = 16;

/// The bytes of operators.
const OPERATOR: [bool; 256] = {
    let mut table = [false; 256];
    let mut byte = 0;
    while byte < 256 {
        let b = byte as u8;
        table[byte] = b.is_ascii_alphanumeric() || matches!(b, b'\'' | b'"' | b'*');
        byte += 1;
    }
    table
};

pub(crate) struct Scan<'a> {
    data: &'a [u8],
    /// After the last operator.
    pub at: usize,
    /// In an inline image, before its data: where its entries begin.
    picture: Option<usize>,
    broken: usize,
}

impl<'a> Scan<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            at: 0,
            picture: None,
            broken: 0,
        }
    }

    /// The entries of the inline image whose `BI` ends at a place of a stream.
    pub fn entries(data: &'a [u8], at: usize) -> &'a [u8] {
        let mut scan = Self::new(data);
        (scan.at, scan.picture) = (at, Some(at));
        scan.next().map_or(&[], |(_, entries)| &data[entries])
    }

    /// Whether a string or a picture without an end was met.
    pub fn is_broken(&self) -> bool {
        self.broken > 0
    }

    /// The next operator, and the bytes since the last one, which hold its
    /// operands.
    pub fn next(&mut self) -> Option<(&'a [u8], Range<usize>)> {
        let data = self.data;
        let (from, mut at) = (self.at, self.at);
        while self.broken < BROKEN {
            at = next_sign(data, at);
            let end = match BYTE_CLASS[*data.get(at)? as usize] {
                SCAN_ALPHA => {
                    let start = at;
                    while data.get(at).is_some_and(|b| OPERATOR[*b as usize]) {
                        at += 1;
                    }
                    let op = &data[start..at];
                    match op {
                        b"true" | b"false" | b"null" => continue,
                        b"BI" => self.picture = Some(at),
                        b"ID" => {
                            if let Some(entries) = self.picture.take() {
                                let found = inline_data(data, entries..start);
                                self.broken += usize::from(found.is_none());
                                at = found.map_or(data.len(), |found| found.after);
                            }
                        }
                        _ => {}
                    }
                    self.at = at;
                    return Some((op, from..start));
                }
                SCAN_PAREN => skip_literal_string_raw(data, at),
                SCAN_ANGLE if data.get(at + 1) == Some(&b'<') => Some(at + 2),
                SCAN_ANGLE => skip_hex_string_raw(data, at),
                SCAN_SLASH => Some(skip_name_raw(data, at)),
                SCAN_PERCENT => {
                    let line = memchr::memchr2(b'\n', b'\r', &data[at..]);
                    Some(line.map_or(data.len(), |length| at + length))
                }
                _ => Some(at + 1),
            };
            self.broken += usize::from(end.is_none());
            at = end.unwrap_or(at + 1);
        }
        None
    }
}

/// The first place from `at` on with a byte that numbers, blanks and brackets do not have. It can begin
/// an operator, a name, a string or a comment. Eight bytes are looked at together, as a drawing consists
/// of numbers.
fn next_sign(data: &[u8], mut at: usize) -> usize {
    const EACH: u64 = 0x0101_0101_0101_0101;
    while let Some(bytes) = data.get(at..).and_then(<[u8]>::first_chunk) {
        let bytes = u64::from_le_bytes(*bytes);
        // The highest bit of each byte from this one on. A larger one can only reach those behind it.
        let from = |least: u64| bytes.wrapping_add((0x80 - least) * EACH);
        let marks = from(0x21) & !from(0x2b) | from(0x2f) & !from(0x30) | from(0x3a);
        let signs = (marks | bytes | bytes << 1) & (0x80 * EACH);
        if signs != 0 {
            return at + signs.trailing_zeros() as usize / 8;
        }
        at += 8;
    }
    let plain = |b: &u8| BYTE_CLASS[*b as usize] == SCAN_SKIP;
    while data.get(at).is_some_and(plain) {
        at += 1;
    }
    at
}

/// The last numbers among some operands.
pub(super) fn numbers<const N: usize>(operands: &[u8]) -> Option<[f32; N]> {
    let (mut found, mut count, mut at) = ([0.0; N], 0, 0);
    while at < operands.len() {
        match parse_float_fast(&operands[at..]) {
            Some((value, length)) => {
                found[count % N] = value;
                count += 1;
                at += length;
            }
            None => at += 1,
        }
    }
    found.rotate_left(count % N);
    (count >= N).then_some(found)
}

pub(super) fn one(operands: &[u8]) -> Option<f32> {
    numbers::<1>(operands).map(|[value]| value)
}

pub(super) fn all_numbers(operands: &[u8]) -> SmallVec<[f32; 8]> {
    let (mut found, mut at) = (SmallVec::new(), 0);
    while at < operands.len() {
        match parse_float_fast(&operands[at..]) {
            Some((value, length)) => {
                found.push(value);
                at += length;
            }
            None => at += 1,
        }
    }
    found
}

/// The last name among some operands.
pub(super) fn name(operands: &[u8]) -> Option<Cow<'_, str>> {
    let start = memchr::memrchr(b'/', operands)?;
    let raw = &operands[start + 1..skip_name_raw(operands, start)];
    Some(match std::str::from_utf8(raw) {
        Ok(name) if !raw.contains(&b'#') => name.into(),
        _ => name_text(raw).into(),
    })
}

/// What stands before the first string.
pub(super) fn before_string(operands: &[u8]) -> &[u8] {
    let end = memchr::memchr2(b'(', b'<', operands);
    &operands[..end.unwrap_or(operands.len())]
}

/// A string to show, or a shift between two of them in thousandths.
pub(super) enum Piece<'a> {
    Text(Cow<'a, [u8]>),
    Shift(f32),
}

/// What a text-showing operator shows.
pub(super) struct Pieces<'a> {
    bytes: &'a [u8],
    at: usize,
    /// The numbers before the string of `"` are no shifts.
    array: bool,
}

/// `bytes` holds the operands.
pub(super) fn pieces(bytes: &[u8]) -> Pieces<'_> {
    Pieces {
        bytes,
        at: 0,
        array: false,
    }
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        let bytes = self.bytes;
        while let Some(&byte) = bytes.get(self.at) {
            let at = self.at;
            self.at += 1;
            let string = match byte {
                b'(' => {
                    let rest = &bytes[at + 1..];
                    match memchr::memchr3(b')', b'(', b'\\', rest) {
                        Some(end) if rest[end] == b')' => {
                            Some((Cow::Borrowed(&rest[..end]), at + end + 2))
                        }
                        _ => parse_literal_string_fast(bytes, at).map(|(s, end)| (s.into(), end)),
                    }
                }
                b'<' => parse_hex_string_fast(bytes, at).map(|(s, end)| (s.into(), end)),
                b'[' => {
                    self.array = true;
                    None
                }
                b'/' => {
                    self.at = skip_name_raw(bytes, at);
                    None
                }
                b'0'..=b'9' | b'.' | b'-' | b'+' if self.array => {
                    if let Some((value, length)) = parse_float_fast(&bytes[at..]) {
                        self.at = at + length;
                        return Some(Piece::Shift(value));
                    }
                    None
                }
                _ => None,
            };
            if let Some((text, end)) = string {
                self.at = end;
                return Some(Piece::Text(text));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_blanks_are_passed_to_the_next_sign() {
        let is_sign = |b: &u8| {
            let class = BYTE_CLASS[*b as usize];
            matches!(
                class,
                SCAN_ALPHA | SCAN_PAREN | SCAN_ANGLE | SCAN_SLASH | SCAN_PERCENT
            )
        };
        // Each byte at each place among numbers, before a larger and a smaller one.
        for byte in 0..=u8::MAX {
            for place in 0..19 {
                let mut data = *b"0.5 -12 +345.6\n7 89";
                data[place] = byte;
                for next in [b'0', b'q', 0xff] {
                    data[place + 1..].iter_mut().take(1).for_each(|b| *b = next);
                    let found = next_sign(&data, 0);
                    let first = data.iter().position(is_sign).unwrap_or(data.len());
                    assert!(found <= first, "{data:?}");
                    let rest = data
                        .get(found)
                        .is_none_or(|b| BYTE_CLASS[*b as usize] != SCAN_SKIP);
                    assert!(rest, "{data:?} {found}");
                }
            }
        }
        assert_eq!(next_sign(b"1 2", 7), 7);
        let mut scan =
            Scan::new(b"1 0 0 1 72.25 720.5 cm [3, 2] 0 d\x01\t12.5 -7 l /Name gs 1 (a) Tj 5 6");
        let mut found = Vec::new();
        while let Some((op, operands)) = scan.next() {
            found.push((std::str::from_utf8(op).unwrap(), operands.len()));
        }
        assert_eq!(
            found,
            [("cm", 20), ("d", 10), ("l", 10), ("gs", 7), ("Tj", 7)]
        );
    }
}
