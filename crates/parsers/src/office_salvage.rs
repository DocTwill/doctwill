//! Retry a failed package from its local headers (ZIP APPNOTE §§4.3.7–9).
//! Never search the payload for another signature. A stream ends at a
//! verified size or at DEFLATE's final block, followed by its descriptor.
//! Where the directory can be read, it says where each part begins and ends.
//! A part behind a damaged header counts when its size and checksum agree.
//! A damaged part that the text can do without is left to [`mend`]. Only the
//! beginning of one that breaks off is known then. After a wrong checksum
//! nobody knows which bytes are the right ones, and nothing of it counts.
//! A part that holds the text itself is read all the same, up to the first
//! fault in its markup and with a notice, unless it can hide something. The
//! numbers of a sheet can be wrong without a sign, so a sheet is left out.
use super::{links, mend, package_limit};
use crate::{services::Session, tree};
use bytes::Bytes;
use doctwill_core::{Builder, Error, Format, Limits, Result, cancel, invalid};
use flate2::{Decompress, FlushDecompress, Status};
use quick_xml::{Reader, events::Event};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Cursor, Write},
    path::Path,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// The place of a sheet that is left out.
const SHEET: &str = "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData/></worksheet>";

/// Whether a file can be read a second time: nobody has been asked anything yet. A picture that
/// says its text itself asks nobody.
pub(super) fn fresh(out: &Builder, session: &Session) -> bool {
    let mut readings = out.doc.readings.iter();
    !session.answered && readings.all(|reading| reading.provider == "file")
}

pub(super) fn retry(error: &Error, out: &Builder, session: &Session) -> bool {
    fresh(out, session)
        && matches!(error, Error::Invalid(_) | Error::Io(_))
        && !matches!(error, Error::Io(e) if e.kind() == std::io::ErrorKind::Interrupted)
        // The shared Office reader reports its own limits as document errors.
        && !matches!(error, Error::Invalid(s) if s.contains("limit exceeded") || s.contains("password") || s.contains("encrypted"))
}

/// Keep the identity of the input, but no rows, visibility decisions or
/// deferred media from the failed pass. Never repeat a provider call.
#[cold]
pub(super) fn again(
    out: &mut Builder,
    bytes: &[u8],
    session: &mut Session,
    before: usize,
    error: Error,
) -> Result<()> {
    let meta = &out.doc.metadata;
    let reason = |text| matches!(&error, Error::Invalid(reason) if reason == text);
    // Nothing is damaged in a file that simply has no style that applies.
    let plain = reason(mend::UNSTYLED) && mend::plain(bytes, meta.format);
    let workbook = matches!(
        meta.format,
        Format::Xls | Format::Xlsx | Format::Xlsm | Format::Ods
    );
    let transfer = if plain {
        None
    } else {
        crate::xls_transfer::workbook(bytes, meta.format, out.limits)?
    };
    let incomplete = transfer.as_ref().is_none_or(|repair| repair.incomplete);
    let mut limits = out.limits;
    let repaired = match transfer {
        Some(repair) => {
            limits.max_archive_bytes -= repair.copy.len();
            Ok(Some((repair.copy, repair.notice.to_owned())))
        }
        None if plain => Ok(None),
        None => recover(bytes, meta.format, out.limits),
    };
    let (copy, message) = match repaired {
        Ok(Some((copy, message))) => (copy, Some(message)),
        // The file is read as it is, with a notice of each part that is missing.
        _ if plain || reason(mend::SKIPPED) => (Bytes::copy_from_slice(bytes), None),
        Ok(None) | Err(Error::Limit("package_part_bytes", _)) => return Err(error),
        Err(error) => return Err(error),
    };
    let name = Path::new(&meta.filename);
    let mut next = Builder::undigested(name, meta.format, bytes.len(), limits)?;
    // A verified Excel package can be smaller than its outer compound file.
    next.doc.metadata.sha256.clone_from(&meta.sha256);
    next.doc.metadata.size_bytes = meta.size_bytes;
    next.table_style = out.table_style;
    next.include_table_cells = out.include_table_cells;
    next.plain_cells = out.plain_cells;
    next.doc.warnings.extend(out.doc.warnings.drain(..before));
    let settled = message.is_none();
    if let Some(message) = message {
        next.warn(message);
        if incomplete {
            next.field("incomplete", true);
        }
        next.field("package_recovered", true);
    }
    *out = next;
    let mut fresh = Session::new(session.services, session.options);
    if session.book.is_some() {
        fresh.book = Some(crate::workbook::Book::new(out.limits.max_output_bytes));
    }
    if workbook {
        fresh.unlisted = session.unlisted;
        fresh.notes = session.notes.as_ref().map(|_| Vec::new());
        fresh.xls = session.xls.as_ref().map(|_| Box::default());
    }
    // A complete transfer restoration still needs the ordinary checks
    // for untrusted package styles and discarded members.
    fresh.settled = incomplete || out.doc.metadata.format == Format::Xls;
    fresh.plain = session.plain;
    if !settled {
        fresh.incomplete = incomplete;
        if out.doc.metadata.format != Format::Xls {
            fresh.recovered = Some(copy.clone());
        }
    }
    *session = fresh;
    super::read(out, copy, session, true)
}

fn short(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn long(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize
}

fn password() -> Error {
    invalid("The package is encrypted. Save a copy without the password and read that.")
}

/// Do not trust a claimed uncompressed size. Charge every output byte,
/// including those discarded from the unfinished last element.
fn inflate(input: &[u8], remaining: usize, limit: usize) -> Result<(Vec<u8>, usize, bool)> {
    let mut decoder = Decompress::new(false);
    let mut bytes = Vec::new();
    let mut block = [0u8; 32 << 10];
    loop {
        cancel::check()?;
        let at = decoder.total_in() as usize;
        let result = decoder.decompress(&input[at..], &mut block, FlushDecompress::None);
        let used = decoder.total_in() as usize;
        let total = decoder.total_out() as usize;
        if total > remaining {
            return Err(Error::Limit("max_archive_bytes", limit));
        }
        let allowed = tree::allowed(used as u64) as usize;
        if total > allowed {
            return Err(Error::Limit("xml_part_bytes", allowed));
        }
        let n = total - bytes.len();
        bytes.extend_from_slice(&block[..n]);
        let complete = matches!(result, Ok(Status::StreamEnd));
        if complete || result.is_err() || (used == at && n == 0) {
            return Ok((bytes, used, complete));
        }
    }
}

/// An interrupted save may end between two cells of one row. Close
/// only the row and its containers, never a formula, value or string.
fn cells(body: &[u8]) -> Result<Option<Vec<u8>>> {
    if super::encoding::needs_conversion(body) {
        return Ok(None);
    }
    // The places that the reader names leave out a byte order mark.
    let body = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    let mut reader = Reader::from_reader(body);
    let mut path = Vec::new();
    let mut last = None;
    loop {
        cancel::check()?;
        let event = match reader.read_event() {
            Ok(Event::Eof) | Err(quick_xml::Error::Syntax(_)) => break,
            Err(_) => return Ok(None),
            Ok(Event::DocType(_)) => return Ok(None),
            Ok(event) => event,
        };
        match event {
            Event::Start(e) => {
                if path.len() >= 256 {
                    return Err(Error::Limit("worksheet XML depth", 256));
                }
                let start = (reader.buffer_position() as usize)
                    .checked_sub(e.len() + 1)
                    .ok_or_else(|| invalid("bad tag position"))?;
                let name = body
                    .get(start..start + e.name().as_ref().len())
                    .filter(|s| *s == e.name().as_ref().as_bytes())
                    .ok_or_else(|| invalid("bad tag name"))?;
                path.push(name);
                continue;
            }
            Event::End(e) => {
                path.pop();
                if path.is_empty() {
                    return Ok(None);
                }
                if e.local_name().as_ref() != "c" {
                    continue;
                }
            }
            Event::Empty(e) if e.local_name().as_ref() == "c" => {}
            _ => continue,
        }
        if path.len() == 3 {
            last = Some((reader.buffer_position() as usize, path.clone()));
        }
    }
    let Some((at, open)) = last else {
        return Ok(None);
    };
    if !open
        .iter()
        .zip([b"worksheet".as_slice(), b"sheetData", b"row"])
        .all(|(part, expected)| part.rsplit(|b| *b == b':').next() == Some(expected))
    {
        return Ok(None);
    }
    let mut kept = body[..at].to_vec();
    for name in open.iter().rev() {
        kept.extend_from_slice(b"</");
        kept.extend_from_slice(name);
        kept.push(b'>');
    }
    let Ok(xml) = std::str::from_utf8(&kept) else {
        return Ok(None);
    };
    tree::parse(xml)?;
    Ok(Some(kept))
}

/// The styles can suppress text, whole tables or individual values.
/// Never treat an absent declared style part as the default style.
fn visibility(zip: &mut ZipArchive<Cursor<&[u8]>>, format: Format) -> Result<()> {
    let (rels, folder) = match format {
        Format::Xlsx | Format::Xlsm => (links::LINKS, "xl/"),
        Format::Docx => ("word/_rels/document.xml.rels", "word/"),
        Format::Pptx => ("ppt/_rels/presentation.xml.rels", "ppt/"),
        _ => {
            if zip.index_for_name("styles.xml").is_some() {
                tree::parse(&tree::text(zip, "styles.xml")?)?;
            } else if zip.index_for_name("META-INF/manifest.xml").is_some() {
                let xml = tree::text(zip, "META-INF/manifest.xml")?;
                if tree::parse(&xml)?
                    .descendants()
                    .any(|n| super::package::attribute(n, "full-path") == Some("styles.xml"))
                {
                    return Err(invalid("missing styles.xml"));
                }
            } else if tree::text(zip, "content.xml")?.contains("style-name=") {
                return Err(invalid("missing style information"));
            }
            return Ok(());
        }
    };
    if zip.index_for_name(rels).is_none() && format == Format::Docx {
        return Err(invalid("missing document relationships"));
    }
    let xml = tree::text(zip, rels)?;
    let tree = tree::parse(&xml)?;
    let mut checked = HashSet::new();
    for n in tree.root_element().children().filter(|n| n.is_element()) {
        let Some(kind) = n.attribute("Type").and_then(|t| t.rsplit('/').next()) else {
            continue;
        };
        if !matches!(kind, "styles" | "worksheet" | "slide" | "sharedStrings") {
            continue;
        }
        let target = n
            .attribute("Target")
            .ok_or_else(|| invalid("missing part name"))?;
        let path = target.strip_prefix('/').map_or_else(
            || format!("{folder}{}", target.trim_start_matches("./")),
            str::to_owned,
        );
        if n.attribute("TargetMode").is_some_and(|m| m != "Internal")
            || zip.index_for_name_raw(path.as_bytes()).is_none()
        {
            return Err(invalid(format!("missing or external {kind} part")));
        }
        if kind == "styles" && checked.insert(path.clone()) {
            tree::parse(&tree::text(zip, &path)?)?;
        }
    }
    Ok(())
}

fn sheet_name(main: &str, rels: &str, part: &str) -> Result<Option<String>> {
    let links = tree::parse(rels)?;
    let Some(id) = links
        .descendants()
        .find(|node| {
            node.attribute("Target").is_some_and(|to| {
                to.strip_prefix('/').map_or_else(
                    || part.strip_prefix("xl/") == Some(to.trim_start_matches("./")),
                    |p| p == part,
                )
            })
        })
        .and_then(|n| n.attribute("Id"))
    else {
        return Ok(None);
    };
    let book = tree::parse(main)?;
    Ok(book
        .descendants()
        .find(|n| {
            n.has_tag_name("sheet")
                && !crate::visibility::away(n.attribute("state"))
                && super::names::relationship(*n, "id") == Some(id)
        })
        .and_then(|n| n.attribute("name"))
        .map(str::to_owned))
}

/// A part as the directory describes it. The header in front of its data may say nothing.
struct Entry<'a> {
    name: &'a [u8],
    flags: u16,
    method: u16,
    crc: u32,
    packed: usize,
    size: usize,
    extra: usize,
}

impl Entry<'_> {
    /// Whether the header of the part says the same.
    fn heads(&self, local: &[u8]) -> bool {
        local.starts_with(b"PK\x03\x04")
            && local.len() >= 30
            && short(local, 6) == self.flags
            && short(local, 8) == self.method
            && local[30..].get(..short(local, 26) as usize) == Some(self.name)
    }
}

/// The records of the directory by the place of their parts. Nothing for one that is not plain.
fn entries(input: &[u8], start: usize) -> Option<BTreeMap<usize, Entry<'_>>> {
    let mut found = BTreeMap::new();
    let mut at = start;
    while input.get(at..)?.starts_with(b"PK\x01\x02") {
        let record = input.get(at..)?;
        let fixed = record.get(..46)?;
        let [name, extra, comment] = [28, 30, 32].map(|i| short(fixed, i) as usize);
        let entry = Entry {
            name: record.get(46..46 + name)?,
            flags: short(fixed, 8),
            method: short(fixed, 10),
            crc: long(fixed, 16) as u32,
            packed: long(fixed, 20),
            size: long(fixed, 24),
            extra,
        };
        let place = long(fixed, 42);
        let plain = [entry.packed, entry.size, place].map(|n| n != u32::MAX as usize);
        if plain != [true; 3] || found.insert(place, entry).is_some() {
            return None;
        }
        at += 46 + name + extra + comment;
    }
    Some(found)
}

/// The data of a part whose header cannot be read, from the space that the directory leaves for
/// it. The header is followed by the name and by a field of unknown length, and a descriptor can
/// stand behind the data. The size and the checksum tell the right place from any other. Every
/// place that is tried is charged to the budget `left`, the usual one first.
fn proven(space: &[u8], entry: &Entry<'_>, left: &mut usize) -> Result<Option<Vec<u8>>> {
    let front = [entry.extra, 0].map(|extra| Some(30 + entry.name.len() + extra));
    let back = [0, 12, 16, 20, 24].map(|end| space.len().checked_sub(entry.packed + end));
    let mut tried = HashSet::new();
    for start in front.into_iter().chain(back).flatten() {
        let end = start.saturating_add(entry.packed);
        let Some(payload) = space.get(start..end).filter(|_| tried.insert(start)) else {
            continue;
        };
        let Some(rest) = left.checked_sub(entry.size) else {
            return Ok(None);
        };
        *left = rest;
        let body = match entry.method {
            0 => payload.to_vec(),
            8 => match inflate(payload, entry.size, entry.size) {
                Ok((body, ..)) => body,
                // Data from another place can look like a longer stream.
                Err(Error::Limit(..)) => continue,
                Err(error) => return Err(error),
            },
            _ => return Ok(None),
        };
        if body.len() == entry.size && crc32fast::hash(&body) == entry.crc {
            return Ok(Some(body));
        }
    }
    Ok(None)
}

/// Whether a part holds text itself: a document, a slide, a sheet or the strings of a workbook.
fn telling(format: Format, key: &str) -> bool {
    match format {
        // Some programs number it.
        Format::Docx => key.starts_with("word/document") && key.ends_with(".xml"),
        Format::Pptx => key.starts_with("ppt/slides/") && key.ends_with(".xml"),
        Format::Xlsx | Format::Xlsm => {
            key == "xl/sharedstrings.xml"
                || key.starts_with("xl/worksheets/") && key.ends_with(".xml")
        }
        _ => key == "content.xml",
    }
}

/// What a part with a wrong checksum says before the first fault in its markup, and whether that is
/// all of it. `None` when nothing can be read, or when the part can hide something.
fn doubtful(format: Format, body: &[u8]) -> Result<Option<(String, bool)>> {
    let read = crate::xml_salvage::before_fault(format, body)?;
    let told = |text: &str| format == Format::Pptx || text.contains("body>");
    Ok(read.filter(|(text, _)| told(text) && !may_hide(format, text)))
}

/// Whether anything in a part hides what it stands on. The mark that does so can be damaged like every
/// other byte, so a name that differs from it in one letter of four counts too. A mark of which less is
/// left is not found.
fn may_hide(format: Format, xml: &str) -> bool {
    let marks: &[&str] = match format {
        Format::Docx => &["vanish", "specVanish", "moveFrom", "hidden"],
        Format::Pptx => &["hidden", "show"],
        _ => &[
            "display",
            "visibility",
            "is-hidden",
            "hidden-text",
            "hidden-paragraph",
            "tracked-changes",
        ],
    };
    let mark = |name: &str| {
        marks.iter().any(|mark| {
            let other = mark.bytes().zip(name.bytes()).filter(|(a, b)| a != b);
            mark.len() == name.len() && other.count() * 4 <= mark.len()
        })
    };
    // The style of an old drawing is one value.
    if format == Format::Docx && xml.contains("visibility:hidden") {
        return true;
    }
    let mut reader = Reader::from_str(xml);
    loop {
        let tag = match reader.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) => tag,
            Ok(Event::Eof) => return false,
            Ok(_) => continue,
            Err(_) => return true,
        };
        // The styles of an OpenDocument file say of a sheet that it shows, too.
        let mut names = tag.attributes().flatten().filter(|attribute| {
            format == Format::Pptx || !matches!(attribute.value.as_ref(), "true" | "visible")
        });
        if mark(tag.local_name().as_ref()) || names.any(|a| mark(a.key.local_name().as_ref())) {
            return true;
        }
    }
}

/// A package whose parts are all verified, what was wrong with it, and the parts that are missing
/// from it, each with what could still be read of it.
#[derive(Default)]
struct Rebuilt {
    copy: Vec<u8>,
    faults: Vec<String>,
    /// The sheet that breaks off.
    cut: Option<String>,
    lost: HashMap<String, String>,
    /// The parts with a wrong checksum that hold text, and how much of each is in the copy.
    doubts: Vec<(String, Kept)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kept {
    All,
    Beginning,
    Nothing,
}

/// The faults of the parts whose checksum is wrong, each by the name that a reader of the file knows.
/// A package that has lost all of its slides or shown sheets says nothing.
fn doubted(
    zip: &mut ZipArchive<Cursor<&[u8]>>,
    format: Format,
    doubts: Vec<(String, Kept)>,
) -> Result<Vec<String>> {
    let mut names = HashMap::new();
    if format == Format::Pptx {
        let (first, slides) = super::silent::slide_parts(zip).unwrap_or_default();
        let numbers = (0..).map(|place| format!("slide {}", first.saturating_add(place)));
        names.extend(slides.into_iter().zip(numbers));
    } else if matches!(format, Format::Xlsx | Format::Xlsm) {
        let links = crate::sheet_media::relations(zip, links::MAIN)?;
        let parts: HashMap<_, _> = links.into_iter().map(|link| (link.id, link.part)).collect();
        let main = tree::text(zip, links::MAIN)?;
        let main = tree::parse(&main)?;
        let sheets = main.descendants().filter(|node| {
            node.has_tag_name("sheet") && !crate::visibility::away(node.attribute("state"))
        });
        names.extend(sheets.filter_map(|sheet| {
            let part = parts.get(super::names::relationship(sheet, "id")?)?;
            Some((part.clone(), format!("sheet {}", sheet.attribute("name")?)))
        }));
    }
    let lost = doubts.iter().filter(|(_, kept)| *kept == Kept::Nothing);
    if lost.filter(|(part, _)| names.contains_key(part)).count() >= names.len().max(1) {
        return Err(invalid("no part passed its checksum"));
    }
    let faults = doubts.into_iter().map(|(part, kept)| {
        let name = match names.get(&part) {
            Some(name) => format!("{name} ({part})"),
            None => part,
        };
        match kept {
            Kept::All => format!("wrong checksum of {name}, so words of it can be wrong"),
            Kept::Beginning => format!(
                "wrong checksum of {name}, kept only what stands before the first fault, and words of it can be wrong"
            ),
            Kept::Nothing => format!("lost {name}, its checksum is wrong"),
        }
    });
    Ok(faults.collect())
}

#[cold]
pub(crate) fn recover(
    input: &[u8],
    format: Format,
    limits: Limits,
) -> Result<Option<(Bytes, String)>> {
    #[cfg(test)]
    match input {
        b"PK\x03\x04test first pass" => return Err(invalid("unexpected retry")),
        b"PK\x03\x04test recovery" => panic!("failed during package recovery"),
        _ => {}
    }
    if input.len() > limits.max_input_bytes {
        return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
    }
    let known = matches!(
        format,
        Format::Xlsx
            | Format::Xlsm
            | Format::Pptx
            | Format::Docx
            | Format::Ods
            | Format::Odt
            | Format::Odp
    );
    if !known || !input.starts_with(b"PK\x03\x04") {
        return Ok(None);
    }
    let rebuilt = rebuild(input, format, limits)?.unwrap_or_default();
    let doubt = !rebuilt.doubts.is_empty();
    match complete(input, format, rebuilt) {
        // Then the wrong checksum is what there is to say.
        Err(Error::Invalid(_) | Error::Io(_)) if doubt => Ok(None),
        result => result,
    }
}

/// Puts something in the place of the parts that are lost, and tells what is wrong with the package.
fn complete(input: &[u8], format: Format, rebuilt: Rebuilt) -> Result<Option<(Bytes, String)>> {
    let Rebuilt {
        copy,
        mut faults,
        cut,
        lost,
        doubts,
    } = rebuilt;
    let whole = faults.is_empty() && cut.is_none() && doubts.is_empty();
    // The package can be whole, and one of its parts still hold nothing that can be read.
    let source = if whole { input } else { &copy };
    let mut notes = String::new();
    let mended = mend::mend(source, format, &lost, &mut faults, &mut notes)?;
    if whole && mended.is_none() {
        return Ok(None);
    }
    let copy = mended.unwrap_or(copy);
    let workbook = matches!(format, Format::Xlsx | Format::Xlsm);
    let mut zip = ZipArchive::new(Cursor::new(copy.as_slice())).map_err(invalid)?;
    visibility(&mut zip, format)?;
    faults.extend(doubted(&mut zip, format, doubts)?);
    if workbook {
        let main = tree::text(&mut zip, links::MAIN)?;
        let rels = tree::text(&mut zip, links::LINKS)?;
        links::check(&main, &rels)?;
        if let Some(part) = cut {
            let Some(name) = sheet_name(&main, &rels, &part)? else {
                return Ok(None);
            };
            faults.push(format!(
                "cut sheet {name} ({part}), kept only complete cells"
            ));
        }
    }
    Ok(Some((
        copy.into(),
        format!(
            "Damaged package: {}. Parts or text may be missing.{notes}",
            faults.join(", ")
        ),
    )))
}

/// Copies every part that can be verified. `None` when that cannot be done without a guess.
fn rebuild(input: &[u8], format: Format, limits: Limits) -> Result<Option<Rebuilt>> {
    macro_rules! require {
        ($test:expr) => {
            if !$test {
                return Ok(None);
            }
        };
    }
    let limit = package_limit(&limits);
    let mut directory = HashMap::new();
    // Where a part ends at the latest, if the directory can be read.
    let mut records = BTreeMap::new();
    let archive = ZipArchive::new(Cursor::new(input))
        .ok()
        .filter(|zip| !crate::route::embedded(input, zip.offset()));
    if let Some(zip) = &archive {
        if zip.len() > limit {
            return Err(Error::Limit("max_entries", limit));
        }
        require!(!zip.has_duplicate_names() && zip.offset() == 0);
        let start = usize::try_from(zip.central_directory_start()).map_err(invalid)?;
        records = entries(input, start).unwrap_or_default();
        let mut budget = limits.max_archive_bytes as u64;
        for i in 0..zip.len() {
            // Of a part without a header, only the record tells something.
            let Ok(file) = zip.by_index_data(i) else {
                require!(records.len() == zip.len());
                continue;
            };
            if file.encrypted() {
                return Err(password());
            }
            require!(
                !file.is_symlink() && directory.insert(file.header_start() as usize, i).is_none()
            );
            budget = budget
                .checked_sub(file.size())
                .ok_or(Error::Limit("max_archive_bytes", limits.max_archive_bytes))?;
        }
        for (place, entry) in &records {
            if directory.contains_key(place) {
                continue;
            }
            if entry.flags & 0x2041 != 0 {
                return Err(password());
            }
            budget = budget
                .checked_sub(entry.size as u64)
                .ok_or(Error::Limit("max_archive_bytes", limits.max_archive_bytes))?;
        }
    }
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut names = HashSet::new();
    let mut faults = Vec::new();
    let mut remaining = limits.max_archive_bytes;
    let mut at = 0;
    let mut cut = None;
    let mut lost = HashMap::new();
    let mut doubts = Vec::new();
    let workbook = matches!(format, Format::Xlsx | Format::Xlsm);
    // The end of the space of a part: where the next one or the directory begins.
    let space = |at: usize| {
        let next = records.range(at + 1..).next().map(|(place, _)| *place);
        let end = archive.as_ref().map(|zip| zip.central_directory_start());
        next.or(end.and_then(|end| usize::try_from(end).ok()))
    };
    loop {
        cancel::check()?;
        let local = &input[at..];
        let headless = records.get(&at).filter(|entry| !entry.heads(local));
        if headless.is_none() && !local.starts_with(b"PK\x03\x04") {
            break;
        }
        if names.len() >= limit {
            return Err(Error::Limit("max_entries", limit));
        }
        if let Some(entry) = headless {
            let end = space(at).unwrap_or(input.len());
            let Some((name, key)) = plain_name(entry.name) else {
                return Ok(None);
            };
            directory.remove(&at);
            require!(names.insert(key.clone()) && end <= input.len());
            // A header that is gone says nothing. One that says something else leaves a doubt.
            let body = match local.starts_with(b"PK\x03\x04") {
                true => None,
                false => proven(&input[at..end], entry, &mut remaining)?,
            };
            if let Some(body) = body {
                encrypted(&key, &body)?;
                faults.push(format!("damaged header of {name}"));
                writer.start_file(name, stored).map_err(invalid)?;
                writer.write_all(&body)?;
            } else {
                require!(mend::dispensable(format, &key));
                lost.insert(name.to_owned(), String::new());
            }
            at = end;
            continue;
        }
        if local.len() < 30 {
            require!(archive.is_none() && !names.is_empty());
            if local.len() >= 8 {
                let flags = short(local, 6);
                if flags & 0x2041 != 0 {
                    return Err(password());
                }
                require!(flags & !0x80e == 0);
            }
            if local.len() >= 10 {
                require!(matches!(short(local, 8), 0 | 8));
            }
            if local.len() >= 22 {
                require!(long(local, 18) != u32::MAX as usize);
            }
            if local.len() >= 26 {
                require!(long(local, 22) != u32::MAX as usize);
            }
            faults.push("truncated trailing entry".into());
            at = input.len();
            break;
        }
        let flags = short(local, 6);
        if flags & 0x2041 != 0 {
            return Err(password());
        }
        let descriptor = flags & 8 != 0;
        let method = short(local, 8);
        require!(flags & !0x80e == 0 && matches!(method, 0 | 8));
        let (crc, packed, size) = (long(local, 14), long(local, 18), long(local, 22));
        let end = 30 + short(local, 26) as usize;
        let start = end + short(local, 28) as usize;
        require!(packed != u32::MAX as usize && size != u32::MAX as usize);
        if start > local.len() {
            require!(archive.is_none() && !names.is_empty());
            if end <= local.len() {
                let Some((name, key)) = plain_name(&local[30..end]) else {
                    return Ok(None);
                };
                require!(names.insert(key.clone()) && mend::dispensable(format, &key));
                lost.insert(name.to_owned(), String::new());
            } else {
                faults.push("truncated trailing entry".into());
            }
            at = input.len();
            break;
        }
        let Some((name, key)) = plain_name(&local[30..end]) else {
            return Ok(None);
        };
        require!(names.insert(key.clone()));
        let info = if let Some(zip) = &archive {
            let Some(index) = directory.remove(&at) else {
                return Ok(None);
            };
            let file = zip.by_index_data(index).map_err(invalid)?;
            require!(
                file.name_raw() == name.as_bytes()
                    && file.flags().as_u16() == flags
                    && file.compression()
                        == if method == 8 {
                            CompressionMethod::Deflated
                        } else {
                            CompressionMethod::Stored
                        }
            );
            Some(file)
        } else {
            None
        };
        if size > remaining {
            return Err(Error::Limit("max_archive_bytes", limits.max_archive_bytes));
        }
        // No part reaches into the next one. So a byte is read once, however many parts claim it.
        let end = space(at).filter(|_| !records.is_empty());
        let room = end.map_or(usize::MAX, |end| end.saturating_sub(at + start));
        let data = &local[start..];
        let data = &data[..data.len().min(room)];
        let declared = if descriptor {
            if method == 0 {
                let Some(file) = &info else { return Ok(None) };
                usize::try_from(file.compressed_size()).map_err(invalid)?
            } else {
                data.len()
            }
        } else {
            packed
        };
        let payload = &data[..declared.min(data.len())];
        let (mut body, used, complete) = if method == 8 {
            match inflate(payload, remaining, limits.max_archive_bytes) {
                Err(Error::Limit("xml_part_bytes", n))
                    if !key.ends_with(".xml") && !key.ends_with(".rels") =>
                {
                    return Err(Error::Limit("package_part_bytes", n));
                }
                other => other?,
            }
        } else {
            if declared > remaining {
                return Err(Error::Limit("max_archive_bytes", limits.max_archive_bytes));
            }
            (payload.to_vec(), payload.len(), payload.len() == declared)
        };
        remaining -= body.len();
        let mut advance = if descriptor { used } else { payload.len() };
        // Everything is right in a part that the end of the file cuts off.
        let short = !complete && used == payload.len() && at + start + used == input.len();
        let listed = (info.as_ref()).map(|file| (file.crc32() as usize, file.size() as usize));
        let next = match (records.is_empty(), descriptor) {
            (false, _) => space(at),
            (true, false) => Some(at.saturating_add(start).saturating_add(packed)),
            (true, true) => short.then_some(input.len()),
        };
        if let Some(next) = next
            && mend::dispensable(format, &key)
            && !(complete && verified(local, start + used, &body, listed))
        {
            let left = body.utf8_chunks().next().filter(|_| short);
            let left = left.map(|left| left.valid().to_owned());
            lost.insert(name.to_owned(), left.unwrap_or_default());
            at = next.min(input.len());
            continue;
        }
        // The data does not agree with its checksum, or stops making sense on the way.
        if let Some(next) = next
            && telling(format, &key)
            && !(complete && verified(local, start + used, &body, listed))
            && (complete || used < payload.len())
        {
            let strings = key == "xl/sharedstrings.xml";
            let kept = match workbook {
                // The strings before a fault keep their numbers.
                true if strings => body.utf8_chunks().next().map(|s| (s.valid().into(), true)),
                true => None,
                false => doubtful(format, &body)?,
            };
            let (text, kept) = match kept {
                Some((text, true)) => (text, Kept::All),
                Some((text, false)) => (text, Kept::Beginning),
                None if format == Format::Pptx => (super::slides::EMPTY.to_owned(), Kept::Nothing),
                None if workbook => (SHEET.to_owned(), Kept::Nothing),
                None => return Ok(None),
            };
            doubts.push((name.to_owned(), kept));
            writer.start_file(name, stored).map_err(invalid)?;
            writer.write_all(text.as_bytes())?;
            at = next.min(input.len());
            continue;
        }
        if complete {
            require!(descriptor || used == packed);
            let (sum, n) = if descriptor {
                let suffix = &data[used..];
                let skip = if suffix.starts_with(b"PK\x07\x08") {
                    4
                } else {
                    0
                };
                require!(suffix.len() >= skip + 12 && long(suffix, skip + 4) == used);
                advance += skip + 12;
                (long(suffix, skip), long(suffix, skip + 8))
            } else {
                (crc, size)
            };
            require!(body.len() == n && crc32fast::hash(&body) as usize == sum);
            if let Some(file) = &info {
                require!(file.crc32() as usize == sum && file.size() >= n as u64);
                if file.compressed_size() != used as u64 || file.size() != n as u64 {
                    faults.push(format!("incorrect sizes for {name}"));
                }
            }
        } else if !descriptor
            // A chart's workbook is a separate document, never a source
            // of visibility for its parent. A missing preview is optional too.
            && ["word/media/", "ppt/media/", "xl/media/", "pictures/", "docprops/thumbnail.", "ppt/embeddings/", "word/embeddings/"]
                .iter()
                .any(|prefix| key.starts_with(prefix))
        {
            faults.push(format!("lost {name}"));
            at += start + advance;
            continue;
        } else {
            // A short final stream can itself lack the following descriptor.
            // There is no reliable way to locate later headers in that case.
            require!(
                used == payload.len()
                    && if descriptor {
                        archive.is_none()
                    } else {
                        body.len() < size
                    }
            );
        }
        if workbook
            && key.starts_with("xl/worksheets/")
            && key.ends_with(".xml")
            && !body.trim_ascii_end().ends_with(b"worksheet>")
            && let Some(prefix) = cells(&body)?
        {
            require!(cut.is_none());
            cut = Some(name.to_owned());
            body = prefix;
        } else if (matches!(format, Format::Odt | Format::Ods | Format::Odp)
            && key == "content.xml"
            || format == Format::Docx && key == "word/document.xml"
            || format == Format::Pptx && key.starts_with("ppt/slides/") && key.ends_with(".xml"))
            && let Some(repaired) = crate::xml_salvage::part(format, &body)?
        {
            if repaired.cut {
                faults.push(format!(
                    "cut {name}, kept only complete content before the fault"
                ));
            }
            if repaired.omitted != 0 {
                faults.push(format!(
                    "omitted {} forbidden characters in {name}",
                    repaired.omitted
                ));
            }
            if repaired.bad_bytes != 0 {
                faults.push(format!(
                    "omitted {} undecodable bytes in {name}",
                    repaired.bad_bytes
                ));
            }
            body = repaired.xml.into_bytes();
        } else {
            require!(complete);
        }
        encrypted(&key, &body)?;
        writer.start_file(name, stored).map_err(invalid)?;
        writer.write_all(&body)?;
        at += start + advance;
    }
    require!(directory.is_empty() && !names.is_empty());
    if let Some(zip) = archive {
        require!(zip.central_directory_start() == at as u64 && zip.len() == names.len());
    } else {
        let tail = &input[at..];
        let cut_sig = !tail.is_empty()
            && (b"PK\x03\x04".starts_with(tail) || b"PK\x01\x02".starts_with(tail));
        require!(tail.is_empty() || tail.starts_with(b"PK\x01\x02") || cut_sig);
        faults.insert(0, "missing or damaged ZIP directory".into());
    }
    let mut copy = writer.finish().map_err(invalid)?.into_inner();
    if workbook && let Some((fixed, notice)) = super::strings::recover(&copy)? {
        copy = fixed;
        faults.push(notice);
    }
    if !lost.is_empty() {
        let mut names: Vec<&str> = lost.keys().map(String::as_str).collect();
        names.sort_unstable();
        faults.extend(names.into_iter().map(|name| format!("lost {name}")));
    }
    Ok(Some(Rebuilt {
        copy,
        faults,
        cut,
        lost,
        doubts,
    }))
}

/// Refuses a package whose list of parts says that they are encrypted.
fn encrypted(key: &str, body: &[u8]) -> Result<()> {
    if key != "meta-inf/manifest.xml" {
        return Ok(());
    }
    let manifest = tree::parse(std::str::from_utf8(body).map_err(invalid)?)?;
    let mut parts = manifest.descendants();
    match parts.any(|n| n.has_tag_name("encryption-data")) {
        true => Err(password()),
        false => Ok(()),
    }
}

/// A part name that stays inside the package, and the same without regard to case.
fn plain_name(name: &[u8]) -> Option<(&str, String)> {
    let name = std::str::from_utf8(name).ok()?;
    let safe = !name.is_empty()
        && !name.starts_with('/')
        && !name.contains(['\\', ':'])
        && !name.contains(char::is_control)
        && !name
            .trim_end_matches('/')
            .split('/')
            .any(|s| matches!(s, "" | "." | ".."));
    safe.then(|| (name, name.to_ascii_lowercase()))
}

/// Whether the size and the checksum of a part are those of its header, of the descriptor that
/// stands at `end` behind its data, or of the directory. One of them can be damaged itself.
fn verified(local: &[u8], end: usize, body: &[u8], listed: Option<(usize, usize)>) -> bool {
    let behind = local.get(end..).unwrap_or_default();
    let skip = if behind.starts_with(b"PK\x07\x08") {
        4
    } else {
        0
    };
    let descriptor = behind.get(skip..skip + 12);
    let found = (crc32fast::hash(body) as usize, body.len());
    found == (long(local, 14), long(local, 22))
        || descriptor.is_some_and(|record| found == (long(record, 0), long(record, 8)))
        || listed == Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_says_its_text_itself_does_not_stop_a_second_reading() {
        let services = crate::Services::default();
        let mut session = Session::new(&services, Default::default());
        let name = Path::new("a.docx");
        let mut out = Builder::new(name, Format::Docx, b"", Limits::default()).unwrap();
        let mut reading = doctwill_core::Reading {
            source: doctwill_core::Source::Document,
            object: "picture".into(),
            start_block: 0,
            end_block: 0,
            status: doctwill_core::ReadStatus::Read,
            provider: "file".into(),
            model: "EMF text records".into(),
            confidence: None,
            width: 0,
            height: 0,
            sha256: String::new(),
            sent: Vec::new(),
            frame: None,
            same_as: None,
            reason: None,
            found: Default::default(),
        };
        out.doc.readings.push(reading.clone());
        assert!(fresh(&out, &session));
        reading.provider = "tesseract".into();
        out.doc.readings.push(reading);
        assert!(!fresh(&out, &session));
        out.doc.readings.pop();
        session.answered = true;
        assert!(!fresh(&out, &session));
    }

    /// The record of a part in the directory.
    fn record(name: &str, place: usize, method: u8, body: &[u8], packed: usize) -> Vec<u8> {
        let mut record = b"PK\x01\x02\x14\0\x14\0\0\0".to_vec();
        record.extend([method, 0, 0, 0, 0, 0]);
        for n in [crc32fast::hash(body), packed as u32, body.len() as u32] {
            record.extend(n.to_le_bytes());
        }
        record.extend((name.len() as u16).to_le_bytes());
        record.extend([0; 12]);
        record.extend((place as u32).to_le_bytes());
        record.extend(name.as_bytes());
        record
    }

    #[test]
    fn a_part_behind_a_damaged_header_is_proven_by_its_checksum() {
        let body = b"<w:styles>the styles</w:styles>";
        let directory = record("word/styles.xml", 0, 0, body, body.len());
        let records = entries(&directory, 0).unwrap();
        let entry = &records[&0];
        // Word fills the header of its first parts with hundreds of bytes that only stand there.
        for (extra, descriptor) in [(0, 0), (264, 0), (0, 16), (264, 12), (28, 24)] {
            let mut space = vec![0xff; 30 + entry.name.len() + extra];
            space.extend(body);
            space.extend(vec![0; descriptor]);
            let found = |space: &[u8]| proven(space, entry, &mut 1_000).unwrap();
            assert_eq!(
                found(&space).as_deref(),
                Some(&body[..]),
                "{extra} {descriptor}"
            );
            let at = space.len() - descriptor - 4;
            space[at] ^= 1;
            assert_eq!(found(&space), None);
        }
        // Each place that is tried counts against the size that a package may have.
        assert_eq!(proven(&[0; 200], entry, &mut 70).unwrap(), None);
    }

    #[test]
    fn parts_that_share_their_data_are_read_once() {
        // The data of every part is the same long row of blocks without content.
        let package = |parts: usize| {
            let names: Vec<String> = (0..parts).map(|i| format!("word/own{i:06}.xml")).collect();
            let blocks = [0, 0, 0, 0xff, 0xff].repeat(200 * parts);
            let (mut bytes, mut directory) = (Vec::new(), Vec::new());
            for (i, name) in names.iter().enumerate() {
                let record = record(name, bytes.len(), 8, b"", blocks.len());
                bytes.extend(b"PK\x03\x04");
                bytes.extend(&record[6..30]);
                // What stands before the data counts as more of the header.
                bytes.extend(((parts - 1 - i) as u16 * 48).to_le_bytes());
                bytes.extend(name.as_bytes());
                directory.extend(record);
            }
            assert_eq!(bytes.len(), parts * 48);
            bytes.extend(blocks);
            let start = bytes.len() as u32;
            let size = directory.len() as u32;
            bytes.extend(directory);
            bytes.extend(b"PK\x05\x06\0\0\0\0");
            bytes.extend([parts as u16; 2].iter().flat_map(|n| n.to_le_bytes()));
            bytes.extend([size, start].iter().flat_map(|n| n.to_le_bytes()));
            bytes.extend([0; 2]);
            bytes
        };
        let growth = crate::effort::growth(300, |parts| {
            let bytes = package(parts);
            let found = rebuild(&bytes, Format::Docx, Limits::default()).unwrap();
            assert_eq!(found.unwrap().lost.len(), parts);
        });
        assert!(growth < 8.0, "{growth}");
    }
}
