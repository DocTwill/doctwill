//! Parts of a package read into a tree, within bounds.
//!
//! A tree takes about 70 bytes for each element and text of a part. A file of a
//! few hundred kilobytes can hold a part of hundreds of megabytes of repetition,
//! whose tree would take gigabytes.
//! Every part that this crate reads into a tree comes through here. A part is
//! read when it is no larger than 4 MiB or than 100 times the bytes that store
//! it, and its tree stops at 4,000,000 nodes, about 280 MB.
//!
//! The development files set the numbers. Their largest tree has 384,658 nodes:
//! the body of a spreadsheet, 31.8 MB stored in 6.9 MB. Their 47 parts of more
//! than 4 MiB, of any kind, deflate at most 16 times; below that a Word body of
//! 1.2 MB deflates 73.5 times. So the bounds leave ten times room for nodes and
//! six times room for the deflation of large parts. A lower node bound would
//! cut ordinary spreadsheets of a million cells, whose body is one tree. A
//! longer one ends at a row, see [`crate::ods::long`].
//!
//! Measured on Linux, a part of 4 MiB costs about 100 MB. The most that a file
//! at the bounds took is 398 MB: 1.35 MiB, whose body inflates to 99 MiB with
//! 11 million elements and is refused at the node bound. A body of 3.9 million
//! elements is read in 334 MB.
//!
//! The shared Office reader refuses a part of more than 64 MiB that deflates
//! more than 1,000 times, so a part that it would refuse is never read here,
//! nor passed on in a copy that stores it plainly.
use doctwill_core::{Builder, Error, Result, invalid};
use libdeflater::Decompressor;
use std::io::{Read, Seek};
use zip::{CompressionMethod, ZipArchive, read::ZipFile};

mod nodes;
mod read;

pub(crate) use nodes::{Document, Node, NodeId, TextPos};
pub(crate) use read::{Error as Fault, ParsingOptions};

/// The nodes of one tree: ten times the largest of the development files.
pub(crate) const MAX_NODES: u32 = 4_000_000;
/// A part up to this size is read however much it deflates.
const FLOOR: u64 = 4 << 20;
/// A larger part may hold this many times the bytes that store it.
const RATIO: u64 = 100;

/// The size that a part may have, given the bytes that store it.
pub(crate) fn allowed(stored: u64) -> u64 {
    stored.saturating_mul(RATIO).max(FLOOR)
}

/// Refuse a part whose declared size is beyond the bound, before it is read.
pub(crate) fn check<R: Read>(part: &ZipFile<'_, R>) -> Result<u64> {
    let allowed = allowed(part.compressed_size());
    if part.size() > allowed {
        return Err(Error::Limit(
            "xml_part_bytes",
            usize::try_from(allowed).unwrap_or(usize::MAX),
        ));
    }
    Ok(part.size())
}

/// The bytes of a part in one step, if it is what the package says of it. `None` for every other one:
/// one that is not there, too large, damaged, encrypted or packed in another way than most. Who reads it
/// piece by piece learns what is wrong with it.
pub(crate) fn at_once<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    let mut part = zip.by_index_raw(zip.index_for_name(name)?).ok()?;
    let (size, sum, method) = (check(&part).ok()?, part.crc32(), part.compression());
    if part.encrypted() {
        return None;
    }
    let mut bytes = Vec::with_capacity(part.compressed_size().min(64 << 10) as usize);
    part.read_to_end(&mut bytes).ok()?;
    if method == CompressionMethod::Deflated {
        // The room for the part is taken by what the file holds, whatever it says of itself.
        let size = Some(size).filter(|size| *size <= allowed(bytes.len() as u64))?;
        let mut whole = vec![0; usize::try_from(size).ok()?];
        let length = Decompressor::new().deflate_decompress(&bytes, &mut whole);
        bytes = length.is_ok_and(|n| n == whole.len()).then_some(whole)?;
    } else if method != CompressionMethod::Stored {
        return None;
    }
    (bytes.len() as u64 == size && crc32fast::hash(&bytes) == sum).then_some(bytes)
}

/// The bytes of a part within the bound. A part that holds more or less than
/// it declares is refused.
pub(crate) fn bytes<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    if let Some(bytes) = at_once(zip, name) {
        return Ok(bytes);
    }
    let part = zip.by_name(name).map_err(invalid)?;
    let size = check(&part)?;
    let mut bytes = Vec::new();
    part.take(size.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(invalid(format!("mismatched length of {name}")));
    }
    Ok(bytes)
}

/// The text of a part within the bound.
pub(crate) fn text<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Result<String> {
    String::from_utf8(bytes(zip, name)?).map_err(invalid)
}

/// The tree of a part's text, with at most [`MAX_NODES`] nodes.
pub(crate) fn parse(xml: &str) -> Result<Document<'_>> {
    let options = ParsingOptions {
        nodes_limit: MAX_NODES,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(xml, options).map_err(|error| match error {
        Fault::NodesLimitReached => Error::Limit("xml_nodes", MAX_NODES as usize),
        error => invalid(error),
    })
}

/// Whether reading stopped at one of the bounds above.
pub(crate) fn exceeded(error: &Error) -> bool {
    matches!(error, Error::Limit("xml_part_bytes" | "xml_nodes", _))
}

/// Warn when reading `part` stopped at a bound. Other errors stay with the caller.
pub(crate) fn warn<T>(out: &mut Builder, part: &str, result: &Result<T>) {
    if let Err(error) = result
        && exceeded(error)
    {
        out.warn(format!("{part} skipped: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    fn package(parts: &[(&str, &[u8], CompressionMethod)]) -> ZipArchive<Cursor<Vec<u8>>> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes, method) in parts {
            let options = SimpleFileOptions::default().compression_method(*method);
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        ZipArchive::new(Cursor::new(zip.finish().unwrap().into_inner())).unwrap()
    }

    /// The bytes of a part or its error, as reading it piece by piece gives them.
    fn by_pieces(
        zip: &mut ZipArchive<Cursor<Vec<u8>>>,
        name: &str,
    ) -> std::result::Result<Vec<u8>, String> {
        let part = zip.by_name(name).map_err(|error| error.to_string())?;
        let size = check(&part).map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        let read = part.take(size + 1).read_to_end(&mut bytes);
        read.map_err(|error| error.to_string())?;
        match bytes.len() as u64 == size {
            true => Ok(bytes),
            false => Err(format!("mismatched length of {name}")),
        }
    }

    #[test]
    fn a_part_in_one_step_is_the_part_by_pieces() {
        let text = b"<a>some words, and some more words</a>".repeat(40);
        let other = b"some words of which no part says anything".repeat(3);
        let parts: [(&str, &[u8], _); 5] = [
            ("deflated.xml", &text, CompressionMethod::Deflated),
            ("stored.xml", &text, CompressionMethod::Stored),
            ("empty.xml", b"", CompressionMethod::Deflated),
            ("nothing.xml", b"", CompressionMethod::Stored),
            ("other.xml", &other, CompressionMethod::Deflated),
        ];
        let names = || parts.iter().map(|part| part.0).chain(["absent.xml"]);
        let mut zip = package(&parts);
        for (name, bytes, _) in &parts {
            assert_eq!(at_once(&mut zip, name).as_deref(), Some(*bytes), "{name}");
        }
        assert!(at_once(&mut zip, "absent.xml").is_none());
        let whole = zip.into_inner().into_inner();
        // Every byte that says something of a part, and every tenth of the parts, is another one: the
        // answer is that of reading piece by piece, also the error.
        let directory = memchr::memmem::rfind(&whole, b"PK\x01\x02deflated").is_none();
        assert!(directory);
        let start = memchr::memmem::find(&whole, b"PK\x01\x02").unwrap();
        let (mut wrong, mut read) = (0, 0);
        for at in (0..start).step_by(10).chain(start..whole.len()) {
            for flip in [0x01, 0x08, 0xFF] {
                let mut bytes = whole.clone();
                bytes[at] ^= flip;
                let Ok(mut zip) = ZipArchive::new(Cursor::new(bytes)) else {
                    continue;
                };
                for name in names() {
                    let pieces = by_pieces(&mut zip, name);
                    let once = super::bytes(&mut zip, name);
                    match (&pieces, &once) {
                        (Ok(pieces), Ok(once)) => assert_eq!(pieces, once),
                        (Err(_), Err(_)) => wrong += 1,
                        _ => panic!("{name} with another byte at {at}: {pieces:?}, {once:?}"),
                    }
                    read += 1;
                }
            }
        }
        assert!(wrong > 500 && read > 5_000, "{wrong} of {read}");
    }

    #[test]
    fn parts_are_read_within_their_size_and_nodes() {
        let flood = [b"<a>".as_slice(), &b"<x/>".repeat(1_200_000), b"</a>"].concat();
        let plain = [b"<a>".as_slice(), &b"<x/>".repeat(1_000), b"</a>"].concat();
        let deflated = CompressionMethod::Deflated;
        let mut zip = package(&[
            ("flood.xml", &flood, deflated),
            ("stored.xml", &flood, CompressionMethod::Stored),
            ("plain.xml", &plain, deflated),
        ]);
        // 4.8 MB that deflate about 1,000 times are not read.
        assert!(matches!(
            text(&mut zip, "flood.xml"),
            Err(Error::Limit("xml_part_bytes", _))
        ));
        // The same bytes stored plainly are read, and their tree is in bounds.
        let stored = text(&mut zip, "stored.xml").unwrap();
        assert_eq!(parse(&stored).unwrap().descendants().count(), 1_200_002);
        assert_eq!(
            parse(&text(&mut zip, "plain.xml").unwrap())
                .unwrap()
                .descendants()
                .count(),
            1_002
        );
        let many = [
            b"<a>".as_slice(),
            &b"<x/>".repeat(MAX_NODES as usize),
            b"</a>",
        ]
        .concat();
        let many = String::from_utf8(many).unwrap();
        assert!(matches!(parse(&many), Err(Error::Limit("xml_nodes", _))));
        assert!(text(&mut zip, "absent.xml").is_err());
    }
}
