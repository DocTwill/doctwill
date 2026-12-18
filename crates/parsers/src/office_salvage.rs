//! Retry a failed package from its local headers (ZIP APPNOTE §§4.3.7–9).
//! Never search the payload for another signature. A stream ends at a
//! verified size or at DEFLATE's final block, followed by its descriptor.
use super::{links, package_limit};
use crate::{services::Session, tree};
use bytes::Bytes;
use doctwill_core::{Builder, Error, Format, Limits, Result, cancel, invalid};
use flate2::{Decompress, FlushDecompress, Status};
use quick_xml::{Reader, events::Event};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Write},
    path::Path,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub(super) fn retry(error: &Error, out: &Builder, session: &Session) -> bool {
    !session.answered
        && out.doc.readings.is_empty()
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
    let repaired = match recover(bytes, meta.format, out.limits) {
        Err(Error::Limit("package_part_bytes", _)) => return Err(error),
        result => result?,
    };
    let Some((copy, message)) = repaired else {
        return Err(error);
    };
    let mut next = Builder::new(Path::new(&meta.filename), meta.format, bytes, out.limits)?;
    // A verified Excel package can be smaller than its outer compound file.
    next.doc.metadata.sha256.clone_from(&meta.sha256);
    next.doc.metadata.size_bytes = meta.size_bytes;
    next.table_style = out.table_style;
    next.include_table_cells = out.include_table_cells;
    next.doc.warnings.extend(out.doc.warnings.drain(..before));
    next.warn(message);
    next.field("incomplete", true);
    next.field("package_recovered", true);
    *out = next;
    let mut fresh = Session::new(session.services, session.options);
    if session.book.is_some() {
        fresh.book = Some(crate::workbook::Book::new(out.limits.max_output_bytes));
    }
    fresh.incomplete = true;
    fresh.recovered = Some(copy.clone());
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
    macro_rules! require {
        ($test:expr) => {
            if !$test {
                return Ok(None);
            }
        };
    }
    if input.len() > limits.max_input_bytes {
        return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
    }
    require!(
        input.starts_with(b"PK\x03\x04")
            && matches!(
                format,
                Format::Xlsx
                    | Format::Xlsm
                    | Format::Pptx
                    | Format::Docx
                    | Format::Ods
                    | Format::Odt
                    | Format::Odp
            )
    );
    let limit = package_limit(&limits);
    let mut directory = HashMap::new();
    let archive = ZipArchive::new(Cursor::new(input))
        .ok()
        .filter(|zip| !crate::route::embedded(input, zip.offset()));
    if let Some(zip) = &archive {
        if zip.len() > limit {
            return Err(Error::Limit("max_entries", limit));
        }
        require!(!zip.has_duplicate_names() && zip.offset() == 0);
        let mut budget = limits.max_archive_bytes as u64;
        for i in 0..zip.len() {
            let file = zip.by_index_data(i).map_err(invalid)?;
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
    }
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut names = HashSet::new();
    let mut faults = Vec::new();
    let mut remaining = limits.max_archive_bytes;
    let mut at = 0;
    let mut cut = None;
    let workbook = matches!(format, Format::Xlsx | Format::Xlsm);
    while input[at..].starts_with(b"PK\x03\x04") {
        cancel::check()?;
        if names.len() >= limit {
            return Err(Error::Limit("max_entries", limit));
        }
        let local = &input[at..];
        require!(local.len() >= 30);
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
        require!(start <= local.len() && packed != u32::MAX as usize && size != u32::MAX as usize);
        let Ok(name) = std::str::from_utf8(&local[30..end]) else {
            return Ok(None);
        };
        let key = name.to_ascii_lowercase();
        require!(
            !name.is_empty()
                && !name.starts_with('/')
                && !name.contains(['\\', ':'])
                && !name.contains(char::is_control)
                && !name
                    .trim_end_matches('/')
                    .split('/')
                    .any(|s| matches!(s, "" | "." | ".."))
                && names.insert(key.clone())
        );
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
        let data = &local[start..];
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
        if key == "meta-inf/manifest.xml" {
            let manifest = tree::parse(std::str::from_utf8(&body).map_err(invalid)?)?;
            if manifest
                .descendants()
                .any(|n| n.has_tag_name("encryption-data"))
            {
                return Err(password());
            }
        }
        writer.start_file(name, stored).map_err(invalid)?;
        writer.write_all(&body)?;
        at += start + advance;
    }
    require!(directory.is_empty() && !names.is_empty());
    if let Some(zip) = archive {
        require!(zip.central_directory_start() == at as u64);
    } else {
        require!(at == input.len() || input[at..].starts_with(b"PK\x01\x02"));
        faults.insert(0, "missing or damaged ZIP directory".into());
    }
    let mut copy = writer.finish().map_err(invalid)?.into_inner();
    if workbook && let Some((fixed, notice)) = super::strings::recover(&copy)? {
        copy = fixed;
        faults.push(notice);
    }
    if faults.is_empty() && cut.is_none() {
        return Ok(None);
    }
    let mut zip = ZipArchive::new(Cursor::new(copy.as_slice())).map_err(invalid)?;
    visibility(&mut zip, format)?;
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
            "Damaged package: {}. Parts or text may be missing.",
            faults.join(", ")
        ),
    )))
}
