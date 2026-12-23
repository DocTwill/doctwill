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
use std::cell::Cell;
use std::ops::Range;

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
        let packed_as_text = [&b"/A85"[..], b"/ASCII85Decode"]
            .iter()
            .any(|name| memmem::find(entries, name).is_some());
        let none_left = &self.none_left[usize::from(packed_as_text)];
        if none_left.get() {
            return None;
        }
        let found = up_to_an_end(stream, id, packed_as_text);
        none_left.set(found.is_none());
        found
    }
}

/// The data of a picture up to the first `EI` that can be its end. `id` is the
/// place behind the operator `ID`.
fn up_to_an_end(stream: &[u8], id: usize, packed_as_text: bool) -> Option<InlineData> {
    let white = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
    let start = id + stream[id..].iter().take_while(|b| white(b)).count();
    let mut ends = memmem::find_iter(&stream[id..], b"EI")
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
        let number = |value: &Object| usize::try_from(value.as_integer()?).ok();
        // The first of a list, or the only one.
        let first = |value: &Object| match value.as_array() {
            Some(values) => values.first().cloned(),
            None => Some(value.clone()),
        };
        let mut rest = skip_ws(entries);
        while !rest.is_empty() {
            let (behind, key) = parse_object(rest).ok()?;
            let (behind, value) = parse_object(skip_ws(behind)).ok()?;
            rest = skip_ws(behind);
            match key.as_name()? {
                "W" | "Width" => width = number(&value),
                "H" | "Height" => height = number(&value),
                "BPC" | "BitsPerComponent" => bits = number(&value)?,
                "IM" | "ImageMask" => is_mask = matches!(value, Object::Boolean(true)),
                "CS" | "ColorSpace" => {
                    let family = value.as_array().and_then(|array| array.first());
                    colours = match family.unwrap_or(&value).as_name() {
                        Some("G" | "DeviceGray" | "CalGray" | "I" | "Indexed") => &[1],
                        Some("RGB" | "DeviceRGB" | "CalRGB" | "Lab") => &[3],
                        Some("CMYK" | "DeviceCMYK") => &[4],
                        _ => colours,
                    };
                }
                "F" | "Filter" => {
                    let name = first(&value);
                    let name = name.as_ref().and_then(Object::as_name);
                    packing = Some(name.unwrap_or_default().to_string());
                }
                "DP" | "DecodeParms" => {
                    let change = first(&value);
                    let change = change.as_ref().and_then(Object::as_dict);
                    let change = change.and_then(|parts| parts.get("EarlyChange")?.as_integer());
                    is_late = change == Some(0);
                }
                "L" | "Length" => stated = number(&value),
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

#[cfg(test)]
mod tests {
    use super::*;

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
