//! A shared-string reference is an index into the workbook's table.
//! After an interrupted table only its complete prefix has stable indices.
//! Keep worksheet coordinates and never pad to an advertised string count.
use super::links;
use crate::{sheet_media, tree, visibility};
use doctwill_core::{Result, cancel, invalid};
use quick_xml::{Reader, events::Event};
use std::{
    collections::HashSet,
    io::{BufReader, Cursor, Read},
};
use zip::ZipArchive;

struct Prefix {
    xml: String,
    count: usize,
}

/// The value reader accepts a second body after the end of the table,
/// or an unmatched string element. Read to EOF even when every visible
/// cell happened to resolve. The optional counts are often stale.
pub(super) fn damaged(
    zip: &mut ZipArchive<Cursor<&[u8]>>,
    bytes: &[u8],
    part: &str,
) -> Result<bool> {
    let Ok(file) = zip.by_name(part) else {
        return Ok(false);
    };
    let length = file.size();
    if length <= tree::allowed(0)
        && let Some(start) = file.data_start()
        && let Some(packed) = usize::try_from(start).ok().and_then(|at| bytes.get(at..))
        && let Some(input) = usize::try_from(file.compressed_size())
            .ok()
            .and_then(|n| packed.get(..n))
        && intact(input, file.compression(), length, file.crc32())
    {
        return Ok(false);
    }
    let mut input = BufReader::new(file.take(length.saturating_add(1)));
    let Ok(head) = std::io::BufRead::fill_buf(&mut input) else {
        return Ok(true);
    };
    if super::encoding::needs_conversion(head) {
        return Ok(false);
    }
    let mut reader = Reader::from_reader(input);
    let mut buf = Vec::new();
    let mut closed = false;
    let mut depth = 0usize;
    loop {
        cancel::check()?;
        buf.clear();
        let event = match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) => return Ok(!closed),
            // A checksum mismatch discovered only while reading the tail
            // deserves a warning. Leave the value reader its normal chance
            // to read the cells it can still decode.
            Err(_) => return Ok(true),
            Ok(event) => event,
        };
        match event {
            Event::Comment(_) | Event::PI(_) => (),
            Event::Text(text) if text.trim_ascii().is_empty() => (),
            _ if closed => return Ok(true),
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let name = tag.local_name();
                if depth == 0 && name.as_ref() != "sst"
                    || depth == 1 && !matches!(name.as_ref(), "si" | "extLst")
                    || tag.name().as_ref().contains(['&', '<'])
                {
                    return Ok(true);
                }
                if matches!(event, Event::Empty(_)) {
                    closed = depth == 0;
                } else {
                    depth += 1;
                }
            }
            Event::End(_) => {
                let Some(next) = depth.checked_sub(1) else {
                    return Ok(true);
                };
                depth = next;
                closed = depth == 0;
            }
            Event::Text(_) if depth <= 1 => return Ok(true),
            _ => (),
        }
    }
}

// A small, independently bounded scratch buffer lets libdeflate check the
// member in one pass. Keep the streaming path for large or unusual parts.
fn intact(input: &[u8], method: zip::CompressionMethod, length: u64, crc: u32) -> bool {
    let mut buffer;
    let raw = match method {
        zip::CompressionMethod::Stored if length == input.len() as u64 => input,
        zip::CompressionMethod::Deflated => {
            buffer = vec![0; length as usize];
            let n = libdeflater::Decompressor::new().deflate_decompress(input, &mut buffer);
            if n.ok() != Some(buffer.len()) {
                return false;
            }
            &buffer
        }
        _ => return false,
    };
    libdeflater::crc32(raw) == crc
        && encoding_rs::Encoding::utf8_valid_up_to(raw) == raw.len()
        && ordinary(raw)
}

/// ISO 29500-1 §18.4. An ordinary string is one t inside one si. Check
/// those exact delimiters directly. Rich text still goes through
/// the XML reader, one complete item at a time.
fn ordinary(raw: &[u8]) -> bool {
    let mut xml = Reader::from_reader(raw);
    loop {
        match xml.read_event() {
            Ok(Event::Decl(_)) => (),
            Ok(Event::Text(t)) if t.trim_ascii().is_empty() => (),
            Ok(Event::Start(tag)) if tag.name().as_ref() == "sst" => break,
            _ => return false,
        }
    }
    let Some(mut rest) = raw.get(xml.buffer_position() as usize..) else {
        return false;
    };
    while let Some(item) = rest.strip_prefix(b"<si>") {
        if let Some(text) = item
            .strip_prefix(b"<t>")
            .or_else(|| item.strip_prefix(b"<t xml:space=\"preserve\">"))
            && let Some(end) = memchr::memchr2(b'<', b'&', text)
            && let Some(tail) = text[end..].strip_prefix(b"</t></si>")
        {
            rest = tail;
            continue;
        }
        let Some(tail) = after_item(rest) else {
            return false;
        };
        rest = tail;
    }
    rest.trim_ascii_end() == b"</sst>"
}

fn after_item(input: &[u8]) -> Option<&[u8]> {
    let mut reader = Reader::from_reader(input);
    let mut depth = 0usize;
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) if tag.name().as_ref().contains(['<', '&']) => {
                return None;
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return input.get(reader.buffer_position() as usize..);
                }
            }
            Event::Eof => return None,
            _ => (),
        }
    }
}

/// The root may have a namespace prefix. Only direct, complete si children
/// contribute a value. Never close a t, rich-text run or si on the user's behalf.
fn prefix(body: &str) -> Result<Option<Prefix>> {
    let mut reader = Reader::from_str(body);
    let mut depth = 0usize;
    let mut end = 0;
    let mut count = 0;
    let mut root = String::new();
    loop {
        cancel::check()?;
        let event = match reader.read_event() {
            Ok(Event::Eof) | Err(quick_xml::Error::Syntax(_) | quick_xml::Error::IllFormed(_)) => {
                break;
            }
            Ok(Event::DocType(_)) | Err(_) => return Ok(None),
            Ok(event) => event,
        };
        match event {
            Event::Start(tag) => {
                if depth == 0 {
                    if tag.local_name().as_ref() != "sst" {
                        return Ok(None);
                    }
                    root = tag.name().as_ref().to_owned();
                    end = reader.buffer_position() as usize;
                }
                depth += 1;
            }
            Event::End(tag) => {
                if depth <= 1 {
                    return Ok(None);
                }
                depth -= 1;
                if depth == 1 && tag.local_name().as_ref() == "si" {
                    count += 1;
                    end = reader.buffer_position() as usize;
                }
            }
            Event::Empty(tag) if depth == 1 && tag.local_name().as_ref() == "si" => {
                count += 1;
                end = reader.buffer_position() as usize;
            }
            _ => (),
        }
    }
    if end == 0 {
        return Ok(None);
    }
    let Some(head) = body.get(..end) else {
        return Ok(None);
    };
    let xml = format!("{head}</{root}>");
    tree::parse(&xml)?;
    Ok(Some(Prefix { xml, count }))
}

/// Keep each cell address (including implicit addresses). A cell whose
/// string is lost becomes empty, with its style and formula left alone.
fn remove_missing(xml: String, count: usize) -> Result<(String, bool)> {
    let mut reader = Reader::from_str(&xml);
    let mut from = 0;
    let mut copy = String::new();
    let mut shared = false;
    let mut used = false;
    loop {
        cancel::check()?;
        let start = reader.buffer_position() as usize;
        match reader.read_event().map_err(invalid)? {
            Event::Start(tag) if tag.local_name().as_ref() == "c" => {
                shared = tag
                    .try_get_attribute("t")
                    .map_err(invalid)?
                    .is_some_and(|t| t.value == "s");
                used |= shared;
            }
            Event::End(tag) if tag.local_name().as_ref() == "c" => shared = false,
            Event::Start(tag) if shared && tag.local_name().as_ref() == "v" => {
                let raw = reader.read_text(tag.name()).map_err(invalid)?;
                if !raw.trim().parse::<usize>().is_ok_and(|index| index < count) {
                    copy.push_str(
                        xml.get(from..start)
                            .ok_or_else(|| invalid("bad cell offset"))?,
                    );
                    from = reader.buffer_position() as usize;
                }
            }
            Event::Eof => break,
            _ => (),
        }
    }
    if from == 0 {
        return Ok((xml, used));
    }
    copy.push_str(xml.get(from..).ok_or_else(|| invalid("bad value offset"))?);
    Ok((copy, used))
}

/// Only called after an ordinary read failed. Both the typed reader and
/// the native reader reuse this one private, checksum-verified package.
pub(super) fn recover(bytes: &[u8]) -> Result<Option<(Vec<u8>, String)>> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
    let rels = sheet_media::relations(&mut zip, links::MAIN)?;
    let mut strings = rels.iter().filter(|r| r.kind == "sharedStrings");
    let Some(table) = strings.next() else {
        return Ok(None);
    };
    if strings.next().is_some() || zip.index_for_name(&table.part).is_none() {
        return Ok(None);
    }
    let body = tree::bytes(&mut zip, &table.part)?;
    if super::encoding::needs_conversion(&body) {
        return Ok(None);
    }
    let raw = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&body);
    let text = match std::str::from_utf8(raw) {
        Ok(text) => text,
        Err(e) if e.error_len().is_none() => {
            std::str::from_utf8(&raw[..e.valid_up_to()]).map_err(invalid)?
        }
        Err(_) => return Ok(None),
    };
    let Some(prefix) = prefix(text)? else {
        return Ok(None);
    };
    let main = tree::text(&mut zip, links::MAIN)?;
    let relationships = tree::text(&mut zip, links::LINKS)?;
    links::check(&main, &relationships)?;
    let parts: HashSet<_> = rels
        .iter()
        .filter(|r| r.kind == "worksheet")
        .map(|r| r.part.clone())
        .collect();
    if parts.contains(&table.part) {
        return Ok(None);
    }
    let mut used = HashSet::new();
    let copy = visibility::replace(
        zip,
        Some((&table.part, &prefix.xml)),
        &parts,
        |part, xml| {
            let (result, referenced) = remove_missing(xml, prefix.count)?;
            if referenced {
                used.insert(part.to_owned());
            }
            Ok(result)
        },
    )?;
    let book = tree::parse(&main)?;
    let mut sheets = Vec::new();
    let referenced: HashSet<_> = rels
        .iter()
        .filter(|r| r.kind == "worksheet" && used.contains(&r.part))
        .map(|r| r.id.as_str())
        .collect();
    for sheet in book
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("sheets"))
        .flat_map(|n| n.children().filter(|s| s.has_tag_name("sheet")))
    {
        if visibility::away(sheet.attribute("state")) {
            continue;
        }
        let Some(id) = super::names::relationship(sheet, "id") else {
            continue;
        };
        if referenced.contains(id) {
            sheets.push(sheet.attribute("name").unwrap_or_default());
        }
    }
    let who = if sheets.is_empty() {
        "workbook".to_owned()
    } else {
        format!("sheet {}", sheets.join(", "))
    };
    Ok(Some((
        copy,
        format!(
            "incomplete shared strings for {who} ({}), kept only complete strings",
            table.part
        ),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_simple_path_checks_item_boundaries_length_encoding_and_checksum() {
        let table = br#"<sst><si><t>One</t></si><si><t xml:space="preserve"> Two </t></si><si><r><t>A&amp;B</t></r></si></sst>"#;
        let check = |bytes: &[u8]| {
            intact(
                bytes,
                zip::CompressionMethod::Stored,
                bytes.len() as u64,
                libdeflater::crc32(bytes),
            )
        };
        assert!(check(table));
        for end in 0..table.len() {
            assert!(!check(&table[..end]));
        }
        for broken in [
            &b"<sst><si><t>A</t></sst>"[..],
            b"<sst><si><t>\xff</t></si></sst>",
            b"<sst><si><r><t>Z</t></si></sst>",
            b"<sst><si><t>A</t></si></sst><si/>",
            b"<sst><!-- </sst> -->",
        ] {
            assert!(!check(broken));
        }
        assert!(!intact(
            table,
            zip::CompressionMethod::Stored,
            table.len() as u64,
            0
        ));
    }
}
