//! The operators of a content stream and their operands (ISO 32000-1, 7.8.2).
use crate::content::parser::{
    is_whitespace, is_whitespace_or_delimiter, parse_float_fast, parse_hex_string_fast,
    parse_literal_string_fast, skip_hex_string_raw, skip_literal_string_raw, skip_name_raw,
    BYTE_CLASS, SCAN_ALPHA, SCAN_ANGLE, SCAN_PAREN, SCAN_PERCENT, SCAN_SKIP, SCAN_SLASH,
};
use crate::lexer::decode_name_escapes;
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

pub(super) struct Scan<'a> {
    data: &'a [u8],
    /// After the last operator.
    pub at: usize,
    /// In an inline image, before its data.
    picture: bool,
    broken: usize,
}

impl<'a> Scan<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            at: 0,
            picture: false,
            broken: 0,
        }
    }

    /// The next operator, and the bytes since the last one, which hold its
    /// operands.
    pub fn next(&mut self) -> Option<(&'a [u8], Range<usize>)> {
        let data = self.data;
        let (from, mut at) = (self.at, self.at);
        while self.broken < BROKEN {
            while data
                .get(at)
                .is_some_and(|b| BYTE_CLASS[*b as usize] == SCAN_SKIP)
            {
                at += 1;
            }
            let end = match BYTE_CLASS[*data.get(at)? as usize] {
                SCAN_ALPHA => {
                    let start = at;
                    while data.get(at).is_some_and(|b| OPERATOR[*b as usize]) {
                        at += 1;
                    }
                    let op = &data[start..at];
                    match op {
                        b"true" | b"false" | b"null" => continue,
                        b"BI" => self.picture = true,
                        b"ID" if self.picture => {
                            self.picture = false;
                            at = picture_end(data, at);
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

/// After the operator that ends the data of an inline image.
fn picture_end(data: &[u8], start: usize) -> usize {
    let mut ends = memchr::memmem::find_iter(&data[start..], b"EI").map(|at| start + at);
    let alone = |at: &usize| {
        is_whitespace(data[at - 1])
            && data
                .get(at + 2)
                .is_none_or(|b| is_whitespace_or_delimiter(*b))
    };
    ends.find(alone).map_or(data.len(), |at| at + 2)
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
    let text = String::from_utf8_lossy(raw);
    Some(match raw.contains(&b'#') {
        true => decode_name_escapes(&text).into(),
        false => text,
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
