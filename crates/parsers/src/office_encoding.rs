//! XML 1.0 §4.3.3 and Appendix F. Each part may declare its own
//! encoding. Give all consumers of its XML the same UTF-8 representation,
//! including the pass that determines which rows and text are visible.
use super::{joined::View, package::Package};
use doctwill_core::{Builder, Error, Format, Result, invalid};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};
use flate2::{Decompress, FlushDecompress, Status};
use std::{collections::HashMap, io::Read};
use zip::{CompressionMethod, read::ZipFileEntry};

/// Even without a declaration the first XML character is whitespace or
/// '<'. Both have a zero high byte in UTF-16. A valid UTF-8 XML part
/// cannot contain a NUL. Never treat an arbitrary invalid UTF-8 byte as
/// evidence for a particular encoding.
fn wide(head: &[u8]) -> Option<&'static Encoding> {
    let sign = |c: u8| matches!(c, b'<' | b' ' | b'\r' | b'\n' | b'\t');
    match head {
        [0xff, 0xfe, ..] => Some(UTF_16LE),
        [0xfe, 0xff, ..] => Some(UTF_16BE),
        [c, 0, ..] if sign(*c) => Some(UTF_16LE),
        [0, c, ..] if sign(*c) => Some(UTF_16BE),
        _ => None,
    }
}

/// A declaration is ASCII even for a legacy encoding. Only the XML
/// declaration can name one, never a processing instruction or a body tag.
fn label(raw: &[u8]) -> Option<std::ops::Range<usize>> {
    if !raw.starts_with(b"<?xml") || !raw.get(5)?.is_ascii_whitespace() {
        return None;
    }
    let end = memchr::memchr(b'>', raw)?;
    let head = std::str::from_utf8(&raw[..end]).ok()?;
    let (_, value) = head.split_once("encoding")?;
    let value = value.trim_start().strip_prefix('=')?.trim_start();
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let start = end - value.len() + 1;
    Some(start..start + head[start..].find(quote)?)
}

/// The common UTF-8 case uses the bytes already in the reader's buffer.
pub(crate) fn needs_conversion(raw: &[u8]) -> bool {
    if wide(raw).is_some() {
        return true;
    }
    let ascii = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
    label(ascii).is_some_and(|span| !ascii[span].eq_ignore_ascii_case(b"utf-8"))
}

fn rewrite(mut text: String) -> String {
    if let Some(range) = label(text.as_bytes()) {
        text.replace_range(range, "UTF-8");
    }
    text
}

/// A mark and the byte order of the opening markup come before any
/// declaration. When an ASCII declaration claims UTF-16 or an unknown
/// encoding, only strictly valid UTF-8 can rescue the text.
pub(crate) fn convert(out: &mut Builder, name: &str, raw: &[u8]) -> Option<String> {
    let (mark, skip) = Encoding::for_bom(raw).map_or((wide(raw), 0), |(e, n)| (Some(e), n));
    let body = &raw[skip..];
    let declared = label(body).map(|span| &body[span]);
    let encoding = declared.and_then(Encoding::for_label);
    let actual = mark.unwrap_or_else(|| match encoding {
        Some(enc) if enc != UTF_16LE && enc != UTF_16BE => enc,
        _ => UTF_8,
    });
    let Some(text) = actual.decode_without_bom_handling_and_without_replacement(body) else {
        // Malformed UTF-16 and parts with no declaration retain the
        // existing decision of the reader that needs them.
        if declared.is_none() || mark.is_some() {
            return None;
        }
        out.field("incomplete", true);
        out.warn(format!(
            "Left out {name} because its declared XML encoding could not be decoded."
        ));
        // Never send undecodable bytes to a reader that guesses a code
        // page. Preserve the slot of an unreadable body without values.
        let path = name.replace('\\', "/").to_ascii_lowercase();
        let empty = if path.starts_with("xl/worksheets/")
            || (path.starts_with("xl/") && body.windows(10).any(|b| b == b"<worksheet"))
        {
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>"#
        } else if path.starts_with("ppt/slides/") {
            super::slides::EMPTY
        } else if path == "word/document.xml" {
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body/></w:document>"#
        } else if path == "content.xml" {
            r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"><office:body/></office:document-content>"#
        } else {
            ""
        };
        return Some(empty.to_owned());
    };
    if let Some(span) = label(text.as_bytes()) {
        let label = &text.as_bytes()[span];
        let generic =
            label.eq_ignore_ascii_case(b"UTF-16") && (actual == UTF_16LE || actual == UTF_16BE);
        if !generic && Encoding::for_label(label) != Some(actual) {
            out.warn(format!(
                "The XML encoding of {name} is unknown or conflicts with the bytes. Read as {}.",
                actual.name()
            ));
        }
    }
    Some(rewrite(text.into_owned()))
}

/// So much of a part tells its encoding, unless its declaration is longer.
const HEAD: usize = 256;

/// A list of links that is not longer is unpacked at once.
const LIST: u64 = 64 << 10;

/// What unpacks the parts of a package that are looked at, one after the other.
struct Hand {
    inflate: Decompress,
    list: Vec<u8>,
}

impl Hand {
    fn new() -> Self {
        Self {
            inflate: Decompress::new(false),
            list: Vec::new(),
        }
    }

    /// A packed part, if it is short and as long as the file says.
    fn whole(&mut self, data: &[u8], part: &ZipFileEntry<'_>) -> Option<&[u8]> {
        let size = part.size();
        if part.compression() != CompressionMethod::Deflated || size > LIST {
            return None;
        }
        self.list.resize(size as usize, 0);
        self.inflate.reset(false);
        let end = (self.inflate).decompress(data, &mut self.list, FlushDecompress::Finish);
        let whole = matches!(end, Ok(Status::StreamEnd)) && self.inflate.total_out() == size;
        whole.then_some(&self.list[..])
    }
}

/// The lists of links and of the types of the parts.
fn links(name: &str) -> bool {
    name.ends_with(".rels") || name == super::links::TYPES
}

/// Whether an XML declaration goes on behind these first bytes of a part.
fn cut(head: &[u8]) -> bool {
    let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    head.starts_with(b"<?xml") && !head.contains(&b'>')
}

/// The bytes that hold a part in the file.
fn held<'a>(file: View<'a>, part: &ZipFileEntry<'_>) -> Option<&'a [u8]> {
    const LOCAL: usize = 30;
    let header = file.rest(usize::try_from(part.header_start()).ok()?)?;
    let length = |at| Some(u16::from_le_bytes(header.get(at..at + 2)?.try_into().ok()?).into());
    let more: usize = length(26)?;
    let data = header.get(LOCAL + more + length(28)?..)?;
    let data = data.get(..usize::try_from(part.compressed_size()).ok()?)?;
    (header.starts_with(b"PK\x03\x04") && !part.encrypted()).then_some(data)
}

/// Whether a part is in UTF-8, as far as its bytes in the file tell. Most parts are, and a reader for
/// each of them takes longer than this look: it needs new room to inflate. The links of a package are
/// checked on the way: a template brings a dozen layouts, each with a list of them, and most are packed
/// as no slide uses them. [`probe`] decides about every other part.
fn usual(
    file: View<'_>,
    part: &ZipFileEntry<'_>,
    name: &str,
    hand: &mut Hand,
    check: &mut impl FnMut(&str, &str),
) -> bool {
    let Some(data) = held(file, part) else {
        return false;
    };
    let stored =
        part.compression() == CompressionMethod::Stored && part.size() == data.len() as u64;
    if links(name) {
        let list = match stored {
            true => Some(data),
            false => hand.whole(data, part),
        };
        let sound = |list: &&[u8]| !needs_conversion(list) && crc32fast::hash(list) == part.crc32();
        let Some(list) = list.filter(sound) else {
            return false;
        };
        if let Ok(xml) = std::str::from_utf8(list) {
            check(name, xml);
        }
        return true;
    }
    let mut room = [0; HEAD];
    let head = if stored {
        &data[..data.len().min(HEAD)]
    } else {
        let head = &mut room[..part.size().min(HEAD as u64) as usize];
        let inflate = &mut hand.inflate;
        inflate.reset(false);
        if part.compression() != CompressionMethod::Deflated
            || inflate
                .decompress(data, head, FlushDecompress::None)
                .is_err()
            || inflate.total_out() != head.len() as u64
        {
            return false;
        }
        head
    };
    !cut(head) && !needs_conversion(head)
}

/// Optional parts stay optional. Relationships will also be checked
/// for missing names, so use their bytes here while the stream is open.
fn probe(
    out: &mut Builder,
    package: &mut Package<'_>,
    index: usize,
    check: &mut impl FnMut(&str, &str),
) -> Option<(String, String, u64)> {
    let mut part = package.by_index(index).ok()?;
    let expected = crate::tree::check(&part).ok()?;
    let name = part.name().ok()?.into_owned();
    let mut head = [0; HEAD];
    let prefix = expected.min(head.len() as u64) as usize;
    part.read_exact(&mut head[..prefix]).ok()?;
    let head = &head[..prefix];
    let links = links(&name);
    if !links && !cut(head) && !needs_conversion(head) {
        return None;
    }
    let mut bytes = Vec::with_capacity((expected as usize).min(64 << 10));
    bytes.extend_from_slice(head);
    part.take(expected - prefix as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 != expected {
        return None;
    }
    if !needs_conversion(&bytes) {
        if links && let Ok(xml) = std::str::from_utf8(&bytes) {
            check(&name, xml);
        }
        return None;
    }
    let text = convert(out, &name, &bytes)?;
    Some((name, text, expected))
}

pub(super) fn unicode(
    out: &mut Builder,
    package: &mut Package<'_>,
    remaining: u64,
    mut check: impl FnMut(&str, &str),
) -> Result<HashMap<String, String>> {
    let mut edits = HashMap::new();
    let mut room = remaining;
    // Legacy worksheet controls store XML in VML drawing parts.
    let workbook = matches!(out.doc.metadata.format, Format::Xlsx | Format::Xlsm);
    let file = package.zip.clone().into_inner();
    let mut hand = Hand::new();
    for index in 0..package.len() {
        let part = package.by_index_data(index).map_err(invalid)?;
        let name = part.name().map_err(invalid)?;
        if !name.rsplit_once('.').is_some_and(|(_, ext)| {
            ext.eq_ignore_ascii_case("xml")
                || ext.eq_ignore_ascii_case("rels")
                || (workbook && ext.eq_ignore_ascii_case("vml"))
        }) {
            continue;
        }
        if usual(file, &part, &name, &mut hand, &mut check) {
            continue;
        }
        let Some((name, text, expected)) = probe(out, package, index, &mut check) else {
            continue;
        };
        let extra = (text.len() as u64).saturating_sub(expected);
        room = room.checked_sub(extra).ok_or(Error::Limit(
            "max_archive_bytes",
            out.limits.max_archive_bytes,
        ))?;
        edits.insert(name, text);
    }
    Ok(edits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::Limits;
    use std::io::{Cursor, Write};
    use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

    /// How many parts of a package need no reader. The reader of each of them must find nothing to change
    /// and give the same links to check.
    fn passed(file: &[u8]) -> usize {
        let Ok(zip) = ZipArchive::new(file.into()) else {
            return 0;
        };
        let (mut package, mut hand) = (Package::new(zip), Hand::new());
        let mut passed = 0;
        for index in 0..package.len() {
            let mut told = [Vec::new(), Vec::new()];
            let part = package.by_index_data(index).unwrap();
            let Ok(name) = part.name() else {
                continue;
            };
            let mut check = |name: &str, xml: &str| told[0].push(format!("{name}: {xml}"));
            let usual = usual(file.into(), &part, &name, &mut hand, &mut check);
            let path = std::path::Path::new("a.docx");
            let mut out = Builder::new(path, Format::Docx, &[], Limits::default()).unwrap();
            let mut check = |name: &str, xml: &str| told[1].push(format!("{name}: {xml}"));
            let found = probe(&mut out, &mut package, index, &mut check);
            if usual {
                assert!(found.is_none() && out.doc.warnings.is_empty());
                assert_eq!(told[0], told[1]);
                passed += 1;
            } else {
                assert!(told[0].is_empty());
            }
        }
        passed
    }

    #[test]
    fn a_look_at_the_file_passes_only_over_parts_that_a_reader_would_leave() {
        let xml = |label: &str, text: &str| {
            format!("<?xml version=\"1.0\" encoding=\"{label}\"?><a>{text}</a>").into_bytes()
        };
        let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let long = format!(
            "<?xml version=\"1.0\" {}encoding=\"big5\"?><a/>",
            " ".repeat(300)
        );
        let parts: [(&str, Vec<u8>, bool); 12] = [
            ("a.xml", xml("UTF-8", &"合計 12.5 ".repeat(90)), true),
            ("b.xml", b"\xef\xbb\xbf<a/>".to_vec(), true),
            ("c.xml", Vec::new(), true),
            ("d.xml", xml("windows-1252", "\u{7f}"), false),
            ("e.xml", wide("<a>wide</a>"), false),
            ("f.xml", long.into_bytes(), false),
            ("g.xml", xml("utf-8", ""), true),
            ("_rels/a.xml.rels", xml("UTF-8", "<b/>"), true),
            ("_rels/b.xml.rels", xml("UTF-16", "<b/>"), false),
            ("_rels/c.xml.rels", b"<a>\xff</a>".to_vec(), true),
            ("[Content_Types].xml", xml("utf-8", "<Types/>"), true),
            ("h.xml", b"<a/>".repeat(3000), true),
        ];
        for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            for (name, bytes, _) in &parts {
                let options = SimpleFileOptions::default().compression_method(method);
                zip.start_file(*name, options).unwrap();
                zip.write_all(bytes).unwrap();
            }
            let file = zip.finish().unwrap().into_inner();
            let usual = parts.iter().filter(|(_, _, usual)| *usual);
            assert_eq!(passed(&file), usual.count());
            // Damage of all kinds: other names, methods, flags, sizes, checksums and data.
            let mut random = 20_261_222_u64;
            let mut next = |below: usize| {
                random = random
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                (random >> 33) as usize % below
            };
            let mut some = 0;
            for _ in 0..6000 {
                let mut copy = file.clone();
                for _ in 0..=next(3) {
                    let at = next(copy.len());
                    copy[at] = [next(256) as u8, 0, 0xff, copy[at] ^ (1 << next(8))][next(4)];
                }
                some += passed(&copy);
            }
            assert!(some > 20_000);
        }
    }
}
