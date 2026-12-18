//! What the library of the second PDF reader would hold of a file, counted
//! before it loads the file.
//!
//! The library parses every object of a file when it loads it, and each
//! object stream unpacks to more objects (ISO 32000-1, 7.5.7). It holds them
//! all at once, though only a few pages are read with it. The object streams
//! of a 24 MB file unpacked to 58 million `null`s, each a whole object of the
//! library, and the process ran out of memory before a page was read. So the
//! library first reads the file with a filter that keeps no object. An object
//! stream that is not kept is never unpacked, and the filter counts what the
//! library would hold of it instead.
use super::pdf_second::{regular, white};
use flate2::read::{DeflateDecoder, ZlibDecoder};
use pdf_extract::{Document, LoadOptions, Object, ObjectId, Stream};
use std::{cell::Cell, io::Read, mem::size_of};

/// What the library may hold of the object streams of a file, in bytes.
pub const MAX_HELD: u64 = 4 << 30;

/// Each token of an object can be an object of the library, in a list that
/// may keep twice the room that it uses.
const TOKEN: u64 = 2 * size_of::<Object>() as u64;

thread_local! {
    /// What the library would hold of the file that is being counted.
    static HELD: Cell<u64> = const { Cell::new(0) };
}

/// Whether the library holds no more than [MAX_HELD] of the object streams
/// of a file when it loads it.
pub fn fits(bytes: &[u8]) -> bool {
    HELD.set(0);
    // The filter keeps nothing, so there is no document to use.
    let _ = Document::load_mem_with_options(bytes, LoadOptions::with_filter(count));
    HELD.get() <= MAX_HELD
}

/// Count an object stream before the library unpacks it, and keep no object.
fn count(_: ObjectId, object: &mut Object) -> Option<(ObjectId, Object)> {
    let held = HELD.get();
    if let Object::Stream(stream) = object
        && held <= MAX_HELD
        && stream.dict.has_type(b"ObjStm")
    {
        let more = unpacked(stream, MAX_HELD - held).unwrap_or(u64::MAX);
        HELD.set(held.saturating_add(more));
    }
    None
}

/// What the library holds of an object stream once it has unpacked it, if no
/// more than `left`: the data, the numbers of its index, and each object that
/// the index names, as often as it names it.
fn unpacked(stream: &Stream, left: u64) -> Option<u64> {
    let data = decoded(stream, left)?;
    let mut held = data.len() as u64;
    let first = stream.dict.get(b"First").and_then(Object::as_i64).ok();
    let first = first.and_then(|first| usize::try_from(first).ok());
    let index = first.and_then(|first| std::str::from_utf8(data.get(..first)?).ok());
    let (Some(first), Some(index)) = (first, index) else {
        return Some(held);
    };
    let numbers = index.split_whitespace();
    held += numbers.clone().count() as u64 * size_of::<Option<u32>>() as u64;
    let mut numbers = numbers.map(|number| number.parse::<u32>().ok());
    while let (Some(id), Some(offset)) = (numbers.next(), numbers.next()) {
        let (Some(_), Some(offset)) = (id, offset) else {
            continue;
        };
        let at = first.saturating_add(offset as usize);
        if let Some(object) = data.get(at..).filter(|object| !object.is_empty()) {
            held = held.saturating_add(weight(object, left.checked_sub(held)?)?);
        }
    }
    (held <= left).then_some(held)
}

/// The data of an object stream as the library unpacks it, if no longer than
/// `left`. The library unpacks these three filters only, and it keeps the data
/// of a stream that it cannot unpack.
fn decoded(stream: &Stream, left: u64) -> Option<Vec<u8>> {
    let raw = &stream.content;
    let filters = stream.filters().unwrap_or_default();
    // What a filter makes of one byte at most: deflate 1,032 bytes, a code of
    // LZW no more than its table of 4,096 entries, and ASCII85 four.
    let most = filters.iter().try_fold(raw.len() as u64, |most, filter| {
        most.checked_mul(match *filter {
            b"FlateDecode" => 1032,
            b"LZWDecode" => 4096,
            b"ASCII85Decode" => 4,
            _ => 1,
        })
    });
    let small = most.is_some_and(|most| most <= left)
        || (matches!(filters[..], [b"FlateDecode"]) && inflated(raw, left) <= left);
    small.then(|| {
        stream
            .decompressed_content()
            .unwrap_or_else(|_| raw.clone())
    })
}

/// How many bytes the library inflates from `raw`, counted up to one more
/// than `left`.
fn inflated(raw: &[u8], left: u64) -> u64 {
    /// The bytes that come out, and whether they ended without an error.
    fn length(mut reader: impl Read) -> (u64, bool) {
        let (mut total, mut buffer) = (0, vec![0; 1 << 16]);
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => return (total, true),
                Ok(n) => total += n as u64,
                Err(_) => return (total, false),
            }
        }
    }
    let cap = left.saturating_add(1);
    match length(ZlibDecoder::new(raw).take(cap)) {
        // As the library does, data that fail before a byte is out are read
        // again without the two bytes of their header.
        (0, false) if raw.len() > 2 => length(DeflateDecoder::new(&raw[2..]).take(cap)).0,
        (total, _) => total,
    }
}

/// What the library holds of the object at the start of `data`, if no more
/// than `left`: an object for each token, and the bytes, which its names and
/// strings keep. Lists and dictionaries are read to their end.
fn weight(data: &[u8], left: u64) -> Option<u64> {
    let (mut at, mut depth, mut tokens) = (0, 0usize, 0u64);
    loop {
        at += space(&data[at..]);
        let Some(&byte) = data.get(at) else { break };
        let pair = data.get(at + 1) == Some(&byte);
        if byte == b']' || (byte == b'>' && pair) {
            at += if byte == b']' { 1 } else { 2 };
            let Some(outer) = depth.checked_sub(1) else {
                break;
            };
            depth = outer;
        } else {
            tokens += 1;
            at += match byte {
                b'[' => 1,
                b'<' if pair => 2,
                b'<' => data[at..]
                    .iter()
                    .position(|&b| b == b'>')
                    .map_or(data.len() - at, |end| end + 1),
                b'(' => literal(&data[at..]),
                b'/' => 1 + run(&data[at + 1..]),
                _ => run(&data[at..]).max(1),
            };
            depth += usize::from(byte == b'[' || (byte == b'<' && pair));
        }
        if tokens.saturating_mul(TOKEN).saturating_add(at as u64) > left {
            return None;
        }
        if depth == 0 {
            break;
        }
    }
    Some(tokens * TOKEN + at as u64)
}

/// The white space and comments at the start of `data`.
fn space(data: &[u8]) -> usize {
    let mut at = 0;
    while let Some(&byte) = data.get(at) {
        if byte == b'%' {
            let rest = &data[at..];
            at += rest
                .iter()
                .position(|&b| b == b'\r' || b == b'\n')
                .unwrap_or(rest.len());
        } else if white(byte) {
            at += 1;
        } else {
            break;
        }
    }
    at
}

/// The regular characters at the start of `data`.
fn run(data: &[u8]) -> usize {
    data.iter().take_while(|&&byte| regular(byte)).count()
}

/// The length of the string at the start of `data`, with its parentheses.
fn literal(data: &[u8]) -> usize {
    let (mut at, mut depth) = (0, 0usize);
    while let Some(&byte) = data.get(at) {
        at += 1;
        match byte {
            b'\\' => at += 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    at.min(data.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf_second::Reader;
    use flate2::{Compression, write::ZlibEncoder};
    use pdf_extract::Dictionary;
    use std::io::Write;

    fn packed(data: &[u8]) -> Vec<u8> {
        let mut packed = ZlibEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(data).unwrap();
        packed.finish().unwrap()
    }

    /// A file of numbered objects, the first of them the catalog. The
    /// library writes no object stream of its own making.
    fn write(objects: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"%PDF-1.5\n".to_vec();
        let size = objects.len() + 1;
        let mut table = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for (number, object) in (1..).zip(objects) {
            table += &format!("{:010} 00000 n \n", out.len());
            out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            out.extend_from_slice(object);
            out.extend_from_slice(b"\nendobj\n");
        }
        let start = out.len();
        out.extend_from_slice(table.as_bytes());
        let end = format!("trailer\n<</Root 1 0 R/Size {size}>>\nstartxref\n{start}\n%%EOF\n");
        out.extend_from_slice(end.as_bytes());
        out
    }

    /// A page with a line of text, and objects that nothing refers to, as a
    /// tagged file keeps its structure.
    fn file(extra: &[Vec<u8>]) -> Vec<u8> {
        let shown = b"BT /F1 12 Tf 72 700 Td (Rainfall by month) Tj ET";
        let length = format!("<</Length {}>>\nstream\n", shown.len());
        let mut objects = vec![
            b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
            b"<</Type/Pages/Kids[3 0 R]/Count 1>>".to_vec(),
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 5 0 R/Resources<</Font<</F1 4 0 R>>>>>>".to_vec(),
            b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_vec(),
            [length.as_bytes(), shown, b"\nendstream"].concat(),
        ];
        objects.extend_from_slice(extra);
        write(&objects)
    }

    /// An object stream that names each of `objects` once, and the first of
    /// them `again` times more.
    fn objects(objects: &[&[u8]], again: u32) -> Vec<u8> {
        let (mut index, mut data) = (String::new(), Vec::new());
        for (number, object) in (1000..).zip(objects) {
            index += &format!("{number} {} ", data.len());
            data.extend_from_slice(object);
            data.push(b'\n');
        }
        for number in 0..again {
            index += &format!("{} 0 ", 2000 + number);
        }
        let count = objects.len() as u64 + u64::from(again);
        let data = packed(&[index.as_bytes(), data.as_slice()].concat());
        let dict = format!(
            "<</Type/ObjStm/N {count}/First {}/Filter/FlateDecode/Length {}>>\nstream\n",
            index.len(),
            data.len()
        );
        [dict.as_bytes(), data.as_slice(), b"\nendstream"].concat()
    }

    fn nulls(count: u64) -> Vec<u8> {
        [b"[".as_slice(), &b"null ".repeat(count as usize)[..], b"]"].concat()
    }

    fn text(file: &[u8]) -> String {
        Reader::new(file).unwrap().whole(0).unwrap()
    }

    #[test]
    fn object_streams_that_unpack_to_too_many_objects_are_not_loaded() {
        let many = MAX_HELD / TOKEN + 1;
        assert!(!fits(&file(&[objects(&[nulls(many).as_slice()], 0)])));
        // Near misses: a thousandth of the list, and the same file with its
        // own objects in object streams of the library's making.
        let few = file(&[objects(&[nulls(many / 1000).as_slice()], 0)]);
        let mut modern = Vec::new();
        let mut doc = Document::load_mem(&few).unwrap();
        doc.save_modern(&mut modern).unwrap();
        assert!(memchr::memmem::find(&modern, b"/ObjStm").is_some());
        for file in [few, modern] {
            assert!(fits(&file));
            assert!(HELD.get() > 0);
            assert!(text(&file).contains("Rainfall by month"));
        }
    }

    #[test]
    fn each_object_that_the_index_names_is_counted() {
        // The library reads the object at a place again for each number
        // that names it.
        let list = nulls(10_000);
        let named = |again| file(&[objects(&[list.as_slice()], again)]);
        let copies = MAX_HELD / (10_000 * TOKEN) + 1;
        assert!(!fits(&named(copies as u32)));
        assert!(fits(&named(0)));
    }

    #[test]
    fn data_that_inflate_past_the_budget_are_counted_and_not_kept() {
        let raw = packed(&vec![b' '; 64 << 20]);
        assert_eq!(inflated(&raw, 1 << 20), (1 << 20) + 1);
        assert_eq!(inflated(&raw, 128 << 20), 64 << 20);
        // As the library does, data with a broken header are read without it.
        let headless = [b"\0\0".as_slice(), &raw[2..]].concat();
        assert_eq!(inflated(&headless, 128 << 20), 64 << 20);
        let dict = Dictionary::from_iter([
            ("Type", Object::from("ObjStm")),
            ("First", 0.into()),
            ("Filter", Object::from("FlateDecode")),
        ]);
        let stream = Stream::new(dict, raw);
        assert_eq!(unpacked(&stream, 1 << 20), None);
        assert_eq!(unpacked(&stream, 128 << 20), Some(64 << 20));
    }

    #[test]
    fn an_object_is_read_to_its_end() {
        let size = |object: &[u8]| weight(object, u64::MAX).unwrap();
        assert_eq!(size(b"12 0 R"), TOKEN + 2);
        let nested = b"<< /Kids [1 0 R (a(b)c) <41>] /S /P >> 7";
        assert_eq!(size(nested), 10 * TOKEN + 38);
        // A string keeps escaped and nested parentheses, and a comment is
        // white space.
        assert_eq!(size(b"(a\\)(b)) 1"), TOKEN + 8);
        assert_eq!(size(b"%[[[\n[ ] 1"), TOKEN + 8);
        assert_eq!(weight(&nulls(100), 99 * TOKEN), None);
    }
}
