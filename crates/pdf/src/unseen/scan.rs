//! The operators of a content stream and their operands (ISO 32000-1, 7.8.2).
use crate::content::graphics_state::Matrix;
use crate::content::parser::{
    is_whitespace, parse_float_fast, parse_hex_string_fast, parse_literal_string_fast,
    skip_literal_string_raw, skip_name_raw, BYTE_CLASS, SCAN_ALPHA, SCAN_ANGLE, SCAN_BRACKET,
    SCAN_PAREN, SCAN_PERCENT, SCAN_SKIP, SCAN_SLASH,
};
use crate::content::InlinePictures;
use crate::lexer::name_text;
use smallvec::SmallVec;
use std::borrow::Cow;
use std::ops::Range;

/// The bytes of operators, and those of all words: neither white space nor a
/// delimiter (7.2.3).
const OPERATOR: [bool; 256] = bytes(false);
const REGULAR: [bool; 256] = bytes(true);

/// How deep the lists of an operand can lie in each other.
const DEPTH: usize = 32;

const fn bytes(all: bool) -> [bool; 256] {
    let mut table = [false; 256];
    let mut byte = 0;
    while byte < 256 {
        let b = byte as u8;
        let ends = matches!(
            b,
            b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ' | b'/' | b'%'
        ) || matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}');
        let name = b.is_ascii_alphanumeric() || matches!(b, b'\'' | b'"' | b'*');
        table[byte] = name || all && !ends;
        byte += 1;
    }
    table
}

pub(crate) struct Scan<'a> {
    data: &'a [u8],
    /// After the last operator.
    pub at: usize,
    /// Where the last string or array among the operands of that operator begins,
    /// or its first operand. This one is shown, whatever stands before it.
    pub shown: usize,
    /// Whether viewers skip something since the operator before: a comment, a word
    /// that they do not know, or all that follows. [`plain`] clears it.
    pub odd: bool,
    /// Whether the last operator is no operator to viewers. They skip it then, and
    /// all from `from` on, where its operands begin, or the picture that it ends.
    skipped: bool,
    pub from: usize,
    /// Whether they take what they skip for an operand, which is 0 as a number.
    nought: bool,
    /// Whether these operands stand in a text object, and whether the next ones do.
    pub text: bool,
    inside: bool,
    /// How many arrays are open.
    arrays: usize,
    /// Where the open array ends, once something stood in it that shows no text.
    closed: Option<usize>,
    /// Whether an array without an end was met.
    unclosed: bool,
    /// Whether a string, an array or a dictionary was met that viewers do not close.
    pub torn: bool,
    /// In an inline image, before its data: where its entries begin.
    picture: Option<usize>,
    pictures: InlinePictures,
    /// How many bytes of pictures may be unpacked to find their ends as viewers do.
    /// Without it nothing is unpacked.
    pub room: Option<usize>,
    /// Whether a picture has no end, and where a string or an array begins that
    /// takes all that follows.
    broken: bool,
    open: Option<usize>,
}

impl<'a> Scan<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self::behind(data, 0, false)
    }

    /// Begin at a place, which can lie in a text object.
    pub fn behind(data: &'a [u8], at: usize, text: bool) -> Self {
        Self {
            data,
            at,
            shown: at,
            odd: false,
            skipped: false,
            from: at,
            nought: false,
            text,
            inside: text,
            arrays: 0,
            closed: None,
            unclosed: false,
            torn: false,
            picture: None,
            pictures: InlinePictures::default(),
            room: None,
            broken: false,
            open: None,
        }
    }

    /// The entries of the inline image whose `BI` ends at a place of a stream.
    pub fn entries(data: &'a [u8], at: usize) -> &'a [u8] {
        let mut scan = Self::behind(data, at, false);
        scan.picture = Some(at);
        scan.next().map_or(&[], |(_, entries)| &data[entries])
    }

    fn begin(&mut self, at: usize) {
        if self.arrays == 0 {
            self.shown = at;
        }
    }

    /// Whether a string or a picture without an end was met.
    pub fn is_broken(&self) -> bool {
        self.broken || self.open.is_some()
    }

    /// The next operator, and the bytes since the last one, which hold its
    /// operands. An empty one stands for something that viewers skip.
    pub fn next(&mut self) -> Option<(&'a [u8], Range<usize>)> {
        let data = self.data;
        let (from, mut at) = (self.at, self.at);
        (self.shown, self.from, self.arrays) = (from, from, 0);
        (self.odd, self.skipped, self.nought) = (false, false, false);
        self.text = self.inside;
        while self.open.is_none() {
            while data
                .get(at)
                .is_some_and(|b| BYTE_CLASS[*b as usize] == SCAN_SKIP)
            {
                at += 1;
            }
            let end = match BYTE_CLASS[*data.get(at)? as usize] {
                SCAN_PAREN => {
                    self.begin(at);
                    skip_literal_string_raw(data, at)
                }
                SCAN_ANGLE if data.get(at + 1) != Some(&b'<') => {
                    self.begin(at);
                    let digits = data[at + 1..].iter();
                    let is_digit = |b: &&u8| b.is_ascii_hexdigit() || is_whitespace(**b);
                    let digits = at + 1 + digits.take_while(is_digit).count();
                    self.odd |= data.get(digits) != Some(&b'>');
                    memchr::memchr(b'>', &data[digits..]).map(|more| digits + more + 1)
                }
                SCAN_PERCENT => {
                    self.odd = true;
                    Some(line_end(data, at))
                }
                _ if self.arrays > 0 && data[at] != b']' && !self.is_closed(at) => {
                    // Within a text object a viewer goes on behind the first thing in
                    // such an array that is no string and no number.
                    if self.text {
                        (self.torn, self.nought) = (true, true);
                        return Some(self.skip(from, token_end(data, at)));
                    }
                    None
                }
                SCAN_ALPHA => {
                    let start = at;
                    while data.get(at).is_some_and(|b| OPERATOR[*b as usize]) {
                        at += 1;
                    }
                    let known = at;
                    while data.get(at).is_some_and(|b| REGULAR[*b as usize]) {
                        at += 1;
                    }
                    let op = &data[start..at];
                    let value = is_value(op);
                    if self.arrays > 0 || value && self.picture.is_some() {
                        self.odd |= !value;
                        continue;
                    }
                    if at > known || value {
                        return Some(self.skip(from, at));
                    }
                    match self.picture.take() {
                        Some(entries) if op == b"ID" => {
                            self.from = entries - 2;
                            let found = match &mut self.room {
                                Some(room) => self.pictures.as_shown(data, entries..start, room),
                                None => self.pictures.data(data, entries..start).ok_or(data.len()),
                            };
                            match found {
                                Ok(found) => at = found.after,
                                Err(end) if self.room.is_some() => {
                                    self.picture = Some(entries);
                                    return Some(self.skip(from, end));
                                }
                                Err(end) => (self.broken, at) = (true, end),
                            }
                        }
                        Some(entries) => {
                            // Entries that no data follow belong to no picture.
                            self.picture = Some(entries);
                            return Some(self.skip(from, at));
                        }
                        None => match op {
                            b"ID" => return Some(self.skip(from, at)),
                            b"BI" => self.picture = Some(at),
                            b"BT" => self.inside = true,
                            b"ET" => self.inside = false,
                            _ => {}
                        },
                    }
                    self.at = at;
                    return Some((op, from..start));
                }
                SCAN_ANGLE => match dictionary(data, at, DEPTH) {
                    Ok(end) => {
                        self.odd |= memchr::memchr(b'%', &data[at..end]).is_some();
                        Some(end)
                    }
                    Err(end) => {
                        (self.torn, self.nought) = (true, true);
                        return Some(self.skip(from, end));
                    }
                },
                SCAN_BRACKET => {
                    self.begin(at);
                    self.arrays += 1;
                    Some(at + 1)
                }
                SCAN_SLASH => Some(skip_name_raw(data, at)),
                _ if data[at] == b']' && self.arrays > 0 => {
                    self.arrays -= 1;
                    Some(at + 1)
                }
                _ if self.arrays > 0 => {
                    self.odd = true;
                    Some(token_end(data, at))
                }
                // A word that no viewer knows, or a bracket without its partner.
                _ => return Some(self.skip(from, token_end(data, at))),
            };
            let Some(end) = end else {
                // This takes all that follows.
                let start = if self.arrays > 0 { self.shown } else { at };
                (self.open, self.odd, self.torn) = (Some(start), true, true);
                break;
            };
            at = end;
        }
        None
    }

    /// Something that clears the operands before it and does nothing else.
    fn skip(&mut self, from: usize, end: usize) -> (&'a [u8], Range<usize>) {
        // What is no entry of a picture ends it before its data.
        self.from = self.picture.take().map_or(from, |entries| entries - 2);
        (self.at, self.odd, self.skipped) = (end, true, true);
        (b"", from..end)
    }

    /// Whether the open array has an end behind a place in it.
    fn is_closed(&mut self, at: usize) -> bool {
        if self.unclosed || self.closed.is_some_and(|end| end >= at) {
            return !self.unclosed;
        }
        let data = self.data;
        let mut end = at;
        let is_sign = |b: &u8| matches!(b, b'(' | b'<' | b'%' | b']');
        while let Some(more) = data[end..].iter().position(is_sign) {
            end += more;
            // A bracket in a string or a comment is none.
            let behind = match data[end] {
                b'(' => skip_literal_string_raw(data, end),
                b'%' => Some(line_end(data, end)),
                b'<' if data.get(end + 1) == Some(&b'<') => Some(end + 2),
                b'<' => memchr::memchr(b'>', &data[end..]).map(|more| end + more + 1),
                _ => {
                    self.closed = Some(end);
                    return true;
                }
            };
            let Some(behind) = behind else {
                break;
            };
            end = behind;
        }
        self.unclosed = true;
        false
    }
}

fn is_value(word: &[u8]) -> bool {
    matches!(word, b"true" | b"false" | b"null")
}

/// Behind the dictionary at a place. If something stands in it that is no key or
/// no value, an error with the place behind that, where viewers go on.
fn dictionary(data: &[u8], at: usize, depth: usize) -> Result<usize, usize> {
    let mut at = at + 2;
    loop {
        at = blanks_end(data, at);
        if data[at..].starts_with(b">>") {
            return Ok(at + 2);
        }
        if data.get(at) != Some(&b'/') {
            return Err(token_end(data, at));
        }
        at = blanks_end(data, skip_name_raw(data, at));
        if !data[at..].starts_with(b">>") {
            at = value(data, at, depth)?;
        }
    }
}

/// Behind a value in a dictionary or an array.
fn value(data: &[u8], at: usize, depth: usize) -> Result<usize, usize> {
    let end = token_end(data, at);
    let word = &data[at..end];
    match word.first() {
        Some(b'<') if word == b"<<" && depth > 0 => dictionary(data, at, depth - 1),
        Some(b'[') if depth > 0 => {
            let mut at = blanks_end(data, end);
            while at < data.len() && data[at] != b']' {
                // Viewers skip words in an array.
                let (Ok(end) | Err(end)) = value(data, at, depth - 1);
                at = blanks_end(data, end);
            }
            data.get(at).map(|_| at + 1).ok_or(at)
        }
        Some(b'0'..=b'9') => {
            // Two numbers and an R are the name of an object.
            let second = blanks_end(data, end);
            if !data.get(second).is_some_and(u8::is_ascii_digit) {
                return Ok(end);
            }
            let third = blanks_end(data, token_end(data, second));
            let is_name = data[third..token_end(data, third)] == *b"R";
            Ok(if is_name { third + 1 } else { end })
        }
        Some(b'+' | b'-' | b'.' | b'/' | b'(') => Ok(end),
        Some(b'<') if word != b"<<" => Ok(end),
        _ if is_value(word) => Ok(end),
        _ => Err(end),
    }
}

/// Behind the word, the string or the bracket at a place.
fn token_end(data: &[u8], at: usize) -> usize {
    let rest = &data[at..];
    let length = match rest {
        [b'(', ..] => skip_literal_string_raw(data, at).map(|end| end - at),
        [b'<', b'<', ..] | [b'>', b'>', ..] => Some(2),
        [b'<', ..] => memchr::memchr(b'>', rest).map(|end| end + 1),
        [b'/', ..] => Some(skip_name_raw(data, at) - at),
        [first, ..] if REGULAR[*first as usize] => rest.iter().position(|b| !REGULAR[*b as usize]),
        _ => Some(1),
    };
    length.map_or(data.len(), |length| data.len().min(at + length))
}

/// Behind white space and comments.
fn blanks_end(data: &[u8], mut at: usize) -> usize {
    while let Some(&byte) = data.get(at) {
        match byte {
            b'%' => at = line_end(data, at),
            _ if is_whitespace(byte) => at += 1,
            _ => break,
        }
    }
    at
}

fn line_end(data: &[u8], at: usize) -> usize {
    let line = memchr::memchr2(b'\n', b'\r', &data[at..]);
    line.map_or(data.len(), |length| at + length)
}

/// A stream in which no reader finds a text that no page shows.
pub(super) struct Plain {
    /// The stream with blanks in place of all that viewers skip.
    pub content: Vec<u8>,
    /// How many strings they skip with it.
    pub strings: usize,
    /// See [`Scan::torn`].
    pub torn: bool,
}

/// Clear a stream from a place on, which can lie in a text object.
pub(super) fn plain(data: &[u8], from: usize, text: bool, room: &mut usize) -> Plain {
    let mut plain = data.to_vec();
    let mut strings = 0;
    let mut scan = Scan::behind(data, from, text);
    scan.room = Some(*room);
    while let Some((_, operands)) = scan.next() {
        if scan.skipped {
            let bytes = &mut plain[scan.from..scan.at];
            strings += clear(bytes);
            if let ([_, .., place, _], true) = (bytes, scan.nought) {
                *place = b'0';
            }
        } else if scan.odd {
            strings += mend(&mut plain[operands]);
        }
    }
    // No operator takes what is left. The string without an end is none itself.
    let end = scan.open.map_or(data.len(), |open| open + 1);
    clear(&mut plain[scan.at..end]);
    strings += clear(&mut plain[end..]);
    *room = scan.room.unwrap_or(0);
    Plain {
        content: plain,
        strings,
        torn: scan.torn,
    }
}

/// Clears some bytes. Gives how many strings there were.
fn clear(bytes: &mut [u8]) -> usize {
    let strings = memchr::memchr_iter(b'(', bytes).count();
    bytes.fill(b' ');
    strings
}

/// Clears what viewers skip among operands: comments, words in an array, and in a
/// string of hexadecimal digits all others. Gives how many strings stood there.
fn mend(operands: &mut [u8]) -> usize {
    let (mut at, mut arrays, mut strings) = (0, 0usize, 0);
    while at < operands.len() {
        let end = match operands[at] {
            b'%' => line_end(operands, at),
            _ => token_end(operands, at),
        };
        let token = &mut operands[at..end];
        match token[0] {
            b'[' => arrays += 1,
            b']' => arrays = arrays.saturating_sub(1),
            b'%' => {
                clear(token);
            }
            b'<' if token.len() > 2 => {
                for byte in &mut token[1..end - at - 1] {
                    strings += usize::from(*byte == b'(');
                    if !byte.is_ascii_hexdigit() {
                        *byte = b' ';
                    }
                }
            }
            b'(' | b'/' | b'<' | b'>' | b'+' | b'-' | b'.' | b'0'..=b'9' => {}
            first if arrays > 0 && !is_whitespace(first) && !is_value(token) => {
                clear(token);
            }
            _ => {}
        }
        at = end;
    }
    strings
}

/// Behind the name or the string at a place, or the byte there. No digit in them
/// is a number.
fn behind(operands: &[u8], at: usize) -> usize {
    match operands[at] {
        b'/' | b'(' => token_end(operands, at),
        _ => at + 1,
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
            None => at = behind(operands, at),
        }
    }
    found.rotate_left(count % N);
    (count >= N).then_some(found)
}

/// The matrix that an operator sets. For numbers that are not there viewers take 0,
/// some behind the others and some before them.
pub(super) fn matrix_of(operands: &[u8]) -> Matrix {
    let of = |[a, b, c, d, e, f]: [f32; 6]| Matrix { a, b, c, d, e, f };
    if let Some(six) = numbers(operands) {
        return of(six);
    }
    let found = all_numbers(operands);
    let (mut first, mut last) = ([0.0; 6], [0.0; 6]);
    first[..found.len()].copy_from_slice(&found);
    last[6 - found.len()..].copy_from_slice(&found);
    let (first, last) = (of(first), of(last));
    match first.a * first.d == first.b * first.c {
        true => last,
        false => first,
    }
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
            None => at = behind(operands, at),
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
