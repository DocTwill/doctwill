//! The XML parts of a package, inflated once for all who read them.
//!
//! One pass looks at the encoding of a part, others at what it hides, at its pictures and at its
//! charts. Then the shared reader opens the package again. Each of them inflated the same part anew.
//! Here the parts are inflated in one go and written behind the file, stored plainly, with a new
//! directory that finds them there. The result is an ordinary package. It starts with the bytes of
//! the file, so every other entry stays where it is. A part that a pass has changed is put in the
//! place of the old one in the same way.
//!
//! A part moves only when its length and its checksum are right and its two headers agree about them.
//! Any other entry stays as the file holds it. Whatever else a header says is copied, so a reader
//! that compares the two finds what it always found.
use std::{collections::HashMap, io::Cursor, ops::Range};
use zip::{CompressionMethod, ZipArchive};

/// A larger part is inflated while it is read, never held whole.
const PART: usize = 8 << 20;
/// All parts that are held together.
const TOTAL: usize = 32 << 20;
/// The lengths of a local header, of a record of the directory and of the record behind them, each
/// without its names and comments (APPNOTE 4.3.7, 4.3.12 and 4.3.16).
const LOCAL: usize = 30;
const RECORD: usize = 46;
const END: usize = 22;
/// General purpose flags. The sizes of an entry may follow its data; the two bits before that one
/// tell how hard the writer tried, and the last one that the name is UTF-8.
const FOLLOWS: u16 = 1 << 3;
const KNOWN: u16 = 0b110 | FOLLOWS | 1 << 11;

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The start of the directory and of each of its records. Nothing for a package that is anything but
/// ordinary: with a comment, with bytes in front of it or behind it, or with a directory that says
/// less than it holds.
fn directory(bytes: &[u8]) -> Option<(usize, Vec<usize>)> {
    let end = bytes.len().checked_sub(END)?;
    let tail = &bytes[end..];
    let count = u16_at(tail, 10)?;
    let start = u32_at(tail, 16)? as usize;
    if !tail.starts_with(b"PK\x05\x06\0\0\0\0")
        || u16_at(tail, 8)? != count
        || u16_at(tail, 20)? != 0
        || start + u32_at(tail, 12)? as usize != end
        // Every offset in a new directory has 32 bits too.
        || bytes.len() > i32::MAX as usize
    {
        return None;
    }
    let (mut records, mut at) = (Vec::with_capacity(count.into()), start);
    for _ in 0..count {
        let record = bytes.get(at..at + RECORD)?;
        if !record.starts_with(b"PK\x01\x02") {
            return None;
        }
        records.push(at);
        at += RECORD;
        for field in [28, 30, 32] {
            at += usize::from(u16_at(record, field)?);
        }
    }
    (at == end).then_some((start, records))
}

fn name(bytes: &[u8], record: usize) -> Option<&[u8]> {
    let length = usize::from(u16_at(bytes, record + 28)?);
    bytes.get(record + RECORD..record + RECORD + length)
}

/// The local header that a record names, with the name and the extra fields in it.
fn header(bytes: &[u8], record: usize) -> Option<Range<usize>> {
    let start = u32_at(bytes, record + 42)? as usize;
    let header = bytes.get(start..start + LOCAL)?;
    let more = usize::from(u16_at(header, 26)?) + usize::from(u16_at(header, 28)?);
    let end = start + LOCAL + more;
    (header.starts_with(b"PK\x03\x04") && end <= bytes.len()).then_some(start..end)
}

/// A package whose entries move behind it.
struct Growing {
    bytes: Vec<u8>,
    directory: Vec<u8>,
}

impl Growing {
    fn new(mut bytes: Vec<u8>, start: usize, room: usize) -> Self {
        let directory = bytes[start..].to_vec();
        bytes.reserve_exact(room + directory.len());
        Self { bytes, directory }
    }

    /// Both headers of an entry that is now stored at `at`. The checksum and the sizes stand in one
    /// row in either of them, behind the flags, the method and the times.
    fn stored(&mut self, record: usize, at: usize, crc: u32, size: usize) {
        let record = &mut self.directory[record..][..RECORD];
        let flags = u16::from_le_bytes([record[8], record[9]]) & !FOLLOWS;
        record[8..10].copy_from_slice(&flags.to_le_bytes());
        record[10..12].fill(0);
        record[16..20].copy_from_slice(&crc.to_le_bytes());
        for field in [20, 24] {
            record[field..field + 4].copy_from_slice(&(size as u32).to_le_bytes());
        }
        record[42..46].copy_from_slice(&(at as u32).to_le_bytes());
        let header = &mut self.bytes[at..at + LOCAL];
        header[6..10].copy_from_slice(&record[8..12]);
        header[14..26].copy_from_slice(&record[16..28]);
    }

    fn finish(mut self) -> Vec<u8> {
        let start = (self.bytes.len() as u32).to_le_bytes();
        let end = self.directory.len() - END;
        self.directory[end + 16..end + 20].copy_from_slice(&start);
        self.bytes.extend_from_slice(&self.directory);
        self.bytes
    }
}

/// A deflated part in the file.
struct Entry {
    /// Its record, counted from the start of the directory.
    record: usize,
    /// Its header, and the data right behind that.
    header: Range<usize>,
    packed: usize,
    size: usize,
    crc: u32,
}

/// The parts of a package that are worth holding.
pub(super) struct Parts {
    entries: Vec<Entry>,
    directory: usize,
}

/// The XML parts, without those that no pass reads or reads only the start of. They can be long.
fn wanted(name: &[u8]) -> bool {
    let ends = |end: &[u8]| {
        let start = name.len().checked_sub(end.len());
        start.is_some_and(|at| name[at..].eq_ignore_ascii_case(end))
    };
    (ends(b".xml") || ends(b".rels") || ends(b".vml"))
        && !name.starts_with(b"customXml/")
        && !name.starts_with(b"xl/pivotCache/")
        && name != b"xl/calcChain.xml"
}

/// An entry that can move, by its record.
fn entry(bytes: &[u8], directory: usize, at: usize) -> Option<Entry> {
    let record = bytes.get(at..at + RECORD)?;
    let flags = u16_at(record, 8)?;
    if u16_at(record, 10)? != 8 || flags & !KNOWN != 0 || !wanted(name(bytes, at)?) {
        return None;
    }
    let crc = u32_at(record, 16)?;
    let (packed, size) = (u32_at(record, 20)?, u32_at(record, 24)?);
    if size as usize > PART || u64::from(size) > crate::tree::allowed(packed.into()) {
        return None;
    }
    let header = header(bytes, at)?;
    let local = &bytes[header.clone()];
    let agree = [(14, crc), (18, packed), (22, size)]
        .into_iter()
        .all(|(at, value)| match u32_at(local, at) {
            Some(0) if flags & FOLLOWS != 0 => true,
            said => said == Some(value),
        });
    let packed = packed as usize;
    let sound = local[6..10] == record[8..12] && agree && header.end + packed <= directory;
    sound.then_some(Entry {
        record: at - directory,
        header,
        packed,
        size: size as usize,
        crc,
    })
}

/// The parts worth holding, if there are any.
pub(super) fn find(bytes: &[u8]) -> Option<Parts> {
    let (directory, records) = directory(bytes)?;
    let mut total = 0;
    let entries: Vec<_> = records
        .into_iter()
        .filter_map(|at| entry(bytes, directory, at))
        .filter(|entry| {
            let fits = total + entry.size <= TOTAL;
            total += if fits { entry.size } else { 0 };
            fits
        })
        .collect();
    (!entries.is_empty()).then_some(Parts { entries, directory })
}

impl Parts {
    /// The package with these parts stored behind the file.
    pub fn hold(&self, bytes: Vec<u8>) -> Vec<u8> {
        let room = self.entries.iter().map(|e| e.header.len() + e.size);
        let mut to = Growing::new(bytes, self.directory, room.sum());
        let mut inflate = libdeflater::Decompressor::new();
        for entry in &self.entries {
            let at = to.bytes.len();
            to.bytes.extend_from_within(entry.header.clone());
            let start = to.bytes.len();
            to.bytes.resize(start + entry.size, 0);
            let (file, part) = to.bytes.split_at_mut(start);
            let packed = &file[entry.header.end..entry.header.end + entry.packed];
            let length = inflate.deflate_decompress(packed, part);
            if length == Ok(entry.size) && crc32fast::hash(part) == entry.crc {
                to.stored(entry.record, at, entry.crc, entry.size);
            } else {
                to.bytes.truncate(at);
            }
        }
        to.finish()
    }
}

/// Where the entries stand that changed parts take the place of.
pub(crate) struct Places {
    /// The record, counted from the start of the directory, the header and the name of each.
    entries: Vec<(usize, Range<usize>, String)>,
    directory: usize,
}

/// The entries with the names of these parts, if a package has them all and is an ordinary one that
/// needs no other change: every name is there once and in UTF-8, and every entry can be read.
pub(crate) fn places(
    zip: &mut ZipArchive<Cursor<&[u8]>>,
    parts: &HashMap<String, String>,
) -> Option<Places> {
    if zip.has_duplicate_names() {
        return None;
    }
    let bytes = zip.clone().into_inner().into_inner();
    let (directory, _) = directory(bytes)?;
    let mut entries = Vec::with_capacity(parts.len());
    for i in 0..zip.len() {
        let file = zip.by_index_raw(i).ok()?;
        let name = file.name().ok()?;
        let plain = [CompressionMethod::Stored, CompressionMethod::Deflated];
        if file.encrypted()
            || name.as_bytes() != file.name_raw()
            || !plain.contains(&file.compression())
            || file.data_start()?.checked_add(file.compressed_size())? > directory as u64
        {
            return None;
        }
        if parts.contains_key(name.as_ref()) {
            let at = usize::try_from(file.central_header_start()).ok()?;
            // Sizes of 64 bits stand in an extra field.
            if [20, 24]
                .iter()
                .any(|field| u32_at(bytes, at + field) == Some(u32::MAX))
            {
                return None;
            }
            let record = at.checked_sub(directory)?;
            entries.push((record, header(bytes, at)?, name.into_owned()));
        }
    }
    (entries.len() == parts.len()).then_some(Places { entries, directory })
}

impl Places {
    /// The package with the changed parts. The old ones are in its bytes, but no longer in its
    /// directory.
    pub fn put(&self, bytes: Vec<u8>, parts: &HashMap<String, String>) -> Vec<u8> {
        let texts = self.entries.iter();
        let room = texts.map(|(_, header, name)| header.len() + parts[name].len());
        let mut to = Growing::new(bytes, self.directory, room.sum());
        for (record, header, name) in &self.entries {
            let at = to.bytes.len();
            let text = parts[name].as_bytes();
            to.bytes.extend_from_within(header.clone());
            to.bytes.extend_from_slice(text);
            to.stored(*record, at, crc32fast::hash(text), text.len());
        }
        to.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use zip::{ZipWriter, read::ZipReadOptions, write::SimpleFileOptions};

    fn package() -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let stored = packed.compression_method(CompressionMethod::Stored);
        for (name, body, options) in [
            ("[Content_Types].xml", "<Types/>".repeat(40), packed),
            (
                "word/document.xml",
                "<w:p>合計 12.5</w:p>".repeat(900),
                packed,
            ),
            ("word/media/image1.emf", "record".repeat(400), packed),
            ("word/styles.xml", "<w:style/>".repeat(70), packed),
            ("word/plain.xml", "<w:p/>".to_owned(), stored),
            ("customXml/item1.xml", "<x/>".repeat(300), packed),
            (
                "word/_rels/document.xml.rels",
                "<Relationships/>".repeat(9),
                packed,
            ),
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn open(bytes: &[u8]) -> ZipArchive<Cursor<&[u8]>> {
        ZipArchive::new(Cursor::new(bytes)).unwrap()
    }

    /// The name, the bytes or the error of every entry, with both headers compared.
    fn told(bytes: &[u8]) -> Vec<(Vec<u8>, String, String)> {
        let mut zip = open(bytes);
        let read = |zip: &mut ZipArchive<_>, i, check| {
            let options = ZipReadOptions::new().enforce_header_consistency(check);
            let mut data = Vec::new();
            match zip.by_index_with_options(i, options) {
                Ok(mut part) => match part.read_to_end(&mut data) {
                    Ok(_) => String::from_utf8(data).unwrap(),
                    Err(error) => error.to_string(),
                },
                Err(error) => error.to_string(),
            }
        };
        (0..zip.len())
            .map(|i| {
                let name = zip.by_index_data(i).unwrap().name_raw().to_vec();
                (name, read(&mut zip, i, false), read(&mut zip, i, true))
            })
            .collect()
    }

    /// The offset of the directory record of the entry `i`.
    fn record(bytes: &[u8], i: usize) -> usize {
        open(bytes).by_index_data(i).unwrap().central_header_start() as usize
    }

    #[test]
    fn xml_parts_stand_inflated_behind_the_untouched_file() {
        let file = package();
        let held = find(&file).unwrap().hold(file.clone());
        assert!(held.starts_with(&file));
        assert_eq!(told(&held), told(&file));
        let (old, mut new) = (open(&file), open(&held));
        for i in 0..old.len() {
            let (old, new) = (old.by_index_data(i).unwrap(), new.by_index_data(i).unwrap());
            let moved = matches!(i, 0 | 1 | 3 | 6);
            assert_eq!(
                new.compression() == CompressionMethod::Stored,
                moved || i == 4
            );
            assert_eq!(new.header_start() >= file.len() as u64, moved);
            assert_eq!((new.size(), new.crc32()), (old.size(), old.crc32()));
            assert_eq!(new.last_modified(), old.last_modified());
        }
        assert!(!new.has_overlapping_entries().unwrap());
        // Nothing is left to hold.
        assert!(find(&held).is_none());
    }

    #[test]
    fn a_part_in_doubt_stays_as_the_file_holds_it() {
        let file = package();
        let body = open(&file).by_index_raw(1).unwrap().data_start().unwrap() as usize;
        let (types, main) = (record(&file, 0), record(&file, 1));
        let local = |at: usize| u32_at(&file, at + 42).unwrap() as usize;
        let (first, second) = (local(types), local(main));
        for (what, edits) in [
            ("damaged data", vec![(body + 20, 0xff)]),
            ("another checksum", vec![(main + 16, 1), (second + 14, 1)]),
            ("another length", vec![(main + 24, 1), (second + 22, 1)]),
            ("a checksum in one header only", vec![(second + 14, 1)]),
            ("encrypted", vec![(main + 8, 1), (second + 6, 1)]),
            ("another method in the local header", vec![(second + 8, 0)]),
            ("no local header", vec![(second, 0)]),
            // These headers differ, but the data are sound: a strict reader still refuses the entry.
            ("another time", vec![(second + 10, 7)]),
            ("another name", vec![(second + LOCAL, b'W')]),
        ] {
            let mut copy = file.clone();
            for (at, value) in edits {
                copy[at] = value;
            }
            let held = find(&copy).unwrap().hold(copy.clone());
            assert!(held.starts_with(&copy), "{what}");
            assert_eq!(told(&held), told(&copy), "{what}");
            let moved = open(&held).by_index_data(1).unwrap().header_start() as usize >= copy.len();
            assert_eq!(
                moved,
                what.starts_with("another time") || what.starts_with("another name")
            );
            assert!(open(&held).by_index_data(0).unwrap().header_start() as usize > first);
        }
    }

    #[test]
    fn sizes_that_follow_the_data_are_known_from_the_directory() {
        let mut zip = ZipWriter::new_stream(Vec::new());
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for name in ["xl/workbook.xml", "xl/worksheets/sheet1.xml"] {
            zip.start_file(name, packed).unwrap();
            zip.write_all(name.repeat(200).as_bytes()).unwrap();
        }
        let file = zip.finish().unwrap().into_inner();
        assert_ne!(u16_at(&file, 6).unwrap() & FOLLOWS, 0);
        let held = find(&file).unwrap().hold(file.clone());
        assert_eq!(told(&held), told(&file));
        assert!(told(&held).iter().all(|(name, loose, strict)| {
            loose == strict && loose.starts_with(std::str::from_utf8(name).unwrap())
        }));
        assert!(find(&held).is_none());
    }

    #[test]
    fn a_changed_part_takes_the_place_of_the_old_one() {
        let mut file = package();
        // The picture is damaged. Nothing here reads it, and whoever does still finds out.
        let image = open(&file).by_index_raw(2).unwrap().data_start().unwrap() as usize;
        file[image + 9] ^= 1;
        for file in [find(&file).unwrap().hold(file.clone()), file] {
            let parts = HashMap::from([
                ("word/document.xml".to_owned(), "<w:p>甲</w:p>".to_owned()),
                ("customXml/item1.xml".to_owned(), String::new()),
            ]);
            let places = places(&mut open(&file), &parts).unwrap();
            let new = places.put(file.clone(), &parts);
            assert!(new.starts_with(&file));
            let mut expected = told(&file);
            for (name, loose, strict) in &mut expected {
                if let Some(text) = parts.get(std::str::from_utf8(name).unwrap()) {
                    (*loose, *strict) = (text.clone(), text.clone());
                }
            }
            assert!(expected[2].1.contains("checksum") || expected[2].1.contains("deflate"));
            assert_eq!(told(&new), expected);
            assert!(!open(&new).has_overlapping_entries().unwrap());
        }
    }

    #[test]
    fn parts_change_places_only_in_an_ordinary_package() {
        let file = package();
        let one = |name: &str| HashMap::from([(name.to_owned(), String::new())]);
        let parts = one("word/styles.xml");
        assert!(places(&mut open(&file), &parts).is_some());
        assert!(places(&mut open(&file), &one("word/none.xml")).is_none());
        let front = [b"front", file.as_slice()].concat();
        assert!(places(&mut open(&front), &parts).is_none());
        // Encrypted, and compressed by an unknown method.
        for (field, local, value) in [(8, 6, 1), (10, 8, 99)] {
            let mut copy = file.clone();
            let at = record(&file, 2);
            copy[at + field] = value;
            copy[u32_at(&file, at + 42).unwrap() as usize + local] = value;
            assert!(places(&mut open(&copy), &parts).is_none());
        }
    }

    #[test]
    fn an_unusual_package_is_left_alone() {
        let file = package();
        let end = file.len() - END;
        assert!(find(&[b"front", file.as_slice()].concat()).is_none());
        assert!(find(&[file.as_slice(), b"behind"].concat()).is_none());
        assert!(find(&file[..file.len() - 1]).is_none());
        // A directory that holds more records than the end of the package says.
        let mut copy = file.clone();
        copy[end + 8] -= 1;
        copy[end + 10] -= 1;
        assert!(find(&copy).is_none());
        assert!(find(b"").is_none());
    }
}
