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
//! library would hold of it instead, by its own data. The filter counts each
//! other object too, as often as the library reads it: the library holds all
//! that it reads of a file before it keeps one object of a number.
//!
//! To read the length of a stream that stands in an object stream, the
//! library unpacks that object stream, each time and before the filter sees
//! the stream. So before it reads the file, each object that the file's own
//! table names is read once by the library from a table of the objects that
//! stand alone, where it finds no object of an object stream, unpacks none,
//! and leaves such a length unread. Each object stream is counted for each
//! length that it holds, and once for what it holds.
//!
//! Most files hold little and have no length in an object stream. They are
//! counted while the library loads them, and the filter keeps no more objects
//! once a small part of the budget is spent ([at_once]).
//!
//! The library also builds its own table of the objects of a file, and not
//! as the main reader does ([retabled]). So it is given the file with the
//! main reader's table written once more at its end, and the count reads the
//! file by that table too. An encrypted file is left to the main reader.
use super::pdf_second::{regular, white};
use doctwill_pdf::{
    object::Object as Value,
    xref::{XRefEntryType, find_xref_offset, parse_xref},
};
use flate2::read::{DeflateDecoder, ZlibDecoder};
use pdf_extract::{
    Dictionary, Document, LoadOptions, Object, ObjectId, Reader, Stream,
    xref::{Xref, XrefEntry, XrefType},
};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashSet},
    fmt::Write,
    io::{Cursor, Read},
    mem::size_of,
    str::FromStr,
};

/// What the library may build of the object streams of a file, in bytes:
/// what it holds, and what it unpacks again to read lengths.
pub const MAX_HELD: u64 = 4 << 30;

/// What it may build of a file that is counted while it is loaded.
const AT_ONCE: u64 = 512 << 20;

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
    /// What the library holds of an object stream once it has unpacked it,
    /// and the object stream so counted.
    weights: BTreeMap<u32, (Stream, u64)>,
    /// The length of the file that the library reads.
    file: u64,
}

thread_local! {
    static COUNT: RefCell<Count> = RefCell::default();
}

/// What the second reader is to do with a file.
pub enum Prepared {
    /// Read it as the library has loaded it, with the main reader's table of
    /// objects written once more at its end ([retabled]).
    Read(Box<Document>),
    /// Leave it: the library would build more than [MAX_HELD] of its object
    /// streams.
    Large,
}

/// What the second reader is to do with a file. None when the library cannot
/// load it, or is not to be given it: the main reader finds no table of
/// objects in it, the file is encrypted ([retabled]), or an object stream or
/// the length of one stands in an object stream, which ISO 32000-1 (7.5.7)
/// forbids. The library would unpack one to read the other, and itself
/// without end.
pub fn prepare(bytes: &[u8]) -> Option<Prepared> {
    prepare_within(bytes, MAX_HELD)
}

fn prepare_within(bytes: &[u8], budget: u64) -> Option<Prepared> {
    let (file, table) = retabled(bytes)?;
    let container = |entry: &XrefEntry| match entry {
        XrefEntry::Compressed { container, .. } => Some(*container),
        _ => None,
    };
    let mut containers = table.values().filter_map(container);
    if containers.any(|number| table.get(&number).and_then(container).is_some()) {
        return None;
    }
    if let Some(loaded) = at_once(&file, &table, budget.min(AT_ONCE)) {
        return Some(Prepared::Read(Box::new(loaded.ok()?)));
    }
    let known = streams(&file, &table, budget)?;
    if known.held > budget {
        return Some(Prepared::Large);
    }
    // The filter counts the object streams that the library holds, after
    // what reading lengths takes. It keeps nothing, so there is no
    // document to use.
    COUNT.set(Count {
        held: known.read,
        file: file.len() as u64,
        ..known
    });
    let _ = Document::load_mem_with_options(&file, LoadOptions::with_filter(count));
    Some(if COUNT.take().held <= budget {
        Prepared::Read(Box::new(Document::load_mem(&file).ok()?))
    } else {
        Prepared::Large
    })
}

/// The file as the library loads it, if that takes no more than `budget` and
/// no length stands in an object stream. The filter sees each object before
/// the library unpacks it, and those of object streams once more. So nothing
/// is counted less here than by [count] before the library loads the file.
fn at_once(
    file: &[u8],
    table: &BTreeMap<u32, XrefEntry>,
    budget: u64,
) -> Option<Result<Document, pdf_extract::Error>> {
    if packed_length(file, table) {
        return None;
    }
    COUNT.set(Count {
        budget,
        file: file.len() as u64,
        ..Count::default()
    });
    let loaded = Document::load_mem_with_options(file, LoadOptions::with_filter(keep));
    (COUNT.take().held <= budget).then_some(loaded)
}

/// Count an object, and keep it while all fit. The library asks for a stream
/// only whether to keep it. Any other object can stand in an object stream,
/// and then it takes the one that it is given.
fn keep(id: ObjectId, object: &mut Object) -> Option<(ObjectId, Object)> {
    count(id, object);
    COUNT
        .with_borrow(|known| known.held <= known.budget)
        .then(|| match object {
            Object::Stream(_) => (id, Object::Null),
            object => (id, object.clone()),
        })
}

/// Whether the length of some stream can stand in an object stream: the name
/// `Length`, also with escaped letters, and the number of such an object.
fn packed_length(file: &[u8], table: &BTreeMap<u32, XrefEntry>) -> bool {
    let hex = |digit: u8| (digit as char).to_digit(16);
    memchr::memchr_iter(b'/', file).any(|at| {
        let mut rest = &file[at + 1..];
        for &letter in b"Length" {
            rest = match *rest {
                [first, ref rest @ ..] if first == letter => rest,
                [b'#', high, low, ref rest @ ..]
                    if hex(high).zip(hex(low))
                        == Some((u32::from(letter >> 4), u32::from(letter & 15))) =>
                {
                    rest
                }
                _ => return false,
            };
        }
        // Another name, such as `Length1`.
        if rest.first().is_some_and(|&byte| regular(byte)) {
            return false;
        }
        let rest = &rest[space(rest)..];
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        let number = std::str::from_utf8(&rest[..digits]).ok();
        let entry = number.and_then(|number| table.get(&number.parse().ok()?));
        let after = &rest[digits..];
        matches!(entry, Some(XrefEntry::Compressed { .. }))
            && after.get(space(after)).is_some_and(u8::is_ascii_digit)
    })
}

/// The file from its header on, with the main reader's table of objects
/// written after it once more, and that table.
///
/// The library builds its own table from the last section of a file and the
/// sections that this one names, and it builds it otherwise than the main
/// reader: it takes the sections before a hybrid file's cross-reference
/// stream (ISO 32000-1, 7.5.8.4) before that stream, and it passes over the
/// free entries of a cross-reference stream, so that older entries stand. The
/// count would read a file by one table and the library by another. The
/// section written last names no other, so the library reads the table that
/// is counted. None when the main reader finds no table, or no catalog by
/// reference in its trailer, or the file is encrypted: the library loads an
/// encrypted file without the filter that counts, it unpacks the object
/// streams that it has decrypted, where the count would read the encrypted
/// data, and it copies each object up to the next `endobj`.
fn retabled(bytes: &[u8]) -> Option<(Vec<u8>, BTreeMap<u32, XrefEntry>)> {
    // The library reads the file from its header on.
    let bytes = &bytes[memchr::memmem::find(bytes, b"%PDF-").unwrap_or(0)..];
    let mut cursor = Cursor::new(bytes);
    let found = find_xref_offset(&mut cursor)
        .and_then(|at| parse_xref(&mut cursor, at))
        .ok()?;
    let trailer = found.trailer()?;
    if trailer.contains_key("Encrypt") {
        return None;
    }
    let reference = |key: &str| match trailer.get(key) {
        Some(Value::Reference(to)) => Some(format!("/{key} {} {} R", to.id, to.r#gen)),
        _ => None,
    };
    let mut keys = reference("Root")?;
    keys += &reference("Info").unwrap_or_default();
    let mut table = BTreeMap::new();
    for number in found.all_object_numbers() {
        let Some(entry) = found.get(number) else {
            continue;
        };
        let Ok(field) = u32::try_from(entry.offset) else {
            continue;
        };
        let entry = match entry.entry_type {
            XRefEntryType::Uncompressed if entry.in_use => XrefEntry::Normal {
                offset: field,
                generation: entry.generation,
            },
            XRefEntryType::Compressed => XrefEntry::Compressed {
                container: field,
                index: entry.generation,
            },
            _ => continue,
        };
        table.insert(number, entry);
    }
    let own = table.last_key_value()?.0.checked_add(1)?;
    let (mut rows, mut runs) = (
        Vec::with_capacity(7 * table.len()),
        Vec::<(u32, u32)>::new(),
    );
    for (&number, entry) in &table {
        let (kind, field, last) = match *entry {
            XrefEntry::Normal { offset, generation } => (1, offset, generation),
            XrefEntry::Compressed { container, index } => (2, container, index),
            _ => continue,
        };
        rows.push(kind);
        rows.extend_from_slice(&field.to_be_bytes());
        rows.extend_from_slice(&last.to_be_bytes());
        match runs.last_mut() {
            Some((start, count)) if number - *start == *count => *count += 1,
            _ => runs.push((number, 1)),
        }
    }
    let index = runs
        .iter()
        .fold(String::new(), |mut index, (start, count)| {
            let _ = write!(index, "{start} {count} ");
            index
        });
    let mut file = Vec::with_capacity(bytes.len() + rows.len() + index.len() + keys.len() + 128);
    file.extend_from_slice(bytes);
    let at = file.len() + 1;
    let head = format!(
        "\n{own} 0 obj\n<</Type/XRef/Size {own}/W[1 4 2]/Index[{index}]{keys}/Length {}>>\nstream\n",
        rows.len()
    );
    file.extend_from_slice(head.as_bytes());
    file.extend_from_slice(&rows);
    file.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{at}\n%%EOF\n").as_bytes());
    Some((file, table))
}

/// What the library builds of the object streams of a file, by the table
/// that it reads: each once, for what it holds, and once more for each
/// length that stands in it. None when the library is not to be given the
/// file.
fn streams(file: &[u8], table: &BTreeMap<u32, XrefEntry>, budget: u64) -> Option<Count> {
    let mut known = Count {
        budget,
        ..Count::default()
    };
    let (mut packed, mut reference_table, mut places) = (
        BTreeMap::new(),
        Xref::new(0, XrefType::CrossReferenceTable),
        Vec::new(),
    );
    for (&number, entry) in table {
        match *entry {
            XrefEntry::Compressed { container, .. } => {
                packed.insert(number, container);
            }
            XrefEntry::Normal { offset, .. } => {
                reference_table.insert(number, entry.clone());
                places.push(offset);
            }
            _ => {}
        }
    }
    let mut reader = Reader {
        buffer: file,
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
        known.weights.insert(container, (stream, weight));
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
        let Some(id) = file.get(at as usize..).and_then(header) else {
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
            let weight = known
                .weights
                .get(container)
                .map_or(0, |(_, weight)| *weight);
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

/// Count what the library holds of an object that it reads, an object stream
/// before it unpacks it, and keep no object. An object stream counts as one
/// counted before only if it is that one: another can give itself its number.
fn count(id: ObjectId, object: &mut Object) -> Option<(ObjectId, Object)> {
    COUNT.with_borrow_mut(|known| {
        if known.held > known.budget {
            return;
        }
        let weight = match object {
            Object::Stream(stream) if stream.dict.has_type(b"ObjStm") => {
                match known.weights.get(&id.0) {
                    Some((counted, weight)) if counted == &*stream => *weight,
                    _ => unpacked(stream, known.budget - known.held).unwrap_or(u64::MAX),
                }
            }
            object => held(object, known.file),
        };
        known.held = known.held.saturating_add(weight);
    });
    None
}

/// What the library holds of an object that it has read from a file of
/// `file` bytes: an object for each value, and the bytes of its names,
/// strings and data. The data of a stream whose length the library cannot
/// read yet it reads once it holds the file, if it then finds the length:
/// as much as that says, to the end of the file at most.
fn held(object: &Object, file: u64) -> u64 {
    TOKEN
        + match object {
            Object::Name(name) => name.len() as u64,
            Object::String(string, _) => string.len() as u64,
            Object::Array(values) => values.iter().map(|value| held(value, file)).sum(),
            Object::Dictionary(dict) => entries(dict, file),
            Object::Stream(stream) => {
                let later = match stream.start_position {
                    Some(start) if stream.content.is_empty() => file.saturating_sub(start as u64),
                    _ => 0,
                };
                stream.content.len() as u64 + later + entries(&stream.dict, file)
            }
            _ => 0,
        }
}

/// What the library holds of the entries of a dictionary: each name, and
/// what it names.
fn entries(dict: &Dictionary, file: u64) -> u64 {
    dict.iter()
        .map(|(key, value)| TOKEN + key.len() as u64 + held(value, file))
        .sum()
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
    use pdf_extract::{
        Dictionary, EncryptionState, EncryptionVersion, Permissions, StringFormat,
        encryption::encrypt_object,
    };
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
        modern_with(alone, packed, "")
    }

    /// The same, with the keys `keys` in its trailer.
    fn modern_with(alone: &[Vec<u8>], packed: &[(u32, u32, u16)], keys: &str) -> Vec<u8> {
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
            "{table} 0 obj\n<</Type/XRef/Size {size}/W[1 4 2]/Root 1 0 R{keys}/Length {}>>\nstream\n",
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

    /// The bytes of a string as hexadecimal digits (ISO 32000-1, 7.3.4.3).
    fn hex(bytes: &[u8]) -> String {
        bytes
            .iter()
            .fold(String::new(), |out, byte| out + &format!("{byte:02X}"))
    }

    fn nulls(count: u64) -> Vec<u8> {
        [b"[".as_slice(), &b"null ".repeat(count as usize)[..], b"]"].concat()
    }

    fn fits(bytes: &[u8]) -> Option<bool> {
        fits_within(bytes, MAX_HELD)
    }

    fn fits_within(bytes: &[u8], budget: u64) -> Option<bool> {
        prepare_within(bytes, budget).map(|prepared| matches!(prepared, Prepared::Read(_)))
    }

    /// The text of the first page, as the second reader reads the file.
    fn text(file: &[u8]) -> String {
        let Some(Prepared::Read(doc)) = prepare(file) else {
            panic!("the file is not read");
        };
        Second::of(*doc).unwrap().whole(0).unwrap()
    }

    /// An entry of a cross-reference stream: number, type and two fields.
    type Row = (u32, u8, u32, u16);

    /// The objects `objects`, numbered as given, after a header; the entry
    /// (number, type, place, generation) of each.
    fn body(objects: &[(u32, Vec<u8>)]) -> (Vec<u8>, Vec<Row>) {
        let (mut out, mut rows) = (b"%PDF-1.5\n".to_vec(), Vec::new());
        for (number, object) in objects {
            rows.push((*number, 1, out.len() as u32, 0));
            out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            out.extend_from_slice(object);
            out.extend_from_slice(b"\nendobj\n");
        }
        (out, rows)
    }

    /// A cross-reference stream (7.5.8) numbered `own` at the end of `out`,
    /// with the entries `rows` and the keys `keys`; where it starts.
    fn section(out: &mut Vec<u8>, own: u32, rows: &[Row], keys: &str) -> usize {
        let (at, mut index, mut data) = (out.len(), String::new(), Vec::new());
        for &(number, kind, field, last) in rows {
            index += &format!("{number} 1 ");
            data.push(kind);
            data.extend_from_slice(&field.to_be_bytes());
            data.extend_from_slice(&last.to_be_bytes());
        }
        let head = format!(
            "{own} 0 obj\n<</Type/XRef/Size 2000/W[1 4 2]/Index[{index}]/Root 1 0 R{keys}/Length {}>>\nstream\n",
            data.len()
        );
        out.extend_from_slice(head.as_bytes());
        out.extend_from_slice(&data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        at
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
    fn a_file_that_is_counted_while_it_is_loaded_has_all_objects() {
        let list = nulls(1000);
        let parts: [&[u8]; 3] = [b"<</A[(b)/C 1.5]/D 3 0 R>>", list.as_slice(), b"(x)"];
        // Two numbers name one place. Some objects are not in the table.
        let held = objects(&parts, 2);
        let named = [(1000, 6, 0), (1001, 6, 1), (2001, 6, 4)];
        let modern = modern(&[page(), vec![held.clone()]].concat(), &named);
        for bytes in [file(&[held]), file(&[]), modern] {
            let (file, table) = retabled(&bytes).unwrap();
            let doc = at_once(&file, &table, AT_ONCE).unwrap().unwrap();
            let whole = Document::load_mem(&file).unwrap();
            assert_eq!(
                (&doc.objects, &doc.trailer),
                (&whole.objects, &whole.trailer)
            );
            assert_eq!(doc.max_id, whole.max_id);
            // With less room the file is counted before the library loads it.
            assert!(at_once(&file, &table, 1 << 10).is_none());
        }
    }

    #[test]
    fn a_length_in_an_object_stream_is_found_in_the_file() {
        let packed = XrefEntry::Compressed {
            container: 6,
            index: 0,
        };
        let alone = XrefEntry::Normal {
            offset: 9,
            generation: 0,
        };
        let table = BTreeMap::from([(12, packed), (13, alone)]);
        let found =
            |text: &str| packed_length(format!("x/Length1 12 0 R/N 1{text}").as_bytes(), &table);
        for length in [
            "Length 12 0 R",
            "Length\n12 0 R",
            "L#65n#67th%c\n12 %c\r0 R",
            "Length 12 0",
        ] {
            assert!(found(&format!("/{length}>>")), "{length}");
        }
        for length in [
            "Length 12",
            "Length 13 0 R",
            "Length 14 0 R",
            "Length1 12 0 R",
            "Len#67t 12 0 R",
            "Length#20 12 0 R",
            "Length",
            "Lengt",
        ] {
            assert!(!found(&format!("/{length}>>")), "{length}");
            assert!(!found(&format!("/{length}")), "{length}");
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
    fn an_object_stream_that_stands_in_one_is_not_given_to_the_library() {
        let data = packed(b"1000 0 (Rainfall)");
        let keys = format!(
            "<</Type/ObjStm/N 1/First 7/Filter/FlateDecode/Length {}>>",
            data.len()
        );
        let own = [keys.as_bytes(), b"\nstream\n", &data, b"\nendstream"].concat();
        let mut alone = page();
        alone.push(own);
        let known = alone.len() as u32;
        assert_eq!(fits(&modern(&alone, &[(1000, known, 0)])), Some(true));
        // In itself, or in one that stands in it. The page asks for the object, as the length of a
        // stream does.
        alone.push(b"<</Length 1000 0 R>>\nstream\n\nendstream".to_vec());
        for more in [
            vec![(known, known, 0)],
            vec![(known, 1001, 0), (1001, known, 0)],
        ] {
            let packed = [vec![(1000, known, 0)], more].concat();
            assert_eq!(fits(&modern(&alone, &packed)), None);
        }
    }

    #[test]
    fn the_library_reads_the_table_that_is_counted() {
        // An object stream (6) that holds objects 1000 and 1001, its length
        // in object 1000, which also stands alone after it.
        let held = holding(&[b"0".as_slice(), b"(x)".as_slice()], 0);
        let line = held.iter().position(|&b| b == b'\n').unwrap();
        let first = std::str::from_utf8(&held[..line]).unwrap();
        let data = packed(&held[line + 1..]);
        let keys = format!("<</Type/ObjStm/N 2/First {first}/Filter/FlateDecode/Length 1000 0 R>>");
        let mut objects: Vec<(u32, Vec<u8>)> = (1..).zip(page()).collect();
        objects.push((
            6,
            [keys.as_bytes(), b"\nstream\n", &data, b"\nendstream"].concat(),
        ));
        objects.push((1000, data.len().to_string().into_bytes()));
        let (body, rows) = body(&objects);
        let (alone, length) = rows.split_at(6);
        let older = [alone, &[(1000, 2, 6, 0), (1001, 2, 6, 1)]].concat();
        // A newer section frees the length. The main reader takes it for
        // free; the library passes over the free entry and takes the older
        // one, which puts the length in the object stream.
        let mut freed = body.clone();
        let at = section(&mut freed, 7, &older, "");
        let start = section(&mut freed, 8, &[(1000, 0, 0, 0)], &format!("/Prev {at}"));
        freed.extend_from_slice(format!("startxref\n{start}\n%%EOF\n").as_bytes());
        // A hybrid file (7.5.8.4): its cross-reference stream puts the length
        // where it stands alone, the section before puts it in the object
        // stream. The main reader takes the stream first, the library last.
        let mut hybrid = body;
        let at = section(&mut hybrid, 7, &older, "");
        let stream = section(&mut hybrid, 8, length, "");
        let classic = format!(
            "xref\n0 1\n0000000000 65535 f \ntrailer\n<</Size 2000/Root 1 0 R/Prev {at}/XRefStm {stream}>>\nstartxref\n{}\n%%EOF\n",
            hybrid.len()
        );
        hybrid.extend_from_slice(classic.as_bytes());
        // By its own table, the library unpacked the object stream to read
        // its length, which it unpacked the object stream to read, until its
        // stack ran out. By the main reader's table it reads both files.
        for file in [freed, hybrid] {
            assert_eq!(fits(&file), Some(true));
            assert!(text(&file).contains("Rainfall by month"));
            let (file, table) = retabled(&file).unwrap();
            let doc = Document::load_mem(&file).unwrap();
            assert_eq!(doc.reference_table.entries.len(), table.len());
            for (number, entry) in &table {
                let read = doc.reference_table.get(*number);
                assert_eq!(format!("{read:?}"), format!("{:?}", Some(entry)));
            }
        }
    }

    #[test]
    fn an_encrypted_file_is_left_to_the_main_reader() {
        // An object stream that holds a list of 100,000 objects, encrypted
        // by the library's own handler, 40 bits and no user password.
        let id = b"0123456789abcdef";
        let mut doc = Document::new();
        let part = Object::String(id.to_vec(), StringFormat::Hexadecimal);
        doc.trailer
            .set("ID", Object::Array(vec![part.clone(), part]));
        let state = EncryptionState::try_from(EncryptionVersion::V1 {
            document: &doc,
            owner_password: "owner",
            user_password: "",
            permissions: Permissions::default(),
        })
        .unwrap();
        let list = nulls(100_000);
        let held = holding(&[list.as_slice()], 0);
        let line = held.iter().position(|&b| b == b'\n').unwrap();
        let first = std::str::from_utf8(&held[..line]).unwrap();
        let mut data = Object::Stream(Stream::new(Dictionary::new(), packed(&held[line + 1..])));
        encrypt_object(&state, (6, 0), &mut data).unwrap();
        let data = &data.as_stream().unwrap().content;
        let dict = state.encode().unwrap();
        let string = |key: &[u8]| hex(dict.get(key).unwrap().as_str().unwrap());
        let number = |key: &[u8]| dict.get(key).unwrap().as_i64().unwrap();
        let handler = format!(
            "<</Filter/Standard/V {}/R {}/O<{}>/U<{}>/P {}>>",
            number(b"V"),
            number(b"R"),
            string(b"O"),
            string(b"U"),
            number(b"P")
        );
        let mut alone = page();
        let keys = format!("/Type/ObjStm/N 1/First {first}/Filter/FlateDecode");
        alone.push(stream(&keys, data));
        alone.push(handler.into_bytes());
        let trailer = format!("/Encrypt 7 0 R/ID[<{0}><{0}>]", hex(id));
        let file = modern_with(&alone, &[(1000, 6, 0)], &trailer);
        // The library decrypts the object stream and unpacks it, past a
        // budget of 1 MiB: it loads an encrypted file without the filter
        // that counts, and the count would read the encrypted data.
        let loaded = Document::load_mem(&file).unwrap();
        let unpacked = loaded.get_object((1000, 0));
        assert!(matches!(unpacked, Ok(Object::Array(list)) if list.len() == 100_000));
        assert!(prepare_within(&file, 1 << 20).is_none());
        assert!(prepare(&file).is_none());
        // The same object stream, not encrypted, is counted.
        let mut open = page();
        open.push(objects(&[list.as_slice()], 0));
        let open = modern(&open, &[(1000, 6, 0)]);
        assert_eq!(fits_within(&open, 1 << 20), Some(false));
        assert_eq!(fits(&open), Some(true));
    }

    #[test]
    fn an_object_stream_is_counted_by_its_own_data() {
        // The object stream at the place of entry 7 calls itself 6, as the
        // object stream that holds object 1000 does, and holds a list of
        // 100,000 objects. The library unpacks both.
        let list = nulls(100_000);
        let mut alone: Vec<(u32, Vec<u8>)> = (1..).zip(page()).collect();
        alone.push((6, objects(&[b"0".as_slice()], 0)));
        alone.push((6, objects(&[list.as_slice()], 0)));
        let (body, mut rows) = body(&alone);
        rows[6].0 = 7;
        rows.push((1000, 2, 6, 0));
        let written = |rows: &[Row]| {
            let mut file = body.clone();
            let start = section(&mut file, 8, rows, "");
            file.extend_from_slice(format!("startxref\n{start}\n%%EOF\n").as_bytes());
            file
        };
        assert_eq!(fits_within(&written(&rows), 1 << 20), Some(false));
        // Without it, the file is read.
        rows.remove(6);
        assert_eq!(fits_within(&written(&rows), 1 << 20), Some(true));
    }

    #[test]
    fn each_object_is_counted_as_often_as_the_library_reads_it() {
        // Entries more at the place of a stream of 1 MiB: the library reads
        // it again for each, and holds them all before it keeps one.
        let data = vec![b' '; 1 << 20];
        let mut alone: Vec<(u32, Vec<u8>)> = (1..).zip(page()).collect();
        alone.push((6, stream("", &data)));
        let (body, rows) = body(&alone);
        let place = rows[5].2;
        let again = |count: u32| {
            let mut file = body.clone();
            let more = (7..7 + count).map(|number| (number, 1, place, 0));
            let rows: Vec<Row> = rows.iter().copied().chain(more).collect();
            let start = section(&mut file, 100, &rows, "");
            file.extend_from_slice(format!("startxref\n{start}\n%%EOF\n").as_bytes());
            file
        };
        assert_eq!(fits_within(&again(10), 4 << 20), Some(false));
        assert_eq!(fits_within(&again(0), 4 << 20), Some(true));
        assert!(text(&again(10)).contains("Rainfall by month"));
    }

    #[test]
    fn a_stream_that_the_library_reads_once_it_holds_the_file_is_counted() {
        // Streams whose length is object 1000, which stands only in an
        // object stream (6) that the table does not name, and 2 MiB of data
        // after them. The library reads each stream once it holds the file
        // and finds the length, 1 MiB.
        let mut alone: Vec<(u32, Vec<u8>)> = (1..).zip(page()).collect();
        alone.push((6, objects(&[b"1048576".as_slice()], 0)));
        let read = b"<</Length 1000 0 R>>\nstream\nBT ET\nendstream".to_vec();
        let filler = vec![b' '; 2 << 20];
        let streams = |count: u32| {
            let mut all = alone.clone();
            all.extend((7..7 + count).map(|number| (number, read.clone())));
            all.push((50, stream("", &filler)));
            let (mut file, rows) = body(&all);
            let start = section(&mut file, 100, &rows, "");
            file.extend_from_slice(format!("startxref\n{start}\n%%EOF\n").as_bytes());
            file
        };
        let loaded = Document::load_mem(&streams(8)).unwrap();
        let again = loaded.get_object((7, 0)).and_then(Object::as_stream);
        assert_eq!(again.unwrap().content.len(), 1 << 20);
        assert_eq!(fits_within(&streams(8), 8 << 20), Some(false));
        assert_eq!(fits_within(&streams(1), 8 << 20), Some(true));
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
