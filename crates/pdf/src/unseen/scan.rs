//! The operators of a content stream and their operands (ISO 32000-1, 7.8.2).
use crate::content::inline_data;
use crate::content::parser::{
    parse_float_fast, parse_hex_string_fast, parse_literal_string_fast, skip_hex_string_raw,
    skip_literal_string_raw, skip_name_raw, BYTE_CLASS, SCAN_ALPHA, SCAN_ANGLE, SCAN_BRACKET,
    SCAN_PAREN, SCAN_PERCENT, SCAN_SKIP, SCAN_SLASH,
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
    /// Where the last string or array among the operands of that operator begins,
    /// or its first operand. This one is shown, whatever stands before it.
    pub shown: usize,
    /// How many arrays are open.
    arrays: usize,
    /// Whether a comment stands among these operands.
    commented: bool,
    /// In an inline image, before its data: where its entries begin.
    picture: Option<usize>,
    broken: usize,
}

impl<'a> Scan<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            at: 0,
            shown: 0,
            arrays: 0,
            commented: false,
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

    fn begin(&mut self, at: usize) {
        if self.arrays == 0 {
            self.shown = at;
        }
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
        (self.shown, self.arrays, self.commented) = (from, 0, false);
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
                SCAN_PAREN => {
                    self.begin(at);
                    skip_literal_string_raw(data, at)
                }
                SCAN_ANGLE if data.get(at + 1) == Some(&b'<') => Some(at + 2),
                SCAN_ANGLE => {
                    self.begin(at);
                    skip_hex_string_raw(data, at)
                }
                SCAN_BRACKET => {
                    self.begin(at);
                    self.arrays += 1;
                    Some(at + 1)
                }
                SCAN_SLASH => Some(skip_name_raw(data, at)),
                SCAN_PERCENT => {
                    self.commented = true;
                    Some(line_end(data, at))
                }
                _ => {
                    if data[at] == b']' {
                        self.arrays = self.arrays.saturating_sub(1);
                    }
                    Some(at + 1)
                }
            };
            self.broken += usize::from(end.is_none());
            at = end.unwrap_or(at + 1);
        }
        None
    }
}

fn line_end(data: &[u8], at: usize) -> usize {
    let line = memchr::memchr2(b'\n', b'\r', &data[at..]);
    line.map_or(data.len(), |length| at + length)
}

/// A stream with blanks in place of its comments, or `None` for one without any.
/// They can stand among operands, where nothing must be read of them.
pub(super) fn plain(data: &[u8]) -> Option<Vec<u8>> {
    // Most of these signs stand in strings.
    let last = memchr::memrchr(b'%', data)?;
    let mut scan = Scan::new(data);
    let mut plain = None;
    while scan.at <= last {
        let from = scan.at;
        let end = scan.next().map(|(_, operands)| operands.end);
        if scan.commented {
            let plain: &mut Vec<u8> = plain.get_or_insert_with(|| data.to_vec());
            blank_comments(&mut plain[from..end.unwrap_or(data.len())]);
        }
        if end.is_none() {
            break;
        }
    }
    plain
}

fn blank_comments(operands: &mut [u8]) {
    let mut at = 0;
    while let Some(byte) = operands.get(at) {
        let end = match byte {
            b'(' => skip_literal_string_raw(operands, at),
            b'%' => {
                let end = line_end(operands, at);
                operands[at..end].fill(b' ');
                Some(end)
            }
            _ => None,
        };
        at = end.unwrap_or(at + 1);
    }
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

/// A string to show, or a shift between two of them in thousandths.
pub(super) enum Piece<'a> {
    Text(Cow<'a, [u8]>),
    Shift(f32),
}

/// What a text-showing operator shows.
pub(super) struct Pieces<'a> {
    bytes: &'a [u8],
    at: usize,
    /// How many arrays are open. What an array holds in another one is not shown.
    arrays: usize,
}

/// `bytes` begins with the string or the array.
pub(super) fn pieces(bytes: &[u8]) -> Pieces<'_> {
    Pieces {
        bytes,
        at: 0,
        arrays: 0,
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
                    self.arrays += 1;
                    None
                }
                b']' => {
                    self.arrays = self.arrays.saturating_sub(1);
                    None
                }
                b'/' => {
                    self.at = skip_name_raw(bytes, at);
                    None
                }
                b'0'..=b'9' | b'.' | b'-' | b'+' if self.arrays == 1 => {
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
                if self.arrays < 2 {
                    return Some(Piece::Text(text));
                }
            }
        }
        None
    }
}
