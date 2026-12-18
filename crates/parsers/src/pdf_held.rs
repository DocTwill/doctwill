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
//!
//! To read the length of a stream that stands in an object stream, the
//! library unpacks that object stream, each time and before the filter sees
//! the stream. So before it reads the file, each object that the file's own
//! table names is read once by the library from a table of the objects that
//! stand alone, where it finds no object of an object stream, unpacks none,
//! and leaves such a length unread. Each object stream is counted for each
//! length that it holds, and once for what it holds.
use super::pdf_second::{regular, white};
use doctwill_pdf::xref::{XRefEntryType, find_xref_offset, parse_xref};
use flate2::read::{DeflateDecoder, ZlibDecoder};
use pdf_extract::{
    Document, LoadOptions, Object, ObjectId, Reader, Stream,
    xref::{Xref, XrefEntry, XrefType},
};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashSet},
    io::{Cursor, Read},
    mem::size_of,
    str::FromStr,
};

/// What the library may build of the object streams of a file, in bytes:
/// what it holds, and what it unpacks again to read lengths.
pub const MAX_HELD: u64 = 4 << 30;

/// Each token of an object can be an object of the library, in a list that
/// may keep twice the room that it uses.
const TOKEN: u64 = 2 * size_of::<Object>() as u64;

/// The most that the main reader unpacks of one stream: the limit of its
/// flate decoder, which the library does not have.
pub(super) const MAX_STREAM: u64 = 256 << 20;

/// What is known of the object streams of the file that is being counted.
#[derive(Default)]
struct Count {
    budget: u64,
    /// What the library builds of them.
    held: u64,
    /// What it builds to read the lengths that stand in them.
    read: u64,
    /// What the library holds of an object stream once it has unpacked it.
    weights: BTreeMap<u32, u64>,
}

thread_local! {
    static COUNT: RefCell<Count> = RefCell::default();
}

/// Whether the library builds no more than [MAX_HELD] of the object streams
/// of a file when it loads it. None when the library is not to be given the
/// file: its own table of objects cannot be read, or the length of an object
/// stream stands in an object stream, which ISO 32000-1 (7.5.7) forbids. The
/// library would unpack one to read the length of another, and of itself
/// without end.
pub fn fits(bytes: &[u8]) -> Option<bool> {
    fits_within(bytes, MAX_HELD)
}

fn fits_within(bytes: &[u8], budget: u64) -> Option<bool> {
    let known = streams(bytes, budget)?;
    if known.held > budget {
        return Some(false);
    }
    // The filter counts the object streams that the library holds, after
    // what reading lengths takes. It keeps nothing, so there is no
    // document to use.
    COUNT.set(Count {
        held: known.read,
        ..known
    });
    let _ = Document::load_mem_with_options(bytes, LoadOptions::with_filter(count));
    Some(COUNT.take().held <= budget)
}

/// What the library builds of the object streams of a file, by the file's
/// own table: each once, for what it holds, and once more for each length
/// that stands in it. None when the library is not to be given the file.
fn streams(bytes: &[u8], budget: u64) -> Option<Count> {
    // The library reads the file from its header on.
    let bytes = &bytes[memchr::memmem::find(bytes, b"%PDF-").unwrap_or(0)..];
    let mut cursor = Cursor::new(bytes);
    let table = find_xref_offset(&mut cursor)
        .and_then(|at| parse_xref(&mut cursor, at))
        .ok()?;
    let mut known = Count {
        budget,
        ..Count::default()
    };
    let (mut packed, mut alone, mut places) = (BTreeMap::new(), Vec::new(), Vec::new());
    for number in table.all_object_numbers() {
        let Some(entry) = table.get(number) else {
            continue;
        };
        let Ok(at) = u32::try_from(entry.offset) else {
            continue;
        };
        match entry.entry_type {
            XRefEntryType::Compressed => {
                packed.insert(number, at);
            }
            XRefEntryType::Uncompressed if entry.in_use => {
                alone.push((
                    number,
                    XrefEntry::Normal {
                        offset: at,
                        generation: entry.generation,
                    },
                ));
                places.push(at);
            }
            _ => {}
        }
    }
    let mut reference_table = Xref::new(0, XrefType::CrossReferenceTable);
    for (number, entry) in alone {
        reference_table.insert(number, entry);
    }
    let mut reader = Reader {
        buffer: bytes,
        document: Document {
            reference_table,
            ..Document::new()
        },
        encryption_state: None,
        raw_objects: BTreeMap::new(),
        password: None,
        strict: false,
    };
    let containers: BTreeSet<u32> = packed.values().copied().collect();
    for container in containers {
        // The library unpacks object streams of generation 0 only.
        let Ok(Object::Stream(stream)) = reader.get_object((container, 0), &mut HashSet::new())
        else {
            continue;
        };
        if let Ok(Object::Reference(length)) = stream.dict.get(b"Length")
            && packed.contains_key(&length.0)
        {
            return None;
        }
        let weight = unpacked(&stream, budget.saturating_sub(known.held)).unwrap_or(u64::MAX);
        known.held = known.held.saturating_add(weight);
        known.weights.insert(container, weight);
        if known.held > budget {
            return Some(known);
        }
    }
    // Without objects in object streams, no length stands in one.
    if packed.is_empty() {
        return Some(known);
    }
    // The library reads the object at the place of each entry, whatever
    // number it gives itself.
    for at in places {
        let Some(id) = bytes.get(at as usize..).and_then(header) else {
            continue;
        };
        let entries = &mut reader.document.reference_table.entries;
        let own = XrefEntry::Normal {
            offset: at,
            generation: id.1,
        };
        let before = entries.insert(id.0, own);
        let object = reader.get_object(id, &mut HashSet::new());
        let entries = &mut reader.document.reference_table.entries;
        match before {
            Some(entry) => entries.insert(id.0, entry),
            None => entries.remove(&id.0),
        };
        if let Ok(Object::Stream(stream)) = object
            && let Ok(Object::Reference(length)) = stream.dict.get(b"Length")
            && let Some(container) = packed.get(&length.0)
        {
            let weight = known.weights.get(container).copied().unwrap_or(0);
            known.read = known.read.saturating_add(weight);
            known.held = known.held.saturating_add(weight);
            if known.held > budget {
                break;
            }
        }
    }
    Some(known)
}

/// The number and generation at the start of an object, `12 0 obj`, as the
/// library reads them.
fn header(data: &[u8]) -> Option<ObjectId> {
    fn field<T: FromStr>(data: &[u8], at: &mut usize) -> Option<T> {
        let digits = data
            .get(*at..)?
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let value = std::str::from_utf8(&data[*at..*at + digits])
            .ok()?
            .parse()
            .ok()?;
        *at += digits;
        *at += space(&data[*at..]);
        Some(value)
    }
    let mut at = space(data);
    let number = field(data, &mut at)?;
    let generation = field(data, &mut at)?;
    data[at..]
        .starts_with(b"obj")
        .then_some((number, generation))
}

/// Count what the library holds of an object stream before it unpacks it,
/// and keep no object.
fn count(id: ObjectId, object: &mut Object) -> Option<(ObjectId, Object)> {
    if let Object::Stream(stream) = object
        && stream.dict.has_type(b"ObjStm")
    {
        COUNT.with_borrow_mut(|known| {
            if known.held <= known.budget {
                let weight = match known.weights.get(&id.0) {
                    Some(&weight) => weight,
                    None => unpacked(stream, known.budget - known.held).unwrap_or(u64::MAX),
                };
                known.held = known.held.saturating_add(weight);
            }
        });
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
    unpacks_within(stream, left).then(|| {
        stream
            .decompressed_content()
            .unwrap_or_else(|_| stream.content.clone())
    })
}

/// Whether the library unpacks a stream to no more than `cap`; unpacked only
/// to count when its size is not known to fit.
pub(super) fn unpacks_within(stream: &Stream, cap: u64) -> bool {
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
    most.is_some_and(|most| most <= cap)
        || (matches!(filters[..], [b"FlateDecode"]) && inflated(raw, cap) <= cap)
}

/// The data of a stream as the library unpacks it, if no longer than `cap`.
pub(super) fn within(stream: &Stream, cap: u64) -> Option<Cow<'_, [u8]>> {
    if stream.filters().is_err() {
        let raw = &stream.content;
        return (raw.len() as u64 <= cap).then_some(Cow::Borrowed(raw));
    }
    decoded(stream, cap).map(Cow::Owned)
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
    use crate::pdf_second::Reader as Second;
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

    /// A file whose table of objects is a stream (ISO 32000-1, 7.5.8). The
    /// objects of `alone` stand by themselves, numbered from 1, the first of
    /// them the catalog; each of `packed` (number, object stream, index)
    /// stands in an object stream.
    fn modern(alone: &[Vec<u8>], packed: &[(u32, u32, u16)]) -> Vec<u8> {
        let mut out = b"%PDF-1.5\n".to_vec();
        let mut places = vec![0];
        for (number, object) in (1..).zip(alone) {
            places.push(out.len());
            out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            out.extend_from_slice(object);
            out.extend_from_slice(b"\nendobj\n");
        }
        let table = places.len() as u32;
        let size = packed.iter().map(|p| p.0 + 1).fold(table + 1, u32::max);
        let start = out.len();
        let mut rows = Vec::new();
        for number in 0..size {
            let (kind, place, at): (u8, u32, u16) =
                match (number, packed.iter().find(|p| p.0 == number)) {
                    (0, _) => (0, 0, 65535),
                    (_, Some(&(_, stream, index))) => (2, stream, index),
                    (n, _) if n == table => (1, start as u32, 0),
                    (n, _) if (n as usize) < places.len() => (1, places[n as usize] as u32, 0),
                    _ => (0, 0, 0),
                };
            rows.push(kind);
            rows.extend_from_slice(&place.to_be_bytes());
            rows.extend_from_slice(&at.to_be_bytes());
        }
        let head = format!(
            "{table} 0 obj\n<</Type/XRef/Size {size}/W[1 4 2]/Root 1 0 R/Length {}>>\nstream\n",
            rows.len()
        );
        out.extend_from_slice(head.as_bytes());
        out.extend_from_slice(&rows);
        let end = format!("\nendstream\nendobj\nstartxref\n{start}\n%%EOF\n");
        out.extend_from_slice(end.as_bytes());
        out
    }

    /// A stream with the keys `keys` and the data `data`.
    fn stream(keys: &str, data: &[u8]) -> Vec<u8> {
        let head = format!("<<{keys}/Length {}>>\nstream\n", data.len());
        [head.as_bytes(), data, b"\nendstream"].concat()
    }

    /// The objects of a page with a line of text, numbered from 1.
    fn page() -> Vec<Vec<u8>> {
        let shown = b"BT /F1 12 Tf 72 700 Td (Rainfall by month) Tj ET";
        vec![
            b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
            b"<</Type/Pages/Kids[3 0 R]/Count 1>>".to_vec(),
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 5 0 R/Resources<</Font<</F1 4 0 R>>>>>>".to_vec(),
            b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_vec(),
            stream("", shown),
        ]
    }

    /// A page, and objects that nothing refers to, as a tagged file keeps
    /// its structure.
    fn file(extra: &[Vec<u8>]) -> Vec<u8> {
        write(&[page(), extra.to_vec()].concat())
    }

    /// The index and the data of an object stream that holds each of
    /// `objects`, numbered from 1000, once, and the first of them `again`
    /// times more.
    fn holding(objects: &[&[u8]], again: u32) -> Vec<u8> {
        let (mut index, mut data) = (String::new(), Vec::new());
        for (number, object) in (1000..).zip(objects) {
            index += &format!("{number} {} ", data.len());
            data.extend_from_slice(object);
            data.push(b'\n');
        }
        for number in 0..again {
            index += &format!("{} 0 ", 2000 + number);
        }
        [
            format!("{}\n", index.len()).as_bytes(),
            index.as_bytes(),
            &data[..],
        ]
        .concat()
    }

    /// An object stream with the keys `keys`, its type said, that holds
    /// `objects` as [holding] does.
    fn objects_with(keys: &str, objects: &[&[u8]], again: u32) -> Vec<u8> {
        let held = holding(objects, again);
        let line = held.iter().position(|&b| b == b'\n').unwrap();
        let first: usize = std::str::from_utf8(&held[..line]).unwrap().parse().unwrap();
        let count = objects.len() as u64 + u64::from(again);
        let keys = format!("{keys}/N {count}/First {first}/Filter/FlateDecode");
        stream(&keys, &packed(&held[line + 1..]))
    }

    fn objects(objects: &[&[u8]], again: u32) -> Vec<u8> {
        objects_with("/Type/ObjStm", objects, again)
    }

    fn nulls(count: u64) -> Vec<u8> {
        [b"[".as_slice(), &b"null ".repeat(count as usize)[..], b"]"].concat()
    }

    fn text(file: &[u8]) -> String {
        Second::new(file).unwrap().whole(0).unwrap()
    }

    #[test]
    fn object_streams_that_unpack_to_too_many_objects_are_not_loaded() {
        let many = MAX_HELD / TOKEN + 1;
        let large = file(&[objects(&[nulls(many).as_slice()], 0)]);
        assert_eq!(fits(&large), Some(false));
        // Near misses: a thousandth of the list, and the same file with its
        // own objects in object streams of the library's making. They are
        // counted: a budget of 1 MiB would leave them out.
        let few = file(&[objects(&[nulls(many / 1000).as_slice()], 0)]);
        let mut modern = Vec::new();
        let mut doc = Document::load_mem(&few).unwrap();
        doc.save_modern(&mut modern).unwrap();
        assert!(memchr::memmem::find(&modern, b"/ObjStm").is_some());
        for file in [few, modern] {
            assert_eq!(fits(&file), Some(true));
            assert_eq!(fits_within(&file, 1 << 20), Some(false));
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
        assert_eq!(fits(&named(copies as u32)), Some(false));
        assert_eq!(fits(&named(0)), Some(true));
    }

    /// A page, an object stream (6) that holds the length 5 (1000) and a
    /// list (1001) and says nothing of its type, so that the library does
    /// not hold it, and `streams` streams whose length it holds.
    fn lengths(list: &[u8], streams: usize) -> Vec<u8> {
        let mut alone = page();
        alone.push(objects_with("", &[b"5".as_slice(), list], 0));
        let read = b"<</Length 1000 0 R>>\nstream\nBT ET\nendstream";
        alone.extend((0..streams).map(|_| read.to_vec()));
        modern(&alone, &[(1000, 6, 0), (1001, 6, 1)])
    }

    #[test]
    fn lengths_in_object_streams_are_counted_as_the_library_reads_them() {
        // The library unpacks the object stream that holds the length of a
        // stream each time, before the filter sees the stream.
        let budget = 64 << 20;
        let list = nulls(budget / 8 / TOKEN);
        assert_eq!(fits_within(&lengths(&list, 4), budget), Some(true));
        assert_eq!(fits_within(&lengths(&list, 16), budget), Some(false));
        assert!(text(&lengths(&list, 4)).contains("Rainfall by month"));
    }

    #[test]
    fn an_object_stream_whose_length_stands_in_one_is_not_given_to_the_library() {
        // To unpack the object stream, the library reads its length, which
        // it unpacks the object stream to read, until its stack runs out.
        let held = holding(&[b"5".as_slice()], 0);
        let line = held.iter().position(|&b| b == b'\n').unwrap();
        let first = std::str::from_utf8(&held[..line]).unwrap();
        let data = packed(&held[line + 1..]);
        let keys = format!("<</Type/ObjStm/N 1/First {first}/Filter/FlateDecode/Length");
        let own = |length: &str| {
            [
                format!("{keys} {length}>>\nstream\n").as_bytes(),
                data.as_slice(),
                b"\nendstream",
            ]
            .concat()
        };
        let mut alone = page();
        alone.push(own("1000 0 R"));
        assert_eq!(fits(&modern(&alone, &[(1000, 6, 0)])), None);
        // With its length standing alone, it is read.
        alone[5] = own("7 0 R");
        alone.push(data.len().to_string().into_bytes());
        let file = modern(&alone, &[(1000, 6, 0)]);
        assert_eq!(fits(&file), Some(true));
        assert!(text(&file).contains("Rainfall by month"));
        // Nor is a file without a table of objects.
        assert_eq!(fits(b"%PDF-1.5\n1 0 obj\n<<>>\nendobj\n"), None);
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
