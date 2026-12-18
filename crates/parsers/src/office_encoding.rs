//! XML 1.0 §4.3.3 and Appendix F. Each part may declare its own
//! encoding. Give all consumers of its XML the same UTF-8 representation,
//! including the pass that determines which rows and text are visible.
use super::package::Package;
use doctwill_core::{Builder, Error, Format, Result, invalid};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};
use std::{collections::HashMap, io::Read};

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
    let mut head = [0; 256];
    let prefix = expected.min(head.len() as u64) as usize;
    part.read_exact(&mut head[..prefix]).ok()?;
    let head = &head[..prefix];
    let long = head
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(head)
        .starts_with(b"<?xml")
        && !head.contains(&b'>');
    let links = name.ends_with(".rels") || name == super::links::TYPES;
    if !links && !long && !needs_conversion(head) {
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
