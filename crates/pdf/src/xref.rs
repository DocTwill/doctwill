// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Cross-reference table parser.
//!
//! The xref table maps object numbers to byte offsets in the PDF file,
//! enabling random access to PDF objects.
//!
//! Supports both traditional xref tables (PDF 1.0-1.4) and
//! cross-reference streams (PDF 1.5+).

use crate::error::{Error, Result};
use crate::object::{Dict, Object};
use crate::parser::parse_object;
use memchr::{memchr2, memmem};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};

/// Cross-reference table entry type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XRefEntryType {
    /// Entry for a free object
    Free,
    /// Entry for an uncompressed object (traditional)
    Uncompressed,
    /// Entry for an object in an object stream (PDF 1.5+)
    Compressed,
}

/// Cross-reference table entry.
///
/// Each entry contains information about where to find an object.
/// Supports both traditional entries (byte offset) and compressed entries
/// (object stream reference).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XRefEntry {
    /// Type of entry
    pub entry_type: XRefEntryType,
    /// Byte offset (for uncompressed) or object stream number (for compressed)
    pub offset: u64,
    /// Generation number (for uncompressed) or index within stream (for compressed)
    pub generation: u16,
    /// Whether the object is in use (for traditional entries only)
    pub in_use: bool,
}

impl XRefEntry {
    /// Create a new cross-reference entry (traditional format).
    pub fn new(offset: u64, generation: u16, in_use: bool) -> Self {
        Self {
            entry_type: if in_use {
                XRefEntryType::Uncompressed
            } else {
                XRefEntryType::Free
            },
            offset,
            generation,
            in_use,
        }
    }

    /// Create a new uncompressed entry.
    pub fn uncompressed(offset: u64, generation: u16) -> Self {
        Self {
            entry_type: XRefEntryType::Uncompressed,
            offset,
            generation,
            in_use: true,
        }
    }

    /// Create a new compressed entry (object in object stream).
    pub fn compressed(stream_obj_num: u64, index_in_stream: u16) -> Self {
        Self {
            entry_type: XRefEntryType::Compressed,
            offset: stream_obj_num,
            generation: index_in_stream,
            in_use: true,
        }
    }

    /// Create a new free entry.
    pub fn free(next_free: u64, generation: u16) -> Self {
        Self {
            entry_type: XRefEntryType::Free,
            offset: next_free,
            generation,
            in_use: false,
        }
    }
}

/// Cross-reference table that maps object numbers to their locations.
#[derive(Debug, Clone)]
pub struct CrossRefTable {
    pub(crate) entries: crate::NumberMap<u32, XRefEntry>,
    /// The trailer or packed page tree survived only in part.
    pub(crate) incomplete_index: bool,
    /// Trailer dictionary (for xref streams, this is the stream dictionary)
    trailer: Option<Dict>,
}

impl CrossRefTable {
    /// Create a new empty cross-reference table.
    pub fn new() -> Self {
        Self {
            entries: Default::default(),
            incomplete_index: false,
            trailer: None,
        }
    }

    /// Set the trailer dictionary.
    pub fn set_trailer(&mut self, trailer: impl Into<Dict>) {
        self.trailer = Some(trailer.into());
    }

    /// Get the trailer dictionary if present.
    pub fn trailer(&self) -> Option<&HashMap<String, Object>> {
        self.trailer.as_deref()
    }

    /// Add an entry to the cross-reference table.
    pub fn add_entry(&mut self, object_number: u32, entry: XRefEntry) {
        self.entries.insert(object_number, entry);
    }

    /// Get an entry by object number.
    pub fn get(&self, object_number: u32) -> Option<&XRefEntry> {
        self.entries.get(&object_number)
    }

    /// Check if an object exists in the xref table.
    pub fn contains(&self, object_number: u32) -> bool {
        self.entries.contains_key(&object_number)
    }

    /// Get all object numbers in the table.
    pub fn all_object_numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.entries.keys().copied()
    }

    /// The `max` smallest **in-use** object numbers, ascending.
    ///
    /// `entries` is a `HashMap`, so iteration order is nondeterministic; a
    /// bounded scan over an arbitrary subset can miss the target. Selecting
    /// the smallest in-use numbers makes scans deterministic and prioritizes
    /// low-numbered live objects (where the Catalog conventionally lives).
    /// Free entries are excluded so a long low-numbered free list can't
    /// crowd the bounded set. A bounded max-heap keeps this O(n log max)
    /// time / O(max) memory rather than sorting all n on a pathological or
    /// maliciously sparse xref.
    pub(crate) fn smallest_object_numbers(&self, max: usize) -> Vec<u32> {
        if max == 0 {
            return Vec::new();
        }
        let mut heap: std::collections::BinaryHeap<u32> =
            std::collections::BinaryHeap::with_capacity(max + 1);
        // Only live objects are scan candidates. Traditional xref tables
        // store free entries (the free list); a file with more than `max`
        // low-numbered *free* objects would otherwise exhaust the bounded
        // candidate set before any live Catalog is even considered.
        for (&n, e) in self.entries.iter() {
            if !e.in_use {
                continue;
            }
            heap.push(n);
            if heap.len() > max {
                heap.pop(); // drop the current largest
            }
        }
        heap.into_sorted_vec()
    }

    /// Merge entries from another xref table.
    ///
    /// Entries in self override entries in other (for incremental updates).
    /// This is used when following /Prev pointers in the trailer.
    pub fn merge_from(&mut self, other: CrossRefTable) {
        // Add entries from other that don't exist in self
        for (obj_num, entry) in other.entries {
            self.entries.entry(obj_num).or_insert(entry);
        }

        // If self doesn't have a trailer but other does, use other's trailer
        if self.trailer.is_none() && other.trailer.is_some() {
            self.trailer = other.trailer;
        }
    }

    /// Get the number of entries in the table.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Check if the table is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Shift all uncompressed entry offsets by a delta.
    ///
    /// Used when a PDF has garbage bytes prepended before `%PDF-`:
    /// the xref offsets are relative to the real start of the PDF data,
    /// but byte positions in the file are shifted by `header_offset`.
    pub fn shift_offsets(&mut self, delta: u64) {
        for entry in self.entries.values_mut() {
            if entry.in_use && entry.entry_type == XRefEntryType::Uncompressed {
                entry.offset += delta;
            }
        }
    }
}

impl Default for CrossRefTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Find the byte offset of the xref table by scanning from the end of the file.
///
/// Searches for the "startxref" keyword in the last portion of the file,
/// then extracts the offset that follows it.
///
/// # Errors
///
/// Returns `Error::InvalidXref` if:
/// - The "startxref" keyword is not found
/// - The offset following "startxref" cannot be parsed
/// - The file is too small to contain a valid xref reference
pub fn find_xref_offset<R: Read + Seek>(reader: &mut R) -> Result<u64> {
    let file_size = reader.seek(SeekFrom::End(0))?;

    // GROW the tail window until `startxref` is found. A fixed 2 KB window assumes
    // the keyword sits close to the end of the file - and real producers break that
    // assumption constantly by PADDING the file after `%%EOF`:
    //
    //   gov.uscourts.ca2.*  192 KiB exactly, with **5,245 trailing NUL bytes**.
    //
    // Those are valid, readable PDFs (poppler and Acrobat open them), but the last
    // 2 KB is nothing but padding, so `startxref` is not in the window and the whole
    // document is rejected as InvalidXref - a TOTAL loss, not a degradation. Growing
    // the window costs nothing on a well-formed file (the first 2 KB read hits) and
    // recovers the padded ones.
    const WINDOWS: [u64; 5] = [2048, 16 * 1024, 128 * 1024, 1024 * 1024, u64::MAX];
    for &want in WINDOWS.iter() {
        let read_size = std::cmp::min(want, file_size);
        reader.seek(SeekFrom::End(-(read_size as i64)))?;

        let mut buf = Vec::new();
        reader.take(read_size).read_to_end(&mut buf)?;

        if let Some(pos) = memmem::rfind(&buf, b"startxref") {
            let after_keyword = &buf[pos + 9..]; // 9 = len("startxref")

            // The offset stands in one of the first lines. Megabytes of other
            // objects can follow them in a file that was put together badly.
            for line in lines_of(after_keyword) {
                let line = String::from_utf8_lossy(line);
                // Trim NUL padding as well as whitespace: a padded file leaves the
                // offset line looking like "189089\0\0\0..." and `str::trim` alone
                // does not strip NULs, so the all-digits check below would fail.
                let trimmed = line.trim_matches(|c: char| c.is_whitespace() || c == '\0');
                if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
                    return trimmed.parse::<u64>().map_err(|_| Error::InvalidXref);
                }
            }
            // Keyword found but no offset after it - a wider window will not help.
            return Err(Error::InvalidXref);
        }

        // Whole file already scanned: the keyword genuinely is not there.
        if read_size == file_size {
            break;
        }
    }

    Err(Error::InvalidXref)
}

/// Parse the cross-reference table at the given byte offset.
///
/// Automatically detects whether this is a traditional xref table or
/// a cross-reference stream (PDF 1.5+) and parses accordingly.
///
/// # Errors
///
/// Returns `Error::InvalidXref` if parsing fails for both formats.
pub fn parse_xref<R: Read + Seek>(reader: &mut R, offset: u64) -> Result<CrossRefTable> {
    parse_xref_iterative(reader, offset)
}

/// Extract /Length value from raw bytes of an xref stream object header.
///
/// Searches for `/Length` followed by an integer in the raw dictionary bytes.
/// Returns `None` if not found or not parseable. This avoids full object parsing
/// just to determine how much data to read.
fn find_stream_length(data: &[u8]) -> Option<usize> {
    // Search for "/Length" (case-sensitive, per PDF spec)
    let keyword = b"/Length";
    let pos = data.windows(keyword.len()).position(|w| w == keyword)?;
    let after = &data[pos + keyword.len()..];

    // Skip whitespace
    let start = after.iter().position(|&b| !b.is_ascii_whitespace())?;
    let after = &after[start..];

    // If the next token is a digit, parse the integer
    if after.first()?.is_ascii_digit() {
        let end = after
            .iter()
            .position(|b| !b.is_ascii_digit())
            .unwrap_or(after.len());
        let num_str = std::str::from_utf8(&after[..end]).ok()?;
        num_str.parse::<usize>().ok()
    } else {
        // /Length is an indirect reference — we can't resolve it without full parsing
        None
    }
}

/// Try to find the actual xref start near the given offset.
///
/// Some PDF producers miscalculate the startxref offset by a few bytes.
/// This function scans a small window around the given offset to find either
/// the "xref" keyword (traditional table) or an object header like "N 0 obj"
/// (cross-reference stream). This tolerance is common in PDF readers (MuPDF,
/// poppler, etc.) because startxref misalignment is a well-known PDF producer bug.
fn find_actual_xref_offset<R: Read + Seek>(reader: &mut R, offset: u64) -> Result<u64> {
    // First, check if the offset is already correct
    reader.seek(SeekFrom::Start(offset))?;
    let mut peek = [0u8; 64];
    let n = reader.read(&mut peek)?;
    let peek_str = String::from_utf8_lossy(&peek[..n]);
    let trimmed = peek_str.trim_start();
    if trimmed.starts_with("xref") || trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return Ok(offset);
    }

    // Offset is misaligned — scan a window around it.
    // We scan backward (up to 32 bytes) and forward (up to 64 bytes).
    const SCAN_BACK: u64 = 32;
    const SCAN_FWD: u64 = 64;
    let scan_start = offset.saturating_sub(SCAN_BACK);
    let scan_len = (SCAN_BACK + SCAN_FWD) as usize;

    reader.seek(SeekFrom::Start(scan_start))?;
    let mut buf = vec![0u8; scan_len];
    let bytes_read = reader.read(&mut buf)?;
    buf.truncate(bytes_read);

    // Look for "xref" keyword preceded by a line break or at buffer start
    for i in 0..bytes_read.saturating_sub(3) {
        if &buf[i..i + 4] == b"xref" {
            // Ensure it's at a line boundary (start of buffer, or preceded by CR/LF)
            if i == 0 || buf[i - 1] == b'\r' || buf[i - 1] == b'\n' {
                let found_offset = scan_start + i as u64;
                log::debug!(
                    "Corrected xref offset: {} -> {} (found 'xref' keyword)",
                    offset,
                    found_offset
                );
                return Ok(found_offset);
            }
        }
    }

    // Look for object header pattern at line boundaries: "\r<digits>" or "\n<digits>"
    // followed by " <gen> obj". This handles cross-reference streams.
    for i in 0..bytes_read {
        // Must be at a line boundary
        let at_line_start = i == 0 || buf[i - 1] == b'\r' || buf[i - 1] == b'\n';
        if !at_line_start || !buf[i].is_ascii_digit() {
            continue;
        }

        // Found a digit at a line boundary — check for "N N obj" pattern
        let remaining = &buf[i..bytes_read];
        let remaining_str = String::from_utf8_lossy(remaining);
        if let Some(obj_pos) = remaining_str.find(" obj") {
            let before_obj = &remaining_str[..obj_pos];
            let parts: Vec<&str> = before_obj.split_whitespace().collect();
            if parts.len() == 2
                && parts[0].chars().all(|c| c.is_ascii_digit())
                && parts[1].chars().all(|c| c.is_ascii_digit())
            {
                let found_offset = scan_start + i as u64;
                log::debug!(
                    "Corrected xref offset: {} -> {} (found object header '{} obj')",
                    offset,
                    found_offset,
                    before_obj.trim()
                );
                return Ok(found_offset);
            }
        }
    }

    // Could not find xref nearby — return original offset and let downstream handle the error
    log::debug!("Could not find xref near offset {}, using original", offset);
    Ok(offset)
}

/// Parse xref table iteratively, following /Prev pointers for incremental updates.
///
/// Uses a `HashSet` of visited offsets to detect circular /Prev chains instead of
/// an arbitrary depth limit. This supports PDFs with hundreds of incremental saves
/// (e.g., 177+ /Prev links) without falling back to expensive full-file reconstruction.
fn parse_xref_iterative<R: Read + Seek>(
    reader: &mut R,
    start_offset: u64,
) -> Result<CrossRefTable> {
    let mut visited = HashSet::new();
    let mut offset = start_offset;
    let mut result_xref: Option<CrossRefTable> = None;

    loop {
        // Cycle detection: stop if we've already visited this offset
        if !visited.insert(offset) {
            log::warn!(
                "Circular /Prev chain detected at offset {}, stopping xref traversal",
                offset
            );
            break;
        }

        // Determine the actual xref offset, tolerating misalignment from PDF producers.
        let actual_offset = find_actual_xref_offset(reader, offset)?;

        reader.seek(SeekFrom::Start(actual_offset))?;

        // Peek at the first few bytes to determine xref type
        let mut peek_buf = [0u8; 64];
        let bytes_read = reader.read(&mut peek_buf)?;
        reader.seek(SeekFrom::Start(actual_offset))?;

        let peek_str = String::from_utf8_lossy(&peek_buf[..bytes_read]);
        let trimmed = peek_str.trim_start();

        log::debug!(
            "Parsing xref at offset {} (original: {}), peek: {:?} [chain depth: {}]",
            actual_offset,
            offset,
            crate::utils::safe_prefix(&peek_str, 15),
            visited.len()
        );

        // Parse the current xref (either traditional or stream)
        let xref = if trimmed.starts_with("xref") {
            log::debug!("Detected traditional xref at offset {}", actual_offset);
            parse_traditional_xref(reader, actual_offset)?
        } else if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            match parse_xref_stream(reader, actual_offset) {
                Ok(xref) => xref,
                Err(e) => {
                    log::debug!("Failed to parse as xref stream: {}", e);
                    reader.seek(SeekFrom::Start(actual_offset))?;
                    match parse_traditional_xref(reader, actual_offset) {
                        Ok(xref) => xref,
                        Err(trad_err) => {
                            log::debug!("Failed to parse as traditional xref: {}", trad_err);
                            return Err(Error::InvalidPdf(format!(
                                "failed to parse xref (stream attempt: {}, traditional attempt: {})",
                                e, trad_err
                            )));
                        }
                    }
                }
            }
        } else {
            log::debug!(
                "Xref at offset {} starts with unexpected data: {:?}",
                actual_offset,
                crate::utils::safe_prefix(trimmed, 20)
            );
            return Err(Error::InvalidXref);
        };

        // Extract /Prev and /XRefStm pointers before `xref` is moved by the merge.
        let prev_offset = xref
            .trailer()
            .and_then(|t| t.get("Prev"))
            .and_then(|o| o.as_integer())
            .map(|v| v as u64);
        // Hybrid-reference files (§7.5.8.4): a classic trailer may carry
        // /XRefStm pointing to an xref stream that indexes the compressed
        // (object-stream) objects invisible to the classic table. Without this
        // the compressed objects are unreachable and the reader falls back to
        // full-file reconstruction.
        let xrefstm_offset = xref
            .trailer()
            .and_then(|t| t.get("XRefStm"))
            .and_then(|o| o.as_integer())
            .map(|v| v as u64);

        // Merge: most recent xref entries take priority over older ones
        match &mut result_xref {
            Some(result) => result.merge_from(xref),
            None => result_xref = Some(xref),
        }

        // Merge the /XRefStm supplement AFTER the classic table, so the classic
        // entries win for any object listed in both (per §7.5.8.4). Parsed
        // standalone (its own /Prev, if any, duplicates the classic chain we
        // already follow) and best-effort: a malformed supplement is skipped,
        // not fatal.
        if let Some(stm_off) = xrefstm_offset {
            if visited.insert(stm_off) {
                match find_actual_xref_offset(reader, stm_off)
                    .and_then(|actual| parse_xref_stream(reader, actual))
                {
                    Ok(stm_xref) => {
                        log::debug!("Merged /XRefStm supplement at offset {}", stm_off);
                        match &mut result_xref {
                            Some(result) => result.merge_from(stm_xref),
                            None => result_xref = Some(stm_xref),
                        }
                    }
                    Err(e) => {
                        log::debug!("Skipping unparseable /XRefStm at offset {}: {}", stm_off, e)
                    }
                }
            }
        }

        // Follow /Prev chain or stop
        match prev_offset {
            Some(prev) => {
                log::debug!(
                    "Following /Prev pointer to offset {} from xref at offset {}",
                    prev,
                    offset
                );
                offset = prev;
            }
            None => break,
        }
    }

    result_xref.ok_or(Error::InvalidXref)
}

/// Parse a traditional cross-reference table (PDF 1.0-1.4).
///
/// The xref table format is:
fn parse_traditional_xref<R: Read + Seek>(reader: &mut R, offset: u64) -> Result<CrossRefTable> {
    log::debug!("parse_traditional_xref: Starting at offset {}", offset);
    reader.seek(SeekFrom::Start(offset))?;

    // Read only until "trailer" or "startxref" instead of the entire remaining file.
    // For linearized PDFs, the first xref may be near byte 0, and read_to_end would
    // load the entire file (e.g., 375MB) just to parse an 8-entry xref table.
    let (raw, after_trailer) = read_until_trailer(reader).map_err(|e| {
        log::error!("Failed to read xref lines: {}", e);
        Error::InvalidXref
    })?;

    if log::log_enabled!(log::Level::Debug) {
        log::debug!(
            "parse_traditional_xref: Read {} lines",
            lines_of(&raw).count()
        );
    }

    let mut xref = CrossRefTable::new();
    // A malformed subsection can fail long before the end of the buffer.
    // Decode only the lines we actually consume, borrowing valid UTF-8.
    let mut lines = lines_of(&raw).map(xref_text).peekable();

    // Find "xref" keyword, skipping leading whitespace and stray data lines
    // Some PDFs have garbage bytes or comments before the xref keyword
    let mut skipped_lines = 0;
    const MAX_SKIP_LINES: usize = 10;
    for line in lines.by_ref() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue; // Skip empty lines (don't count toward limit)
        }
        if trimmed.starts_with("xref") {
            break; // Found xref keyword
        }
        // Tolerate a few unexpected lines before xref
        skipped_lines += 1;
        if skipped_lines > MAX_SKIP_LINES {
            return Err(Error::InvalidXref);
        }
        log::debug!("Skipping unexpected line before xref: {:?}", trimmed);
    }

    // Parse subsections
    while let Some(line) = lines.next() {
        let trimmed = line.trim();

        // End of xref table
        if trimmed.starts_with("trailer") {
            break;
        }

        // Skip empty lines and comments
        if trimmed.is_empty() || trimmed.starts_with('%') {
            continue;
        }

        // Parse subsection header: "start_obj count"
        let mut parts = trimmed.split_whitespace();
        let (Some(start), Some(count), None) = (parts.next(), parts.next(), parts.next()) else {
            continue; // Skip malformed lines
        };

        let start_obj: u32 = start.parse().map_err(|_| Error::InvalidXref)?;
        let count: u32 = count.parse().map_err(|_| Error::InvalidXref)?;

        // Validate reasonable count to prevent memory exhaustion
        if count > 1_000_000 {
            return Err(Error::InvalidPdf(
                "xref subsection count exceeds limit".to_string(),
            ));
        }

        // Parse entries in this subsection. They are numbered once the
        // whole subsection is read (see `first_number`).
        let mut entries: Vec<XRefEntry> = Vec::new();
        let mut free_head = false;
        let mut i = 0;
        while i < count {
            // Leave an early trailer for the outer loop.
            let Some(line) = lines.next_if(|line| !line.trim_start().starts_with("trailer")) else {
                if lines.peek().is_some() {
                    log::warn!(
                        "Expected {} entries but only found {} before trailer",
                        count,
                        i
                    );
                }
                break;
            };
            let trimmed = line.trim();

            // Skip empty lines (don't increment counter)
            if trimmed.is_empty() {
                continue;
            }

            // Parse entry: "nnnnnnnnnn ggggg f/n"
            // Be flexible with whitespace and format
            let mut parts = trimmed.split_whitespace();
            let (Some(offset), Some(generation), Some(type_flag)) =
                (parts.next(), parts.next(), parts.next())
            else {
                log::warn!(
                    "Malformed xref entry (too few parts) at index {}: {:?}",
                    i,
                    trimmed
                );

                // Still increment counter to maintain object numbering
                // Add a placeholder free entry to maintain object number sequence
                entries.push(XRefEntry::free(0, 65535));
                i += 1;
                continue;
            };

            // Allow extra parts (some PDFs have trailing data)
            if parts.next().is_some() {
                log::debug!(
                    "XRef entry has {} parts (expected 3): {:?}",
                    4 + parts.count(),
                    trimmed
                );
            }

            let offset: u64 = match offset.parse() {
                Ok(v) => v,
                Err(_) => {
                    log::warn!("Failed to parse offset at index {}: {:?}", i, offset);
                    // Add free entry to maintain numbering
                    entries.push(XRefEntry::free(0, 65535));
                    i += 1;
                    continue;
                }
            };

            let generation: u16 = match generation.parse() {
                Ok(v) => v,
                Err(_) => {
                    log::warn!(
                        "Failed to parse generation at index {}: {:?}",
                        i,
                        generation
                    );
                    // Add free entry to maintain numbering
                    entries.push(XRefEntry::free(0, 65535));
                    i += 1;
                    continue;
                }
            };

            // Validate type flag - be flexible with case and truncation
            let type_char = type_flag
                .chars()
                .flat_map(char::to_lowercase)
                .next()
                .unwrap_or('?');

            let in_use = match type_char {
                'n' => true,
                'f' => false,
                _ => {
                    log::warn!(
                        "Invalid type flag at index {}: {:?}, treating as free",
                        i,
                        type_flag
                    );
                    // Treat as free entry instead of skipping
                    false
                }
            };

            free_head |= i == 0 && type_char == 'f' && generation == 65535;
            entries.push(XRefEntry::new(offset, generation, in_use));
            i += 1;
        }
        let first = first_number(reader, start_obj, free_head, &entries);
        for (i, entry) in entries.into_iter().enumerate() {
            // Object numbers end at u32::MAX; a hostile header cannot wrap them.
            let Some(n) = u32::try_from(i).ok().and_then(|i| first.checked_add(i)) else {
                break;
            };
            xref.add_entry(n, entry);
        }
    }

    // Parse the trailer dictionary that follows the "trailer" keyword, so that
    // /Prev and the other entries are available via xref.trailer(). It is read
    // from the file's bytes, as every object is: its strings, the /ID above
    // all, may hold any byte, and the text of the lines above replaces those
    // that are not UTF-8, which changes the key of an encrypted file.
    if let Some(at) = after_trailer {
        let after = &raw[at..];
        // The dictionary starts on the keyword's line or on the next one.
        let eol = after.iter().position(|b| matches!(b, b'\r' | b'\n'));
        for line in [Some(after), eol.map(|i| &after[i..])]
            .into_iter()
            .flatten()
        {
            let blank = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0 | 12);
            let dict = &line[line.iter().position(|b| !blank(b)).unwrap_or(line.len())..];
            if dict.starts_with(b"<<") {
                if let Ok((_, trailer_obj)) = parse_object(dict) {
                    if let Some(dict) = trailer_obj.as_dict() {
                        xref.set_trailer(dict.clone());
                    }
                }
                break;
            }
        }
    }

    Ok(xref)
}

/// The object number of the first entry of a subsection of a classic table.
///
/// Object 0 is always free and has generation 65535: it heads the list of free
/// objects (ISO 32000-1 §7.5.4). Some writers list that entry first but number
/// the subsection from 1, so every entry names the next object; the catalog's
/// entry then leads to the page tree, a page's to its picture. Such a
/// subsection is numbered from 0, but only when the file proves it: more of the
/// object headers at its offsets name the lower numbers than the declared ones.
fn first_number<R: Read + Seek>(
    reader: &mut R,
    declared: u32,
    free_head: bool,
    entries: &[XRefEntry],
) -> u32 {
    if declared != 1 || !free_head {
        return declared;
    }
    // A bound on the work for a hostile table, not a threshold: the vote of
    // the first entries already shows how the writer numbered them.
    const CHECKED: usize = 64;
    let (mut lower, mut stated) = (0usize, 0usize);
    let in_use = entries.iter().zip(0u64..).filter(|(e, _)| e.in_use);
    for (entry, index) in in_use.take(CHECKED) {
        match header_number(reader, entry.offset) {
            Some(n) if n == index => lower += 1,
            Some(n) if n == index + 1 => stated += 1,
            _ => {}
        }
    }
    if lower > stated {
        log::info!("xref subsection numbered from 1 lists object 0 first; numbering it from 0");
        0
    } else {
        declared
    }
}

/// The object number of the indirect object header `N G obj` at `offset`.
fn header_number<R: Read + Seek>(reader: &mut R, offset: u64) -> Option<u64> {
    reader.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = [0u8; 40];
    let n = reader.read(&mut buf).ok()?;
    let mut fields = buf[..n]
        .split(u8::is_ascii_whitespace)
        .filter(|f| !f.is_empty());
    let number = fields.next()?;
    let generation = fields.next()?;
    let keyword = fields.next()?;
    let digits = |f: &[u8]| !f.is_empty() && f.len() <= 10 && f.iter().all(u8::is_ascii_digit);
    if !digits(number) || !digits(generation) || !keyword.starts_with(b"obj") {
        return None;
    }
    std::str::from_utf8(number).ok()?.parse().ok()
}

/// Parse a cross-reference stream (PDF 1.5+).
///
/// Cross-reference streams are stream objects with `/Type /XRef` that contain
/// binary encoded xref data. They replace traditional xref tables in modern PDFs.
///
/// The stream dictionary contains:
/// - `/W [w1 w2 w3]` - Field widths in bytes
/// - `/Size` - Total number of entries
/// - `/Index [start1 count1 start2 count2...]` - Optional subsection ranges
///
/// Each entry consists of 3 fields:
/// - Field 1: Entry type (0=free, 1=uncompressed, 2=compressed)
/// - Field 2: Offset (type 1) or stream object number (type 2)
/// - Field 3: Generation (type 1) or index within stream (type 2)
fn parse_xref_stream<R: Read + Seek>(reader: &mut R, offset: u64) -> Result<CrossRefTable> {
    use crate::lexer::token;

    reader.seek(SeekFrom::Start(offset))?;

    // Read a bounded amount of data for the xref stream object.
    // We avoid read_to_end because for linearized PDFs the first xref may be
    // near the start of the file, and reading to end would load the entire file.
    //
    // Strategy: read an initial 256KB chunk, then check /Length to see if we
    // need more. Most xref streams are <64KB.
    let file_len = reader.seek(SeekFrom::End(0))?;
    reader.seek(SeekFrom::Start(offset))?;

    let remaining = (file_len - offset) as usize;
    let initial_read = remaining.min(256 * 1024);
    let mut content = vec![0u8; initial_read];
    let bytes_read = reader.read(&mut content)?;
    content.truncate(bytes_read);

    // Check if we need more data based on /Length or endobj presence
    let needs_more = if let Some(length_val) = find_stream_length(&content) {
        let stream_kw_pos = content.windows(6).position(|w| w == b"stream").unwrap_or(0);
        let needed = stream_kw_pos + 20 + length_val + 30;
        if needed > bytes_read {
            Some(needed)
        } else {
            None
        }
    } else if content.windows(6).any(|w| w == b"endobj") {
        None
    } else {
        // No /Length and no endobj in 256KB — read more (capped at 16MB)
        Some(remaining.min(16 * 1024 * 1024))
    };

    if let Some(needed) = needs_more {
        let total = needed.min(remaining);
        reader.seek(SeekFrom::Start(offset))?;
        content = vec![0u8; total];
        let mut total_read = 0;
        while total_read < total {
            let n = reader.read(&mut content[total_read..])?;
            if n == 0 {
                break;
            }
            total_read += n;
        }
        content.truncate(total_read);
    }

    // Parse the indirect object wrapper: "obj_num gen obj"
    let input = &content[..];

    // Skip object number
    let (rest, _obj_num_token) = token(input)
        .map_err(|e| Error::InvalidPdf(format!("failed to parse xref object number: {}", e)))?;

    // Skip generation number
    let (rest, _gen_token) = token(rest)
        .map_err(|e| Error::InvalidPdf(format!("failed to parse xref generation: {}", e)))?;

    // Skip 'obj' keyword
    let (rest, obj_keyword_token) = token(rest)
        .map_err(|e| Error::InvalidPdf(format!("failed to parse 'obj' keyword: {}", e)))?;

    // Verify it's actually the obj keyword
    if !matches!(obj_keyword_token, crate::lexer::Token::ObjStart) {
        return Err(Error::InvalidPdf(
            "expected 'obj' keyword in xref stream".to_string(),
        ));
    }

    // Now parse the actual object (should be a stream)
    let parse_result = parse_object(rest)
        .map_err(|e| Error::InvalidPdf(format!("failed to parse xref stream object: {}", e)))?;

    // Extract the Object from the IResult tuple (remaining_input, parsed_object)
    let (_remaining, obj) = parse_result;

    // Extract the stream dict and data
    let (stream_dict, stream_data) = match obj {
        Object::Stream { dict, data } => (dict, data),
        _ => {
            return Err(Error::InvalidPdf(
                "xref stream is not a stream object".to_string(),
            ))
        }
    };

    // Verify this is an xref stream
    if let Some(type_obj) = stream_dict.get("Type") {
        if let Some(type_name) = type_obj.as_name() {
            if type_name != "XRef" {
                return Err(Error::InvalidPdf(format!(
                    "expected /Type /XRef, got /Type /{}",
                    type_name
                )));
            }
        }
    }

    // Get field widths
    let w_array = stream_dict
        .get("W")
        .and_then(|o| o.as_array())
        .ok_or_else(|| Error::InvalidPdf("missing /W array in xref stream".to_string()))?;

    if w_array.len() != 3 {
        return Err(Error::InvalidPdf("invalid /W array length".to_string()));
    }

    // A negative or absurd width is damage. Report it like any other broken
    // table, so that the caller rebuilds the table from the objects.
    let width = |i: usize| {
        w_array[i]
            .as_integer()
            .and_then(|w| u32::try_from(w).ok())
            .map(|w| w as usize)
            .ok_or_else(|| Error::InvalidPdf(format!("invalid /W[{i}]")))
    };
    let (w1, w2, w3) = (width(0)?, width(1)?, width(2)?);

    let entry_size = w1 + w2 + w3;
    if entry_size == 0 {
        return Err(Error::InvalidPdf("xref stream entry size is 0".to_string()));
    }

    // Get size
    let size = stream_dict
        .get("Size")
        .and_then(|o| o.as_integer())
        .ok_or_else(|| Error::InvalidPdf("missing /Size in xref stream".to_string()))?
        as u32;

    // Get index array (or default to [0 Size])
    let index_ranges = if let Some(index_obj) = stream_dict.get("Index") {
        let index_array = index_obj
            .as_array()
            .ok_or_else(|| Error::InvalidPdf("invalid /Index".to_string()))?;

        if index_array.len() % 2 != 0 {
            return Err(Error::InvalidPdf(
                "xref stream /Index array has odd length".to_string(),
            ));
        }
        let mut ranges = Vec::new();
        for i in (0..index_array.len()).step_by(2) {
            let start = index_array[i]
                .as_integer()
                .ok_or_else(|| Error::InvalidPdf("invalid index start".to_string()))?
                as u32;
            let count = index_array[i + 1]
                .as_integer()
                .ok_or_else(|| Error::InvalidPdf("invalid index count".to_string()))?
                as u32;
            ranges.push((start, count));
        }
        ranges
    } else {
        vec![(0, size)]
    };

    // Extract decode parameters if present
    let decode_params = if let Some(decode_params_obj) = stream_dict.get("DecodeParms") {
        extract_decode_params(decode_params_obj)?
    } else {
        None
    };

    // Decode the stream data
    let decoded_data = if let Some(filter_obj) = stream_dict.get("Filter") {
        let filter_name = match filter_obj {
            Object::Name(name) => name.clone(),
            Object::Array(arr) => {
                // Multiple filters - use first one for now (or chain them)
                if let Some(Object::Name(name)) = arr.first() {
                    name.clone()
                } else {
                    return Err(Error::InvalidPdf("invalid filter array".to_string()));
                }
            }
            _ => {
                return Err(Error::InvalidPdf(
                    "invalid /Filter in xref stream".to_string(),
                ))
            }
        };

        crate::decoders::decode_stream_with_params(
            &stream_data,
            &[filter_name],
            decode_params.as_ref(),
        )?
    } else {
        stream_data.to_vec()
    };

    // Parse the binary xref data
    let mut xref = CrossRefTable::new();
    let mut data_pos = 0;

    for (start_obj, count) in index_ranges {
        for i in 0..count {
            if data_pos + entry_size > decoded_data.len() {
                return Err(Error::InvalidPdf("truncated xref stream data".to_string()));
            }

            let entry_data = &decoded_data[data_pos..data_pos + entry_size];
            data_pos += entry_size;

            // Read field 1 (type)
            let entry_type = if w1 > 0 {
                read_int(&entry_data[0..w1])
            } else {
                1 // Default to type 1 if width is 0
            };

            // Read field 2
            let field2 = read_int(&entry_data[w1..w1 + w2]);

            // Read field 3
            let field3 = read_int(&entry_data[w1 + w2..w1 + w2 + w3]);

            let entry = match entry_type {
                0 => {
                    // Type 0: Free object
                    XRefEntry::free(field2, field3 as u16)
                }
                1 => {
                    // Type 1: Uncompressed object at byte offset
                    XRefEntry::uncompressed(field2, field3 as u16)
                }
                2 => {
                    // Type 2: Compressed object in object stream
                    XRefEntry::compressed(field2, field3 as u16)
                }
                _ => {
                    return Err(Error::InvalidPdf(format!(
                        "invalid xref entry type: {}",
                        entry_type
                    )));
                }
            };

            xref.add_entry(start_obj + i, entry);
        }
    }

    // For xref streams, the stream dictionary serves as the trailer
    xref.set_trailer(stream_dict);

    Ok(xref)
}

/// Extract decode parameters from a DecodeParms object.
///
/// DecodeParms can be either a dictionary or an array of dictionaries.
/// For simplicity, we only extract from the first dictionary if it's an array.
fn extract_decode_params(
    decode_params_obj: &Object,
) -> Result<Option<crate::decoders::DecodeParams>> {
    let dict = match decode_params_obj {
        Object::Dictionary(d) => d,
        Object::Array(arr) => {
            // For array of params, use first one
            if let Some(Object::Dictionary(d)) = arr.first() {
                d
            } else {
                return Ok(None);
            }
        }
        _ => return Ok(None),
    };

    let predictor = dict
        .get("Predictor")
        .and_then(|o| o.as_integer())
        .unwrap_or(1);

    let columns = dict
        .get("Columns")
        .and_then(|o| o.as_integer())
        .unwrap_or(1) as usize;

    let colors = dict.get("Colors").and_then(|o| o.as_integer()).unwrap_or(1) as usize;

    let bits_per_component = dict
        .get("BitsPerComponent")
        .and_then(|o| o.as_integer())
        .unwrap_or(8) as usize;

    Ok(Some(crate::decoders::DecodeParams {
        predictor,
        columns,
        colors,
        bits_per_component,
    }))
}

/// Read an integer from a byte slice (big-endian).
fn read_int(bytes: &[u8]) -> u64 {
    let mut result: u64 = 0;
    for &byte in bytes {
        result = (result << 8) | (byte as u64);
    }
    result
}

/// The lines of some bytes, each when it is asked for. A line ends with LF, CR LF or CR.
fn lines_of(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = bytes;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let (line, tail) = rest.split_at(memchr2(b'\r', b'\n', rest).unwrap_or(rest.len()));
        let tail = tail.strip_prefix(b"\r\n").or_else(|| tail.get(1..));
        rest = tail.unwrap_or_default();
        Some(line)
    })
}

#[cfg(test)]
thread_local! {
    static TEXT_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SEARCH_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn xref_text(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    #[cfg(test)]
    TEXT_BYTES.set(TEXT_BYTES.get() + bytes.len());
    String::from_utf8_lossy(bytes)
}

/// Split a string into lines, handling all PDF line ending styles (LF, CRLF, CR).
///
/// Standard .lines() only handles LF and CRLF, but some PDFs use
/// standalone CR (Mac-style line endings). This function handles all three.
#[cfg(test)]
fn split_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current_line = String::new();

    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        match chars[i] {
            '\r' => {
                // Check if next is \n (CRLF)
                if i + 1 < chars.len() && chars[i + 1] == '\n' {
                    // CRLF
                    lines.push(current_line.clone());
                    current_line.clear();
                    i += 2;
                } else {
                    // Just CR
                    lines.push(current_line.clone());
                    current_line.clear();
                    i += 1;
                }
            }
            '\n' => {
                // LF
                lines.push(current_line.clone());
                current_line.clear();
                i += 1;
            }
            ch => {
                current_line.push(ch);
                i += 1;
            }
        }
    }

    // Don't forget the last line if it doesn't end with a line ending
    if !current_line.is_empty() {
        lines.push(current_line);
    }

    lines
}

/// Read the xref and trailer bytes, retaining the position just after the
/// first raw "trailer" marker, even if its dictionary is incomplete.
///
/// This avoids `read_to_end` which would read the entire remaining file for
/// linearized PDFs where the first xref is near byte 0. Instead, we read in
/// chunks and search for the "trailer" keyword in raw bytes, which correctly
/// handles all line ending styles (CR, LF, CRLF).
fn read_until_trailer<R: Read + Seek>(reader: &mut R) -> std::io::Result<(Vec<u8>, Option<usize>)> {
    // Read in chunks until we find "trailer" keyword followed by a dict,
    // followed by "startxref" or ">>" closing the dict.
    // Most xref tables are <1MB. We cap at 32MB to prevent runaway reads.
    const CHUNK_SIZE: usize = 256 * 1024;
    const MAX_TOTAL: usize = 32 * 1024 * 1024;

    let mut data = Vec::with_capacity(CHUNK_SIZE);
    let mut total_read = 0usize;
    let mut after_trailer = None;
    let mut after_dict = None;

    loop {
        let prev_len = data.len();
        data.resize(prev_len + CHUNK_SIZE, 0);
        let n = reader.read(&mut data[prev_len..])?;
        data.truncate(prev_len + n);
        total_read += n;

        if n == 0 {
            break; // EOF
        }

        // A new match can start in the previous chunk only if it spans the
        // boundary. Keep the first match for each marker across short reads.
        let marker_end = |from: usize, marker: &[u8]| {
            let start = from.max(prev_len.saturating_sub(marker.len() - 1));
            find_bytes(&data[start..], marker).map(|pos| start + pos + marker.len())
        };
        after_trailer = after_trailer.or_else(|| marker_end(0, b"trailer"));
        after_dict = after_dict.or_else(|| marker_end(after_trailer?, b">>"));
        if let Some(end) = after_dict {
            let tail = &data[end..];
            if tail.len() > 20 || find_bytes(tail, b"startxref").is_some() {
                data.truncate(end + 50.min(tail.len()));
                return Ok((data, after_trailer));
            }
        }

        if total_read >= MAX_TOTAL {
            break;
        }
    }

    log::warn!(
        "Could not find trailer end marker within {}MB of xref",
        total_read / (1024 * 1024)
    );
    Ok((data, after_trailer))
}

/// Find the position of a byte pattern in a byte slice.
fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    #[cfg(test)]
    SEARCH_BYTES.set(SEARCH_BYTES.get() + haystack.len());
    memmem::find(haystack, needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn invalid_subsection_only_decodes_the_prefix() {
        let header = b"xref\r\nbad 42\r";
        let mut data = header.to_vec();
        data.extend(b"0000000010 00000 n \n".repeat(8192));
        data.extend_from_slice(b"trailer\n<< /Size 3 >>\nstartxref\n0\n%%EOF");
        TEXT_BYTES.set(0);
        let result = parse_traditional_xref(&mut Cursor::new(data), 0);
        assert!(matches!(result, Err(Error::InvalidXref)));
        let bytes = TEXT_BYTES.get();
        assert!(
            bytes <= header.len(),
            "decoded {bytes} bytes before rejecting the header"
        );
    }

    #[test]
    fn trailer_search_does_not_rescan_earlier_chunks() {
        let mut data = b"xref\n0 1\n0000000000 65535 f\n%".to_vec();
        data.resize(2 * 1024 * 1024 - 3, b'x');
        data.extend_from_slice(b"\ntrailer\r<< /Size 1 >>\nstartxref\n0\n%%EOF");
        SEARCH_BYTES.set(0);
        let table = parse_traditional_xref(&mut Cursor::new(&data), 0).unwrap();
        assert_eq!(table.get(0), Some(&XRefEntry::free(0, 65535)));
        assert_eq!(table.trailer().unwrap()["Size"].as_integer(), Some(1));
        let bytes = SEARCH_BYTES.get();
        assert!(
            bytes <= data.len() * 2,
            "searched {bytes} bytes for {} input bytes",
            data.len()
        );
    }

    #[test]
    fn mixed_lines_keep_bad_slots_and_raw_trailer_bytes() {
        let data = [
            &b"\xff\r\nxref\r% note\nignored three fields\r\n"[..],
            "\u{2003}+7\u{a0}7\r\n\n12\u{2003}7 Nextra more fields\r".as_bytes(),
            b"short\nbad 3 n\r\n4 99999 n\n2 12 \xff\r3 9 Free\n",
            b"  trailer\r\n<< /Note (\x80\xff) >>\nstartxref\n0\n%%EOF",
        ]
        .concat();
        let table = parse_traditional_xref(&mut Cursor::new(data), 0).unwrap();
        assert_eq!(table.len(), 6);
        assert_eq!(table.get(7), Some(&XRefEntry::uncompressed(12, 7)));
        for n in 8..=10 {
            assert_eq!(table.get(n), Some(&XRefEntry::free(0, 65535)));
        }
        assert_eq!(table.get(11), Some(&XRefEntry::free(2, 12)));
        assert_eq!(table.get(12), Some(&XRefEntry::free(3, 9)));
        assert_eq!(
            table.trailer().unwrap()["Note"].as_string(),
            Some(&b"\x80\xff"[..])
        );
    }

    #[test]
    fn trailer_boundaries_keep_the_first_close_and_the_same_tail() {
        let tail = b"\ntrailer\n<< /A << /Size 1 >> >>\nstartxref\n0\n%%EOF\n";
        for split in 1..tail.len() {
            let mut data = vec![b' '; 256 * 1024 - split];
            let before = data.len();
            data.extend_from_slice(tail);
            data.extend_from_slice(&[b'x'; 100]);
            let mut reader = Cursor::new(&data);
            let (raw, after_trailer) = read_until_trailer(&mut reader).unwrap();
            let end = before + b"\ntrailer\n<< /A << /Size 1 >>".len();
            let stop = if split >= b"\ntrailer\n<< /A << /Size 1 >> >>\nstartxref".len() {
                before + split
            } else {
                data.len()
            };
            assert_eq!(reader.position(), stop as u64);
            assert_eq!(raw, data[..stop.min(end + 50)]);
            assert_eq!(after_trailer, Some(before + b"\ntrailer".len()));
        }
    }

    #[test]
    fn the_offset_has_a_line_of_its_own() {
        let offset = |tail: &[u8]| {
            let file = [b"%PDF-1.4\n", tail].concat();
            find_xref_offset(&mut Cursor::new(file)).ok()
        };
        assert_eq!(offset(b"startxref\r189\r%%EOF"), Some(189));
        assert_eq!(offset(b"startxref\r\n189\0\0\0\n%%EOF\n\0\0"), Some(189));
        assert_eq!(offset(b"startxref\xff\n7 0\n\n 189 \n12\n"), Some(189));
        assert_eq!(offset(b"startxref\n1\nstartxref\n189"), Some(189));
        assert_eq!(offset(b"startxref\n12 0 obj\n"), None);
    }

    #[test]
    fn lines_end_with_each_of_three_signs() {
        let parts = ["", "a", "\r", "\n", "\r\n", "b c"];
        for number in 0..parts.len().pow(5) {
            let part = |place| parts[number / parts.len().pow(place) % parts.len()];
            let text: String = (0..5).map(part).collect();
            let lines = lines_of(text.as_bytes()).map(|line| String::from_utf8_lossy(line));
            assert!(lines.eq(split_lines(&text)), "{text:?}");
        }
    }
}
