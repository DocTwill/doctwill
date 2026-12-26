// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Cross-reference table reconstruction for damaged PDFs.
//!
//! When the xref table is corrupted, missing, or incomplete, this module
//! provides functionality to reconstruct it by scanning the entire PDF file
//! for object markers.
//!
//! This is a fallback mechanism used only when standard xref parsing fails.

use crate::error::{Error, Result};
use crate::object::{Object, ObjectRef};
use crate::parser::parse_object;
use crate::xref::{CrossRefTable, XRefEntry};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::LazyLock;

mod partial;

static RE_OBJ_PATTERN: LazyLock<regex::bytes::Regex> =
    LazyLock::new(|| regex::bytes::Regex::new(r"(\d+)\s+(\d+)\s+obj").unwrap());
static RE_TRAILER: LazyLock<regex::bytes::Regex> =
    LazyLock::new(|| regex::bytes::Regex::new(r"trailer\s*<<").unwrap());

/// The keyword is the shortest fixed part of a header. Every
/// backward walk stops at the previous keyword at the latest.
fn headers(contents: &[u8]) -> impl Iterator<Item = (usize, usize, &[u8], &[u8])> {
    let mut after = 0;
    memchr::memchr_iter(b'j', contents).filter_map(move |pos| {
        if !contents[..pos].ends_with(b"ob") {
            return None;
        };
        let at = pos - 2;
        let stop = at + 3;
        let previous = std::mem::replace(&mut after, stop);
        let mut end = at;
        let blanks = |b| matches!(b, b' ' | b'\t'..=b'\r');
        let digits = |b: u8| b.is_ascii_digit();
        let mut take = |accept: fn(u8) -> bool| {
            let right = end;
            while end > previous && accept(contents[end - 1]) {
                end -= 1;
            }
            end..right
        };
        let last = take(blanks);
        let generation = take(digits);
        let middle = take(blanks);
        let number = take(digits);
        if end > previous && !contents[end - 1].is_ascii() {
            // Keep the reader's tolerance of non-ASCII whitespace
            // and its exact treatment of Unicode decimal runs.
            let c = RE_OBJ_PATTERN.captures(&contents[previous..stop])?;
            return Some((
                previous + c.get(0)?.start(),
                stop,
                c.get(1)?.as_bytes(),
                c.get(2)?.as_bytes(),
            ));
        }
        if last.is_empty() || generation.is_empty() || middle.is_empty() || number.is_empty() {
            return None;
        }
        Some((end, stop, &contents[number], &contents[generation]))
    })
}

#[test]
fn recovered_object_headers_have_the_same_exact_ranges() {
    let matched = |data: &[u8]| {
        let expected: Vec<_> = RE_OBJ_PATTERN
            .captures_iter(data)
            .map(|hit| {
                let all = hit.get(0).unwrap();
                (
                    all.start(),
                    all.end(),
                    hit.get(1).unwrap().as_bytes(),
                    hit.get(2).unwrap().as_bytes(),
                )
            })
            .collect();
        assert_eq!(headers(data).collect::<Vec<_>>(), expected);
    };
    let mut data = b"jobj endobj object 4 56 ob".to_vec();
    for a in [
        " ", "\t", "\n\r", "\u{0b}", "\u{c}", "\u{a0}", "\u{2002}", "\0", "",
    ] {
        for b in ["\r", "   ", "\n\t", "\u{85}", "\0", ""] {
            for digits in [
                "12",
                "3",
                "000000000009",
                "１２3",
                "٥",
                "12345678999999999999999",
                "",
            ] {
                data.extend_from_slice(format!(" {digits}{a}009{b}obj <<>> endobj").as_bytes());
            }
        }
    }
    data.extend_from_slice(b"\xff1 2 obj3 4 obj endobj 1 1 obj extra obj");
    matched(&data);
}

/// Reconstruct the cross-reference table by scanning the entire PDF file.
///
/// This function scans for "N G obj" patterns throughout the file and builds
/// an xref table from the discovered objects. It also attempts to find the
/// trailer dictionary and identify the catalog.
///
/// # Performance
///
/// For small to medium files (<10 MB), the entire file is read into memory.
/// For larger files, this could be optimized to scan in chunks, but that's
/// deferred until needed.
///
/// # Returns
///
/// The reconstructed cross-reference table, the trailer, and any SYNTHETIC
/// objects the caller must inject (they have no byte offset in the file).
/// Synthetic objects appear only when the file's own Catalog / page-tree root did
/// not survive and one had to be rebuilt from the orphaned pages; the vector is
/// empty in every ordinary reconstruction.
///
/// # Errors
///
/// Returns an error if:
/// - The file cannot be read
/// - No objects are found during scanning
/// - No catalog, page-tree root, or page object survived to rebuild from
pub fn reconstruct_xref<R: Read + Seek>(
    reader: &mut R,
) -> Result<(CrossRefTable, Object, Vec<(ObjectRef, Object)>)> {
    log::info!("Reconstructing xref table by scanning file...");

    // Read entire file into memory for scanning
    reader.seek(SeekFrom::Start(0))?;
    let mut contents = Vec::new();
    reader.read_to_end(&mut contents)?;

    log::debug!("File size: {} bytes", contents.len());

    let mut xref = CrossRefTable::new();
    let mut objects_found = 0;

    // Scan for "N G obj" patterns
    // Pattern: one or more digits, whitespace, one or more digits, whitespace, "obj"
    for (start, validation_start, obj_num_bytes, gen_num_bytes) in headers(&contents) {
        // Parse object and generation numbers
        let obj_num: u32 = match std::str::from_utf8(obj_num_bytes)
            .ok()
            .and_then(|s| s.parse().ok())
        {
            Some(n) => n,
            None => {
                log::warn!("Failed to parse object number at offset {}", start);
                continue;
            }
        };

        let gen_num: u16 = match std::str::from_utf8(gen_num_bytes)
            .ok()
            .and_then(|s| s.parse().ok())
        {
            Some(n) => n,
            None => {
                log::warn!("Failed to parse generation number at offset {}", start);
                continue;
            }
        };

        let offset = start as u64;

        // SPEC COMPLIANCE FIX: Validate that this is actually an object header
        // PDF Spec: ISO 32000-1:2008, Section 7.5.4 - Cross-Reference Table
        //
        // Previous implementation would add ANY "N G obj" pattern to the xref table,
        // even if it appeared inside strings, comments, or corrupted data.
        //
        // This creates security risks:
        // 1. False positives can point to invalid object locations
        // 2. Can cause crashes when trying to parse non-object data as objects
        // 3. Malicious PDFs can craft fake object headers to confuse parsers
        //
        // Correct behavior: Validate that the pattern is followed by valid object syntax

        // Check if the next bytes after "obj" form a valid PDF object
        // We do basic validation: look for dictionary start, array start, or primitive values
        if validation_start < contents.len() {
            let remaining = &contents[validation_start..];

            // Skip whitespace
            let mut i = 0;
            while i < remaining.len() && remaining[i].is_ascii_whitespace() {
                i += 1;
            }

            if i < remaining.len() {
                let next_byte = remaining[i];

                // Valid object should start with:
                // - << (dictionary)
                // - [ (array)
                // - < (hex string or dict - ambiguous at this point)
                // - ( (literal string)
                // - / (name)
                // - t, f, n (true, false, null)
                // - digit or - (number)
                let is_valid_object_start = matches!(
                    next_byte,
                    b'<' | b'[' | b'(' | b'/' | b't' | b'f' | b'n' | b'-'
                ) || next_byte.is_ascii_digit();

                if !is_valid_object_start {
                    log::debug!(
                        "Skipping false positive object header at offset {} (next byte: 0x{:02x} '{}')",
                        offset,
                        next_byte,
                        if next_byte.is_ascii_graphic() {
                            next_byte as char
                        } else {
                            '?'
                        }
                    );
                    continue;
                }

                log::debug!(
                    "Validated object {} gen {} at offset {}",
                    obj_num,
                    gen_num,
                    offset
                );
            }
        }

        // Add to xref table
        let entry = XRefEntry::uncompressed(offset, gen_num);
        xref.add_entry(obj_num, entry);
        objects_found += 1;
    }

    log::info!("Reconstructed xref with {} objects", objects_found);

    if objects_found == 0 {
        return Err(Error::InvalidPdf(
            "No objects found during xref reconstruction".to_string(),
        ));
    }

    // Try to find the trailer dictionary
    let (trailer, synthetic) = find_trailer(&contents, &mut xref)?;

    Ok((xref, trailer, synthetic))
}

/// Find and parse the trailer dictionary.
///
/// Searches for "trailer" keyword in the file and attempts to parse the
/// dictionary that follows. If not found, attempts to reconstruct a minimal
/// trailer by finding the catalog object.
fn find_trailer(
    contents: &[u8],
    xref: &mut CrossRefTable,
) -> Result<(Object, Vec<(ObjectRef, Object)>)> {
    log::debug!("Searching for trailer dictionary...");

    // Search for all "trailer" keywords and prefer the last valid one.
    // Per ISO 32000-1:2008 Section 7.5.5, the most recent trailer (from the
    // latest incremental update) takes precedence. Using the first trailer can
    // miss /Encrypt entries added in later revisions.
    // The chosen /Root-bearing trailer plus the byte offset it was parsed
    // from (RE_TRAILER yields matches in ascending file order, so a later
    // offset = a more recent incremental update). Prefer a trailer whose /Root
    // actually resolves in `xref` to a loadable catalog with a loadable /Pages
    // dictionary, so a corrupted/truncated incremental update appended after a
    // valid revision does not shadow the working revision. Keep the last raw
    // /Root-bearing trailer as a fallback for files whose /Root or /Pages lives
    // inside a compressed object stream or encrypted container.
    let mut best_valid_trailer: Option<(Object, usize)> = None;
    let mut best_fallback_trailer: Option<(Object, usize)> = None;
    // /Encrypt /ID /Info salvaged from /Root-less parsed trailers, each
    // tracked with the offset it came from. If no /Root-bearing trailer
    // exists and we synthesize a minimal one, an encrypted file's /Encrypt
    // (and /ID, used for the encryption key) would otherwise be lost, making
    // the document undecryptable. Per ISO 32000-1 §7.5.5 the most recent
    // occurrence wins — including over a /Root-bearing trailer that appears
    // earlier in the file.
    let mut salvaged: HashMap<String, (Object, usize)> = HashMap::new();
    for mat in RE_TRAILER.find_iter(contents) {
        let trailer_start = mat.start();
        log::debug!("Found trailer keyword at offset {}", trailer_start);

        let trailer_keyword_end = trailer_start + 7; // len("trailer")
        let input = &contents[trailer_keyword_end..];
        let parsed = parse_object(input).or_else(|err| {
            let trailer = partial::trailer(input).ok_or(err)?;
            xref.incomplete_index = true;
            Ok::<_, nom::Err<nom::error::Error<&[u8]>>>((&input[input.len()..], trailer))
        });
        match parsed {
            Ok((_, obj)) => {
                // Only accept a parsed trailer that actually carries /Root.
                // A Linearized file's sparse end-of-file trailer legitimately
                // omits /Root — the Catalog is reachable via the linearization
                // parameters / first xref chain, not the trailing trailer
                // (issue #509). Accepting a /Root-less trailer here would
                // short-circuit Catalog discovery and fail downstream with
                // "Trailer missing /Root entry". The *last* valid /Root-bearing
                // trailer still wins for /Root itself.
                if let Some(root_val) = obj.as_dict().and_then(|d| d.get("Root")) {
                    if root_val
                        .as_reference()
                        .is_some_and(|r| catalog_has_live_pages(contents, xref, r))
                    {
                        best_valid_trailer = Some((obj, trailer_start));
                    } else {
                        log::debug!(
                            "Parsed trailer at offset {} has /Root that does not resolve to a live Catalog+/Pages; keeping only as fallback",
                            trailer_start
                        );
                        best_fallback_trailer = Some((obj, trailer_start));
                    }
                } else {
                    if let Some(d) = obj.as_dict() {
                        for key in ["Encrypt", "ID", "Info"] {
                            if let Some(v) = d.get(key) {
                                salvaged.insert(key.to_string(), (v.clone(), trailer_start));
                            }
                        }
                    }
                    log::debug!(
                        "Parsed trailer at offset {} has no /Root — skipping (Catalog located by object scan; /Encrypt /ID /Info preserved)",
                        trailer_start
                    );
                }
            }
            Err(e) => {
                log::warn!(
                    "Failed to parse trailer dictionary at offset {}: {}",
                    trailer_start,
                    e
                );
            }
        }
    }
    // PDF 1.5+ cross-reference streams (`/Type /XRef`, ISO 32000-1 §7.5.8) carry
    // the trailer entries (`/Root`, `/Encrypt`, `/ID`, `/Info`) directly in their
    // stream dictionary without a `trailer <<` keyword. When an incremental update
    // appended a cross-reference stream after an earlier traditional trailer,
    // honor the latest live `/Type /XRef` dictionary by byte offset so deleted
    // pages from earlier revisions are never resurrected.
    if memchr::memmem::find(contents, b"/XRef").is_some() {
        const MAX_XREF_SCAN: usize = 4096;
        for obj_num in xref.smallest_object_numbers(MAX_XREF_SCAN) {
            let Some(entry) = xref.get(obj_num) else {
                continue;
            };
            if !entry.in_use {
                continue;
            }
            let off = entry.offset as usize;
            let Ok(obj) = object_of_type(contents, entry.offset, &["XRef"]) else {
                continue;
            };
            let Some(dict) = obj.as_dict() else {
                continue;
            };
            if dict.get("Type").and_then(|t| t.as_name()) != Some("XRef") {
                continue;
            }
            if let Some(root_val) = dict.get("Root") {
                if root_val
                    .as_reference()
                    .is_some_and(|r| catalog_has_live_pages(contents, xref, r))
                {
                    if best_valid_trailer.as_ref().is_none_or(|(_, bo)| off > *bo) {
                        best_valid_trailer = Some((Object::Dictionary(dict.clone().into()), off));
                    }
                } else if best_fallback_trailer
                    .as_ref()
                    .is_none_or(|(_, bo)| off > *bo)
                {
                    best_fallback_trailer = Some((Object::Dictionary(dict.clone().into()), off));
                }
            } else {
                for key in ["Encrypt", "ID", "Info"] {
                    if let Some(v) = dict.get(key) {
                        let newer = salvaged
                            .get(key)
                            .is_none_or(|(_, prev_off)| off > *prev_off);
                        if newer {
                            salvaged.insert(key.to_string(), (v.clone(), off));
                        }
                    }
                }
            }
        }
    }
    let merge_salvaged = |trailer: &mut Object, best_off: usize| {
        if !salvaged.is_empty() {
            if let Object::Dictionary(d) = trailer {
                for (key, (value, off)) in &salvaged {
                    match d.get(key) {
                        Some(_) if *off <= best_off => {} // existing is newer/equal
                        _ => {
                            d.insert(key.clone(), value.clone());
                        }
                    }
                }
            }
        }
    };
    // A later trailer can name an intact catalog with a packed root.
    // A recoverable last revision supersedes an older direct tree.
    if let Some((latest, at)) = best_fallback_trailer.as_ref().filter(|(_, at)| {
        best_valid_trailer
            .as_ref()
            .is_none_or(|(_, prior)| at > prior)
    }) {
        let revised = || {
            if salvaged.contains_key("Encrypt")
                || latest.as_dict()?.contains_key("Encrypt")
                || memchr::memmem::find(contents, b"/Encrypt").is_some()
            {
                return None;
            }
            let catalog = latest.as_dict()?.get("Root")?.as_reference()?;
            let entry = xref.get(catalog.id)?;
            if !entry.in_use || entry.generation != catalog.gen {
                return None;
            }
            let live = object_of_type(contents, entry.offset, &["Catalog"]).ok()?;
            if !is_catalog(&live) {
                return None;
            }
            let tree = live.as_dict()?.get("Pages")?.as_reference()?;
            Some((tree, packed_pages(contents, xref, tree)?))
        };
        if let Some(pages) = revised() {
            let mut newer = latest.clone();
            merge_salvaged(&mut newer, *at);
            return Ok((newer, vec![pages]));
        }
    }
    if let Some((mut trailer, best_off)) = best_valid_trailer {
        // Merge salvaged /Encrypt /ID /Info from /Root-less trailers using
        // most-recent-occurrence-wins (ISO 32000-1 §7.5.5).
        merge_salvaged(&mut trailer, best_off);
        log::info!("Successfully parsed trailer dictionary (last valid /Root-bearing occurrence)");
        // A parsed /Root-bearing trailer needs no synthesis.
        return Ok((trailer, Vec::new()));
    }

    let salvaged_values: HashMap<String, Object> = salvaged
        .iter()
        .map(|(k, (v, _))| (k.clone(), v.clone()))
        .collect();

    // The fallback below only reads ordinary compressed objects. A
    // protected document must go through the normal authenticated path.
    let partial = (!salvaged_values.contains_key("Encrypt")
        && memchr::memmem::find(contents, b"/Encrypt").is_none())
    .then_some(contents);
    if let Some((mut fallback, fallback_off)) = best_fallback_trailer {
        merge_salvaged(&mut fallback, fallback_off);
        let is_encrypted = fallback
            .as_dict()
            .is_some_and(|d| d.get("Encrypt").is_some());
        if !is_encrypted {
            // The trailer's /Root did not resolve to a live Catalog+/Pages.
            // Prefer a live Catalog or synthesized page tree recovered from
            // surviving objects if one exists; otherwise keep the fallback
            // trailer (e.g. compressed /Root or standard error reporting).
            if let Ok(rebuilt) =
                reconstruct_minimal_trailer(contents, xref, &salvaged_values, partial)
            {
                log::info!(
                    "Recovered live catalog via object scan after unresolvable trailer /Root"
                );
                return Ok(rebuilt);
            }
        }
        log::info!("Using fallback /Root-bearing trailer dictionary");
        return Ok((fallback, Vec::new()));
    }

    // No /Root-bearing trailer found — synthesize one by scanning objects
    // for /Type /Catalog (handles Linearized files whose only trailer is the
    // sparse, /Root-less end-of-file trailer).
    log::info!(
        "No /Root-bearing trailer found; reconstructing minimal trailer via Catalog scan..."
    );
    reconstruct_minimal_trailer(contents, xref, &salvaged_values, partial)
}

/// Reconstruct a minimal trailer dictionary.
///
/// Scans objects to find the catalog (object with /Type /Catalog) and
/// creates a minimal trailer with the required entries, plus any
/// `salvaged` entries (/Encrypt, /ID, /Info) carried over from a
/// /Root-less parsed trailer so encrypted documents remain decryptable.
fn reconstruct_minimal_trailer(
    contents: &[u8],
    xref: &mut CrossRefTable,
    salvaged: &HashMap<String, Object>,
    partial: Option<&[u8]>,
) -> Result<(Object, Vec<(ObjectRef, Object)>)> {
    log::debug!("Scanning objects to find catalog...");

    // We need to find the catalog object
    // The catalog is an object with /Type /Catalog. Prefer the most recent
    // (highest byte offset, per ISO 32000-1 §7.5.6 incremental updates) catalog
    // whose /Pages reference actually resolves to a loadable dictionary in `xref`,
    // keeping any other /Type /Catalog only as a fallback.
    let mut catalog_ref: Option<(u32, u16, u64)> = None;
    let mut fallback_catalog_ref: Option<(u32, u16, u64)> = None;
    let mut packed_root = None;

    // Scan objects looking for the catalog. `all_object_numbers()` is
    // `HashMap`-backed, so iterating it directly is nondeterministic: a
    // bounded scan over an arbitrary subset can miss the Catalog on
    // different runs (even for a ~114-object Linearized file).
    // `smallest_object_numbers` is deterministic, visits low-numbered
    // objects first (where the Catalog conventionally lives), and bounds the
    // candidate set *before* sorting so a maliciously sparse/huge xref stays
    // O(n log MAX_SCAN) time / O(MAX_SCAN) memory.
    const MAX_SCAN: usize = 4096;
    let obj_nums = xref.smallest_object_numbers(MAX_SCAN);
    let mut checked = 0usize;
    for obj_num in obj_nums {
        if checked >= MAX_SCAN {
            break;
        }

        if let Some(entry) = xref.get(obj_num) {
            if !entry.in_use {
                continue;
            }
            checked += 1;

            // Try to load and check this object
            match object_of_type(contents, entry.offset, &["Catalog"]) {
                Ok(obj) => {
                    if is_catalog(&obj) {
                        if catalog_obj_has_live_pages(contents, xref, &obj) {
                            if catalog_ref
                                .as_ref()
                                .is_none_or(|&(_, _, best_off)| entry.offset > best_off)
                            {
                                log::info!(
                                    "Found catalog: object {} gen {} at offset {}",
                                    obj_num,
                                    entry.generation,
                                    entry.offset
                                );
                                catalog_ref = Some((obj_num, entry.generation, entry.offset));
                            }
                        } else if fallback_catalog_ref
                            .as_ref()
                            .is_none_or(|&(_, _, best_off)| entry.offset > best_off)
                        {
                            fallback_catalog_ref = Some((obj_num, entry.generation, entry.offset));
                            packed_root = obj.as_dict().and_then(|dict| {
                                let pages = dict.get("Pages")?.as_reference()?;
                                Some((ObjectRef::new(obj_num, entry.generation), pages))
                            });
                        }
                    }
                }
                Err(e) => {
                    log::debug!(
                        "Failed to load object {} at offset {}: {}",
                        obj_num,
                        entry.offset,
                        e
                    );
                    continue;
                }
            }
        }
    }

    // No live Catalog anywhere in the surviving objects. This is the
    // truncated-file case (a web crawl capped mid-stream, an incremental update
    // lost its tail): the Catalog and page-tree root lived at the end and are
    // gone, but the page objects themselves survived. Rebuild a Catalog from
    // those pages rather than declaring the whole document a total loss.
    // `synthetic` carries the objects we invent - they have no byte offset, so
    // the caller injects them into the object cache.
    let (root_ref, synthetic) = match catalog_ref {
        Some((cat_num, cat_gen, _)) => (ObjectRef::new(cat_num, cat_gen), Vec::new()),
        None => match synthesize_catalog_from_pages(contents, xref, partial, packed_root) {
            Ok(rebuilt) => rebuilt,
            Err(err) => match fallback_catalog_ref {
                Some((cat_num, cat_gen, _)) => (ObjectRef::new(cat_num, cat_gen), Vec::new()),
                None => return Err(err),
            },
        },
    };

    // Create minimal trailer dictionary
    let mut trailer_dict = HashMap::new();
    trailer_dict.insert("Root".to_string(), Object::Reference(root_ref));
    trailer_dict.insert("Size".to_string(), Object::Integer(xref.len() as i64));

    // Carry over /Encrypt, /ID, /Info salvaged from a skipped /Root-less
    // trailer. Never clobber the Root/Size we just computed.
    for (key, value) in salvaged {
        if key != "Root" && key != "Size" {
            trailer_dict.insert(key.clone(), value.clone());
        }
    }

    Ok((Object::Dictionary(trailer_dict.into()), synthetic))
}

/// Resolve only the page-tree root named by a surviving catalog. In a
/// mixed file there can also be loose leaves, unconnected pages and old
/// versions of the same keys. Leave every other object to the document's
/// ordinary lookup, where a live direct entry takes precedence.
fn packed_pages(contents: &[u8], xref: &CrossRefTable, tree: ObjectRef) -> Option<Object> {
    use crate::decoders::{FlateDecoder, StreamDecoder};
    if tree.gen != 0 || tree.id == 0 || xref.contains(tree.id) {
        return None;
    }
    // A newer revision may use a lower object number. Search the bounded
    // candidate set in reverse file order, once, with a shared byte limit.
    let mut positions: Vec<_> = xref
        .smallest_object_numbers(4096)
        .into_iter()
        .filter_map(|number| xref.get(number).map(|entry| entry.offset))
        .collect();
    positions.sort_unstable();
    let mut room = 8usize << 20;
    for at in positions.into_iter().rev() {
        let Ok(Object::Stream { mut dict, mut data }) = object_of_type(contents, at, &["ObjStm"])
        else {
            continue;
        };
        if dict.get("Type").and_then(Object::as_name) != Some("ObjStm") {
            continue;
        }
        // If a newer directory cannot be checked, an older copy of the
        // same object cannot safely be assumed to be the live revision.
        if !matches!(dict.get("N").and_then(Object::as_integer), Some(1..=4096))
            || dict.contains_key("DecodeParms")
        {
            return None;
        }
        room = room.checked_sub(data.len())?;
        if let Some(filter) = dict.remove("Filter") {
            let filter = match &filter {
                Object::Array(filters) if filters.len() == 1 => &filters[0],
                other => other,
            };
            if !matches!(filter.as_name(), Some("FlateDecode" | "Fl")) {
                return None;
            }
            let limit = room.min(data.len().saturating_mul(128).clamp(64 << 10, 4 << 20));
            if limit == 0 {
                return None;
            }
            let mut decoder = FlateDecoder::default();
            decoder.max_decompressed_bytes = decoder.max_decompressed_bytes.min(limit as u64);
            let decoded = decoder.decode(&data).ok()?;
            room = room.checked_sub(decoded.len())?;
            data = decoded.into();
        }
        let directory = crate::objstm::unpack(&Object::Stream { dict, data }, None, 0, 0).ok()?;
        let mut matches = directory.numbers().filter(|&id| id == tree.id);
        if matches.next().is_none() {
            continue;
        }
        if matches.next().is_some() {
            return None;
        }
        let node = directory.object(tree.id)?;
        let pages = node.as_dict()?;
        return (pages.get("Type")?.as_name()? == "Pages"
            && !pages.contains_key("Parent")
            && pages
                .get("Kids")?
                .as_array()?
                .iter()
                .any(|k| k.as_reference().is_some())
            && pages.get("Count")?.as_integer()? > 0)
            .then_some(node);
    }
    None
}

/// Rebuild a Catalog (and, if needed, a page-tree root) from the surviving page
/// objects of a truncated file, returning the Root reference and the SYNTHETIC
/// objects to inject.
///
/// Two cases, in order of fidelity:
///  1. A `/Type /Pages` node survived (the page-tree root, or any internal node).
///     Prefer a root - a `/Pages` with no `/Parent` - and point a synthesized
///     Catalog at it, preserving the file's own tree and its inherited attributes.
///  2. No `/Pages` survived: collect every `/Type /Page` object and hang them off
///     a synthesized flat `/Pages` node, then a Catalog. Page order follows object
///     number (the conventional page order). The flat node carries a default
///     `/MediaBox` so a page that relied on inheritance from its lost parent still
///     has a media box to fall back to.
///
/// Returns `Error::InvalidPdf` only when NEITHER a `/Pages` nor any `/Type /Page`
/// survived - there is genuinely nothing to show.
fn synthesize_catalog_from_pages(
    contents: &[u8],
    xref: &mut CrossRefTable,
    partial: Option<&[u8]>,
    packed_root: Option<(ObjectRef, ObjectRef)>,
) -> Result<(ObjectRef, Vec<(ObjectRef, Object)>)> {
    // Free object numbers for the objects we invent: above every surviving one.
    //
    // Both operands come from the file's own object numbering, and this path
    // runs only on files that are already malformed — so hostile input is
    // guaranteed here rather than merely possible. `max_obj + 1` on a file
    // containing `4294967295 0 obj` panics in debug and wraps in release (no
    // profile sets `overflow-checks`), and the wrapped number then collides
    // with a real object, placing the synthetic page tree on top of it.
    let max_obj = xref.all_object_numbers().max().unwrap_or(0);
    let Some(catalog_num) = max_obj.checked_add(1) else {
        return Err(Error::InvalidPdf(
            "Cannot reconstruct: the file's object numbering leaves no free number \
             for a synthesized Catalog"
                .to_string(),
        ));
    };

    // Deterministic, low-first scan (the same bound the Catalog scan uses).
    const MAX_SCAN: usize = 4096;
    let obj_nums = xref.smallest_object_numbers(MAX_SCAN);

    // Look for a surviving /Type /Pages node - prefer a genuine ROOT (no /Parent)
    // at the highest byte offset (latest incremental update).
    let mut pages_root: Option<(u32, u64)> = None;
    let mut pages_any: Option<(u32, u64)> = None;
    let mut page_objs: Vec<u32> = Vec::new();
    for obj_num in obj_nums {
        let Some(entry) = xref.get(obj_num) else {
            continue;
        };
        if !entry.in_use {
            continue;
        }
        let Ok(obj) = object_of_type(contents, entry.offset, &["Page", "Pages"]) else {
            continue;
        };
        let Some(dict) = obj.as_dict() else { continue };
        match dict.get("Type").and_then(|t| t.as_name()) {
            Some("Pages") => {
                if pages_any
                    .as_ref()
                    .is_none_or(|&(_, off)| entry.offset > off)
                {
                    pages_any = Some((obj_num, entry.offset));
                }
                if dict.get("Parent").is_none()
                    && pages_root
                        .as_ref()
                        .is_none_or(|&(_, off)| entry.offset > off)
                {
                    pages_root = Some((obj_num, entry.offset));
                }
            }
            Some("Page") => page_objs.push(obj_num),
            _ => {}
        }
    }

    // A direct leaf or an internal branch does not prove the root was
    // lost. Check the catalog's exact reference before flattening the tree.
    if partial.is_some() && (!page_objs.is_empty() || pages_any.is_some()) {
        if let Some((catalog, tree)) = packed_root {
            if let Some(root) = packed_pages(contents, xref, tree) {
                return Ok((catalog, vec![(tree, root)]));
            }
        }
    }

    // Case 1: a /Pages node survived - point a Catalog at the latest one.
    if let Some((root, _)) = pages_root.or(pages_any) {
        log::info!("Recovery: synthesizing Catalog -> surviving /Pages object {root}");
        let catalog = catalog_dict(ObjectRef::new(root, 0));
        return Ok((
            ObjectRef::new(catalog_num, 0),
            vec![(ObjectRef::new(catalog_num, 0), catalog)],
        ));
    }

    // Case 2: no uncompressed page survived. Before giving up, look inside any
    // surviving object streams (/Type /ObjStm): PDF 1.5+ files routinely pack the
    // Catalog, page-tree nodes and page dictionaries into ObjStms, which the
    // offset scan above cannot see (it only finds `N G obj` markers). The objects
    // parsed out carry their real numbers, so injecting them lets their refs -
    // including /Contents streams, which live UNCOMPRESSED in the rebuilt xref -
    // resolve normally.
    if page_objs.is_empty() {
        if let Some(result) =
            recover_from_objstms(contents, xref, catalog_num, partial, packed_root)
        {
            return Ok(result);
        }
        return Err(Error::InvalidPdf(
            "Could not find catalog or any page in reconstructed xref".to_string(),
        ));
    }
    page_objs.sort_unstable();
    log::info!(
        "Recovery: synthesizing flat /Pages over {} orphan pages",
        page_objs.len()
    );
    let Some(pages_num) = max_obj.checked_add(2) else {
        return Err(Error::InvalidPdf(
            "Cannot reconstruct: the file's object numbering leaves no free number \
             for a synthesized /Pages node"
                .to_string(),
        ));
    };
    let kids: Vec<Object> = page_objs
        .iter()
        .map(|&n| Object::Reference(ObjectRef::new(n, 0)))
        .collect();
    let mut pages = HashMap::new();
    pages.insert("Type".to_string(), Object::Name("Pages".to_string()));
    pages.insert("Count".to_string(), Object::Integer(page_objs.len() as i64));
    pages.insert("Kids".to_string(), Object::Array(kids));
    // Fallback media box for any page that inherited its size from the lost parent.
    pages.insert(
        "MediaBox".to_string(),
        Object::Array(vec![
            Object::Integer(0),
            Object::Integer(0),
            Object::Integer(612),
            Object::Integer(792),
        ]),
    );
    let catalog = catalog_dict(ObjectRef::new(pages_num, 0));
    Ok((
        ObjectRef::new(catalog_num, 0),
        vec![
            (
                ObjectRef::new(pages_num, 0),
                Object::Dictionary(pages.into()),
            ),
            (ObjectRef::new(catalog_num, 0), catalog),
        ],
    ))
}

/// A minimal `<< /Type /Catalog /Pages ref >>`.
fn catalog_dict(pages: ObjectRef) -> Object {
    let mut d = HashMap::new();
    d.insert("Type".to_string(), Object::Name("Catalog".to_string()));
    d.insert("Pages".to_string(), Object::Reference(pages));
    Object::Dictionary(d.into())
}

/// Recover pages packed inside object streams when no uncompressed page survived.
///
/// Decompresses every surviving `/Type /ObjStm` and injects ALL objects it
/// contains (at their real numbers) so their cross-references resolve, then
/// anchors a Root: a real Catalog if one was packed in, otherwise a synthesized
/// Catalog over the ObjStm's own `/Pages` root or a flat `/Pages` of the packed
/// page dictionaries. `None` when no ObjStm yields a page.
fn recover_from_objstms(
    contents: &[u8],
    xref: &mut CrossRefTable,
    catalog_num: u32,
    partial: Option<&[u8]>,
    packed_root: Option<(ObjectRef, ObjectRef)>,
) -> Option<(ObjectRef, Vec<(ObjectRef, Object)>)> {
    const MAX_SCAN: usize = 4096;
    let mut injected: Vec<(ObjectRef, Object)> = Vec::new();
    let mut catalog: Option<u32> = None;
    let mut pages_root: Option<u32> = None;
    let mut pages_any: Option<u32> = None;
    let mut page_objs: Vec<u32> = Vec::new();
    let mut room = 8usize << 20;
    let last = xref
        .entries
        .values()
        .filter(|e| e.in_use)
        .map(|e| e.offset)
        .max();

    for obj_num in xref.smallest_object_numbers(MAX_SCAN) {
        let Some(entry) = xref.get(obj_num) else {
            continue;
        };
        if !entry.in_use {
            continue;
        }
        let (container, cut) = match object_of_type(contents, entry.offset, &["ObjStm"]) {
            Ok(container) => (container, false),
            Err(_) if Some(entry.offset) == last => {
                let Some(container) = partial
                    .and_then(|p| p.get(entry.offset as usize..))
                    .and_then(partial::last)
                else {
                    continue;
                };
                (container, true)
            }
            Err(_) => continue,
        };
        // Only /Type /ObjStm streams carry other objects.
        let is_objstm = container
            .as_dict()
            .and_then(|d| d.get("Type"))
            .and_then(|t| t.as_name())
            == Some("ObjStm");
        if !is_objstm {
            continue;
        }
        let normal = if cut {
            None
        } else {
            crate::objstm::parse_object_stream(&container).ok()
        };
        let contained = if let Some(objects) = normal {
            objects
        } else {
            let Some(recovered) = partial.and_then(|_| partial::pages(&container, &mut room))
            else {
                continue;
            };
            if recovered.keys().any(|&id| xref.get(id).is_some()) {
                continue;
            }
            xref.incomplete_index = true;
            recovered
        };
        // `parse_object_stream` returns a HashMap, and the selections below are
        // all `get_or_insert` — first one seen wins. Walking it in hash order
        // therefore let the same damaged bytes recover a *different* /Root
        // between runs of the same binary. Ascending object number is the order
        // the sibling non-object-stream path already uses
        // (`smallest_object_numbers`), so use it here too.
        let mut contained: Vec<(u32, Object)> = contained.into_iter().collect();
        contained.sort_by_key(|(num, _)| *num);
        for (num, obj) in contained {
            match obj
                .as_dict()
                .and_then(|d| d.get("Type"))
                .and_then(|t| t.as_name())
            {
                Some("Catalog") => {
                    catalog.get_or_insert(num);
                }
                Some("Pages") => {
                    pages_any.get_or_insert(num);
                    if obj.as_dict().and_then(|d| d.get("Parent")).is_none() {
                        pages_root.get_or_insert(num);
                    }
                }
                Some("Page") => page_objs.push(num),
                _ => {}
            }
            injected.push((ObjectRef::new(num, 0), obj));
        }
    }

    // A real Catalog was packed in - use it directly.
    if let Some(cat) = catalog {
        log::info!("Recovery: Catalog {cat} recovered from an object stream");
        return Some((ObjectRef::new(cat, 0), injected));
    }

    // The catalog may have survived outside the stream. Keep its
    // outlines and form fields only when it names this exact root.
    if let Some((catalog, tree)) = packed_root {
        if pages_root.is_some_and(|root| tree == ObjectRef::new(root, 0)) {
            return Some((catalog, injected));
        }
    }

    // Free object numbers for anything we synthesize must clear EVERY injected
    // number too, not just the uncompressed max (compressed objects can outrank
    // it), or a synthetic Catalog could shadow a real recovered object.
    let free_base = match injected.iter().map(|(r, _)| r.id).max() {
        Some(last) => catalog_num.max(last.checked_add(1)?),
        None => catalog_num,
    };

    // Else anchor a synthesized Catalog on the best page tree we found.
    if let Some(root) = pages_root.or(pages_any) {
        injected.push((
            ObjectRef::new(free_base, 0),
            catalog_dict(ObjectRef::new(root, 0)),
        ));
        return Some((ObjectRef::new(free_base, 0), injected));
    }
    if page_objs.is_empty() {
        return None;
    }
    page_objs.sort_unstable();
    log::info!(
        "Recovery: flat /Pages over {} ObjStm-packed pages",
        page_objs.len()
    );
    let synth_catalog = free_base;
    let pages_num = free_base.checked_add(1)?;
    let kids: Vec<Object> = page_objs
        .iter()
        .map(|&n| Object::Reference(ObjectRef::new(n, 0)))
        .collect();
    let mut pages = HashMap::new();
    pages.insert("Type".to_string(), Object::Name("Pages".to_string()));
    pages.insert("Count".to_string(), Object::Integer(page_objs.len() as i64));
    pages.insert("Kids".to_string(), Object::Array(kids));
    pages.insert(
        "MediaBox".to_string(),
        Object::Array(vec![
            Object::Integer(0),
            Object::Integer(0),
            Object::Integer(612),
            Object::Integer(792),
        ]),
    );
    injected.push((
        ObjectRef::new(pages_num, 0),
        Object::Dictionary(pages.into()),
    ));
    injected.push((
        ObjectRef::new(synth_catalog, 0),
        catalog_dict(ObjectRef::new(pages_num, 0)),
    ));
    Some((ObjectRef::new(synth_catalog, 0), injected))
}

/// A recovery already has all the bytes. Borrow an object's window
/// from that buffer, bounded even for a missing delimiter. Stop at
/// either line ending. A CR-only document otherwise made every object
/// read and copy the whole remainder up to the next LF.
const MAX_OBJECT_SIZE: usize = 1 << 20;

fn window(contents: &[u8], offset: u64) -> Result<&[u8]> {
    let from = usize::try_from(offset)
        .ok()
        .and_then(|at| contents.get(at..))
        .ok_or(Error::InvalidXref)?;
    Ok(&from[..from.len().min(MAX_OBJECT_SIZE + 1)])
}

/// The scans for the catalog, pages and compressed directories have
/// no use for an image or content stream. A complete dictionary can
/// rule it out before any of its payload is copied. Leave unusual
/// syntax and incomplete headers to the ordinary parser.
fn object_of_type(contents: &[u8], offset: u64, wanted: &[&str]) -> Result<Object> {
    let raw = window(contents, offset)?;
    let head = &raw[..raw.len().min(1024)];
    if let Some(at) = memchr::memmem::find(head, b"stream") {
        let prefix = head[..at].trim_ascii_end();
        if prefix.ends_with(b">>") && memchr::memmem::find(prefix, b"endobj").is_none() {
            if let Ok(Object::Dictionary(dict)) = object(prefix, false) {
                let kind = dict.get("Type").and_then(Object::as_name);
                if kind.is_none_or(|name| !wanted.contains(&name)) {
                    return Ok(Object::Null);
                }
            }
        }
    }
    load_object_at_offset(contents, offset)
}

fn load_object_at_offset(contents: &[u8], offset: u64) -> Result<Object> {
    let raw = window(contents, offset)?;
    let Some(at) = memchr::memmem::find(raw, b"endobj") else {
        return object(raw, true);
    };
    let end = at + 6;
    let Some(delimiter) = memchr::memchr2(b'\n', b'\r', &raw[end..]).map(|i| end + i) else {
        return object(raw, false);
    };
    let result = object(&raw[..=delimiter], false);
    // The bytes "endobj" can also occur inside a literal or a
    // stream. Preserve the previous LF window in that case.
    if result.is_err() && raw[delimiter] == b'\r' {
        let size =
            memchr::memchr(b'\n', &raw[delimiter..]).map_or(raw.len(), |i| delimiter + i + 1);
        return object(&raw[..size], false);
    }
    result
}

fn object(input: &[u8], cut: bool) -> Result<Object> {
    use crate::lexer::token;
    if input.len() > MAX_OBJECT_SIZE {
        return Err(Error::InvalidPdf("Object too large".to_string()));
    }

    // Skip object number
    let (rest, _) = token(input).map_err(|e| Error::ParseError {
        offset: 0,
        reason: format!("failed to parse object number: {}", e),
    })?;

    // Skip generation number
    let (rest, _) = token(rest).map_err(|e| Error::ParseError {
        offset: 0,
        reason: format!("failed to parse generation: {}", e),
    })?;

    // Skip 'obj' keyword
    let (rest, _) = token(rest).map_err(|e| Error::ParseError {
        offset: 0,
        reason: format!("failed to parse 'obj' keyword: {}", e),
    })?;

    // Parse the actual object
    let parsed = if cut {
        crate::parser::parse_at_cut(rest)
    } else {
        parse_object(rest)
    };
    let (_, obj) = parsed.map_err(|e| Error::ParseError {
        offset: 0,
        reason: format!("failed to parse object: {}", e),
    })?;

    Ok(obj)
}

#[test]
fn recovery_stops_at_the_first_object_or_the_byte_limit() {
    let mut data = b"1 0 obj\n".to_vec();
    data.extend_from_slice(&b"% 2 0 obj\n".repeat(20_000));
    data.extend_from_slice(b"42\nendobj\n");
    let next = data.len() as u64;
    data.extend_from_slice(b"2 0 obj ");
    data.extend_from_slice(&vec![b' '; 2 * 1024 * 1024]);
    assert_eq!(
        load_object_at_offset(&data, 0).unwrap().as_integer(),
        Some(42)
    );
    assert!(matches!(
        load_object_at_offset(&data, next),
        Err(Error::InvalidPdf(_))
    ));
    assert_eq!(window(&data, next).unwrap().len(), 1024 * 1024 + 1);
    assert!(window(&data, u64::MAX).is_err());

    let mut cr = b"1 0 obj\r42\rendobj\r".to_vec();
    cr.extend_from_slice(&data[next as usize..]);
    assert_eq!(
        load_object_at_offset(&cr, 0).unwrap().as_integer(),
        Some(42)
    );
    let quoted = b"1 0 obj (endobj\rsecond part) endobj\n";
    assert!(
        matches!(load_object_at_offset(quoted,0),Ok(Object::String(s)) if s.ends_with(b"second part"))
    );
}

/// Check if an object is the document catalog.
///
/// The catalog has /Type /Catalog in its dictionary.
fn is_catalog(obj: &Object) -> bool {
    if let Some(dict) = obj.as_dict() {
        if let Some(type_obj) = dict.get("Type") {
            if let Some(type_name) = type_obj.as_name() {
                return type_name == "Catalog";
            }
        }
    }
    false
}

/// Check whether a loaded catalog dictionary's `/Pages` entry is inline or
/// resolves in `xref` to a loadable dictionary.
fn catalog_obj_has_live_pages(contents: &[u8], xref: &CrossRefTable, root: &Object) -> bool {
    let Some(dict) = root.as_dict() else {
        return false;
    };
    let Some(pages) = dict.get("Pages") else {
        return false;
    };
    match pages {
        Object::Dictionary(_) => true,
        Object::Reference(pages_ref) => {
            let Some(p_entry) = xref.get(pages_ref.id) else {
                return false;
            };
            if !p_entry.in_use || p_entry.generation != pages_ref.gen {
                return false;
            }
            load_object_at_offset(contents, p_entry.offset)
                .ok()
                .is_some_and(|o| o.as_dict().is_some())
        }
        _ => false,
    }
}

/// Check whether `root_ref` resolves in `xref` to a loadable dictionary whose
/// `/Pages` entry also resolves to a loadable dictionary.
fn catalog_has_live_pages(contents: &[u8], xref: &CrossRefTable, root_ref: ObjectRef) -> bool {
    let Some(entry) = xref.get(root_ref.id) else {
        return false;
    };
    if !entry.in_use || entry.generation != root_ref.gen {
        return false;
    }
    let Ok(root) = load_object_at_offset(contents, entry.offset) else {
        return false;
    };
    catalog_obj_has_live_pages(contents, xref, &root)
}
