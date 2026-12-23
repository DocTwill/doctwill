//! Bounded edits of an Office package before the shared reader opens it.
use super::joined::Zip;
use crate::tree::Node;
use doctwill_core::{Result, invalid};
use quick_xml::events::Event;
use std::{
    collections::HashMap,
    io::{Cursor, Read, Write},
    ops::{Deref, DerefMut, Range},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// The first pass sees the bytes of the XML it needs while it is reading
/// them anyway. Delay the full Unicode pass until one actually needs it.
pub(super) struct Package<'a> {
    pub zip: Zip<'a>,
    pub transcode: bool,
    /// A part that is there cannot be read.
    pub broken: bool,
}
impl<'a> Package<'a> {
    pub fn new(zip: Zip<'a>) -> Self {
        Self {
            zip,
            transcode: false,
            broken: false,
        }
    }
}
impl<'a> Deref for Package<'a> {
    type Target = Zip<'a>;
    fn deref(&self) -> &Self::Target {
        &self.zip
    }
}
impl DerefMut for Package<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.zip
    }
}
/// Byte ranges of a part and the text that takes their place.
pub(super) type Edits = Vec<(Range<usize>, String)>;

/// APPNOTE 4.3.7 and 4.3.12 store the modification time twice. These
/// four bytes describe a timestamp, not the file data. Copy only those
/// bytes from the local header to the directory, then have the library
/// check both headers, including names, methods, flags, sizes and CRCs.
/// Never write into a local record or the member payload.
pub(super) fn align_times(package: &mut Package<'_>, bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut copy = None;
    for i in 0..package.len() {
        let part = package.by_index_data(i).map_err(invalid)?;
        let offset = |pos| usize::try_from(pos).map_err(invalid);
        let dir = offset(part.central_header_start())?;
        let local = offset(part.header_start())?;
        let header = |start: usize, count| {
            bytes
                .get(start..)
                .and_then(|rest| rest.get(..count))
                .ok_or_else(|| invalid("missing ZIP header"))
        };
        let central = header(dir, 46)?;
        let local = header(local, 30)?;
        if !central.starts_with(b"PK\x01\x02") || !local.starts_with(b"PK\x03\x04") {
            return Err(invalid("invalid ZIP header"));
        }
        if central[12..16] != local[10..14] {
            if part.encrypted() || dir < offset(package.central_directory_start())? {
                return Err(invalid("cannot reconcile ZIP timestamps"));
            }
            copy.get_or_insert_with(|| bytes.to_vec())[dir + 12..dir + 16]
                .copy_from_slice(&local[10..14]);
        }
    }
    if let Some(data) = &copy {
        let mut checked = ZipArchive::new(Cursor::new(data.as_slice())).map_err(invalid)?;
        if checked.has_overlapping_entries().map_err(invalid)? {
            return Err(invalid("overlapping ZIP entries"));
        }
        checked.validate_header_consistency().map_err(invalid)?;
    }
    Ok(copy)
}

/// A copy of a package with one time for each part, where its two headers tell different ones.
pub(crate) fn aligned(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let zip = ZipArchive::new(bytes.into()).map_err(invalid)?;
    align_times(&mut Package::new(zip), bytes)
}

/// Read one XML part. The caller has already checked the declared sizes, so a
/// part that holds more or less than it declares is refused. `None` leaves an
/// absent part or an encoding other than UTF-8 to the shared reader. A part
/// beyond the bounds of [`crate::tree`] is refused with [`Error::Limit`]: it stays
/// as stored, so that the shared reader judges it as the file holds it.
///
/// [`Error::Limit`]: doctwill_core::Error::Limit
pub(super) fn text(package: &mut Package<'_>, name: &str) -> Result<Option<String>> {
    let raw = match crate::tree::at_once(&mut package.zip, name) {
        Some(raw) => raw,
        None => {
            let missing = package.index_for_name(name).is_none();
            let Ok(part) = package.zip.by_name(name) else {
                package.broken |= !missing;
                return Ok(None);
            };
            let expected = crate::tree::check(&part)?;
            let mut raw = Vec::with_capacity((expected as usize).min(64 << 10));
            part.take(expected.saturating_add(1))
                .read_to_end(&mut raw)?;
            if raw.len() as u64 != expected {
                return Err(invalid(format!("mismatched length of {name}")));
            }
            raw
        }
    };
    if super::encoding::needs_conversion(&raw) {
        package.transcode = true;
        return Ok(None);
    }
    let Ok(mut text) = String::from_utf8(raw) else {
        package.broken = true;
        return Ok(None);
    };
    // Positions count from the markup on.
    if text.starts_with('\u{feff}') {
        text.drain(..'\u{feff}'.len_utf8());
    }
    Ok(Some(text))
}

/// An attribute by its local name.
pub(super) fn attribute<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

/// The prefix, with its colon, that puts a new element into the namespace of
/// `node` at that place.
pub(super) fn prefix(node: Node<'_, '_>) -> String {
    node.tag_name()
        .namespace()
        .and_then(|uri| node.lookup_prefix(uri))
        .map_or(String::new(), |prefix| format!("{prefix}:"))
}

/// An end tag may hold white space before its `>` (XML 1.0, production
/// ETag). The shared reader tells a whole part from one cut short by the end
/// tag of its root, and misses one written so: a whole slide or document then
/// counts as cut and is lost. The white space of the last end tag is taken
/// out; `None` when there is none to take.
pub(super) fn closed(xml: &str) -> Option<String> {
    let space = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let end = xml.trim_end_matches(space);
    let body = end.strip_suffix('>')?;
    let open = body.rfind("</")?;
    let inside = &body[open + 2..];
    let name = inside.trim_end_matches(space);
    let plain = |c: char| !space(c) && !matches!(c, '<' | '>' | '/' | '=' | '"' | '\'' | '!');
    if name.len() == inside.len() || name.is_empty() || !name.chars().all(plain) {
        return None;
    }
    let mut whole = String::with_capacity(xml.len());
    whole.push_str(&xml[..open + 2 + name.len()]);
    whole.push_str(&xml[end.len() - 1..]);
    Some(whole)
}

/// XML lets an empty element have an end tag of its own: `<p:ph></p:ph>` is `<p:ph/>`, and ONLYOFFICE
/// writes all of them so. The shared reader knows a placeholder, and the mark of a level of a layout or
/// master, in the short form alone. Without it the slides have no title and no notes, and the prompts of
/// the layouts come out as text. `None` when no placeholder has the long form.
pub(super) fn shortened(xml: &str) -> Option<String> {
    let bytes = xml.as_bytes();
    let ends = |at: usize| {
        let before = &bytes[at.saturating_sub(40)..at];
        let open = before.iter().rposition(|&byte| byte == b'<');
        let name = open.and_then(|open| before[open..].strip_prefix(b"</"));
        name.is_some_and(|prefix| prefix.is_empty() || prefix.ends_with(b":"))
    };
    memchr::memmem::find_iter(bytes, b"ph>").find(|&at| ends(at))?;
    let mut reader = super::xml::Tags::new(xml, true);
    let known = |name: &str| matches!(name, "ph" | "buNone" | "buChar" | "buAutoNum");
    let (mut edits, mut open) = (Edits::new(), None);
    loop {
        let event = reader.read_event().ok()?;
        let at = reader.buffer_position() as usize;
        match event {
            Event::Start(tag) if known(tag.local_name().as_ref()) => open = Some(at - 1),
            Event::End(tag) if known(tag.local_name().as_ref()) => {
                edits.extend(open.take().map(|from| (from..at, "/>".to_owned())));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    (!edits.is_empty()).then(|| splice(xml, edits))
}

/// XML lets an ampersand only begin a reference: `&name;`, `&#digits;` or
/// `&#xhex;`. A careless writer leaves one that begins none, as in "R & D".
/// It can stand only for itself, yet the shared reader refuses the whole part
/// over it. Such an ampersand is written `&amp;`; those in comments, CDATA
/// sections and processing instructions are text already and stay. `None`
/// when there is none to write.
pub(crate) fn ampersands(xml: &str) -> Option<String> {
    let bytes = xml.as_bytes();
    // The usual part has none: look for one before walking the markup.
    memchr::memchr_iter(b'&', bytes).find(|&at| !reference(&bytes[at + 1..]))?;
    let mut out = String::with_capacity(xml.len() + 64);
    let (mut from, mut at) = (0, 0);
    while let Some(found) = memchr::memchr2(b'&', b'<', &bytes[at..]) {
        let i = at + found;
        at = i + 1;
        if bytes[i] == b'<' {
            let rest = &bytes[i..];
            let close: &[u8] = if rest.starts_with(b"<!--") {
                b"-->"
            } else if rest.starts_with(b"<![CDATA[") {
                b"]]>"
            } else if rest.starts_with(b"<?") {
                b"?>"
            } else {
                continue;
            };
            match memchr::memmem::find(&rest[2..], close) {
                Some(end) => at = i + 2 + end + close.len(),
                None => break,
            }
        } else if !reference(&bytes[at..]) {
            out.push_str(&xml[from..i]);
            out.push_str("&amp;");
            from = at;
        }
    }
    if from == 0 {
        return None;
    }
    out.push_str(&xml[from..]);
    Some(out)
}

/// Whether the text after an ampersand completes a reference.
fn reference(after: &[u8]) -> bool {
    let start = |b: u8| b.is_ascii_alphabetic() || matches!(b, b'_' | b':') || b >= 0x80;
    let within = |b: u8| start(b) || b.is_ascii_digit() || matches!(b, b'-' | b'.');
    let hex = |b: u8| b.is_ascii_hexdigit();
    let digit = |b: u8| b.is_ascii_digit();
    let (rest, valid): (&[u8], &dyn Fn(u8) -> bool) = match after {
        [b'#', b'x', rest @ ..] => (rest, &hex),
        [b'#', rest @ ..] => (rest, &digit),
        [first, ..] if start(*first) => (after, &within),
        _ => return false,
    };
    let length = rest.iter().take_while(|&&b| valid(b)).count();
    length > 0 && rest.get(length) == Some(&b';')
}

/// Apply `edits` to `xml`. One inside an already replaced range disappears
/// with it, one in front of such a range does not.
pub(super) fn splice(xml: &str, mut edits: Edits) -> String {
    sort(&mut edits);
    let mut out = String::with_capacity(xml.len());
    piece(xml, &edits, 0..xml.len(), &mut out);
    out
}

/// Put edits into the order in which [`piece`] takes them.
pub(super) fn sort(edits: &mut Edits) {
    edits.sort_by_key(|(at, _)| (at.start, at.end));
}

/// Write a piece of a part with the edits that begin in it.
pub(super) fn piece(
    xml: &str,
    edits: &[(Range<usize>, String)],
    piece: Range<usize>,
    out: &mut String,
) {
    let mut from = piece.start;
    let first = edits.partition_point(|(at, _)| at.start < from);
    let last = piece.end == xml.len();
    for (at, text) in &edits[first..] {
        if at.start >= piece.end && !last {
            break;
        }
        if at.start < from {
            continue;
        }
        out.push_str(&xml[from..at.start]);
        out.push_str(text);
        from = at.end;
    }
    out.push_str(xml.get(from..piece.end).unwrap_or_default());
}

/// Copy the package with the given parts replaced. All other parts keep their
/// compressed bytes. The copy only lives until the shared reader has read it,
/// so compressing the new parts would be wasted time.
pub(super) fn replace(
    package: &mut Package<'_>,
    parts: &HashMap<String, String>,
) -> Result<Vec<u8>> {
    copy(package, parts, &HashMap::new(), &Default::default(), None)
}

/// Whether a deck is one of the larger ones, which go on without a part that is not UTF-8. The other
/// decks are read again then, as damaged files.
pub(super) fn goes_on(bytes: &[u8], parts: &HashMap<String, String>) -> bool {
    let Ok(mut package) = ZipArchive::new(Cursor::new(bytes)) else {
        return false;
    };
    let mut large = || {
        if package.has_duplicate_names() || package.offset() != 0 || !package.comment().is_empty() {
            return None;
        }
        let entries = package.len().checked_mul(parts.len())?;
        let cost = entries.checked_mul(size_of::<usize>())?;
        let (mut unchanged, mut changed, mut end) = (0u64, 0, 0);
        for i in 0..package.len() {
            let file = package.by_index_raw(i).ok()?;
            let name = file.name().ok()?;
            let plain = [CompressionMethod::Stored, CompressionMethod::Deflated];
            if file.header_start() < end
                || file.encrypted()
                || name.as_bytes() != file.name_raw()
                || !plain.contains(&file.compression())
            {
                return None;
            }
            end = file.data_start()?.checked_add(file.compressed_size())?;
            if parts.contains_key(name.as_ref()) {
                changed += 1;
            } else {
                unchanged = unchanged.checked_add(file.compressed_size())?;
            }
        }
        let text = office_oxide::limits::max_text_chars() as u64;
        let least = text.div_ceil(office_oxide::limits::TEXT_BUDGET_CHARS_PER_INPUT_BYTE);
        Some(
            changed == parts.len()
                && end <= package.central_directory_start()
                && unchanged >= least.max(cost as u64),
        )
    };
    large() == Some(true)
}

/// A private view for readers which need one spelling of a part name.
/// Look up replacement text by the original name before renaming the part.
pub(super) fn copy(
    package: &mut Package<'_>,
    parts: &HashMap<String, String>,
    rename: &HashMap<String, String>,
    omit: &std::collections::HashSet<String>,
    extra: Option<(&str, &str)>,
) -> Result<Vec<u8>> {
    let mut output = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for i in 0..package.len() {
        let file = package.by_index_raw(i).map_err(invalid)?;
        let name = file.name().map_err(invalid)?.into_owned();
        if omit.contains(&name) {
            continue;
        }
        let new = rename.get(&name);
        if let Some(text) = parts.get(&name) {
            output
                .start_file(new.unwrap_or(&name), stored)
                .map_err(invalid)?;
            output.write_all(text.as_bytes())?;
        } else if let Some(new) = new {
            output.raw_copy_file_rename(file, new).map_err(invalid)?;
        } else {
            output.raw_copy_file(file).map_err(invalid)?;
        }
    }
    if let Some((name, text)) = extra {
        output.start_file(name, stored).map_err(invalid)?;
        output.write_all(text.as_bytes())?;
    }
    Ok(output.finish().map_err(invalid)?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ampersand_that_begins_no_reference_stands_for_itself() {
        let text =
            "<w:t a=\"x & y\">R & D, AT&T, &amp; &lt; &#65; &#x41; &#x; &#X41; &1; &é; &</w:t>";
        assert_eq!(
            ampersands(text).unwrap(),
            "<w:t a=\"x &amp; y\">R &amp; D, AT&amp;T, &amp; &lt; &#65; &#x41; &amp;#x; &amp;#X41; \
             &amp;1; &é; &amp;</w:t>"
        );
        // References, and ampersands where XML takes them as text, stay.
        for kept in [
            "<w:t>&amp;&quot;&#10;&a.b-c:d_e;</w:t>",
            "<!-- R & D --><w:t>x</w:t>",
            "<w:t><![CDATA[R & D]]></w:t>",
            "<?pi R & D?><w:t/>",
            "<!-- open & never closed",
            "",
        ] {
            assert_eq!(ampersands(kept), None, "{kept}");
        }
        assert_eq!(
            ampersands("<!-- & --><![CDATA[&]]>&").unwrap(),
            "<!-- & --><![CDATA[&]]>&amp;"
        );
        // Long runs cost one pass each.
        let run = format!("&{}", "a".repeat(1 << 20)).repeat(4);
        assert_eq!(ampersands(&run).unwrap().matches("&amp;").count(), 4);
        assert_eq!(ampersands(&"&".repeat(1 << 20)).unwrap().len(), 5 << 20);
    }

    #[test]
    fn white_space_leaves_only_the_last_end_tag() {
        let slide = "<p:sld><a:t >Go</a:t ></p:sld \t\r\n>\r\r ";
        assert_eq!(
            closed(slide).as_deref(),
            Some("<p:sld><a:t >Go</a:t ></p:sld>\r\r ")
        );
        assert_eq!(
            closed("<w:document>x</w:document >").unwrap(),
            "<w:document>x</w:document>"
        );
        // A whole part, one cut short and markup that ends in no end tag stay.
        for kept in [
            "<p:sld>Go</p:sld>",
            "<p:sld><a:t>Go</a:t   >",
            "<p:sld>Go</p:sld",
            "<p:sld>Go",
            "<p:sld/>",
            "<p:sld>Go<!-- </x -->",
            "<p:sld>Go<![CDATA[</x ]]>",
            "<p:sld>Go</ >",
            "<p:sld>Go</a b>",
            "",
        ] {
            let expected =
                (kept == "<p:sld><a:t>Go</a:t   >").then(|| "<p:sld><a:t>Go</a:t>".to_owned());
            assert_eq!(closed(kept), expected, "{kept}");
        }
    }
}
