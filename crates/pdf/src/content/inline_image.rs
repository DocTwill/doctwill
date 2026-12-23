// Added by DocTwill to pdf_oxide 0.3.78.
//! Where a picture ends that is written into the commands of a page
//! (ISO 32000-1, 8.9.7).
//!
//! Its data stand between `ID` and `EI`, and nothing marks their end: the bytes
//! of a picture can be a blank, `EI` and a blank by chance. Whoever takes them
//! for the end reads the rest of the picture as commands, and loses the text
//! behind it. Two things tell the true end. A picture is as long as its entries
//! say: PDF 2.0 has one for the length, and one that is not packed has a width,
//! a height and bits. Behind any other one the commands go on, which are plain
//! text, and the bytes of a packed picture are not.
use super::packed_length::Packing;
use super::parser::{is_whitespace, is_whitespace_or_delimiter};
use crate::lexer::skip_ws;
use crate::object::Object;
use crate::parser::parse_object;
use memchr::memmem;
use std::borrow::Cow;
use std::cell::Cell;
use std::ops::Range;
use std::sync::LazyLock;

/// Bytes behind `EI` that must be plain text. A byte of a packed picture is
/// plain text by chance once in 2.6, so that 16 of them are it once in four
/// million, and 8 once in two thousand. No more than this many are looked at,
/// because the next commands can hold strings, and those are not plain text.
const BEHIND: usize = 16;

/// Places with `EI` between two blanks that are looked at for one picture. In
/// packed data one comes by chance every fifty million bytes, so two are more
/// than any picture has; the bound keeps a stream made of them cheap.
const PLACES: usize = 8;

/// The data of a picture in the commands of a page.
#[derive(Debug, PartialEq)]
pub struct InlineData {
    pub bytes: Range<usize>,
    /// Behind the operator `EI`.
    pub after: usize,
}

/// The data of the picture whose entries stand between `BI` and `ID`. `entries`
/// ends where that `ID` begins. `None` if no `EI` follows.
pub fn inline_data(stream: &[u8], entries: Range<usize>) -> Option<InlineData> {
    InlinePictures::default().data(stream, entries)
}

/// The pictures of one stream, asked for one behind the other. Each part of the
/// stream that is asked with has the same end. So once an `EI` is looked for in
/// vain, there is none behind any later picture, and nothing is read again.
#[derive(Default)]
pub struct InlinePictures {
    /// Whether no `EI` is left, for any picture and for one packed as text.
    none_left: [Cell<bool>; 2],
}

impl InlinePictures {
    /// See [`inline_data`].
    pub fn data(&self, stream: &[u8], entries: Range<usize>) -> Option<InlineData> {
        let told = Entries::read(&stream[entries.start.min(entries.end)..entries.end]);
        self.find(stream, entries, told.as_ref())
    }

    /// The data of a picture, if viewers find the same. They look for the end behind
    /// the bytes that its points need or its packing tells, so that a text in these is
    /// not on the page. An error gives the place where they go on then. `room` is how
    /// many bytes may be unpacked.
    pub(crate) fn as_shown(
        &self,
        stream: &[u8],
        entries: Range<usize>,
        room: &mut usize,
    ) -> Result<InlineData, usize> {
        let told = Entries::read(&stream[entries.start.min(entries.end)..entries.end]);
        let id = (entries.end + 2).min(stream.len());
        let found = self.find(stream, entries, told.as_ref());
        let least = told.and_then(|told| told.least_end(stream, id, room));
        let least = least.unwrap_or(id).min(stream.len());
        found
            .filter(|found| found.after >= least + 2)
            .ok_or_else(|| {
                // One of them takes these two letters for the end wherever they stand.
                let end = memmem::find(&stream[least..], b"EI");
                end.map_or(stream.len(), |end| least + end + 2)
            })
    }

    fn find(
        &self,
        stream: &[u8],
        entries: Range<usize>,
        told: Option<&Entries>,
    ) -> Option<InlineData> {
        let id = (entries.end + 2).min(stream.len());
        let entries = &stream[entries.start.min(entries.end)..entries.end];
        if let Some(found) = told.and_then(|told| of_stated_length(stream, id, told)) {
            return Some(found);
        }
        let packed_as_text = has_name(entries, b"/A85") || has_name(entries, b"/ASCII85Decode");
        let none_left = &self.none_left[usize::from(packed_as_text)];
        if none_left.get() {
            return None;
        }
        let found = up_to_an_end(stream, id, packed_as_text);
        none_left.set(found.is_none());
        found
    }
}

fn has_name(entries: &[u8], name: &[u8]) -> bool {
    entries.windows(name.len()).any(|bytes| bytes == name)
}

/// The data of a picture up to the first `EI` that can be its end. `id` is the
/// place behind the operator `ID`.
fn up_to_an_end(stream: &[u8], id: usize, packed_as_text: bool) -> Option<InlineData> {
    let white = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
    let start = id + stream[id..].iter().take_while(|b| white(b)).count();
    static END: LazyLock<memmem::Finder<'static>> = LazyLock::new(|| memmem::Finder::new("EI"));
    let mut ends = END
        .find_iter(&stream[id..])
        .map(|at| id + at)
        .filter(|&at| ends_data(stream, start, at, packed_as_text));
    let first = ends.next()?;
    let mut end = first;
    if !text_follows(stream, first) {
        let next = ends.take(PLACES).find(|at| text_follows(stream, *at));
        // Another picture that begins before it has that end, not this one.
        end = next
            .filter(|next| !holds_beginning(&stream[first + 2..*next]))
            .unwrap_or(first);
    }
    Some(InlineData {
        bytes: start..start.max(end - 1),
        after: end + 2,
    })
}

/// Whether the `EI` at a place stands alone, so that it can end the data that
/// begin at `start`. A line of ASCII85 data can begin with `EI`, and a bracket
/// or a slash can follow it there: such data end behind their own mark.
fn ends_data(stream: &[u8], start: usize, at: usize, ascii85: bool) -> bool {
    let marked = || {
        let data = stream.get(start..at).unwrap_or_default();
        data.trim_ascii_end().ends_with(b"~>")
    };
    at > 0
        && is_whitespace(stream[at - 1])
        && stream.get(at + 2).is_none_or(|b| {
            is_whitespace(*b) || is_whitespace_or_delimiter(*b) && (!ascii85 || marked())
        })
}

/// Whether the bytes behind the `EI` at a place can be commands. A string can
/// hold any bytes.
fn text_follows(stream: &[u8], at: usize) -> bool {
    let behind = &stream[at + 2..stream.len().min(at + 2 + BEHIND)];
    let mut before_string = behind.iter().take_while(|b| **b != b'(');
    before_string.all(|b| matches!(b, b'\t' | b'\n' | b'\x0C' | b'\r' | b' '..=b'~'))
}

/// Whether the operator `BI` stands among some bytes.
fn holds_beginning(bytes: &[u8]) -> bool {
    memmem::find_iter(bytes, b"BI").any(|at| {
        at.checked_sub(1).is_none_or(|b| is_whitespace(bytes[b]))
            && bytes
                .get(at + 2)
                .is_some_and(|b| is_whitespace_or_delimiter(*b))
    })
}

/// The data of a picture, if its entries tell their length and `EI` stands where
/// they end by it. `id` is the place behind the operator `ID`.
fn of_stated_length(stream: &[u8], id: usize, told: &Entries) -> Option<InlineData> {
    let lengths = match told.stated {
        Some(length) => vec![length],
        None if told.packing.is_some() => return None,
        None => told.lengths()?,
    };
    // One blank follows `ID`. Some programs write the two bytes of a line end.
    let blanks: &[usize] = match *stream.get(id..id + 2)? {
        [b'\r', b'\n'] => &[2, 1],
        [blank, _] if is_whitespace(blank) => &[1],
        _ => return None,
    };
    let ends_at = |start: usize, length: usize| {
        let end = start.checked_add(length)?;
        let behind = stream.get(end..)?;
        let blanks = behind.iter().take(3).take_while(|b| is_whitespace(**b));
        let behind = behind[blanks.count()..].strip_prefix(b"EI")?;
        let alone = behind
            .first()
            .is_none_or(|b| is_whitespace_or_delimiter(*b));
        alone.then(|| InlineData {
            bytes: start..end,
            after: stream.len() - behind.len(),
        })
    };
    lengths.into_iter().find_map(|length| {
        let mut starts = blanks.iter().map(|blank| id + blank);
        starts.find_map(|start| ends_at(start, length))
    })
}

/// What the entries of a picture say about its data.
struct Entries {
    /// How many bytes they are.
    stated: Option<usize>,
    /// How many points it has in a row, how many rows, and how many bits a colour.
    size: Option<(usize, usize)>,
    bits: usize,
    /// How many numbers a point has. Where the page gives its colours a name of its
    /// own, they can be one, three or four.
    colours: &'static [usize],
    packing: Option<Packing>,
}

impl Entries {
    fn read(entries: &[u8]) -> Option<Self> {
        let (mut width, mut height, mut bits, mut is_mask) = (None, None, 8, false);
        let (mut stated, mut packing, mut is_late) = (None, None, false);
        let mut colours: &[usize] = &[1, 3, 4];
        let mut rest = skip_ws(entries);
        while !rest.is_empty() {
            let (behind, key) = first_value(rest)?;
            let given = skip_ws(behind);
            let (behind, value) = first_value(given)?;
            rest = skip_ws(behind);
            let Value::Name(key) = key else { return None };
            let number = match value {
                Value::Number(number) => Some(number),
                _ => None,
            };
            match &*key {
                "W" | "Width" => width = number,
                "H" | "Height" => height = number,
                "BPC" | "BitsPerComponent" => bits = number?,
                "IM" | "ImageMask" => is_mask = matches!(value, Value::True),
                "CS" | "ColorSpace" => {
                    colours = match &value {
                        Value::Name(family) => match &**family {
                            "G" | "DeviceGray" | "CalGray" | "I" | "Indexed" => &[1],
                            "RGB" | "DeviceRGB" | "CalRGB" | "Lab" => &[3],
                            "CMYK" | "DeviceCMYK" => &[4],
                            _ => colours,
                        },
                        _ => colours,
                    };
                }
                "F" | "Filter" => {
                    packing = Some(match value {
                        Value::Name(name) => name.into_owned(),
                        _ => String::new(),
                    });
                }
                "DP" | "DecodeParms" => {
                    is_late = grows_late(&given[..given.len() - behind.len()]);
                }
                "L" | "Length" => stated = number,
                _ => {}
            }
        }
        if is_mask {
            (bits, colours) = (1, &[1]);
        }
        let mut told = Self {
            stated,
            size: width.zip(height),
            bits,
            colours,
            packing: None,
        };
        told.packing = packing.map(|name| Packing {
            name,
            is_late,
            needed: told.lengths().and_then(|lengths| lengths.into_iter().min()),
        });
        Some(told)
    }

    /// How many bytes the points of the picture need.
    fn lengths(&self) -> Option<Vec<usize>> {
        let (width, height) = self.size?;
        let length = |colours: &usize| {
            let row = width.checked_mul(*colours)?.checked_mul(self.bits)?;
            row.div_ceil(8).checked_mul(height)
        };
        Some(self.colours.iter().filter_map(length).collect())
    }

    /// Where the data end at the earliest. `id` is the place behind the operator `ID`.
    fn least_end(&self, stream: &[u8], id: usize, room: &mut usize) -> Option<usize> {
        let behind = stream.get(id..)?;
        let Some(packing) = &self.packing else {
            return id
                .checked_add(1)?
                .checked_add(self.lengths()?.into_iter().min()?);
        };
        let blanks = match packing.name.as_str() {
            "LZW" | "LZWDecode" | "RL" | "RunLengthDecode" => {
                1 + usize::from(behind.starts_with(b"\r\n"))
            }
            _ => behind.iter().take_while(|b| is_whitespace(**b)).count(),
        };
        let start = id + blanks;
        Some(start + packing.length(stream.get(start..)?, room)?)
    }
}

/// Whether what describes the packing of a picture has `/EarlyChange 0`.
fn grows_late(described: &[u8]) -> bool {
    // A name can be written with the numbers of its letters.
    if !has_name(described, b"EarlyChange") && !described.contains(&b'#') {
        return false;
    }
    let described = match parse_object(described) {
        Ok((_, Object::Array(all))) => all.into_iter().next(),
        Ok((_, one)) => Some(one),
        Err(_) => None,
    };
    let parts = described.as_ref().and_then(Object::as_dict);
    parts.and_then(|parts| parts.get("EarlyChange")?.as_integer()) == Some(0)
}

/// The key or the value of an entry, as far as the length of a picture depends
/// on it.
#[derive(Debug, PartialEq)]
enum Value<'a> {
    /// A name, or the first one of a list.
    Name(Cow<'a, str>),
    Number(usize),
    True,
    Other,
}

/// The value at the start of some bytes, and what follows it. A page can have a
/// hundred thousand pictures, and nearly all of their entries are told by a
/// look at their bytes. The others are left to the parser.
fn first_value(input: &[u8]) -> Option<(&[u8], Value<'_>)> {
    if let Some(found) = plain_value(input).or_else(|| plain_dictionary(input)) {
        return Some(found);
    }
    let (behind, value) = parse_object(input).ok()?;
    let value = match value {
        Object::Array(all) => all
            .into_iter()
            .next()
            .filter(|first| first.as_name().is_some()),
        value => Some(value),
    };
    let value = match value {
        Some(Object::Name(name)) => Value::Name(name.into()),
        Some(Object::Integer(number)) => {
            usize::try_from(number).map_or(Value::Other, Value::Number)
        }
        Some(Object::Boolean(true)) => Value::True,
        _ => Value::Other,
    };
    Some((behind, value))
}

/// A name, a truth value or a whole number that no other number follows, with
/// which it could be a reference.
fn plain_value(input: &[u8]) -> Option<(&[u8], Value<'_>)> {
    let ends = |b: &u8| is_whitespace_or_delimiter(*b);
    let length = 1 + input.get(1..)?.iter().take_while(|b| !ends(b)).count();
    let (word, behind) = input.split_at(length);
    let value = match word {
        [b'/', name @ ..] => {
            let is_plain = |b: &u8| b.is_ascii_graphic() && *b != b'#';
            let name = name.iter().all(is_plain).then_some(name)?;
            Value::Name(std::str::from_utf8(name).ok()?.into())
        }
        b"true" => Value::True,
        b"false" => Value::Other,
        _ => {
            let digits = word.strip_prefix(b"-").unwrap_or(word);
            let is_number =
                (1..10).contains(&digits.len()) && digits.iter().all(u8::is_ascii_digit);
            let next = skip_ws(behind).first();
            let is_alone = next.is_none_or(|b| matches!(b, b'/' | b'>'));
            (is_number && is_alone).then_some(())?;
            let add = |all, digit: &u8| 10 * all + usize::from(digit - b'0');
            let number = digits.iter().fold(0, add);
            match digits.len() < length && number > 0 {
                true => Value::Other,
                false => Value::Number(number),
            }
        }
    };
    Some((behind, value))
}

/// A dictionary of plain values. With it the packing of a picture is described.
fn plain_dictionary(input: &[u8]) -> Option<(&[u8], Value<'_>)> {
    let mut rest = skip_ws(input.strip_prefix(b"<<")?);
    let behind = loop {
        if let Some(behind) = rest.strip_prefix(b">>") {
            break behind;
        }
        let (behind, Value::Name(_)) = plain_value(rest)? else {
            return None;
        };
        let (behind, _) = plain_value(skip_ws(behind))?;
        rest = skip_ws(behind);
    };
    // It is a stream if that word follows.
    let next = skip_ws(behind).first();
    (next.is_none_or(|b| *b == b'/')).then_some((behind, Value::Other))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_values_are_those_of_the_parser() {
        let words = [
            "/W",
            "/",
            "/A#42",
            "/\u{e9}",
            "/F(",
            "12",
            "0",
            "-0",
            "-",
            "-7",
            "+3",
            "1.5",
            "4294967296",
            "12 0 R",
            "true",
            "false",
            "null",
            "truefalse",
            "[/I/RGB 1<00>]",
            "[]",
            "[1 2]",
            "[/CCF/Fl]",
            "<</K -1/Columns 12>>",
            "<</K 0>>",
            "<<>>",
            "<</K 1/Rows>>",
            "<</K<</A 1>>>>",
            "<<1 2>>",
            "<00>",
            "(a)",
            "% note\n9",
            "12a",
            "R",
            "ID",
            ">>",
            "",
        ];
        for word in words {
            for behind in [
                "",
                " ",
                "/H 3",
                " /H 3",
                " 3 R",
                " 0 R/H",
                "(b)",
                "\n% note\n/H",
                " stream\n",
                "]",
                "abc",
            ] {
                let input = format!("{word}{behind}");
                let input = input.as_bytes();
                let quick = plain_value(input).or_else(|| plain_dictionary(input));
                let Some((rest, value)) = quick else { continue };
                let (parsed_rest, parsed) = parse_object(input).unwrap();
                let parsed = match parsed {
                    Object::Name(name) => Value::Name(name.into()),
                    Object::Integer(number) => {
                        usize::try_from(number).map_or(Value::Other, Value::Number)
                    }
                    Object::Boolean(true) => Value::True,
                    _ => Value::Other,
                };
                let text = String::from_utf8_lossy(input);
                assert_eq!((rest, value), (parsed_rest, parsed), "{text}");
            }
        }
        // They are those that a picture has.
        for word in [
            "/W 12/",
            "/IM true/",
            "<</K -1/Columns 12>>/",
            "<</K 0/Rows 7>>",
            "/CS/G ",
        ] {
            let quick = plain_value(word.as_bytes()).or_else(|| plain_dictionary(word.as_bytes()));
            assert!(quick.is_some(), "{word}");
        }
    }

    /// The data that are found in a stream with one `BI`, and what follows them.
    fn found(stream: &[u8]) -> Option<(&[u8], &[u8])> {
        let start = memmem::find(stream, b"BI").unwrap() + 2;
        let end = memmem::find(stream, b"ID").unwrap();
        let data = inline_data(stream, start..end)?;
        Some((&stream[data.bytes], &stream[data.after..]))
    }

    #[test]
    fn a_picture_is_as_long_as_its_entries_say() {
        // Dark points are plain text by their bytes, also behind the ` EI `.
        let dark = b" EI and more text here ".repeat(12);
        for (entries, length) in [
            ("/W 12 /H 20 /BPC 8 /CS /G ", 240),
            (
                "/Width 10 /Height 8 /BitsPerComponent 8 /ColorSpace /DeviceRGB ",
                240,
            ),
            ("/W 10/H 6/BPC 8/CS/CMYK ", 240),
            ("/W 40 /H 48 /IM true ", 240),
            ("/W 37 /H 48 /BPC 1 /CS [/I /RGB 1 <000000FFFFFF>] ", 240),
            ("/W 16 /H 5 /BPC 8 /CS /Cs1 ", 240),
            ("/W 1 /H 1 /BPC 8 /CS /G ", 1),
            ("/W 99 /H 99 /BPC 8 /CS /G /F /Fl /L 200 ", 200),
            ("/W 99 /H 99 /BPC 8 /CS /G /Filter /LZW /Length 200 ", 200),
        ] {
            for (blank, behind) in [(" ", "\nEI"), ("\n", "EI"), ("\r\n", "\r\nEI")] {
                let mut stream = format!("BI {entries}ID{blank}").into_bytes();
                stream.extend(&dark[..length]);
                stream.extend(behind.bytes());
                stream.extend(b" Q BT (a) Tj ET");
                let (data, rest) = found(&stream).unwrap();
                assert_eq!(rest, b" Q BT (a) Tj ET", "{entries}");
                assert_eq!(data, &dark[..length], "{entries}");
            }
        }
    }

    #[test]
    fn behind_a_packed_picture_stands_plain_text() {
        let packed =
            b"BI /W 9 /H 9 /BPC 8 /CS /G /F /Fl ID \x8a\x01 EI \xfe\x9a8u\xff\nEI\nQ\n(\xe9) Tj";
        let (data, rest) = found(packed).unwrap();
        assert_eq!(data, b"\x8a\x01 EI \xfe\x9a8u\xff");
        assert_eq!(rest, b"\nQ\n(\xe9) Tj");
        // The first place stays where no other one is better, and where the
        // next one belongs to another picture.
        for behind in [
            &b" /\xe9 12 Tf"[..],
            b" /\xe9 12 Tf BI /W 1 /H 1 /F /Fl ID \x8a EI Q",
        ] {
            let stream = [&b"BI /W 9 /H 9 /F /Fl ID \x8a\x01 EI"[..], behind].concat();
            assert_eq!(found(&stream), Some((&b"\x8a\x01"[..], behind)));
        }
        // Entries that are wrong about the length do not count.
        let short = b"BI /W 90 /H 90 /BPC 8 /CS /G ID \x8a\x01 EI Q";
        assert_eq!(found(short), Some((&b"\x8a\x01"[..], &b" Q"[..])));
        assert_eq!(found(b"BI /W 9 /H 9 /F /Fl ID \x8a\x01"), None);
        assert_eq!(found(b"BI ID"), None);
    }

    #[test]
    fn ascii85_data_end_behind_their_mark() {
        let stream = b"BI /W 9 /H 9 /F /A85 ID abc\nEI(cd ~>\nEI(a) Tj";
        assert_eq!(found(stream), Some((&b"abc\nEI(cd ~>"[..], &b"(a) Tj"[..])));
    }
}
