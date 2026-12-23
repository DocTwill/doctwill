// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! ToUnicode CMap parser with optimized state machine and binary search.
//!
//! CMap (Character Map) streams define the mapping from character codes
//! to Unicode characters. This is essential for text extraction when fonts
//! use custom encodings.
//!
//! Phase 4, Task 4.4
//! Phase 4.1: Advanced CMap Directives support
//!   - beginnotdefrange sections (fallback for unmapped characters)
//!   - Escape sequences for special characters (space, tab, newline, etc.)
//!   - Flexible whitespace in CMap syntax
//!
//! Phase 5.2: Global CMap Caching System
//!   - Global cache prevents re-parsing of identical CMaps across fonts
//!   - Reference counting with `Arc<CMap>` for efficient sharing
//!   - Cache keyed by stream hash for fast lookup
//!   - Thread-safe design using Mutex and Arc
//!
//! Phase 5.3: Optimized CMap Parsing
//!   - State machine parser replacing regex-based approach
//!   - Binary search for O(log n) range lookups
//!   - Support for 100k+ entry CMaps
//!   - 20-40% faster parsing performance

use crate::cache::MutexExt;
use crate::error::Result;
use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

/// A range entry for efficient binary search lookups.
///
/// Stores start and end character codes with the corresponding target Unicode.
/// Used for fast O(log n) range lookups in large CMaps.
#[derive(Clone, Debug)]
struct RangeEntry {
    start: u32,
    end: u32,
    target: u32,
}

/// Codes from this number on whose characters follow each other as well are one
/// entry instead of a text for each.
const MIN_RUN: usize = 256;

impl RangeEntry {
    fn len(&self) -> usize {
        (self.end - self.start) as usize + 1
    }

    /// Each code with its character, without the halves of a pair (U+D800 to
    /// U+DFFF), which are none.
    fn texts(&self) -> impl Iterator<Item = (u32, char)> + '_ {
        (self.start..=self.end).filter_map(|code| {
            let character = self.target.wrapping_add(code - self.start);
            Some((code, char::from_u32(character)?))
        })
    }

    /// The code that stands for this character.
    fn code(&self, character: char) -> Option<u32> {
        let at = u32::from(character).checked_sub(self.target)?;
        (at <= self.end - self.start).then(|| self.start + at)
    }
}

/// A character map from character codes to Unicode strings.
///
/// Optimized storage for efficient lookups:
/// - `chars`: HashMap for individual bfchar mappings (direct lookup O(1))
/// - `ranges`: Sorted Vec of range entries for binary search (O(log n))
/// - `notdef_ranges`: Sorted Vec for fallback mappings
/// - `code_width`: Maximum code width in bytes (1 or 2), from `begincodespacerange`
///
/// Keys are character codes (typically 1-4 bytes), values are Unicode strings.
/// We use u32 to support multi-byte character codes found in CID fonts.
#[derive(Clone, Debug)]
pub struct CMap {
    /// Individual character mappings from bfchar sections
    chars: crate::NumberMap<u32, String>,
    /// In a mixed-width codespace, keep short sources independent of
    /// the two-byte sources containing a leading zero (ISO 32000-1 §9.7.5).
    short: Option<HashMap<u8, String>>,
    /// Some producers give a complete word to one glyph and write <>
    /// for each continuation. This alone does not change normal lookup.
    pub(crate) empty_sources: std::collections::HashSet<(u32, usize)>,
    /// Range mappings for O(log n) binary search lookups
    ranges: Vec<RangeEntry>,
    /// Undefined range fallbacks for unmapped codes
    notdef_ranges: Vec<RangeEntry>,
    /// Maximum character code width in bytes, derived from `begincodespacerange`.
    ///
    /// - `1` (default) means single-byte codes (standard simple fonts).
    /// - `2` means two-byte codes (CJK composite fonts, Identity-H CMaps).
    ///
    /// Set during parsing if any codespace entry has a 2-byte (4-hex-digit) hex string.
    /// Used by the text extractor to decide whether to read 1 or 2 bytes per character
    /// from the PDF content stream (§9.7.5 "CMaps").
    pub code_width: u8,
    /// Writing mode declared by the CMap stream via `/WMode 0 def` or `/WMode 1 def`.
    ///
    /// - `0` (default): horizontal writing — per-glyph advance is along the x-axis.
    /// - `1`: vertical writing — per-glyph advance is along the y-axis and the
    ///   per-CID vertical-origin offset `(v_x, v_y)` shifts the glyph from its
    ///   horizontal origin to its vertical origin before painting.
    ///
    /// Populated by `parse_tounicode_cmap` when the CMap source contains a
    /// `/WMode <int> def` directive (ISO 32000-1:2008 §9.7.5.4 / Adobe CMap and
    /// CIDFont Files Specification §7.2). Predefined PDF CMaps whose names end
    /// in `-V` (Identity-V, UniJIS-UTF16-V, UniGB-UTF16-V, UniCNS-UTF16-V,
    /// UniKS-UTF16-V) and the bare legacy `V` are detected separately on
    /// `FontInfo` from the encoding name; this field is the authoritative
    /// signal for *embedded* CMap streams which may carry `/WMode 1` even when
    /// their `/CMapName` does not advertise a `-V` suffix.
    pub wmode: u8,
}

impl CMap {
    /// Unicode string for a character code.
    ///
    /// 1. `chars` (bfchar + non-contiguous bfrange entries) — O(1), borrowed.
    /// 2. `ranges` (compressed contiguous bfranges) — O(log n) binary search;
    ///    the value is computed (`target + (code - start)`), so owned.
    /// 3. `notdef_ranges` fallback.
    ///
    /// `chars` is checked first and holds the document-order-correct value for
    /// any code a later `bfchar` redefined (§9.10.3); `ranges` only holds
    /// runs that were contiguous in the final `chars` state.
    pub fn get(&self, code: &u32) -> Option<std::borrow::Cow<'_, str>> {
        if let Some(s) = self.chars.get(code) {
            return Some(std::borrow::Cow::Borrowed(s));
        }

        if let Ok(pos) = self.ranges.binary_search_by(|r| {
            if r.end < *code {
                std::cmp::Ordering::Less
            } else if r.start > *code {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        }) {
            let r = &self.ranges[pos];
            let cp = r.target.wrapping_add(*code - r.start);
            if let Some(ch) = char::from_u32(cp) {
                return Some(std::borrow::Cow::Owned(ch.to_string()));
            }
        }

        for range in &self.notdef_ranges {
            if range.start <= *code && *code <= range.end {
                if let Some(s) = self.chars.get(&range.target) {
                    return Some(std::borrow::Cow::Borrowed(s));
                }
            }
        }

        None
    }

    /// Added by DocTwill: the codes that stand for one code of a font of signs each,
    /// U+F020 to U+F0FF.
    pub(super) fn sign_codes(&self) -> impl Iterator<Item = (u32, char)> + '_ {
        let listed = self.chars.iter().filter_map(|(code, text)| {
            let mut chars = text.chars();
            let sign = chars.next().filter(|c| super::symbol_fonts::is_code(*c))?;
            chars.next().is_none().then_some((*code, sign))
        });
        let runs = self.ranges.iter().flat_map(|run| {
            let last = run.target.saturating_add(run.end - run.start);
            let signs = run.target.max(0xF020)..=last.min(0xF0FF);
            signs.filter_map(|sign| Some((run.start + (sign - run.target), char::from_u32(sign)?)))
        });
        listed.chain(runs)
    }

    /// Added by DocTwill: whether a text of the table has such a character. Of a run of codes only the ends are asked.
    pub(super) fn has(&self, is_such: impl Fn(char) -> bool) -> bool {
        let ends = |run: &RangeEntry| [run.target, run.target.saturating_add(run.end - run.start)];
        let runs = self.ranges.iter().flat_map(ends);
        let mut runs = runs.filter_map(char::from_u32);
        self.chars.values().any(|text| text.contains(&is_such)) || runs.any(&is_such)
    }

    /// The codes that stand for this character alone.
    pub(crate) fn codes(&self, character: char) -> impl Iterator<Item = u32> + '_ {
        let chars = self.chars.iter();
        let chars = chars.filter(move |(_, text)| text.chars().eq([character]));
        let ranged = self.ranges.iter();
        let ranged = ranged.filter_map(move |range| range.code(character));
        chars
            .map(|(code, _)| *code)
            .chain(ranged.filter(|code| !self.chars.contains_key(code)))
    }

    pub(crate) fn mixed_widths(&self) -> bool {
        self.short.is_some()
    }

    pub fn get_with_width(&self, code: u32, width: usize) -> Option<std::borrow::Cow<'_, str>> {
        if width == 0 {
            if let (Some(short), Ok(key)) = (&self.short, u8::try_from(code)) {
                if let Some(s) = short.get(&key) {
                    return self
                        .get(&code)
                        .is_none()
                        .then_some(std::borrow::Cow::Borrowed(s.as_str()));
                }
            }
        }
        if width == 1 {
            if let Some(short) = &self.short {
                return short
                    .get(&u8::try_from(code).ok()?)
                    .map(|s| std::borrow::Cow::Borrowed(s.as_str()));
            }
        }
        self.get(&code)
    }

    fn put(&mut self, code: u32, width: usize, text: String) {
        if text.is_empty() {
            if self.get_with_width(code, width).is_none() {
                self.empty_sources.insert((code, width));
            }
            return;
        }
        if !self.empty_sources.is_empty() {
            self.empty_sources.remove(&(code, width));
        }
        if width == 1 {
            if let (Some(short), Ok(key)) = (&mut self.short, u8::try_from(code)) {
                short.insert(key, text);
                return;
            }
        }
        self.insert(code, text);
    }

    /// Modified by DocTwill: a long run of codes stays one entry. The map of a
    /// font that holds all of Unicode would else be 65,536 texts for a moment,
    /// only to become a range again at the end.
    fn put_run(&mut self, run: RangeEntry, width: usize) {
        let last = run.target.checked_add(run.end - run.start);
        let Some(last) = last.filter(|_| width != 1 && run.len() >= MIN_RUN) else {
            for (code, character) in run.texts() {
                self.put(code, width, character.to_string());
            }
            return;
        };
        for (low, high) in [(0, 0xD7FF), (0xE000, 0x10FFFF)] {
            let (low, high) = (run.target.max(low), last.min(high));
            if low > high {
                continue;
            }
            let run = RangeEntry {
                start: run.start + (low - run.target),
                end: run.start + (high - run.target),
                target: low,
            };
            let codes = run.start..=run.end;
            // Go through the shorter of the two.
            if self.empty_sources.capacity() <= run.len() {
                self.empty_sources
                    .retain(|(code, of)| *of != width || !codes.contains(code));
            } else {
                for code in codes {
                    self.empty_sources.remove(&(code, width));
                }
            }
            self.lay(run);
        }
    }

    /// Put a run over all that its codes meant before.
    fn lay(&mut self, run: RangeEntry) {
        let codes = run.start..=run.end;
        if self.chars.capacity() <= run.len() {
            self.chars.retain(|code, _| !codes.contains(code));
        } else {
            for code in codes {
                self.chars.remove(&code);
            }
        }
        // Nearly every map gives its codes in ascending order.
        match self.ranges.last_mut() {
            Some(last) if last.end >= run.start => {}
            Some(last)
                if last.end + 1 == run.start
                    && last.target + (run.start - last.start) == run.target =>
            {
                last.end = run.end;
                return;
            }
            _ => {
                self.ranges.push(run);
                return;
            }
        }
        let from = self.ranges.partition_point(|r| r.end < run.start);
        let to = self.ranges.partition_point(|r| r.start <= run.end);
        let covered = &self.ranges[from..to];
        let left = covered.first().filter(|r| r.start < run.start);
        let left = left.map(|r| RangeEntry {
            end: run.start - 1,
            ..r.clone()
        });
        let right = covered.last().filter(|r| r.end > run.end);
        let right = right.map(|r| RangeEntry {
            start: run.end + 1,
            end: r.end,
            target: r.target + (run.end + 1 - r.start),
        });
        let entries = left.into_iter().chain([run]).chain(right);
        self.ranges.splice(from..to, entries);
    }

    /// The characters of the ranges, without those of codes that have a text of
    /// their own.
    fn in_ranges(&self) -> impl Iterator<Item = (u32, char)> + '_ {
        let texts = self.ranges.iter().flat_map(RangeEntry::texts);
        texts.filter(|(code, _)| !self.chars.contains_key(code))
    }

    /// Some programs name a glyph by the last of its characters. In a font
    /// with one glyph for both, as Segoe UI, the parentheses then become the
    /// ornate ones of Arabic. Beside letters of other scripts they are plain.
    fn plain_parentheses(&mut self) {
        let texts = || {
            self.chars
                .values()
                .chain(self.short.iter().flat_map(HashMap::values))
        };
        let ornate = [('\u{fd3e}', "("), ('\u{fd3f}', ")")];
        let ranges = self.ranges.iter();
        let ranged: Vec<(u32, &str)> = ranges
            .flat_map(|range| ornate.map(|(sign, plain)| Some((range.code(sign)?, plain))))
            .flatten()
            .filter(|(code, _)| !self.chars.contains_key(code))
            .collect();
        if ranged.is_empty()
            && !texts().any(|text| matches!(text.as_str(), "\u{fd3e}" | "\u{fd3f}"))
        {
            return;
        }
        let letters = || {
            texts()
                .flat_map(|text| text.chars())
                .chain(self.in_ranges().map(|(_, c)| c))
                .filter(|c| c.is_alphabetic())
        };
        if letters().next().is_none() || letters().any(crate::text::bidi::rtl_letter) {
            return;
        }
        let short = self.short.iter_mut().flat_map(HashMap::values_mut);
        for text in self.chars.values_mut().chain(short) {
            match text.as_str() {
                "\u{fd3e}" => *text = "(".into(),
                "\u{fd3f}" => *text = ")".into(),
                _ => {}
            }
        }
        for (code, plain) in ranged {
            self.insert(code, plain.into());
        }
    }

    /// Collapse long contiguous runs in `chars` into `ranges`, cutting the
    /// persistent memory of maps that name each code by itself (shared via
    /// `Arc` in the global cache).
    ///
    /// Operates on the *final* `chars` state, so any code a later definition
    /// redefined already holds the document-order-correct value (§9.10.3)
    /// — compressing it cannot change semantics. A run is collapsed only when
    /// both the code and its single-char codepoint are contiguous and the run
    /// is long enough to be worth it; multi-char (ligature) values and
    /// notdef-range targets are left in `chars`.
    fn compress_sequential_ranges(&mut self) {
        let notdef_targets: std::collections::HashSet<u32> =
            self.notdef_ranges.iter().map(|r| r.target).collect();

        // (code, codepoint) for single-char entries, sorted by code.
        let mut singles: Vec<(u32, u32)> = self
            .chars
            .iter()
            .filter(|(c, _)| !notdef_targets.contains(c))
            .filter_map(|(&c, s)| {
                let mut it = s.chars();
                match (it.next(), it.next()) {
                    (Some(ch), None) => Some((c, ch as u32)),
                    _ => None,
                }
            })
            .collect();
        if singles.len() < MIN_RUN {
            return;
        }
        singles.sort_unstable_by_key(|&(c, _)| c);

        let mut i = 0;
        while i < singles.len() {
            let mut j = i;
            while j + 1 < singles.len()
                && singles[j + 1].0 == singles[j].0 + 1
                && singles[j + 1].1 == singles[j].1 + 1
            {
                j += 1;
            }
            if j - i + 1 >= MIN_RUN {
                self.lay(RangeEntry {
                    start: singles[i].0,
                    end: singles[j].0,
                    target: singles[i].1,
                });
            }
            i = j + 1;
        }
    }

    /// Check if the CMap is empty.
    pub fn is_empty(&self) -> bool {
        self.short.as_ref().is_none_or(HashMap::is_empty)
            && self.chars.is_empty()
            && self.ranges.is_empty()
            && self.notdef_ranges.is_empty()
    }

    /// Get the number of mappings.
    pub fn len(&self) -> usize {
        self.short.as_ref().map_or(0, HashMap::len)
            + self.chars.len()
            + self.ranges.len()
            + self.notdef_ranges.len()
    }

    /// Create a new empty CMap.
    fn new() -> Self {
        CMap {
            chars: Default::default(),
            short: None,
            empty_sources: Default::default(),
            ranges: Vec::new(),
            notdef_ranges: Vec::new(),
            code_width: 1,
            wmode: 0,
        }
    }

    /// Insert individual character mapping.
    fn insert(&mut self, code: u32, unicode: String) {
        self.chars.insert(code, unicode);
    }
}

/// Key for indexing into the global CMap cache.
///
/// CMap streams are cached by the hash of their raw bytes.
/// This allows identical CMaps (even with different object IDs) to share
/// a single parsed instance, reducing memory usage and parsing overhead
/// in documents with repeated font definitions.
///
/// # Why Stream Hash?
/// - Deterministic: Same stream content = same hash
/// - Fast: O(n) to compute, O(1) to lookup
/// - Reliable: Collisions extremely unlikely for real PDFs
/// - Flexible: Doesn't require PDF object metadata
#[derive(Hash, Eq, PartialEq, Clone, Copy, Debug)]
pub struct CMapKey(u64);

/// Compute a hash of the raw CMap stream bytes.
///
/// Uses the platform's default hasher (SipHash by default).
/// The hash is used as the key in the global CMap cache.
fn compute_stream_hash(data: &[u8]) -> CMapKey {
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    CMapKey(hasher.finish())
}

// Global CMap cache for deduplicating parsed CMaps.
//
// Design:
// - Maps from stream hash to Arc<CMap> (reference-counted parsed CMap)
// - Arc allows efficient sharing without cloning
// - Mutex ensures thread-safe access
// - Bounded at MAX_CMAP_CACHE_ENTRIES with LRU-style eviction (`get` promotes hot entries)
//
// Usage:
// When a LazyCMap is first accessed, it checks this cache before parsing.
// If the same stream bytes appear in multiple fonts, only one CMap is
// parsed and shared via Arc reference counting.
//
// Thread Safety:
// Multiple threads can safely:
// - Check cache simultaneously (read-only Arc clones)
// - Parse and insert new entries (Mutex serializes writes)
// - Access shared CMaps concurrently (Arc is thread-safe)

/// Maximum number of entries in the global CMap cache.
const MAX_CMAP_CACHE_ENTRIES: usize = 1024;

static CMAP_CACHE: std::sync::LazyLock<Mutex<crate::cache::BoundedEntryCache<CMapKey, Arc<CMap>>>> =
    std::sync::LazyLock::new(|| {
        Mutex::new(crate::cache::BoundedEntryCache::new(MAX_CMAP_CACHE_ENTRIES))
    });

/// Lazy-loaded ToUnicode CMap wrapper.
///
/// Defers parsing of ToUnicode CMap streams until first character lookup,
/// improving performance during initial font loading. After first access,
/// the parsed CMap is cached and reused for subsequent lookups.
///
/// # Two-Level Caching
/// - **Local cache** (`parsed`): Caches result in this LazyCMap instance
/// - **Global cache**: Deduplicates identical CMaps across fonts (Phase 5.2)
///
/// # Design
/// - **raw_stream**: Stores unparsed CMap stream bytes
/// - **cache_key**: Hash of stream bytes for global cache lookup
/// - **parsed**: the parsed CMap, or `None` if the stream is not one
///
/// # Thread Safety
/// Multiple threads can safely call `get()` concurrently:
/// - Parse happens once, even with concurrent access
/// - Cached result is shared via `Arc<CMap>` globally
///
/// # Performance Impact
/// - Font creation: 30-40% faster (skips CMap parsing)
/// - First lookup: Slightly slower (parse + store cost, amortized across fonts)
/// - Subsequent lookups: Same speed (cached result)
/// - Multi-font documents: Significant improvement (50-70% for repeated fonts)
/// - Global cache: Deduplicates identical CMaps across fonts
#[derive(Debug, Clone)]
pub struct LazyCMap {
    /// Raw CMap stream bytes (not yet parsed)
    raw_stream: Vec<u8>,

    /// Cache key derived from stream hash
    cache_key: CMapKey,

    /// Parsed CMap, lazily loaded on first access.
    /// Modified by DocTwill: every string of a page asks for it, on several
    /// threads at once. A lock or a counter would go from one processor to
    /// the other each time, so a look at the known map writes nothing.
    parsed: Arc<OnceLock<Option<Arc<CMap>>>>,
}

impl LazyCMap {
    /// Create a new lazy CMap from raw stream bytes.
    ///
    /// # Arguments
    /// * `raw_stream` - Unparsed CMap stream bytes
    ///
    /// # Returns
    /// A new LazyCMap that will parse on first access via `get()`
    ///
    /// # Performance
    /// This is O(n) where n is the size of raw_stream (for hashing).
    /// Parsing is deferred until first call to `get()`.
    pub fn new(raw_stream: Vec<u8>) -> Self {
        let cache_key = compute_stream_hash(&raw_stream);
        LazyCMap {
            raw_stream,
            cache_key,
            parsed: Arc::default(),
        }
    }

    /// Return the character code width (1 or 2) declared by `begincodespacerange`.
    ///
    /// Parses and caches the CMap if not already done.
    /// Returns `1` when the CMap is missing or unparseable (safe default for simple fonts).
    /// Returns `2` when the codespace declares 2-byte codes, indicating a CJK composite font
    /// whose content stream must be read two bytes at a time.
    pub fn code_width(&self) -> u8 {
        self.get().map(|cmap| cmap.code_width).unwrap_or(1)
    }

    /// Return the writing mode declared by the underlying CMap stream.
    ///
    /// Parses and caches the CMap if not already done.
    /// Returns `0` (horizontal) when the CMap is missing, unparseable, or does
    /// not contain an explicit `/WMode` directive — matching the spec default.
    /// Returns `1` when the CMap declares `/WMode 1 def` (vertical writing).
    pub fn wmode(&self) -> u8 {
        self.get().map(|cmap| cmap.wmode).unwrap_or(0)
    }

    /// Returns the parsed CMap, loading and caching it on first access.
    pub fn get(&self) -> Option<&CMap> {
        self.parsed.get_or_init(|| self.parse()).as_deref()
    }

    fn parse(&self) -> Option<Arc<CMap>> {
        // Check global cache
        {
            let mut global = CMAP_CACHE.lock_or_recover();
            if let Some(cached) = global.get(&self.cache_key) {
                log::debug!(
                    "CMap cache hit (global) for stream hash {:?}",
                    self.cache_key
                );
                return Some(Arc::clone(cached));
            }
        }

        // Parse on miss
        match parse_tounicode_cmap(&self.raw_stream) {
            Ok(cmap) => {
                let cmap_arc = Arc::new(cmap);

                // Update global cache
                {
                    let mut global = CMAP_CACHE.lock_or_recover();
                    global.insert(self.cache_key, Arc::clone(&cmap_arc));
                }

                log::debug!("CMap parsed and cached (stream hash {:?})", self.cache_key);
                Some(cmap_arc)
            }
            Err(e) => {
                log::warn!("Failed to parse lazy CMap: {}", e);
                None
            }
        }
    }
}

/// Parse an escape sequence token like `<space>`, `<tab>`, etc.
///
/// These are symbolic names for special characters in CMap files.
/// Supported sequences:
/// - `<space>` -> U+0020 (space)
/// - `<tab>` -> U+0009 (tab)
/// - `<newline>` -> U+000A (newline)
/// - `<carriage return>` -> U+000D (carriage return)
///
/// # Arguments
///
/// * `token` - What stands in the angle brackets of the CMap
///
/// # Returns
///
/// Some(String) containing the mapped character, or None if not an escape sequence
fn parse_escape_sequence(token: &str) -> Option<String> {
    let names = [
        ("space", " "),
        ("tab", "\t"),
        ("newline", "\n"),
        ("carriage return", "\r"),
    ];
    let named = names
        .iter()
        .find(|(name, _)| token.trim().eq_ignore_ascii_case(name));
    named.map(|(_, text)| (*text).to_owned())
}

// Modified by DocTwill: the lines of a map are read sign by sign. The patterns
// that did so cost more to build than a small file to read, and each line of a
// range was asked for two of them.

/// What stands between the angle brackets at the start of a text, and what
/// follows them.
fn bracket(text: &str) -> Option<(&str, &str)> {
    text.strip_prefix('<')?.split_once('>')
}

/// What stands in the next `N` pairs of angle brackets that have only blanks
/// between them, and what follows the last.
fn brackets<const N: usize>(mut text: &str) -> Option<([&str; N], &str)> {
    'start: loop {
        text = &text[text.find('<')?..];
        let (mut found, mut rest) = ([""; N], text);
        for slot in &mut found {
            let Some((inner, behind)) = bracket(rest.trim_start()) else {
                text = bracket(text)?.1;
                continue 'start;
            };
            (*slot, rest) = (inner, behind);
        }
        return Some((found, rest));
    }
}

/// The digits of a hexadecimal string without the blanks between them.
fn digits(text: &str) -> Cow<'_, str> {
    if text.contains(char::is_whitespace) {
        text.replace(char::is_whitespace, "").into()
    } else {
        text.into()
    }
}

/// Decode a UTF-16 surrogate pair encoded as a 32-bit value.
///
/// PDF ToUnicode CMaps sometimes encode Unicode code points > U+FFFF
/// as UTF-16 surrogate pairs represented as 8 hex digits.
///
/// Example: D835DF0C (0xD835DF0C) represents:
/// - High surrogate: 0xD835
/// - Low surrogate: 0xDF0C
/// - Decoded: U+1D70C (MATHEMATICAL ITALIC SMALL RHO '𝜌')
///
/// # Arguments
///
/// * `value` - A 32-bit value where the high 16 bits are the high surrogate
///            and the low 16 bits are the low surrogate
///
/// # Returns
///
/// The decoded Unicode character as a String, or None if the surrogate pair is invalid
fn decode_utf16_surrogate_pair(value: u32) -> Option<String> {
    let high = (value >> 16) as u16;
    let low = (value & 0xFFFF) as u16;

    // Check if these are valid surrogate pairs
    // High surrogate: 0xD800 - 0xDBFF
    // Low surrogate: 0xDC00 - 0xDFFF
    if (0xD800..=0xDBFF).contains(&high) && (0xDC00..=0xDFFF).contains(&low) {
        // Decode UTF-16 surrogate pair to Unicode code point
        let codepoint = 0x10000 + (((high & 0x3FF) as u32) << 10) + ((low & 0x3FF) as u32);
        char::from_u32(codepoint).map(|ch| ch.to_string())
    } else {
        // Not a valid surrogate pair, try as a direct code point
        char::from_u32(value).map(|ch| ch.to_string())
    }
}

/// Adobe Technical Note 5411 limits a Unicode destination to 512 bytes.
/// A hexadecimal string uses two digits for each byte.
pub const MAX_DESTINATION_DIGITS: usize = 2 * 512;

/// Parse a ToUnicode CMap stream with optimized state machine parser.
///
/// ToUnicode CMaps contain mappings in two formats:
/// - `bfchar`: Single character mappings
/// - `bfrange`: Range mappings
///
/// # Format Examples
///
/// # Phase 5.3 Optimization
///
/// Uses state machine parsing for 20-40% faster performance:
/// - State transitions: HEADER -> CODESPACE -> BFCHAR/BFRANGE/NOTDEFRANGE -> FOOTER
/// - Sequential token processing without full buffering
/// - Binary search on sorted ranges for O(log n) lookups
/// - Direct insertion into HashMap for bfchar entries
///
/// # Arguments
///
/// * `data` - Raw CMap stream data (should be decoded/decompressed first)
///
/// # Returns
///
/// A CMap with optimized storage for O(1) direct lookup and O(log n) range lookup.
pub fn parse_tounicode_cmap(data: &[u8]) -> Result<CMap> {
    let mut cmap = CMap::new();
    let content = String::from_utf8_lossy(data);

    // Parse `/WMode N def` directive (Adobe CMap & CIDFont Files Spec §7.2, ISO
    // 32000-1 §9.7.5.4). `N` is `0` (horizontal) or `1` (vertical). The
    // directive appears at the top level of the CMap stream, outside any
    // `begin…end` block, so a substring + integer scan is sufficient and
    // avoids a second tokenizer pass.
    if let Some(parsed_wmode) = parse_wmode_directive(&content) {
        cmap.wmode = parsed_wmode;
        if parsed_wmode == 1 {
            log::trace!("CMap declares /WMode 1 (vertical writing)");
        }
    }

    // Parse begincodespacerange sections (PDF Spec §9.7.5 / §9.10.3)
    //
    // The codespace range declares the valid domain of character codes and,
    // critically, **their byte width**.  A range like `<00> <FF>` is 1-byte;
    // `<0000> <FFFF>` is 2-byte.  We use the widest range found to set
    // `cmap.code_width`, which the text extractor uses to decide how many
    // bytes to consume per character from the PDF content stream.
    //
    // Without this, any CJK ToUnicode CMap that does not use one of the
    // well-known encoding names (Identity-H, EUC, GBK, …) would be read
    // one byte at a time, splitting every 2-byte CID into two wrong codes.
    let mut short = false;
    for section in extract_sections(&content, "begincodespacerange", "endcodespacerange") {
        for line in section.lines() {
            let width = parse_codespacerange_line_width(line, &mut short);
            if width > cmap.code_width {
                cmap.code_width = width;
                log::trace!(
                    "ToUnicode codespacerange: code_width set to {}",
                    cmap.code_width
                );
            }
        }
    }

    if short && cmap.code_width > 1 {
        cmap.short = Some(HashMap::new());
    }
    // Parse bfchar and bfrange sections in document order so that later entries
    // overwrite earlier ones for the same code (ISO 32000-1:2008 §9.10.3).
    // pdf.js, MuPDF, and Poppler all use this last-wins, document-order semantics.
    for (kind, section) in bf_sections_in_document_order(&content) {
        match kind {
            BfSectionKind::Char => {
                // Format: <srcCode> <dstString>
                for line in section.lines() {
                    for (src, width, dst) in bfchar_entries(line) {
                        log::trace!("ToUnicode bfchar: 0x{:02X} -> {:?}", src, dst);
                        cmap.put(src, width, dst);
                    }
                }
            }
            BfSectionKind::Range => {
                // Format: <srcCodeLo> <srcCodeHi> [<dstString0> <dstString1> ... <dstStringN>]
                //     or: <srcCodeLo> <srcCodeHi> <dstString>
                for line in section.lines() {
                    match bfrange_entries(line) {
                        Some(Mappings::Run(run)) => cmap.put_run(run, source_width(line)),
                        Some(Mappings::Texts(mappings)) => {
                            log::trace!("ToUnicode bfrange: {} mappings parsed", mappings.len());
                            let width = source_width(line);
                            for (src, dst) in mappings {
                                cmap.put(src, width, dst);
                            }
                        }
                        None => {}
                    }
                }
            }
        }
    }

    // Parse beginnotdefrange sections (Phase 4.1)
    // Format: <srcCodeLo> <srcCodeHi> <dstString>
    // Maps a range of codes to a single Unicode character (fallback for unmapped codes)
    for section in extract_sections(&content, "beginnotdefrange", "endnotdefrange") {
        for line in section.lines() {
            if let Some(mappings) = parse_notdefrange_line(line) {
                let width = source_width(line);
                log::trace!("ToUnicode notdefrange: {} mappings parsed", mappings.len());
                for (src, dst) in mappings {
                    // Only insert if not already mapped (normal mappings take precedence)
                    // For notdefrange, we need to check if source is already mapped
                    if cmap.get_with_width(src, width).is_none() {
                        cmap.put(src, width, dst);
                    }
                }
            }
        }
    }

    cmap.plain_parentheses();
    cmap.compress_sequential_ranges();
    Ok(cmap)
}

enum BfSectionKind {
    Char,
    Range,
}

/// Yield `beginbfchar` and `beginbfrange` sections in the order they appear in
/// the CMap stream, so that callers can process them with document-order,
/// last-wins semantics (matching pdf.js, MuPDF, and Poppler).
fn bf_sections_in_document_order(content: &str) -> impl Iterator<Item = (BfSectionKind, &str)> {
    let mut remaining = content;
    std::iter::from_fn(move || {
        loop {
            let pos = remaining.find("beginbf")?;
            let after = &remaining[pos + "beginbf".len()..];

            if let Some(body) = after.strip_prefix("char") {
                if let Some(end) = body.find("endbfchar") {
                    remaining = &body[end + "endbfchar".len()..];
                    return Some((BfSectionKind::Char, &body[..end]));
                }
            } else if let Some(body) = after.strip_prefix("range") {
                if let Some(end) = body.find("endbfrange") {
                    remaining = &body[end + "endbfrange".len()..];
                    return Some((BfSectionKind::Range, &body[..end]));
                }
            }
            // Unrecognised "beginbf…" token or missing end marker; skip past it.
            remaining = after;
        }
    })
}

/// Extract sections between begin and end markers.
fn extract_sections<'a>(content: &'a str, begin: &str, end: &str) -> Vec<&'a str> {
    let mut sections = Vec::new();
    let mut remaining = content;

    while let Some(begin_pos) = remaining.find(begin) {
        let after_begin = &remaining[begin_pos + begin.len()..];
        if let Some(end_pos) = after_begin.find(end) {
            sections.push(&after_begin[..end_pos]);
            remaining = &after_begin[end_pos + end.len()..];
        } else {
            break;
        }
    }

    sections
}

/// Parse a `/WMode N def` directive from a CMap source string.
///
/// Returns `Some(0)` for explicit horizontal, `Some(1)` for explicit vertical,
/// and `None` when no directive is present (caller keeps the spec default of
/// `0`). Per Adobe CMap & CIDFont Files Spec §7.2 and ISO 32000-1 §9.7.5.4,
/// `/WMode` must precede `begincmap` but in practice all writers we have seen
/// place it within the prologue before `begincodespacerange`. A direct lexical
/// scan is robust to either ordering.
///
/// Only matches values `0` or `1`; any other integer is treated as a malformed
/// directive and ignored (returns `None`).
pub(crate) fn parse_wmode_directive_public(content: &str) -> Option<u8> {
    parse_wmode_directive(content)
}

fn parse_wmode_directive(content: &str) -> Option<u8> {
    // Modified by DocTwill: nearly no map of a font names a direction.
    if !content.contains("/WMode") {
        return None;
    }
    // PostScript comments run from `%` to end-of-line (Adobe PostScript
    // Language Reference §3.3.1). Strip them so a commented-out directive
    // like `% /WMode 1 def` does not flip the writing mode. Keep newlines
    // intact so any subsequent legitimate `/WMode` on a later line is
    // still matched.
    let cleaned: String = content
        .lines()
        .map(|line| match line.find('%') {
            Some(idx) => &line[..idx],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n");
    // `/WMode`, a number and `def`, with blanks between them.
    let value = cleaned.match_indices("/WMode").find_map(|(at, word)| {
        let behind = &cleaned[at + word.len()..];
        let number = behind.trim_start();
        let (number, rest) = number.split_at(number.find(|c: char| !c.is_ascii_digit())?);
        let parted = behind.starts_with(char::is_whitespace)
            && rest.starts_with(char::is_whitespace)
            && rest.trim_start().starts_with("def");
        (parted && !number.is_empty()).then_some(number)
    });
    let value: u32 = value?.parse().ok()?;
    match value {
        0 => Some(0),
        1 => Some(1),
        // M6: non-spec values (e.g. `/WMode 2 def`) surface a warning so
        // producer bugs are diagnosable. We still return None and let
        // the caller fall back to the horizontal default — the spec
        // (§9.7.5.4) only defines values 0 and 1.
        other => {
            log::warn!(
                "Non-standard /WMode {} in CMap stream; falling back to horizontal (WMode 0)",
                other
            );
            None
        }
    }
}

/// Parse a `begincodespacerange` line and return the maximum code byte-width found.
///
/// Each entry is a pair of hex strings: `<lo> <hi>`.  The number of hex digits
/// in each string determines the byte width of the character codes:
/// - 2 hex digits  → 1-byte code  (e.g. `<00> <FF>`)
/// - 4 hex digits  → 2-byte code  (e.g. `<0000> <FFFF>`)
///
/// Returns 1 if the line does not contain a valid codespace pair, or 2 if at
/// least one 2-byte (4-hex-digit) entry is found.
fn parse_codespacerange_line_width(line: &str, short: &mut bool) -> u8 {
    let mut max_width: u8 = 1;
    let mut rest = line;
    while let Some(([low, high], behind)) = brackets(rest) {
        rest = behind;
        let (lo_hex, hi_hex) = (digits(low), digits(high));
        *short |= lo_hex.len() == 2 && hi_hex.len() == 2;
        // 4 or more hex digits mean ≥2-byte codes.
        if lo_hex.len() >= 4 || hi_hex.len() >= 4 {
            max_width = 2;
        }
    }
    max_width
}

/// Parse a bfchar line, returning all `<src> <dst>` pairs found on the line.
///
/// Example: `<0041> <0041>` maps character code 0x41 to Unicode U+0041.
/// Example: `<0003> <00410042>` maps character code 0x03 to Unicode "AB" (multi-char mapping).
/// Example: `<01> <0041> <02> <0042>` maps two character codes on one line.
///
/// Supports multiple pairs per line, hex code points, ligatures, escape sequences,
/// and flexible whitespace inside angle brackets.
#[cfg(test)]
fn parse_bfchar_line(line: &str) -> Vec<(u32, String)> {
    bfchar_entries(line)
        .into_iter()
        .map(|(code, _, text)| (code, text))
        .collect()
}

fn bfchar_entries(line: &str) -> Vec<(u32, usize, String)> {
    let mut results = Vec::new();

    let mut rest = line;
    while let Some(([source, target], behind)) = brackets(rest) {
        rest = behind;
        let parsed = (|| -> Option<(u32, usize, String)> {
            let src_str = digits(source);
            let src = u32::from_str_radix(&src_str, 16).ok()?;

            let dst = if let Some(escape) = parse_escape_sequence(target) {
                escape
            } else {
                let dst_hex = digits(target);

                // A PDF hexadecimal string uses ASCII digits (ISO 32000-1
                // §7.3.4.3). Only then can we slice it at four-byte intervals.
                if !dst_hex.is_ascii() {
                    return None;
                }
                if dst_hex.len() > MAX_DESTINATION_DIGITS {
                    return Some((src, src_str.len().div_ceil(2), "\u{fffd}".to_owned()));
                }
                if dst_hex.is_empty() {
                    return Some((src, src_str.len().div_ceil(2), String::new()));
                }
                if dst_hex.len() <= 4 {
                    let dst_code = u32::from_str_radix(&dst_hex, 16).ok()?;
                    char::from_u32(dst_code)?.to_string()
                } else if dst_hex.len() <= 6 {
                    // 5-6 hex digits: direct supplementary Unicode code point (e.g., 020BB7 = U+20BB7)
                    let dst_code = u32::from_str_radix(&dst_hex, 16).ok()?;
                    char::from_u32(dst_code)?.to_string()
                } else if dst_hex.len() == 8 {
                    let dst_code = u32::from_str_radix(&dst_hex, 16).ok()?;
                    if let Some(decoded) = decode_utf16_surrogate_pair(dst_code) {
                        decoded
                    } else {
                        // Not a surrogate pair — try as two BMP characters
                        let mut result = String::new();
                        if let Ok(code1) = u32::from_str_radix(&dst_hex[0..4], 16) {
                            if let Some(ch) = char::from_u32(code1) {
                                result.push(ch);
                            }
                        }
                        if let Ok(code2) = u32::from_str_radix(&dst_hex[4..8], 16) {
                            if let Some(ch) = char::from_u32(code2) {
                                result.push(ch);
                            }
                        }
                        if result.is_empty() {
                            return None;
                        }
                        result
                    }
                } else {
                    let mut result = String::new();
                    for i in (0..dst_hex.len()).step_by(4) {
                        let end = (i + 4).min(dst_hex.len());
                        if let Ok(code) = u32::from_str_radix(&dst_hex[i..end], 16) {
                            if let Some(ch) = char::from_u32(code) {
                                result.push(ch);
                            }
                        }
                    }
                    if result.is_empty() {
                        return None;
                    }
                    result
                }
            };

            Some((src, src_str.len().div_ceil(2), dst))
        })();

        if let Some(pair) = parsed {
            results.push(pair);
        }
    }

    results
}

fn source_width(line: &str) -> usize {
    line.split_once('<')
        .and_then(|(_, s)| s.split_once('>'))
        .map_or(0, |(n, _)| {
            n.bytes()
                .filter(|b| !b.is_ascii_whitespace())
                .count()
                .div_ceil(2)
        })
}

#[cfg(test)]
fn parse_bfrange_line(line: &str) -> Option<Vec<(u32, String)>> {
    Some(match bfrange_entries(line)? {
        Mappings::Texts(texts) => texts,
        Mappings::Run(run) => run.texts().map(|(code, c)| (code, c.into())).collect(),
    })
}

/// What a line of a range gives: a text for each of its codes, or codes whose
/// characters follow each other as they do.
enum Mappings {
    Texts(Vec<(u32, String)>),
    Run(RangeEntry),
}

/// `<start> <end> [<text> <text> …]`: the two codes, and the texts.
fn array(line: &str) -> Option<(&str, &str, Vec<&str>)> {
    if !line.contains('[') {
        return None;
    }
    let read = |text| {
        let (start, rest) = bracket(text)?;
        let (end, rest) = bracket(rest.trim_start())?;
        let mut rest = rest.trim_start().strip_prefix('[')?;
        let mut texts = Vec::new();
        loop {
            let (text, behind) = bracket(rest.trim_start())?;
            if text.is_empty() {
                return None;
            }
            texts.push(text);
            rest = behind;
            if rest.trim_start().starts_with(']') {
                return Some((start, end, texts));
            }
        }
    };
    let mut text = line;
    loop {
        text = &text[text.find('<')?..];
        if let Some(found) = read(text) {
            return Some(found);
        }
        text = bracket(text)?.1;
    }
}

/// Parse a bfrange line: `<start> <end> <dst>`
///
/// Example: `<0020> <007E> <0020>` maps codes 0x20-0x7E to Unicode U+0020-U+007E.
///
/// There are two formats:
/// 1. `<start> <end> <dst>` - Sequential mapping starting at dst
/// 2. `<start> <end> [<dst1> <dst2> ...]` - Array of individual destinations
///
/// This function supports both formats and flexible whitespace within angle brackets.
fn bfrange_entries(line: &str) -> Option<Mappings> {
    // Try format 2 first (array format)
    // Example: <005F> <0061> [<00660066> <00660069> <00660066006C>]
    // Maps codes 0x5F, 0x60, 0x61 to "ff", "fi", "ffl" respectively
    if let Some((start, end, texts)) = array(line) {
        let (start_str, end_str) = (digits(start), digits(end));
        if start_str.len().div_ceil(2) != end_str.len().div_ceil(2) {
            return None;
        }
        let start = u32::from_str_radix(&start_str, 16).ok()?;
        let end = u32::from_str_radix(&end_str, 16).ok()?;
        if start > end {
            return None;
        }

        // Each can be a single Unicode code point OR multiple code points (for ligatures)
        let dst_hexes = texts.into_iter().map(digits);
        let dst_hexes: Vec<_> = dst_hexes.filter(|hex| !hex.is_empty()).collect();

        let mut result = Vec::new();
        let range_size = usize::try_from(end.checked_sub(start)?)
            .ok()?
            .checked_add(1)?;

        // SPEC VALIDATION: PDF Spec ISO 32000-1:2008, Section 9.10.3
        // The array must have exactly (end - start + 1) entries.
        // Current behavior (lenient): Use what's available, ignore extras/missing.
        // Proper strict mode: Should fail if array size doesn't match range_size.
        if dst_hexes.len() != range_size {
            log::warn!(
                "ToUnicode bfrange array size mismatch: expected {} entries for range 0x{:X}-0x{:X}, got {}",
                range_size,
                start,
                end,
                dst_hexes.len()
            );
        }

        for (i, dst_hex) in dst_hexes.iter().take(range_size).enumerate() {
            // Keep the source index aligned when just one destination is bad.
            if !dst_hex.is_ascii() {
                continue;
            }
            let src = start + i as u32;

            if dst_hex.len() > MAX_DESTINATION_DIGITS {
                result.push((src, "\u{fffd}".to_owned()));
                continue;
            }

            // Parse destination - could be one Unicode code point, UTF-16 surrogate, or multiple (ligature)
            let dst = if dst_hex.len() <= 4 {
                // Single Unicode code point (BMP)
                let dst_code = u32::from_str_radix(dst_hex, 16).ok()?;
                char::from_u32(dst_code)?.to_string()
            } else if dst_hex.len() <= 6 {
                // 5-6 hex digits: supplementary Unicode code point (e.g., 020BB7 = U+20BB7)
                let dst_code = u32::from_str_radix(dst_hex, 16).ok()?;
                if let Some(ch) = char::from_u32(dst_code) {
                    ch.to_string()
                } else {
                    continue;
                }
            } else if dst_hex.len() == 8 {
                // 8 hex digits - try UTF-16 surrogate pair first
                let dst_code = u32::from_str_radix(dst_hex, 16).ok()?;
                if let Some(decoded) = decode_utf16_surrogate_pair(dst_code) {
                    decoded
                } else {
                    // Fall back to two separate code points (ligature)
                    let mut unicode_string = String::new();
                    if let Ok(code) = u32::from_str_radix(&dst_hex[0..4], 16) {
                        if let Some(ch) = char::from_u32(code) {
                            unicode_string.push(ch);
                        }
                    }
                    if let Ok(code) = u32::from_str_radix(&dst_hex[4..8], 16) {
                        if let Some(ch) = char::from_u32(code) {
                            unicode_string.push(ch);
                        }
                    }
                    if unicode_string.is_empty() {
                        continue;
                    }
                    unicode_string
                }
            } else {
                // Multi-character mapping (e.g., "ffi", "ffl" for ligatures)
                // Split into 4-char chunks, each representing one Unicode code point
                let mut unicode_string = String::new();
                for chunk_start in (0..dst_hex.len()).step_by(4) {
                    let chunk_end = (chunk_start + 4).min(dst_hex.len());
                    if let Ok(code) = u32::from_str_radix(&dst_hex[chunk_start..chunk_end], 16) {
                        if let Some(ch) = char::from_u32(code) {
                            unicode_string.push(ch);
                        }
                    }
                }
                if unicode_string.is_empty() {
                    continue; // Skip this mapping if parsing failed
                }
                unicode_string
            };

            result.push((src, dst));
        }
        return Some(Mappings::Texts(result));
    }

    // Try format 1 (sequential format)
    if let Some(([start, end, first], _)) = brackets(line) {
        let (start_str, end_str) = (digits(start), digits(end));
        let dst_start_str = digits(first);
        if start_str.len().div_ceil(2) != end_str.len().div_ceil(2) {
            return None;
        }
        let start = u32::from_str_radix(&start_str, 16).ok()?;
        let end = u32::from_str_radix(&end_str, 16).ok()?;
        if start > end {
            return None;
        }
        let range_size = end.saturating_sub(start).min(10000); // Safety limit
        if dst_start_str.len() > MAX_DESTINATION_DIGITS {
            return Some(Mappings::Texts(
                (start..=end.min(start.saturating_add(range_size)))
                    .map(|src| (src, "\u{fffd}".to_owned()))
                    .collect(),
            ));
        }
        let dst_start = u32::from_str_radix(&dst_start_str, 16).ok()?;

        // For surrogate pair destinations (8 hex digits), decode to Unicode code point
        // first, then increment the code point. Naively incrementing the raw u32 would
        // overflow across the low surrogate boundary (0xDFFF → 0xE000).
        let decoded = Some(dst_start).filter(|first| *first > 0xFFFF);
        let decoded = decoded.and_then(decode_utf16_surrogate_pair);
        // Not a surrogate pair — use as direct code point
        let base_cp = decoded.and_then(|text| text.chars().next());
        return Some(Mappings::Run(RangeEntry {
            start,
            end: start + range_size,
            target: base_cp.map_or(dst_start, u32::from),
        }));
    }

    None
}

/// Parse a notdefrange line: `<start> <end> <dst>`
///
/// Phase 4.1 addition: Support for beginnotdefrange sections
///
/// Example: `<0000> <0040> <FFFD>` maps codes 0x0000-0x0040 to U+FFFD (replacement character)
/// for unmapped character codes (fallback/notdef handling).
///
/// Unlike bfrange, notdefrange only supports the sequential format (not arrays).
/// Notdefrange mappings are applied only to codes not already mapped by bfchar/bfrange.
fn parse_notdefrange_line(line: &str) -> Option<Vec<(u32, String)>> {
    if let Some(([start, end, target], _)) = brackets(line) {
        let (start_str, end_str) = (digits(start), digits(end));

        if start_str.len().div_ceil(2) != end_str.len().div_ceil(2) {
            return None;
        }
        let start = u32::from_str_radix(&start_str, 16).ok()?;
        let end = u32::from_str_radix(&end_str, 16).ok()?;
        if start > end {
            return None;
        }

        // Parse destination - try escape sequence first, then hex
        let dst = if let Some(escape) = parse_escape_sequence(target) {
            escape
        } else {
            let dst_hex = digits(target);
            let dst_code = u32::from_str_radix(&dst_hex, 16).ok()?;
            if dst_code > 0xFFFF {
                // Try surrogate pair decoding first, then direct code point
                decode_utf16_surrogate_pair(dst_code)
                    .or_else(|| char::from_u32(dst_code).map(|ch| ch.to_string()))?
            } else {
                char::from_u32(dst_code)?.to_string()
            }
        };

        let mut result = Vec::new();
        let range_size = end.saturating_sub(start).min(10000); // Safety limit
        for i in 0..=range_size {
            let src = start.wrapping_add(i);
            result.push((src, dst.clone()));
        }
        return Some(result);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_map_is_looked_at_in_its_place() {
        let map = "1 begincodespacerange\n<00> <FF>\nendcodespacerange\n\
                   1 beginbfchar\n<41> <0042>\nendbfchar";
        let lazy = LazyCMap::new(map.into());
        let copy = lazy.clone();
        let known = lazy.get().unwrap();
        assert_eq!(known.get(&0x41).as_deref(), Some("B"));
        assert!(std::ptr::eq(known, lazy.get().unwrap()));
        assert!(std::ptr::eq(known, copy.get().unwrap()));
    }

    /// Fonts that hold all of Unicode have a map like this one.
    #[test]
    fn a_map_of_all_codes_is_two_ranges_from_the_start() {
        let line = |n| format!("<{n:02x}00> <{n:02x}ff> <{n:02x}00>\n");
        let lines: String = (0..256).map(line).collect();
        let map = format!("beginbfrange\n{lines}endbfrange");
        let cmap = parse_tounicode_cmap(map.as_bytes()).unwrap();
        // No code has had a text of its own, not even for a moment.
        assert_eq!((cmap.ranges.len(), cmap.chars.capacity()), (2, 0));
        for code in [
            0, 0x41, 0x5D0, 0xD7FF, 0xD800, 0xDFFF, 0xE000, 0xFD3E, 0xFFFF,
        ] {
            let text = char::from_u32(code).map(String::from);
            assert_eq!(cmap.get(&code).as_deref(), text.as_deref(), "{code:x}");
        }
        assert_eq!(cmap.get(&0x10000), None);
    }

    /// Ranges, single codes and codes without a text in any order give what a
    /// map with a text for each code gives.
    #[test]
    fn the_last_line_for_a_code_counts() {
        let mut seed = 7_u32;
        let mut next = move |below: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 8) % below
        };
        for round in 0..200 {
            let mut map = "begincodespacerange\n<0000> <ffff>\nendcodespacerange\n".to_owned();
            let (mut texts, mut empty) = (HashMap::new(), std::collections::HashSet::new());
            for _ in 0..1 + next(12) {
                let start = next(6_000);
                let length = [1, 3, 255, 256, 257, 2_000][next(6) as usize];
                // Letters, the halves of pairs, and the ornate parentheses.
                let target = [0x41, 0x4E00, 0xD700, 0xFD3E, 0xF900][next(5) as usize] + next(90);
                let kind = next(4);
                if kind == 0 {
                    map += &format!("beginbfchar\n<{start:04x}> <>\nendbfchar\n");
                    if !texts.contains_key(&start) {
                        empty.insert((start, 2));
                    }
                    continue;
                }
                let length = if kind == 1 { 1 } else { length };
                map += &match kind {
                    1 => format!("beginbfchar\n<{start:04x}> <{target:04X}>\nendbfchar\n"),
                    _ => {
                        let end = start + length - 1;
                        format!(
                            "beginbfrange\n<{start:04x}><{end:04x}> <{target:04x}>\nendbfrange\n"
                        )
                    }
                };
                for i in 0..length {
                    if let Some(c) = char::from_u32(target + i) {
                        texts.insert(start + i, c);
                        empty.remove(&(start + i, 2));
                    }
                }
            }
            let letters = || texts.values().filter(|c| c.is_alphabetic());
            let plain =
                letters().next().is_some() && !letters().any(|c| crate::text::bidi::rtl_letter(*c));
            let cmap = parse_tounicode_cmap(map.as_bytes()).unwrap();
            for code in 0..9_000 {
                let text = texts.get(&code).map(|c| match c {
                    '\u{fd3e}' if plain => '(',
                    '\u{fd3f}' if plain => ')',
                    c => *c,
                });
                let text = text.map(String::from);
                assert_eq!(
                    cmap.get(&code),
                    text.map(Cow::Owned),
                    "{round}: {code:x} in\n{map}"
                );
            }
            assert_eq!(cmap.empty_sources, empty, "{round}: {map}");
        }
    }

    #[test]
    fn test_parse_bfchar_single() {
        let data = b"beginbfchar\n<0041> <0041>\nendbfchar";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.get(&0x41).as_deref(), Some("A"));
    }

    #[test]
    fn test_parse_bfchar_multiple() {
        let data = b"beginbfchar\n<0041> <0041>\n<0042> <0042>\n<0043> <0043>\nendbfchar";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.get(&0x41).as_deref(), Some("A"));
        assert_eq!(cmap.get(&0x42).as_deref(), Some("B"));
        assert_eq!(cmap.get(&0x43).as_deref(), Some("C"));
    }

    #[test]
    fn test_large_bfrange_compresses_and_resolves() {
        // A 513-code contiguous range collapses into `ranges`, leaving `chars`
        // empty, and still resolves via computed range lookup.
        let data = b"beginbfrange\n<0100> <0300> <0500>\nendbfrange";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert!(
            !cmap.ranges.is_empty(),
            "large contiguous range should compress"
        );
        assert!(
            cmap.chars.is_empty(),
            "compressed codes should leave `chars`"
        );
        assert_eq!(cmap.get(&0x100).as_deref(), Some("\u{0500}"));
        assert_eq!(cmap.get(&0x300).as_deref(), Some("\u{0700}"));
        assert_eq!(cmap.get(&0x0FF), None);
        assert_eq!(cmap.get(&0x301), None);
    }

    #[test]
    fn test_bfchar_override_survives_range_compression() {
        // A bfchar after a bfrange wins for that code (§9.10.3); compression must
        // not swallow it (it breaks contiguity and stays in `chars`).
        let data = b"beginbfrange\n<0100> <0300> <0500>\nendbfrange\n\
                     beginbfchar\n<0200> <0041>\nendbfchar";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(
            cmap.get(&0x200).as_deref(),
            Some("A"),
            "later bfchar must win"
        );
        assert_eq!(cmap.get(&0x1FF).as_deref(), Some("\u{05FF}"));
        assert_eq!(cmap.get(&0x201).as_deref(), Some("\u{0601}"));
    }

    #[test]
    fn test_parse_bfchar_non_ascii() {
        let data = b"beginbfchar\n<00E9> <00E9>\nendbfchar"; // é
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.get(&0xE9).as_deref(), Some("é"));
    }

    #[test]
    fn test_parse_bfrange_simple() {
        let data = b"beginbfrange\n<0041> <0043> <0041>\nendbfrange";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.get(&0x41).as_deref(), Some("A"));
        assert_eq!(cmap.get(&0x42).as_deref(), Some("B"));
        assert_eq!(cmap.get(&0x43).as_deref(), Some("C"));
    }

    #[test]
    fn test_parse_bfrange_ascii_printable() {
        let data = b"beginbfrange\n<0020> <007E> <0020>\nendbfrange";
        let cmap = parse_tounicode_cmap(data).unwrap();

        // Check space
        assert_eq!(cmap.get(&0x20).as_deref(), Some(" "));
        // Check '0'
        assert_eq!(cmap.get(&0x30).as_deref(), Some("0"));
        // Check 'A'
        assert_eq!(cmap.get(&0x41).as_deref(), Some("A"));
        // Check 'z'
        assert_eq!(cmap.get(&0x7A).as_deref(), Some("z"));
        // Check '~'
        assert_eq!(cmap.get(&0x7E).as_deref(), Some("~"));
    }

    #[test]
    fn test_parse_mixed_bfchar_bfrange() {
        let data = b"beginbfchar\n<0041> <0058>\nendbfchar\nbeginbfrange\n<0042> <0044> <0042>\nendbfrange";
        let cmap = parse_tounicode_cmap(data).unwrap();

        assert_eq!(cmap.get(&0x41).as_deref(), Some("X")); // Custom mapping
        assert_eq!(cmap.get(&0x42).as_deref(), Some("B")); // Range mapping
        assert_eq!(cmap.get(&0x43).as_deref(), Some("C"));
        assert_eq!(cmap.get(&0x44).as_deref(), Some("D"));
    }

    #[test]
    fn test_parse_empty_cmap() {
        let data = b"";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert!(cmap.is_empty());
    }

    #[test]
    fn test_parse_cmap_with_whitespace() {
        let data = b"beginbfchar\n  <0041>    <0041>  \n  <0042>  <0042>\nendbfchar";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.get(&0x41).as_deref(), Some("A"));
        assert_eq!(cmap.get(&0x42).as_deref(), Some("B"));
    }

    #[test]
    fn invalid_bytes_in_a_destination_do_not_shift_following_codes() {
        let raw = b"1 beginbfchar\n<01> <005a> <02> <\xff\x80\xa3> <03> <0058>\nendbfchar\n1 beginbfrange\n<04> <06> [<004a> <\xc4\xc2\xff> <004b>]\nendbfrange";
        let cmap = parse_tounicode_cmap(raw).unwrap();
        for (code, expected) in [(1, "Z"), (3, "X"), (4, "J"), (6, "K")] {
            assert_eq!(cmap.get(&code).as_deref(), Some(expected));
        }
        assert!(cmap.get(&2).is_none());
        assert!(cmap.get(&5).is_none());
        assert!(parse_bfrange_line("<21> <20> [<0041>]").is_none());
    }

    #[test]
    fn test_parse_bfchar_line() {
        assert_eq!(
            parse_bfchar_line("<0041> <0041>"),
            vec![(0x41, "A".to_string())]
        );
        assert_eq!(
            parse_bfchar_line("<00E9> <00E9>"),
            vec![(0xE9, "é".to_string())]
        );
        assert!(parse_bfchar_line("invalid line").is_empty());
    }

    #[test]
    fn test_parse_bfchar_multiple_pairs_per_line() {
        let result = parse_bfchar_line("<01> <0041> <02> <0042> <03> <0043>");
        assert_eq!(result.len(), 3);
        assert_eq!(result[0], (0x01, "A".to_string()));
        assert_eq!(result[1], (0x02, "B".to_string()));
        assert_eq!(result[2], (0x03, "C".to_string()));
    }

    #[test]
    fn test_parse_bfrange_line() {
        let result = parse_bfrange_line("<0041> <0043> <0041>").unwrap();
        assert_eq!(result.len(), 3);
        assert_eq!(result[0], (0x41, "A".to_string()));
        assert_eq!(result[1], (0x42, "B".to_string()));
        assert_eq!(result[2], (0x43, "C".to_string()));
    }

    #[test]
    fn test_parse_bfrange_line_single_char() {
        let result = parse_bfrange_line("<0041> <0041> <0041>").unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0], (0x41, "A".to_string()));
    }

    #[test]
    fn test_parse_bfrange_line_invalid() {
        assert!(parse_bfrange_line("invalid").is_none());
    }

    #[test]
    fn test_extract_sections() {
        let content =
            "before\nbeginbfchar\ndata1\nendbfchar\nmiddle\nbeginbfchar\ndata2\nendbfchar\nafter";
        let sections = extract_sections(content, "beginbfchar", "endbfchar");
        assert_eq!(sections.len(), 2);
        assert!(sections[0].contains("data1"));
        assert!(sections[1].contains("data2"));
    }

    #[test]
    fn test_extract_sections_none() {
        let content = "no sections here";
        let sections = extract_sections(content, "beginbfchar", "endbfchar");
        assert_eq!(sections.len(), 0);
    }

    #[test]
    fn test_parse_hex_case_insensitive() {
        let data = b"beginbfchar\n<00aB> <00Ab>\nendbfchar";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.get(&0xAB).as_deref(), Some("«"));
    }

    #[test]
    fn test_parse_multiple_sections() {
        let data = b"beginbfchar\n<0041> <0041>\nendbfchar\nbeginbfchar\n<0042> <0042>\nendbfchar";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.len(), 2);
        assert_eq!(cmap.get(&0x41).as_deref(), Some("A"));
        assert_eq!(cmap.get(&0x42).as_deref(), Some("B"));
    }

    #[test]
    fn test_parse_bfchar_ligature() {
        // Test single glyph to multiple characters (ligature expansion)
        let data = b"beginbfchar\n<000C> <00660069>\nendbfchar"; // fi ligature
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.get(&0x0C).as_deref(), Some("fi"));
    }

    #[test]
    fn test_parse_bfchar_multiple_ligatures() {
        // Test multiple ligature mappings
        let data =
            b"beginbfchar\n<000B> <00660066>\n<000C> <00660069>\n<000D> <0066006C>\nendbfchar";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.get(&0x0B).as_deref(), Some("ff")); // ff
        assert_eq!(cmap.get(&0x0C).as_deref(), Some("fi")); // fi
        assert_eq!(cmap.get(&0x0D).as_deref(), Some("fl")); // fl
    }

    #[test]
    fn test_parse_bfrange_array_ligatures() {
        // Test bfrange with array format containing ligature mappings
        // Example from PDF spec: <005F> <0061> [<00660066> <00660069> <00660066006C>]
        let data =
            b"beginbfrange\n<005F> <0061> [<00660066> <00660069> <00660066006C>]\nendbfrange";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.get(&0x5F).as_deref(), Some("ff")); // code 0x5F -> "ff"
        assert_eq!(cmap.get(&0x60).as_deref(), Some("fi")); // code 0x60 -> "fi"
        assert_eq!(cmap.get(&0x61).as_deref(), Some("ffl")); // code 0x61 -> "ffl"
    }

    #[test]
    fn test_parse_bfrange_array_mixed() {
        // Test bfrange with array containing both single and multi-character mappings
        let data = b"beginbfrange\n<0010> <0012> [<0041> <00660069> <0043>]\nendbfrange";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.get(&0x10).as_deref(), Some("A")); // code 0x10 -> "A"
        assert_eq!(cmap.get(&0x11).as_deref(), Some("fi")); // code 0x11 -> "fi"
        assert_eq!(cmap.get(&0x12).as_deref(), Some("C")); // code 0x12 -> "C"
    }

    #[test]
    fn test_parse_zekat_cmap() {
        let cmap_data = r#"
/CIDInit /ProcSet findresource begin
19 dict begin
begincmap
/CIDSystemInfo
<< /Registry (Adobe)
/Ordering (UCS)
/Supplement 0
>> def
/CMapName /Adobe-Identity-UCS def
/CMapType 2 def
1 begincodespacerange
<0000> <FFFF>
endcodespacerange
1 beginbfrange
<0003> <0004> <0020>
endbfrange
3 beginbfchar
<000F> <002C>
<0011> <002E>
<0024> <0041>
endbfchar
1 beginbfrange
<0027> <0029> <0044>
endbfrange
2 beginbfchar
<002C> <0049>
<002E> <004B>
endbfchar
2 beginbfrange
<0030> <0032> <004D>
<0035> <0037> <0052>
endbfrange
2 beginbfchar
<0039> <0056>
<003D> <005A>
endbfchar
5 beginbfrange
<0044> <0048> <0061>
<004A> <004C> <0067>
<004E> <0053> <006B>
<0055> <0059> <0072>
<005C> <005D> <0079>
endbfrange
5 beginbfchar
<006B> <00E2>
<006F> <00E7>
<007C> <00F6>
<0081> <00FC>
<00AB> <2026>
endbfchar
1 beginbfrange
<00B3> <00B4> <201C>
endbfrange
4 beginbfchar
<00C6> <00C2>
<00D5> <0131>
<00F7> <011F>
<00FA> <015F>
endbfchar
endcmap
CMapName currentdict /CMap defineresource pop
end
end
"#
        .as_bytes();

        let cmap = parse_tounicode_cmap(cmap_data).expect("Failed to parse CMap");

        // ZEKAT check
        assert_eq!(cmap.get(&0x3D).as_deref(), Some("Z"));
        assert_eq!(cmap.get(&0x24).as_deref(), Some("A"));
        assert_eq!(cmap.get(&0xC6).as_deref(), Some("\u{00C2}")); // Â
    }

    /// `/WMode 1 def` on a CMap stream marks the font as vertical writing,
    /// even when the CMap name does not advertise a `-V` suffix. This is the
    /// authoritative signal per ISO 32000-1 §9.7.5.4 and is required for
    /// embedded CMap streams used by tategaki layouts where the writer keeps
    /// a horizontal-shaped CMap name but flips the writing mode internally.
    #[test]
    fn test_parse_wmode_vertical() {
        let data = b"\
/CIDInit /ProcSet findresource begin
12 dict begin
begincmap
/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def
/CMapName /Adobe-Identity-UCS def
/CMapType 2 def
/WMode 1 def
1 begincodespacerange
<0000> <FFFF>
endcodespacerange
1 beginbfchar
<0041> <0041>
endbfchar
endcmap
CMapName currentdict /CMap defineresource pop
end
end
";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(
            cmap.wmode, 1,
            "explicit /WMode 1 def must set vertical writing"
        );
        // Sanity: rest of the CMap still parses correctly.
        assert_eq!(cmap.get(&0x41).as_deref(), Some("A"));
        assert_eq!(cmap.code_width, 2);
    }

    /// Default WMode is `0` (horizontal) when the directive is absent. Most
    /// ToUnicode CMaps for horizontal text omit `/WMode` entirely; this
    /// guards the dominant code path.
    #[test]
    fn test_parse_wmode_default_horizontal() {
        let data = b"beginbfchar\n<0041> <0041>\nendbfchar";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.wmode, 0, "missing /WMode must default to horizontal");
    }

    /// `/WMode 0 def` is a no-op but must be parsed without warning.
    #[test]
    fn test_parse_wmode_explicit_horizontal() {
        let data = b"\
begincmap
/WMode 0 def
1 begincodespacerange
<0000> <FFFF>
endcodespacerange
1 beginbfchar
<0041> <0041>
endbfchar
endcmap
";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.wmode, 0);
    }

    /// M5: a `/WMode N def` directive that lives inside a PostScript
    /// comment (`%` to end-of-line, §3.3.1) must NOT flip the writing
    /// mode. Without comment-stripping, this commented-out producer
    /// debug line would silently switch a horizontal CMap to vertical.
    #[test]
    fn test_parse_wmode_ignored_inside_postscript_comment() {
        // First-line commented-out directive — must be ignored.
        let data = b"\
begincmap
% /WMode 1 def
1 begincodespacerange
<0000> <FFFF>
endcodespacerange
1 beginbfchar
<0041> <0041>
endbfchar
endcmap
";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(
            cmap.wmode, 0,
            "/WMode 1 def inside a PostScript comment must be ignored"
        );
    }

    /// M5 corollary: a legitimate `/WMode 1 def` on a later line is
    /// still picked up even when an earlier line carries an unrelated
    /// comment.
    #[test]
    fn test_parse_wmode_after_comment_still_seen() {
        let data = b"\
begincmap
% some prologue comment unrelated to wmode
/WMode 1 def
1 begincodespacerange
<0000> <FFFF>
endcodespacerange
1 beginbfchar
<0041> <0041>
endbfchar
endcmap
";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(cmap.wmode, 1);
    }

    /// M6: a non-standard `/WMode 2 def` must NOT silently flip writing
    /// mode; the spec only defines 0 and 1 (§9.7.5.4). Parser returns
    /// None (callers fall back to horizontal default) and emits a warn
    /// log so producer bugs are diagnosable.
    #[test]
    fn test_parse_wmode_non_standard_value_falls_back() {
        let data = b"\
begincmap
/WMode 2 def
1 begincodespacerange
<0000> <FFFF>
endcodespacerange
1 beginbfchar
<0041> <0041>
endbfchar
endcmap
";
        let cmap = parse_tounicode_cmap(data).unwrap();
        assert_eq!(
            cmap.wmode, 0,
            "/WMode 2 def is non-standard; parser must fall back to horizontal"
        );
    }
}
