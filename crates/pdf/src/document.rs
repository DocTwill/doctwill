// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! PDF document model.

use crate::encryption::EncryptionHandler;
use crate::error::{Error, Result};
use crate::layout::{slanted::body_len, slanted_lines, TextChar, TextSpan};
use crate::object::{Object, ObjectRef};
use crate::parser::parse_object;

use crate::pipeline::{
    converters::OutputConverter, MarkdownOutputConverter, ReadingOrderContext, TextPipeline,
    TextPipelineConfig,
};

use crate::xref::{find_xref_offset, parse_xref, CrossRefTable};
use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::HashSet;
use std::io::{Cursor, Read, Seek, SeekFrom};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::sync::Mutex;

// Re-export MutexExt from cache module for local use and backward compatibility
pub(crate) use crate::cache::MutexExt;

/// Maximum recursion depth for object resolution
const MAX_RECURSION_DEPTH: u32 = 100;

/// Per-branch safety bound for inherited page attributes and tree lookups.
/// A visited set alone does not protect the call stack on a long, acyclic path.
// Largest measured debug frame on AArch64 was 4,288 bytes. Allow 8 KiB
// per level and leave half of the 2 MiB stack for parsing and callers.
const MAX_PAGE_DEPTH: usize = (2 << 20) / 2 / (8 << 10);

/// Page information for rendering.
#[derive(Debug, Clone)]
pub struct PageInfo {
    /// Media box defining the page boundaries
    pub media_box: crate::geometry::Rect,
    /// Crop box if specified (for visible area)
    pub crop_box: Option<crate::geometry::Rect>,
    /// Page rotation in degrees (0, 90, 180, 270)
    pub rotation: i32,
}

/// Default maximum size in bytes for the object cache (64 MB).
///
/// This is a soft guardrail, not a hard ceiling. Real memory usage can be
/// 1.5–2× the cap because `estimate_size` does not account for HashMap bucket
/// overhead, Arc headers, or allocator padding.
const DEFAULT_OBJECT_CACHE_MAX_BYTES: usize = 64 * 1024 * 1024;

/// Default maximum number of entries for the XObject span/image caches.
const DEFAULT_XOBJECT_CACHE_MAX_ENTRIES: usize = 1024;

/// Heuristic multiplier for the forward-gap guard in the main
/// assembly loop's compound newline predicate
/// (`y_diff > 2.0 && gap > K * max(fs)`). Visual gap-sweep over
/// synthetic two-column examples at fs=10 and fs=14 placed the
/// plausible operating band at roughly 0.7-1.5; 1.25 is a
/// conservative interim pick. Not corpus-calibrated; a page-level
/// layout signal would be a stronger long-term replacement for
/// this pairwise heuristic.
const FORWARD_GAP_K: f32 = 1.25;

/// Maximum allowed inter-span X gap inside a candidate same-line reorder run.
/// If the candidate's tentative X-order contains a larger gap, the run is
/// probably a disjoint footer/header/field layout rather than a local
/// mixed-baseline repair.
const SAME_LINE_REORDER_MAX_GAP_FACTOR: f32 = 3.0;

/// Fraction of page height counted as the top/bottom margin band for
/// running-header/footer/pagination artifact detection
const RUNNING_ARTIFACT_BAND_FRACTION: f32 = 0.12;

/// Position tolerance for treating recurring text as position-locked chrome
/// rather than genuine content that happens to repeat.
const ARTIFACT_POS_TOL_X: f32 = 40.0;
const ARTIFACT_POS_TOL_Y: f32 = 24.0;

// Re-export BoundedEntryCache from cache module for local use and backward compatibility
pub(crate) use crate::cache::BoundedEntryCache;

/// Size-bounded object cache with FIFO eviction.
///
/// Wraps a `HashMap<ObjectRef, Object>` with byte-size tracking. When an
/// insertion would push total estimated size past `max_bytes`, the oldest
/// entries are evicted first (FIFO order via a `VecDeque` of keys).
///
/// FIFO is chosen over LRU because the access pattern is predominantly
/// insert-once-read-once — higher-level caches (font caches, xobject stream
/// cache) serve repeated lookups, so recency is not a useful signal here.
struct BoundedObjectCache {
    map: HashMap<ObjectRef, Object>,
    insertion_order: std::collections::VecDeque<ObjectRef>,
    current_bytes: usize,
    max_bytes: usize,
    /// Objects that exist only in this cache and cannot be re-read.
    ///
    /// A synthetic Catalog or page tree rebuilt for a truncated file has no
    /// byte offset, and reconstruction pre-populates the scanned-offset map, so
    /// a later lookup reports "not found" immediately rather than rescanning.
    /// Evicting one therefore does not cost a re-parse — it makes the object
    /// permanently unreachable, and a large truncated document would open,
    /// extract its first pages, then fail silently on every later call once the
    /// cache turned over.
    pinned: HashSet<ObjectRef>,
}

impl BoundedObjectCache {
    fn new(max_bytes: usize) -> Self {
        Self {
            map: HashMap::new(),
            insertion_order: std::collections::VecDeque::new(),
            current_bytes: 0,
            max_bytes,
            pinned: HashSet::new(),
        }
    }

    /// Insert an object that has no backing bytes and so must never be evicted.
    fn insert_pinned(&mut self, key: ObjectRef, value: Object) {
        self.pinned.insert(key);
        self.insert(key, value);
    }

    fn get(&self, key: &ObjectRef) -> Option<&Object> {
        self.map.get(key)
    }

    fn insert(&mut self, key: ObjectRef, value: Object) {
        let entry_size = Self::estimate_size(&value);

        // Don't cache objects that alone exceed the budget
        if entry_size > self.max_bytes {
            return;
        }

        // If the key already exists, subtract old size first
        if let Some(old_val) = self.map.get(&key) {
            self.current_bytes = self
                .current_bytes
                .saturating_sub(Self::estimate_size(old_val));
        }

        // Evict oldest entries until under budget. If the front of the
        // queue is the key we're about to (re)insert, skip past it so a
        // larger replacement doesn't leave the cache over budget — keep
        // evicting other entries instead.
        let mut skipped_self = false;
        // Bounds the rotation below: once every remaining entry has been
        // examined without evicting anything, the queue is all pinned (or all
        // this key) and there is nothing left to reclaim.
        let mut examined = 0usize;
        while self.current_bytes + entry_size > self.max_bytes {
            if examined > self.insertion_order.len() {
                break;
            }
            match self.insertion_order.pop_front() {
                Some(old_key) => {
                    examined += 1;
                    if self.pinned.contains(&old_key) {
                        // Unevictable: rotate it to the back and keep looking.
                        self.insertion_order.push_back(old_key);
                        continue;
                    }
                    if old_key == key {
                        if skipped_self {
                            self.insertion_order.push_front(old_key);
                            break;
                        }
                        self.insertion_order.push_back(old_key);
                        skipped_self = true;
                        continue;
                    }
                    if let Some(old_val) = self.map.remove(&old_key) {
                        self.current_bytes = self
                            .current_bytes
                            .saturating_sub(Self::estimate_size(&old_val));
                    }
                }
                None => break,
            }
        }

        // Insert (or replace) the entry
        if self.map.insert(key, value).is_none() {
            // New key — track insertion order
            self.insertion_order.push_back(key);
        }
        self.current_bytes += entry_size;
    }

    fn len(&self) -> usize {
        self.map.len()
    }

    fn keys(&self) -> impl Iterator<Item = &ObjectRef> {
        self.map.keys()
    }

    /// Drop every evictable entry, keeping the pinned ones.
    ///
    /// Callers clear this cache to force a re-parse (after authentication, for
    /// instance). A pinned object has nothing to re-parse from, so clearing it
    /// would destroy it rather than refresh it.
    fn clear(&mut self) {
        let pinned = std::mem::take(&mut self.pinned);
        self.map.retain(|k, _| pinned.contains(k));
        self.insertion_order.retain(|k| pinned.contains(k));
        self.current_bytes = self.map.values().map(Self::estimate_size).sum();
        self.pinned = pinned;
    }

    fn estimate_size(obj: &Object) -> usize {
        Self::estimate_size_depth(obj, 8)
    }

    /// Rough estimate of an Object's heap size in bytes.
    /// Recurses into nested containers up to `depth` levels to avoid
    /// both underestimation and stack overflow on adversarial input.
    fn estimate_size_depth(obj: &Object, depth: u8) -> usize {
        if depth == 0 {
            return 64;
        }
        match obj {
            Object::Stream { dict, data } => {
                let dict_size: usize = dict
                    .iter()
                    .map(|(k, v)| k.len() + 32 + Self::estimate_size_depth(v, depth - 1))
                    .sum();
                data.len() + dict_size + 64
            }
            Object::Dictionary(d) => {
                let inner: usize = d
                    .iter()
                    .map(|(k, v)| k.len() + 32 + Self::estimate_size_depth(v, depth - 1))
                    .sum();
                inner + 64
            }
            Object::Array(a) => {
                let inner: usize = a
                    .iter()
                    .map(|v| Self::estimate_size_depth(v, depth - 1))
                    .sum();
                inner + 64
            }
            Object::String(s) => s.len() + 32,
            Object::Name(s) => s.len() + 32,
            _ => 32,
        }
    }
}

// Per-thread resolving stack and recursion depth for load_object.
// Thread-local storage avoids document-global lock contention and prevents
// false "circular reference" errors when two threads resolve the same object
// concurrently (#398 Race C).
thread_local! {
    static RESOLVING_STACK: RefCell<HashSet<ObjectRef>> = RefCell::new(HashSet::new());
    static RECURSION_DEPTH: RefCell<u32> = const { RefCell::new(0) };
}

/// Modified by DocTwill: an object that this thread is resolving, marked as
/// long as this lives. A panic inside is caught further out, and the thread
/// goes on with the next file, where the same number is another object.
struct Resolving(ObjectRef);

impl Resolving {
    fn enter(id: ObjectRef) -> Self {
        RESOLVING_STACK.with(|s| s.borrow_mut().insert(id));
        RECURSION_DEPTH.with(|d| *d.borrow_mut() += 1);
        Self(id)
    }
}

impl Drop for Resolving {
    fn drop(&mut self) {
        RECURSION_DEPTH.with(|d| *d.borrow_mut() -= 1);
        RESOLVING_STACK.with(|s| s.borrow_mut().remove(&self.0));
    }
}

/// Modified by DocTwill: the runs in the top and bottom bands of each page,
/// with their boxes, indexed by page. See [`PdfDocument::band_runs`].
pub type BandRuns = std::sync::Arc<Vec<Vec<(crate::geometry::Rect, String)>>>;

/// Modified by DocTwill: the runs kept from the bands of one page, the first
/// that the page draws with a finite box. Running lines take a few dozen runs;
/// a hostile page can draw tens of thousands there, and the reader of running
/// lines (`MAX_ROWS` in doctwill-parsers) looks at no more than these.
pub const BAND_RUNS: usize = 5_000;

/// One registered running-header/footer signature: the earliest page it was
/// observed on (kept intact — often a cover-page title echoed by later
/// pages), and every `(page, bbox)` it was recorded at. The latter backs
/// `mark_running_artifact_spans`'s position check — text equality on a
/// short/degenerate signature (e.g. "#a", any digit-collapsed shape)
/// doesn't distinguish a genuine running page number from unrelated
/// per-page content (a form line-item label like "1a"/"2a", a chapter
/// numeral) that happens to normalize the same way but sits in a
/// different place on every page.
struct RunningArtifactSignature {
    first_seen_page: usize,
    occurrences: Vec<(usize, crate::geometry::Rect)>,
}

// The page stream and each annotation appearance can be read more than
// once. Retain a single diagnostic per source, in a stable order.
type UnmappedRuns = std::collections::BTreeMap<Option<(u32, u16)>, UnreadableText>;

struct UnreadableText {
    count: usize,
    fonts: Vec<String>,
    adjacent: bool,
}

#[derive(Default)]
struct RawPage {
    spans: Vec<TextSpan>,
    drawings: Vec<Vec<TextSpan>>,
    glyphs: Option<Vec<TextChar>>,
}

/// A pending page is handed to the caller only once. After merging
/// a page may have many fewer spans than the buffer originally held.
struct PendingPage {
    spans: Box<[TextSpan]>,
    glyphs: Option<PendingGlyphs>,
}

impl PendingPage {
    fn into_raw(self) -> RawPage {
        RawPage {
            spans: self.spans.into_vec(),
            drawings: Vec::new(),
            glyphs: self.glyphs.map(PendingGlyphs::into_chars),
        }
    }
}

/// Most adjacent characters on a horizontal line have identical vertical
/// geometry. Share those exact bits only until the page is first requested.
#[derive(Clone, Copy, PartialEq, Eq)]
struct GlyphLine {
    y: u32,
    height: u32,
    size: u32,
    rotation: u32,
}

impl GlyphLine {
    fn of(c: &TextChar) -> Self {
        Self {
            y: c.bbox.y.to_bits(),
            height: c.bbox.height.to_bits(),
            size: c.font_size.to_bits(),
            rotation: c.rotation_degrees.to_bits(),
        }
    }
}

struct GlyphPosition {
    x: f32,
    width: f32,
    ch: char,
}

enum PendingGlyphs {
    Plain(Box<[TextChar]>),
    Lines {
        positions: Box<[GlyphPosition]>,
        lines: Box<[(usize, GlyphLine)]>,
    },
}

impl PendingGlyphs {
    fn new(chars: Vec<TextChar>) -> Self {
        if chars.len() < 64
            || chars.iter().any(|c| {
                c.bbox.x.to_bits() != c.origin_x.to_bits()
                    || c.bbox.y.to_bits() != c.origin_y.to_bits()
                    || c.bbox.width.to_bits() != c.advance_width.to_bits()
            })
        {
            return Self::Plain(chars.into_boxed_slice());
        }
        let mut lines = Vec::new();
        let mut last = None;
        for (i, c) in chars.iter().enumerate() {
            let line = GlyphLine::of(c);
            if last != Some(line) {
                if lines.len() >= chars.len() / 4 {
                    return Self::Plain(chars.into_boxed_slice());
                }
                lines.push((i, line));
                last = Some(line);
            }
        }
        let positions = chars
            .iter()
            .map(|c| GlyphPosition {
                x: c.bbox.x,
                width: c.bbox.width,
                ch: c.char,
            })
            .collect();
        Self::Lines {
            positions,
            lines: lines.into_boxed_slice(),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Plain(chars) => std::mem::size_of_val(&**chars),
            Self::Lines { positions, lines } => {
                std::mem::size_of_val(&**positions)
                    + std::mem::size_of_val(&**lines)
                    + 4 * std::mem::size_of::<usize>()
            }
        }
    }

    fn into_chars(self) -> Vec<TextChar> {
        let (positions, lines) = match self {
            Self::Plain(chars) => return chars.into_vec(),
            Self::Lines { positions, lines } => (positions, lines),
        };
        let mut result = Vec::with_capacity(positions.len());
        for (i, &(start, line)) in lines.iter().enumerate() {
            let end = lines.get(i + 1).map_or(positions.len(), |(at, _)| *at);
            let y = f32::from_bits(line.y);
            for p in &positions[start..end] {
                result.push(TextChar {
                    char: p.ch,
                    bbox: crate::geometry::Rect {
                        x: p.x,
                        y,
                        width: p.width,
                        height: f32::from_bits(line.height),
                    },
                    font_size: f32::from_bits(line.size),
                    rotation_degrees: f32::from_bits(line.rotation),
                    origin_x: p.x,
                    origin_y: y,
                    advance_width: p.width,
                });
            }
        }
        result
    }
}

/// The first page asks for header signatures before the other pages are read.
/// Keep the unmarked spans until each page takes ownership, within a byte
/// budget independent of page count. Empty pages need no storage.
#[derive(Default)]
struct PendingSpans {
    pages: HashMap<usize, PendingPage>,
    remaining: usize,
    glyphs_full: bool,
}

impl PendingSpans {
    // At most a quarter of the object cache budget, including spare capacity.
    const LIMIT: usize = DEFAULT_OBJECT_CACHE_MAX_BYTES / 4;

    fn glyph_room(&self) -> usize {
        if self.glyphs_full {
            0
        } else {
            self.remaining
        }
    }

    fn keep(&mut self, page: usize, spans: Vec<TextSpan>, glyphs: Option<Vec<TextChar>>) {
        if spans.is_empty() {
            return;
        }
        // Budget the backing store and each owned buffer, not just the glyphs.
        // Allow for the hash bucket, slack in the index and allocator headers.
        let mut bytes = 4 * std::mem::size_of::<(usize, PendingPage)>()
            + spans.len() * std::mem::size_of::<TextSpan>();
        for span in &spans {
            bytes += span.text.capacity()
                + span.font_name.capacity()
                + (span.char_widths.capacity() + span.char_x_offsets.capacity())
                    * std::mem::size_of::<f32>()
                + 4 * 2 * std::mem::size_of::<usize>();
            if bytes > self.remaining {
                self.glyphs_full = true;
                return;
            }
        }
        self.remaining -= bytes;
        let mut glyphs = glyphs.map(PendingGlyphs::new);
        if let Some(chars) = &glyphs {
            let size = chars.bytes();
            if size <= self.remaining {
                self.remaining -= size;
            } else {
                self.glyphs_full = true;
                glyphs = None;
            }
        }
        self.pages.insert(
            page,
            PendingPage {
                spans: spans.into_boxed_slice(),
                glyphs,
            },
        );
    }
}

/// PDF document.
///
/// This structure represents an open PDF document, providing access to:
/// - Document metadata (version, catalog, trailer)
/// - Page information (count, page tree)
/// - Object loading and dereferencing
///
/// # Memory management
///
/// The document maintains several internal caches for performance. The main
/// object cache is bounded at 64 MB (see `DEFAULT_OBJECT_CACHE_MAX_BYTES`)
/// uses FIFO eviction to prevent unbounded heap growth when processing
/// many pages sequentially.
pub struct PdfDocument {
    /// Only the first load of each object may populate the caches.
    load_lock: Mutex<()>,
    /// The source is shared by all readers. A lookup has no shared cursor
    /// that another thread inspecting an XObject could move.
    pub source_bytes: Vec<u8>,
    /// Live uncompressed objects in file order. This also bounds recovery
    /// when a stream declares the wrong length or is missing its terminator.
    object_offsets: Vec<u64>,
    /// PDF version (major, minor)
    version: (u8, u8),
    /// Cross-reference table mapping object IDs to byte offsets
    xref: CrossRefTable,
    /// Recovery rebuilt the file index instead of using the supplied one.
    xref_reconstructed: bool,
    /// Trailer dictionary
    trailer: Object,
    /// Cache for loaded objects to avoid re-parsing.
    /// Bounded at [`DEFAULT_OBJECT_CACHE_MAX_BYTES`] with FIFO eviction to
    /// prevent unbounded heap growth during multi-page extraction.
    object_cache: Mutex<BoundedObjectCache>,
    /// Encryption handler (if PDF is encrypted).
    /// Wrapped in RefCell for interior mutability (lazy initialization from &self).
    encryption_handler: Mutex<Option<EncryptionHandler>>,
    /// ObjectRef of the /Encrypt dictionary, cached so its strings are
    /// skipped during per-object string decryption. The entries in the
    /// encryption dict (/O, /U, /OE, /UE, /Perms, …) are key material used
    /// to derive the encryption key, not ciphertext, and must never be
    /// passed through `decrypt_string`.
    encrypt_dict_ref: Mutex<Option<ObjectRef>>,
    /// Font cache keyed by indirect ObjectRef to avoid re-parsing fonts across pages.
    /// Arc-wrapped to eliminate deep cloning when populating per-page TextExtractor.
    /// Bounded at 512 entries — TeX PDFs can create unique font objects per page.
    font_cache: Mutex<BoundedEntryCache<ObjectRef, Arc<crate::fonts::FontInfo>>>,
    pub(crate) font_turns: crate::cache::Turns,
    /// The programs of fonts that are in use, and whether they are compact ones
    /// (`/FontFile3`). Fonts with the same program share its bytes.
    font_programs: Mutex<HashMap<(ObjectRef, bool), std::sync::Weak<Vec<u8>>>>,
    /// Font dictionaries sharing a FontFile2 stream share its parsed
    /// cmap as well. Distinct indirect objects retain separate mappings.
    program_cmaps: Mutex<
        BoundedEntryCache<ObjectRef, Arc<std::sync::OnceLock<Option<crate::fonts::TrueTypeCMap>>>>,
    >,
    /// Cached font sets keyed by /Font dictionary ObjectRef.
    /// Pages sharing the same /Font dict skip the entire load_fonts() loop.
    /// Bounded at 256 entries.
    font_set_cache: Mutex<BoundedEntryCache<ObjectRef, Vec<(String, Arc<crate::fonts::FontInfo>)>>>,
    /// Fingerprint-based font set cache for direct /Font dictionaries.
    /// Keyed by sorted font ObjectRefs hash, catches pages with different
    /// /Resources but same font references. Bounded at 256 entries.
    font_fingerprint_cache:
        Mutex<BoundedEntryCache<u64, Vec<(String, Arc<crate::fonts::FontInfo>)>>>,
    /// Name-based font set cache keyed by hash of sorted font names.
    /// Catches pages with different font ObjectRefs but the same font name→base font
    /// mapping (common in PDFs that create new font objects per page).
    /// Stores the resolved font set (Arc-wrapped to avoid cloning) plus a combined
    /// identity hash over ALL fonts for verification before reuse. Bounded at 256 entries.
    font_name_set_cache:
        Mutex<BoundedEntryCache<u64, (Arc<Vec<(String, Arc<crate::fonts::FontInfo>)>>, u64)>>,
    /// Per-font identity cache keyed by font_identity_hash (BaseFont + Subtype + Encoding +
    /// ToUnicode + FontDescriptor + DescendantFonts references). Skips expensive
    /// `FontInfo::from_dict()` when a structurally identical font was already parsed.
    /// Bounded at 512 entries.
    font_identity_cache: Mutex<BoundedEntryCache<u64, Arc<crate::fonts::FontInfo>>>,
    /// Per-object `font_identity_hash_cheap`, memoized. An object's content is
    /// fixed within a document, so the Layer-4 cache guard (#408) need not
    /// re-load and re-hash each font's `/Widths` on every page.
    font_id_hash_cache: Mutex<HashMap<ObjectRef, u64>>,
    /// Cached structure tree (None = not yet checked, Some(None) = untagged, Some(Some) = tagged).
    /// Uses Arc to avoid expensive deep clones on every page extraction.
    /// Mutex provides interior mutability for `&self` read-path methods (#398).
    structure_tree_cache: Mutex<Option<Option<Arc<crate::structure::StructTreeRoot>>>>,
    /// Cached per-page structure tree traversal results.
    /// Built once from the structure tree, then O(1) lookup per page.
    /// Mutex provides interior mutability for `&self` read-path methods (#398).
    structure_content_cache: Mutex<Option<HashMap<u32, Vec<crate::structure::OrderedContent>>>>,
    /// Cached resolved structure-tree `/ActualText` scopes.
    ///
    /// `None` = not yet built, `Some(None)` = built and the document has
    /// no resolvable ActualText (untagged, or every bearing element
    /// dropped during finalisation), `Some(Some(idx))` = built.
    ///
    /// Mirrors `structure_tree_cache` so every extraction surface
    /// applies tree-scope ActualText consistently without re-walking the
    /// structure tree. Decoupled from `/MarkInfo /Suspects`: producer-
    /// supplied ActualText is trusted regardless of Suspects (it is
    /// content replacement, not reading order — see
    /// `actualtext_index`).
    actualtext_index_cache: Mutex<Option<Option<Arc<crate::structure::ActualTextIndex>>>>,
    /// Per-page set of MCIDs whose marked-content sequence carried an
    /// inline `/ActualText` property (ISO 32000-1:2008 §14.6).
    ///
    /// Populated by `extract_spans_impl` from the text extractor's
    /// per-call detection: the per-page entry is REPLACED on each
    /// extraction so MC-scope precedence reflects the latest run, not
    /// stale data from an earlier filter set.
    ///
    /// The struct-tree-scope ActualText applier consults this set to
    /// enforce the precedence rule: the MC-scope (inline) replacement
    /// is the innermost and most specific declaration for the MCID
    /// it covers, so a struct-tree-scope `/ActualText` on an ancestor
    /// element must NOT override it.
    pub(crate) mc_actualtext_mcids: Mutex<HashMap<usize, HashSet<u32>>>,
    /// Visible text with no Unicode mapping. Page reads may run concurrently
    /// or be served from cache, so diagnostics belong to the document.
    unmapped_fonts: Mutex<HashMap<usize, UnmappedRuns>>,
    default_off: std::sync::OnceLock<HashSet<String>>,
    substitute_fonts: Mutex<HashMap<usize, Vec<String>>>,
    /// Borrow tables from the structure tree using a single index.
    table_elements_cache: std::sync::OnceLock<crate::structure::table_extractor::TableIndex>,
    /// Tagged tables with merged cells by page, from top to bottom.
    table_shapes: Mutex<HashMap<usize, Vec<crate::structure::TableShape>>>,
    /// The first rows of tagged tables that go on over the page, by the number
    /// of the table. A later page can print them again.
    table_heads: Mutex<HashMap<usize, Vec<crate::structure::TableRow>>>,
    /// Page object cache keyed by page index to avoid re-traversing the page tree.
    /// The page tree structure is static (§7.7.3.2), so pages can be safely cached.
    /// Mutex provides interior mutability for `&self` read-path methods (#398).
    page_cache: Mutex<HashMap<usize, Arc<Object>>>,
    /// Unique leaves in /Kids order. An annotation may not be assigned
    /// to an orphan recovered by scanning objects outside the page tree.
    annotation_pages: std::sync::OnceLock<Vec<ObjectRef>>,
    /// Whether the bulk page tree walk has been attempted (successful or not).
    /// Prevents re-walking the tree on every cache miss for malformed PDFs.
    page_cache_populated: AtomicBool,
    /// Cached object offsets from full file scan (built on first xref miss).
    /// Maps object number to byte offset in file.
    scanned_object_offsets: Mutex<Option<HashMap<u32, u64>>>,
    /// Whether the one-time object-stream recovery sweep has been attempted.
    /// See `recover_from_object_streams`. Separate from the scanned offsets
    /// cache because the sweep is only triggered on free-entry misses that
    /// also failed the file-body scan — the common path never needs it.
    objstm_recovery_done: Mutex<bool>,
    /// Cache of XObject refs known to NOT be Form XObjects (i.e., Image or unknown).
    /// Used by text extraction to skip expensive full-object loads for images.
    image_xobject_cache: Mutex<HashSet<ObjectRef>>,
    pub(crate) rendered_images: Mutex<crate::rendering::image_cache::ImageCache>,
    /// Document-level cache of Form XObject refs whose streams contain NO text
    /// operators (BT) and no nested Do invocations. Persists across pages so that
    /// shared graphics-only XObjects (watermarks, logos, chart elements) are
    /// decompressed and scanned at most once across the entire document.
    pub(crate) xobject_text_free_cache: Mutex<HashSet<ObjectRef>>,
    /// Cache of decompressed Form XObject streams. Bounded at 50MB total.
    /// Avoids repeated FlateDecode decompression of shared Form XObjects.
    pub(crate) xobject_stream_cache: Mutex<HashMap<ObjectRef, std::sync::Arc<Vec<u8>>>>,
    pub(crate) xobject_stream_cache_bytes: AtomicUsize,
    /// Span results for forms with their own resources. Each placement
    /// (reference and rounded CTM) also checks the inherited font on reuse.
    pub(crate) xobject_spans_cache:
        Mutex<BoundedEntryCache<(ObjectRef, [i64; 6]), crate::extractors::text::FormSpans>>,
    /// LRU cache of decompressed page content streams, keyed by page index.
    page_content_cache: Mutex<crate::cache::PageContents>,
    /// LRU cache of postprocessed [`TextSpan`]s per page. `to_markdown`/`to_html`
    /// reach `extract_spans` twice per page — once directly, once via
    /// `extract_page_tables` → `extract_words` → `page_reading_order`; this serves
    /// the second from cache.
    page_spans_cache:
        Mutex<BoundedEntryCache<usize, (Arc<Vec<TextSpan>>, Arc<Vec<Vec<TextSpan>>>)>>,
    /// Per-page character cache for the unfiltered (`extract_chars`) result.
    /// `postprocess_spans` needs the same char sequence the public API returns,
    /// so without this every span extraction re-parses the content stream a
    /// second time purely to stamp per-glyph x-origins.
    page_chars_cache: Mutex<BoundedEntryCache<usize, std::sync::Arc<Vec<crate::layout::TextChar>>>>,
    /// Only the document loader can establish that page order does not affect fonts.
    reuse_header_spans: bool,
    pending_spans: Mutex<PendingSpans>,
    /// Cached signatures of running headers/footers detected via cross-page
    /// repetition. A span whose normalized text matches a signature
    /// sits near the top/bottom of the page is treated as an artifact.
    /// Populated lazily on first access; `Some(set)` with an empty set
    /// means detection ran and found nothing (vs `None` = not yet run).
    /// Signatures of running headers/footers plus the first page index where
    /// each signature was observed. Used to mark repeat occurrences as
    /// pagination artifacts while keeping the first appearance intact — the
    /// first appearance is often the document's cover-page title that just
    /// happens to echo into the header band on every page (B3: pdfa_010
    /// would otherwise drop "University of Oklahoma 2009"). Keyed by
    /// normalized signature — see [`RunningArtifactSignature`]. Each
    /// signature's occurrences are narrowed to a single geometrically-
    /// consistent cluster by `ensure_position_consistency` before this map
    /// is populated — see `ensure_running_artifact_signatures`.
    running_artifact_signatures:
        Mutex<Option<std::sync::Arc<std::collections::HashMap<String, RunningArtifactSignature>>>>,
    /// Modified by DocTwill: every run that the same pass found in the top and
    /// bottom bands of each page, with its box, indexed by page. A reader can
    /// compare the margins of pages close by without reading them again.
    running_band: Mutex<Option<BandRuns>>,
    /// Modified by DocTwill: the size of most letters of the document, to half
    /// a point, from the same pass. `None` until it has run, and for a
    /// document of one page.
    running_text_size: Mutex<Option<f32>>,
    /// Document-wide article threads (`/Threads`), parsed once. Reading-order
    /// resolution consults them per page, and parsing walks the whole page
    /// tree — so without this the cost per page scaled with the document.
    article_threads_cache: Mutex<Option<std::sync::Arc<Vec<crate::structure::ArticleThread>>>>,
    /// Memoised result of [`PdfDocument::output_intent_cmyk_profile`].
    ///
    /// The accessor walks `/OutputIntents` and decodes + parses the ICC
    /// stream every call. The hot transparency / overprint paths invoke
    /// it once per paint and the parse is non-trivial (qcms / lcms2
    /// header validation + LUT decode on a profile blob that can be
    /// hundreds of KB), so the result is cached for the document
    /// lifetime here. `Some(None)` means "checked once, no usable CMYK
    /// OutputIntent" — distinct from `None` (not yet checked).
    output_intent_cmyk_profile_cache:
        Mutex<Option<Option<std::sync::Arc<crate::color::IccProfile>>>>,
    /// Accumulated extraction warnings for programmatic inspection.
    /// Populated when silent fallbacks occur (font not found, CMap absent, etc.).
    /// Retrieve with [`PdfDocument::warnings`]; drain with [`PdfDocument::take_warnings`].
    accumulated_warnings: Mutex<Vec<String>>,
    /// structured warnings accumulator. Each
    /// internal warning site that previously only called `log::warn!`
    /// can additionally push a typed [`crate::extractors::warnings::Warning`]
    /// here, letting callers retrieve diagnostics as structured data
    /// (via [`PdfDocument::structured_warnings`]) instead of parsing
    /// stderr text. The existing String-list `accumulated_warnings`
    /// stays for back-compat.
    warning_sink: crate::extractors::warnings::WarningSink,
    flattened_tags: AtomicBool,
    incomplete_operands: AtomicBool,
}

// Compile-time verification that PdfDocument is Send + Sync.
const _: () = {
    fn _assert_send_sync<T: Send + Sync>() {}
    fn _check() {
        _assert_send_sync::<PdfDocument>();
    }
};

impl std::fmt::Debug for PdfDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfDocument")
            .field("version", &self.version)
            .field("xref_entries", &self.xref.len())
            .field("cached_objects", &self.object_cache.lock_or_recover().len())
            .finish_non_exhaustive()
    }
}

/// Scan raw file bytes for candidate ObjStm positions.
///
/// Each hit is `(object_number, byte_offset_of_N_G_obj_header)`. We look
/// for the shape `N G obj ... /Type /ObjStm` within a small window after
/// each object header so that the caller can then `load_uncompressed_object`
/// at exactly that offset without parsing the whole file body.
///
/// The scan is intentionally tolerant: it doesn't require `/Type`
/// `/ObjStm` to be separated by whitespace (many producers write
/// `/Type/ObjStm`), doesn't anchor on any particular position within the
/// header, and doesn't rely on xref entries being correct — which is the
/// whole point of the recovery path it serves.
fn find_objstm_candidates(content: &[u8]) -> Vec<(u32, u64)> {
    const DICT_PEEK_BYTES: usize = 2048;
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < content.len() {
        let valid_start = pos == 0
            || content[pos - 1] == b'\n'
            || content[pos - 1] == b'\r'
            || content[pos - 1] == b' ';
        if !valid_start || !content[pos].is_ascii_digit() {
            pos += 1;
            continue;
        }
        let header_start = pos;

        // Parse N (object number)
        let num_start = pos;
        while pos < content.len() && content[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos >= content.len() || content[pos] != b' ' {
            pos = header_start + 1;
            continue;
        }
        let obj_num: u32 = match std::str::from_utf8(&content[num_start..pos])
            .ok()
            .and_then(|s| s.parse().ok())
        {
            Some(n) => n,
            None => {
                pos = header_start + 1;
                continue;
            }
        };
        pos += 1;

        // Parse G (generation)
        let gen_start = pos;
        while pos < content.len() && content[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos >= content.len() || content[pos] != b' ' {
            pos = header_start + 1;
            continue;
        }
        if std::str::from_utf8(&content[gen_start..pos])
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .is_none()
        {
            pos = header_start + 1;
            continue;
        }
        pos += 1;

        // Require literal "obj"
        if pos + 3 > content.len() || &content[pos..pos + 3] != b"obj" {
            pos = header_start + 1;
            continue;
        }

        // Peek up to DICT_PEEK_BYTES ahead for `/Type` followed (after
        // optional whitespace) by `/ObjStm`. We don't decompress — the
        // ObjStm dict header is always uncompressed plaintext even when
        // the stream body is Flate-encoded.
        let window_end = (pos + DICT_PEEK_BYTES).min(content.len());
        let window = &content[pos..window_end];
        if contains_objstm_marker(window) {
            out.push((obj_num, header_start as u64));
        }

        pos = header_start + 1;
    }
    out
}

fn contains_objstm_marker(window: &[u8]) -> bool {
    // Tolerant match: find `/Type` then allow optional whitespace before `/ObjStm`.
    let mut i = 0;
    while i + 5 <= window.len() {
        if &window[i..i + 5] == b"/Type" {
            let mut j = i + 5;
            while j < window.len()
                && (window[j] == b' '
                    || window[j] == b'\t'
                    || window[j] == b'\r'
                    || window[j] == b'\n')
            {
                j += 1;
            }
            if j + 7 <= window.len() && &window[j..j + 7] == b"/ObjStm" {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Append ink names declared by `Separation` and `DeviceN` colour spaces
/// in `cs_dict` to `out`. Reserved colorants `/All` and `/None` (§8.6.6.4)
/// are skipped. Caller is responsible for deduping across multiple calls.
///
/// When `doc` is `Some`, indirect references inside each colour-space array
/// (e.g. a DeviceN whose names list is `4 0 R` rather than inline) are
/// resolved. Tools that hand-build inline arrays and don't need indirection
/// resolution can pass `None`.
///
/// Used by both [`PdfDocument::get_page_inks`] and
/// [`PdfDocument::get_page_inks_deep`] so the per-colorant rules live in
/// exactly one place.
fn extract_inks_from_color_space_dict(
    cs_dict: &std::collections::HashMap<String, Object>,
    doc: Option<&PdfDocument>,
    out: &mut Vec<String>,
) {
    let mut visited: std::collections::HashSet<ObjectRef> = std::collections::HashSet::new();
    for cs_def in cs_dict.values() {
        collect_inks_from_color_space(cs_def, doc, out, &mut visited, 0);
    }
}

/// Inner walker — surfaces inks from a single colour-space definition.
/// Factored out of [`extract_inks_from_color_space_dict`] so the
/// Pattern arm can recurse into its underlying colour space without
/// requiring a synthetic single-entry dict.
///
/// **Cycle handling:** the Pattern arm recurses into the underlying
/// colour space (§8.7.3.1). A self-referential array such as
/// `5 0 obj [/Pattern 5 0 R]` would otherwise blow the stack, so
/// indirect references are de-duplicated via `visited` (keyed on
/// `ObjectRef`) and total depth is capped at `MAX_RECURSION_DEPTH`
/// — the same backstop used by [`PdfDocument::walk_form_xobject_tree_for_inks`].
fn collect_inks_from_color_space(
    cs_def: &Object,
    doc: Option<&PdfDocument>,
    out: &mut Vec<String>,
    visited: &mut std::collections::HashSet<ObjectRef>,
    depth: u32,
) {
    if depth >= MAX_RECURSION_DEPTH {
        return;
    }
    let deref = |obj: &Object| -> Object {
        match (obj.as_reference(), doc) {
            (Some(r), Some(d)) => d.load_object(r).unwrap_or_else(|_| obj.clone()),
            _ => obj.clone(),
        }
    };

    let arr = match cs_def.as_array() {
        Some(a) => a,
        None => return,
    };
    if arr.len() < 2 {
        return;
    }
    let cs_type = match arr.first().and_then(Object::as_name) {
        Some(n) => n,
        None => return,
    };
    match cs_type {
        "Pattern" => {
            // ISO 32000-1 §8.7.3.1: a Pattern colour space's
            // optional second array element is the underlying
            // colour space (uncoloured Tiling carries the
            // underlying space's tints). Recurse so a Pattern
            // with /Separation or /DeviceN underlying surfaces
            // the spot colorants for plate allocation.
            //
            // Guard against self-referential cycles (e.g.
            // `5 0 obj [/Pattern 5 0 R]`): an indirect underlying
            // ref is recorded in `visited`; a repeat hit terminates
            // the recursion silently.
            if let Some(r) = arr[1].as_reference() {
                if !visited.insert(r) {
                    return;
                }
            }
            let underlying = deref(&arr[1]);
            collect_inks_from_color_space(&underlying, doc, out, visited, depth + 1);
        }
        "Separation" => {
            // §8.6.6.2: [/Separation /InkName /AlternateCS /TintTransform].
            // The name slot is usually inline but resolve indirects for safety.
            let name_obj = deref(&arr[1]);
            if let Some(ink) = name_obj.as_name() {
                if ink != "All" && ink != "None" {
                    out.push(ink.to_string());
                }
            }
        }
        "DeviceN" => {
            // §8.6.6.5: [/DeviceN <names-array> /AlternateCS /TintTransform <attrs>].
            // The names array is commonly emitted as an indirect reference
            // when the same colorant set is shared across multiple DeviceN
            // spaces; resolve before unpacking the names.
            let names_obj = match arr.get(1) {
                Some(o) => deref(o),
                None => return,
            };
            // ISO 32000-1 §8.6.6.5 / Table 73: the optional 5th array
            // element is the attributes dictionary. When its `/Process`
            // sub-dictionary declares a `/Components` array, those names
            // are PROCESS colorants (riding the page's process plates),
            // not spot inks. The same rule applies whether the attrs
            // dict's `/Subtype` is `/DeviceN` (the default, PDF 1.6) or
            // `/NChannel` (PDF 1.7 stricter subtype) — §8.6.6.5 names the
            // /Process key on both subtypes. Build the process-name set
            // here so the colorants loop can filter against it.
            let process_names: std::collections::HashSet<String> = arr
                .get(4)
                .map(&deref)
                .as_ref()
                .and_then(Object::as_dict)
                .and_then(|attrs| attrs.get("Process"))
                .map(&deref)
                .as_ref()
                .and_then(Object::as_dict)
                .and_then(|proc_dict| proc_dict.get("Components"))
                .map(&deref)
                .as_ref()
                .and_then(Object::as_array)
                .map(|comps| {
                    comps
                        .iter()
                        .filter_map(|o| o.as_name().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(inks) = names_obj.as_array() {
                for ink_obj in inks {
                    if let Some(ink) = ink_obj.as_name() {
                        if ink != "All" && ink != "None" && !process_names.contains(ink) {
                            out.push(ink.to_string());
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

/// Per-page MCID action computed from the
/// [`crate::structure::ActualTextIndex`].
///
/// Drives every consumer of struct-tree-scope `/ActualText`
/// (`extract_text`'s structure-order assembler, the raw-span applier,
/// and the ordered-span applier). The map is computed once per page
/// from the cached `ActualTextIndex` plus the visibility / MC-scope
/// filters; consumers then dispatch per MCID without re-walking the
/// structure tree.
#[derive(Debug, Clone)]
pub(crate) enum ActualTextAction {
    /// Replace this MCID's span text with the supplied string AND drop
    /// subsequent spans / MCIDs in the same consecutive-replacement
    /// run. Assigned to exactly one MCID per emitting run: the first
    /// visible MCID that is not exempted by MC-scope-wins.
    EmitAndSuppress(std::sync::Arc<str>),
    /// Suppress the raw glyphs for this MCID without emitting anything.
    /// Used for run continuations after the run's emission MCID, for
    /// suppress-only entries (non-first-page coverage of a multi-page
    /// ActualText scope), and for MCIDs in a fully-hidden run.
    Suppress,
}

/// The rotated reading frame a page's spans were mapped into.
///
/// A landscape table typeset on a portrait page carries a dominant text-matrix
/// rotation, and the row-major assembler only reads it correctly after the
/// spans are rotated upright. That map used to be an unwritten convention of
/// whichever local variable held the mapped spans, so every other page-space
/// value a converter compared them against — a `/Link` rectangle, a widget
/// `/Rect`, a table's bounding box — was silently in the wrong frame. Making
/// the frame a value means a consumer can map its own geometry into the same
/// one instead of having to know the convention.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ReadingFrame {
    /// Quadrant rotation applied, one of 90, 180 or 270.
    rot: u16,
    /// The media box the map was built against.
    llx: f32,
    lly: f32,
    w: f32,
    h: f32,
}

impl ReadingFrame {
    /// Map a page-space point into the frame.
    fn map_point(&self, x: f32, y: f32) -> (f32, f32) {
        let (rx, ry) = (x - self.llx, y - self.lly);
        let (mx, my) = match self.rot {
            90 => (ry, self.w - rx),
            180 => (self.w - rx, self.h - ry),
            270 => (self.h - ry, rx),
            _ => (rx, ry),
        };
        (self.llx + mx, self.lly + my)
    }

    /// Map a page-space rectangle into the frame.
    ///
    /// A quadrant rotation takes an axis-aligned rectangle to an axis-aligned
    /// rectangle, so mapping two opposite corners and normalising is exact
    /// rather than a bounding approximation.
    fn map_rect(&self, r: &crate::geometry::Rect) -> crate::geometry::Rect {
        let (x0, y0) = self.map_point(r.x, r.y);
        let (x1, y1) = self.map_point(r.x + r.width, r.y + r.height);
        crate::geometry::Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
    }

    /// Map a detected table's geometry into the frame.
    ///
    /// `extract_page_tables` works from page-space words and paths and returns
    /// page-space rectangles, so on a rotated-frame page the table's own boxes
    /// and the spans a converter tests against them are in different frames.
    /// Every ownership test then fails: the table renders, and the spans it
    /// should have claimed are emitted a second time as flow text beside it.
    fn map_table(&self, table: &mut crate::structure::Table) {
        if let Some(ref b) = table.bbox {
            table.bbox = Some(self.map_rect(b));
        }
        for row in &mut table.rows {
            for cell in &mut row.cells {
                if let Some(ref b) = cell.bbox {
                    cell.bbox = Some(self.map_rect(b));
                }
                // The runs a cell draws travel with it. Ownership is decided by
                // measuring a page span against the spans a cell renders, so
                // leaving these in page space puts the two sides of that
                // comparison in different frames: no cell claims the spans it
                // draws, and every one is emitted by the table and again as
                // prose beside it. Mapping the boxes alone was enough only
                // while ownership was a question about boxes.
                for span in &mut cell.spans {
                    self.map_span_origin(span);
                }
            }
        }
    }

    /// Map a span's origin into the frame, keeping its text-local extents.
    ///
    /// Rotated spans store text-local extents (origin, advance-along-the-run as
    /// `width`, font size as `height`), which already describe the run in its
    /// own upright frame, so only the origin moves.
    fn map_span_origin(&self, span: &mut crate::layout::TextSpan) {
        let (x, y) = self.map_point(span.bbox.x, span.bbox.y);
        span.bbox.x = x;
        span.bbox.y = y;
        span.rotation_degrees = 0.0;
    }
}

/// RAII borrow of the thread-local warning sink on behalf of one document.
///
/// See [`PdfDocument::sink_scope`] for why this exists.
pub(crate) struct SinkScope<'a> {
    doc: &'a PdfDocument,
    stashed: Vec<crate::extractors::warnings::Warning>,
}

impl Drop for SinkScope<'_> {
    fn drop(&mut self) {
        let mine = crate::extractors::warnings::drain_global_warnings();
        if !mine.is_empty() {
            self.doc.warning_sink.extend(mine);
        }
        crate::extractors::warnings::restore_global_warnings(std::mem::take(&mut self.stashed));
    }
}

/// What the geometry at a seam says about a soft-hyphen wrap.
///
/// ISO 32000-1:2008 §14.8.2.2.3 makes U+00AD a break offered *inside* a word,
/// so a marker with a letter on each side is either a wrap to close or a
/// coincidence to leave alone — and §9.4.2 puts the only evidence in the glyph
/// positions, which are gone once the text is assembled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoftHyphenSeam {
    /// A line wrap: the baseline dropped by about one line and the
    /// continuation returned to the left of where the previous run ended.
    Close,
    /// Neither a wrap nor contiguous glyphs. The marker has to survive, and
    /// the seam has to be made non-empty so nothing downstream reads string
    /// adjacency as page adjacency.
    Keep,
    /// Contiguous glyphs on one line — a word the file split into two runs.
    /// Left to the existing rule, which already closes it.
    Contiguous,
}

impl PdfDocument {
    /// Open a PDF document from in-memory bytes.
    ///
    /// This is the primary constructor for cases where
    /// the PDF data is already fully loaded in memory. This parses the PDF by
    /// wrapping the bytes in a memory reader and delegating to internal parsers.
    ///
    /// # Errors
    ///
    /// Returns an error if the PDF data is invalid, unsupported, or cannot be parsed.
    pub fn from_bytes(data: Vec<u8>) -> Result<Self> {
        Self::open_bytes(data)
    }

    /// Deprecated alias for `from_bytes`.
    #[deprecated(since = "0.3.15", note = "Use `from_bytes` instead")]
    pub fn open_from_bytes(data: Vec<u8>) -> Result<Self> {
        Self::from_bytes(data)
    }

    /// Open a PDF document from a file path.
    ///
    /// Reads the entire file into memory, then parses the PDF structure.
    /// This is the standard constructor for desktop/server environments.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The file cannot be opened or read
    /// - The PDF header is invalid
    /// - The cross-reference table is corrupted
    /// - The trailer dictionary is invalid
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let data = std::fs::read(path.as_ref())?;
        Self::from_bytes(data)
    }

    fn open_bytes(source_bytes: Vec<u8>) -> Result<Self> {
        let mut reader = Cursor::new(&source_bytes[..]);
        // Parse header with lenient mode by default (handle PDFs with binary prefixes)
        let (major, minor, header_offset) = parse_header(&mut reader, true)?;
        let version = (major, minor);

        // Whether the xref table below came from a full-file reconstruction
        // scan (vs. a parsed xref). Used to pre-seed the object-scan cache so
        // a later miss doesn't rescan the whole file a second time (#572).
        let mut xref_reconstructed = false;
        // SYNTHETIC objects a recovery invented (a rebuilt Catalog / page-tree
        // root for a truncated file). They have no byte offset, so they are
        // seeded into the object cache after the document is built. Empty in the
        // ordinary case.
        let mut synthetic_objects: Vec<(ObjectRef, Object)> = Vec::new();

        // Try to parse xref table normally
        let (mut xref, trailer) = match Self::try_open_regular(&mut reader) {
            Ok((xref, trailer)) => {
                // Success with regular parsing
                // However, if the xref is suspiciously small (< 5 entries), it's likely corrupted
                // Try reconstruction to get a complete table
                if xref.is_empty() {
                    log::warn!(
                        "Regular xref parsing succeeded but table is empty, attempting reconstruction"
                    );
                    xref_reconstructed = true;
                    let (x, t, syn) = Self::try_reconstruct_xref(&mut reader)?;
                    synthetic_objects = syn;
                    (x, t)
                } else {
                    // A valid xref can have any number of entries (§7.5.4).
                    // Small xrefs (e.g. portfolio PDFs with 3-4 objects) are perfectly
                    // normal — don't trigger expensive full-file reconstruction for them.
                    (xref, trailer)
                }
            }
            Err(e) => {
                log::warn!(
                    "Regular xref parsing failed: {}, attempting reconstruction",
                    e
                );

                // Fall back to xref reconstruction
                match Self::try_reconstruct_xref(&mut reader) {
                    Ok((reconstructed_xref, reconstructed_trailer, syn)) => {
                        log::info!("Successfully reconstructed xref table");
                        xref_reconstructed = true;
                        synthetic_objects = syn;
                        (reconstructed_xref, reconstructed_trailer)
                    }
                    Err(recon_err) => {
                        log::error!("XRef reconstruction also failed: {}", recon_err);
                        return Err(e); // Return original error
                    }
                }
            }
        };

        // If PDF header is not at byte 0 (garbage-prepended), xref offsets may need adjustment.
        // The xref offsets are relative to the original PDF start, but file positions are
        // shifted by header_offset bytes.
        if header_offset > 0 {
            // Probe an object to decide whether xref offsets are off by
            // header_offset. Prefer /Root (common case), but the probe MUST
            // be seek-validatable: `validate_object_at_offset` returns true
            // for *compressed* entries without seeking, so a /Root that
            // lives in an object stream would falsely report "no shift
            // needed" and leave every uncompressed offset wrong. Use /Root
            // only when its entry is in-use + uncompressed; otherwise (no
            // /Root — issue #509 — or a compressed /Root) fall back to the
            // first in-use uncompressed object.
            let probe = get_root_ref_from_trailer(&trailer)
                .filter(|r| {
                    xref.get(r.id).is_some_and(|e| {
                        e.in_use && e.entry_type == crate::xref::XRefEntryType::Uncompressed
                    })
                })
                .or_else(|| first_in_use_uncompressed(&xref));
            if let Some(probe_ref) = probe {
                if !validate_object_at_offset(&mut reader, &xref, probe_ref) {
                    log::info!(
                        "Probe object {} not loadable at xref offset, adjusting all offsets by header_offset={}",
                        probe_ref.id, header_offset
                    );
                    xref.shift_offsets(header_offset);
                }
            }
        }

        // Validate the /Root catalog is actually loadable. If not, the xref data is
        // corrupt despite parsing successfully — fall back to reconstruction.
        let (xref, trailer) = if !validate_root_loadable(&mut reader, &xref, &trailer) {
            log::warn!(
                "Root object not loadable after xref parse, falling back to xref reconstruction"
            );
            match Self::try_reconstruct_xref(&mut reader) {
                Ok((x, t, syn)) => {
                    xref_reconstructed = true;
                    synthetic_objects = syn;
                    (x, t)
                }
                Err(_) => (xref, trailer), // Use original if reconstruction also fails
            }
        } else {
            (xref, trailer)
        };

        // #572: a reconstruction scan already located every uncompressed
        // "N G obj" in the file, so a later scan_for_object full-file rescan
        // (on the first object miss) would find nothing new — it just repeats
        // the work, the ~25 s "first extract_text" cost on corrupt-xref
        // polyglots. Pre-seed the scan-offset cache from the reconstructed
        // table so that first miss is O(1). Only do this when reconstructed:
        // a normal (parsed) xref may be legitimately partial, and there the
        // full scan is the intended recovery path.
        let prepopulated_scan: Option<HashMap<u32, u64>> = if xref_reconstructed {
            Some(
                xref.all_object_numbers()
                    .filter_map(|id| {
                        xref.get(id).and_then(|e| {
                            (e.in_use && e.entry_type == crate::xref::XRefEntryType::Uncompressed)
                                .then_some((id, e.offset))
                        })
                    })
                    .collect(),
            )
        } else {
            None
        };

        // A damaged xref can point inside the *previous* stream or even
        // inside its own header. Only an actual header can bound a read.
        let mut object_offsets: Vec<_> = xref
            .entries
            .iter()
            .filter_map(|(&id, entry)| {
                if !entry.in_use || entry.entry_type != crate::xref::XRefEntryType::Uncompressed {
                    return None;
                }
                let bytes = source_bytes.get(usize::try_from(entry.offset).ok()?..)?;
                let (number, _, _) = object_header(&bytes[..bytes.len().min(128)])?;
                (number.parse::<u32>().ok()? == id).then_some(entry.offset)
            })
            .collect();
        object_offsets.sort_unstable();

        // Note: Encryption initialization was originally lazy, but decode_stream_with_encryption
        // only has &self access which prevents initialization.
        // We now initialize eagerly to ensure the handler is ready when needed.
        let document = Self {
            load_lock: Mutex::new(()),
            source_bytes,
            object_offsets,
            version,
            xref,
            xref_reconstructed,
            trailer,
            object_cache: Mutex::new(BoundedObjectCache::new(DEFAULT_OBJECT_CACHE_MAX_BYTES)),
            encryption_handler: Mutex::new(None),
            encrypt_dict_ref: Mutex::new(None),

            font_cache: Mutex::new(BoundedEntryCache::new(512)),
            font_turns: Default::default(),
            font_programs: Mutex::default(),
            program_cmaps: Mutex::new(BoundedEntryCache::new(512)),
            font_set_cache: Mutex::new(BoundedEntryCache::new(256)),
            font_fingerprint_cache: Mutex::new(BoundedEntryCache::new(256)),
            font_name_set_cache: Mutex::new(BoundedEntryCache::new(256)),
            font_identity_cache: Mutex::new(BoundedEntryCache::new(512)),
            font_id_hash_cache: Mutex::new(HashMap::new()),
            structure_tree_cache: Mutex::new(None),
            structure_content_cache: Mutex::new(None),
            actualtext_index_cache: Mutex::new(None),
            mc_actualtext_mcids: Mutex::new(HashMap::new()),
            unmapped_fonts: Mutex::default(),
            default_off: std::sync::OnceLock::new(),
            substitute_fonts: Mutex::default(),
            table_elements_cache: std::sync::OnceLock::new(),
            table_shapes: Mutex::new(HashMap::new()),
            table_heads: Mutex::new(HashMap::new()),
            page_cache: Mutex::new(HashMap::new()),
            annotation_pages: std::sync::OnceLock::new(),
            page_cache_populated: AtomicBool::new(false),
            scanned_object_offsets: Mutex::new(prepopulated_scan),
            objstm_recovery_done: Mutex::new(false),
            image_xobject_cache: Mutex::new(HashSet::new()),
            rendered_images: Mutex::default(),
            xobject_text_free_cache: Mutex::new(HashSet::new()),
            xobject_stream_cache: Mutex::new(HashMap::new()),
            xobject_stream_cache_bytes: AtomicUsize::new(0),
            xobject_spans_cache: Mutex::new(BoundedEntryCache::new(
                DEFAULT_XOBJECT_CACHE_MAX_ENTRIES,
            )),
            page_content_cache: Mutex::new(crate::cache::PageContents::new()),
            page_spans_cache: Mutex::new(BoundedEntryCache::new(8)),
            page_chars_cache: Mutex::new(BoundedEntryCache::new(8)),
            reuse_header_spans: false,
            pending_spans: Mutex::default(),
            running_artifact_signatures: Mutex::new(None),
            running_band: Mutex::new(None),
            running_text_size: Mutex::new(None),
            article_threads_cache: Mutex::new(None),
            output_intent_cmyk_profile_cache: Mutex::new(None),
            accumulated_warnings: Mutex::new(Vec::new()),
            warning_sink: crate::extractors::warnings::WarningSink::new(),
            flattened_tags: AtomicBool::new(false),
            incomplete_operands: AtomicBool::new(false),
        };

        // Seed any SYNTHETIC recovery objects (a Catalog / page-tree root rebuilt
        // for a truncated file) into the object cache. They have no byte offset,
        // so `load_object` - which checks the cache before the xref - is the only
        // way to reach them. Done before encryption init so the /Root resolves.
        if !synthetic_objects.is_empty() {
            let mut cache = document.object_cache.lock_or_recover();
            for (obj_ref, obj) in synthetic_objects {
                // Pinned: there is no byte offset to re-read these from, so an
                // eviction would not cost a re-parse — it would lose the object.
                cache.insert_pinned(obj_ref, obj);
            }
        }

        // Initialize encryption immediately
        if let Err(e) = document.ensure_encryption_initialized() {
            log::error!("Failed to initialize encryption: {}", e);
            // We continue anyway, as it might just be an unsupported security handler
            // and maybe we can still read parts of the file (or fail later)
        } else if document.is_encrypted() {
            document.check_rc4_width();
        }

        Ok(document)
    }

    /// Some older RC4 crypt filters specify a short key even though V=4
    /// calls for 128 bits. Keep a working short key. Only on a decoding
    /// failure in the page tree can the tree itself prove the padded form.
    fn check_rc4_width(&self) {
        let padded = self
            .encryption_handler
            .lock_or_recover()
            .as_ref()
            .and_then(EncryptionHandler::padded_rc4);
        let Some(padded) = padded else { return };
        if !matches!(self.get_page_count_standard(), Err(Error::Decode(_))) {
            return;
        }
        // No other reader can see the document yet. Clear any strings
        // decrypted with the old width before loading the catalog again.
        let original = self.encryption_handler.lock_or_recover().replace(padded);
        self.object_cache.lock_or_recover().clear();
        if !matches!(self.get_page_count_standard(), Ok(1..)) {
            *self.encryption_handler.lock_or_recover() = original;
            self.object_cache.lock_or_recover().clear();
        }
    }

    /// Use the same authenticated cipher for in-memory PDF corrections,
    /// including the file key width selected when opening the page tree.
    #[doc(hidden)]
    pub fn update_cipher(&self) -> Option<EncryptionHandler> {
        let handler = self.encryption_handler.lock_or_recover();
        handler.as_ref().filter(|h| h.is_authenticated()).cloned()
    }

    /// Try to open the PDF using regular xref parsing.
    fn try_open_regular<R: Read + Seek>(reader: &mut R) -> Result<(CrossRefTable, Object)> {
        // Find xref table offset
        let xref_offset = find_xref_offset(reader)?;

        // Parse xref table
        let xref = parse_xref(reader, xref_offset)?;

        // Get trailer dictionary
        let trailer = if let Some(trailer_dict) = xref.trailer() {
            // XRef stream: trailer is already in the xref table
            Object::Dictionary(trailer_dict.clone())
        } else {
            // Traditional xref: parse trailer separately
            reader.seek(SeekFrom::Start(xref_offset))?;
            parse_trailer(reader)?
        };

        Ok((xref, trailer))
    }

    /// Try to reconstruct the xref table by scanning the file. The third tuple
    /// element is any SYNTHETIC objects (a rebuilt Catalog / page-tree root for a
    /// truncated file) the caller must seed into the object cache - empty in the
    /// ordinary case.
    fn try_reconstruct_xref<R: Read + Seek>(
        reader: &mut R,
    ) -> Result<(CrossRefTable, Object, Vec<(ObjectRef, Object)>)> {
        crate::xref_reconstruction::reconstruct_xref(reader)
    }

    /// Initialize encryption handler lazily if PDF is encrypted.
    ///
    /// PDF Spec: Section 7.6.1 - Encryption dictionary in trailer
    ///
    /// This checks for the /Encrypt entry in the trailer, loads it if it's a
    /// reference, and creates an encryption handler. It automatically attempts
    /// to authenticate with an empty password (common for PDFs with default encryption).
    ///
    /// This is called lazily the first time we need to decrypt something, after
    /// the document is fully constructed and can load objects.
    fn ensure_encryption_initialized(&self) -> Result<()> {
        // Already initialized?
        if self.encryption_handler.lock_or_recover().is_some() {
            return Ok(());
        }

        // Clone what we need from trailer to avoid borrow conflicts
        let (encrypt_ref, file_id) = {
            let trailer_dict = match self.trailer.as_dict() {
                Some(d) => d,
                None => return Ok(()), // No trailer dict, no encryption
            };

            // Check for /Encrypt entry
            let encrypt_entry = match trailer_dict.get("Encrypt") {
                Some(obj) => obj,
                None => {
                    log::debug!("PDF is not encrypted (no /Encrypt entry)");
                    return Ok(());
                }
            };

            // Clone the encrypt entry (we'll load it outside this block)
            let encrypt_ref = encrypt_entry.clone();

            // Get file ID (required for encryption key derivation)
            let file_id = match trailer_dict.get("ID") {
                Some(Object::Array(arr)) => {
                    if let Some(first_id) = arr.first() {
                        if let Some(id_bytes) = first_id.as_string() {
                            id_bytes.to_vec()
                        } else {
                            log::warn!(
                                "Invalid /ID array entry (not a string), using empty file ID"
                            );
                            vec![]
                        }
                    } else {
                        log::warn!("Empty /ID array, using empty file ID");
                        vec![]
                    }
                }
                _ => {
                    log::warn!("Missing or invalid /ID entry in trailer, using empty file ID");
                    vec![]
                }
            };

            (encrypt_ref, file_id)
        }; // End of borrow scope

        // Now load the encrypt object (dereference if needed)
        let encrypt_obj = match encrypt_ref {
            Object::Dictionary(_) => encrypt_ref,
            Object::Reference(obj_ref) => {
                log::debug!(
                    "Loading /Encrypt object reference {} {}",
                    obj_ref.id,
                    obj_ref.gen
                );
                // Remember which object holds the /Encrypt dict so its own
                // strings are skipped during per-object string decryption.
                *self.encrypt_dict_ref.lock_or_recover() = Some(obj_ref);
                self.load_object(obj_ref)?
            }
            _ => {
                return Err(Error::InvalidPdf(format!(
                    "Invalid /Encrypt entry type: {}",
                    encrypt_ref.type_name()
                )));
            }
        };

        // Resolve any indirect references within the encrypt dictionary.
        // Some PDFs store /O, /U, /V, /R, /P as indirect references (e.g., `7 0 R`).
        let encrypt_obj = if let Some(dict) = encrypt_obj.as_dict() {
            let mut resolved_dict = dict.clone();
            for value in resolved_dict.values_mut() {
                if let Object::Reference(obj_ref) = value {
                    match self.load_object(*obj_ref) {
                        Ok(resolved) => *value = resolved,
                        Err(e) => {
                            log::warn!("Failed to resolve indirect ref in /Encrypt dict: {}", e);
                        }
                    }
                }
            }
            Object::Dictionary(resolved_dict)
        } else {
            encrypt_obj
        };

        // Create encryption handler with the file_id we extracted above
        let mut handler = EncryptionHandler::new(&encrypt_obj, file_id)?;

        // Try to authenticate with empty password (common default)
        match handler.authenticate(b"") {
            Ok(true) => {
                log::info!("Successfully authenticated with empty password");
            }
            Ok(false) => {
                log::warn!("PDF is encrypted and requires a password");
                self.push_structured_warning(crate::extractors::warnings::Warning {
                    category: crate::extractors::warnings::WarningCategory::Encryption,
                    page: None,
                    message: "PDF is encrypted and requires a password; call \
                              authenticate() before extracting text"
                        .to_string(),
                    spec_section: Some("7.6"),
                });
                // Set handler anyway - user can call authenticate() later
            }
            Err(e) => {
                log::error!("Failed to initialize encryption: {}", e);
                return Err(e);
            }
        }

        *self.encryption_handler.lock_or_recover() = Some(handler);
        Ok(())
    }

    /// Decode stream data with encryption support.
    ///
    /// This is a helper method that decodes stream data using the PDF's encryption handler
    /// if the document is encrypted. It automatically handles object-specific key derivation.
    ///
    /// # Arguments
    ///
    /// * `stream_obj` - The stream object to decode
    /// * `obj_ref` - The object reference (for encryption key derivation)
    ///
    /// # Returns
    ///
    /// The decoded (and decrypted if needed) stream data.
    ///
    /// # PDF Spec Reference
    ///
    /// ISO 32000-1:2008, Section 7.6.2 - Streams must be decrypted BEFORE applying filters.
    pub(crate) fn decode_stream_with_encryption(
        &self,
        stream_obj: &Object,
        obj_ref: ObjectRef,
    ) -> Result<Vec<u8>> {
        if matches!(stream_obj, Object::Null) {
            return Ok(Vec::new());
        }

        // Per ISO 32000-2:2020 Section 7.6.3, object streams (/Type /ObjStm)
        // and cross-reference streams (/Type /XRef) shall NOT be encrypted.
        // Skip decryption for these stream types to avoid AES block-size errors
        // on data that was never encrypted in the first place.
        let is_unencrypted_stream_type = if let Object::Stream { dict, .. } = stream_obj {
            dict.get("Type")
                .and_then(|t| t.as_name())
                .map(|name| name == "ObjStm" || name == "XRef")
                .unwrap_or(false)
        } else {
            false
        };

        let handler_ref = self.encryption_handler.lock_or_recover();
        if let Some(handler) = handler_ref.as_ref() {
            if is_unencrypted_stream_type {
                // These stream types are never encrypted per spec
                drop(handler_ref);
                return stream_obj.decode_stream_data();
            }
            // Create decryption closure for this specific object
            let decrypt_fn = |data: &[u8]| -> Result<Vec<u8>> {
                handler.decrypt_stream(data, obj_ref.id, obj_ref.gen as u32)
            };
            stream_obj.decode_stream_data_with_decryption(
                Some(&decrypt_fn),
                obj_ref.id,
                obj_ref.gen as u32,
            )
        } else {
            drop(handler_ref);
            // No encryption, use regular decoding
            stream_obj.decode_stream_data()
        }
    }

    /// The program of a font, ready for the reader of its outlines.
    pub(crate) fn font_program(
        &self,
        stream: &Object,
        id: ObjectRef,
        compact: bool,
    ) -> Result<Arc<Vec<u8>>> {
        let programs = || self.font_programs.lock_or_recover();
        let known = programs().get(&(id, compact)).and_then(|p| p.upgrade());
        if let Some(program) = known {
            return Ok(program);
        }
        let mut program = self.decode_stream_with_encryption(stream, id)?;
        if compact && program.len() > 4 && program[0] == 1 {
            program = crate::fonts::font_dict::wrap_cff_in_opentype(&program);
        }
        let program = Arc::new(program);
        programs().insert((id, compact), Arc::downgrade(&program));
        Ok(program)
    }

    /// Authenticate with a password to decrypt encrypted PDFs.
    ///
    /// If the PDF is encrypted, `open()` automatically tries an empty password.
    /// Call this method to authenticate with a non-empty password.
    ///
    /// # Arguments
    ///
    /// * `password` - The password as bytes
    ///
    /// # Returns
    ///
    /// `Ok(true)` if authentication succeeded, `Ok(false)` if the password was wrong,
    /// or `Ok(true)` if the PDF is not encrypted (no authentication needed).
    pub fn authenticate(&self, password: &[u8]) -> Result<bool> {
        self.ensure_encryption_initialized()?;
        // Capture current authentication state *before* calling the
        // handler so we can detect the transition from "not authenticated"
        // to "authenticated" and invalidate the object cache accordingly.
        // Any objects loaded and cached before successful authentication
        // still hold ciphertext strings (see `load_uncompressed_object_impl`
        // at the `handler.is_authenticated()` guard), so a cache hit after
        // authentication would return those stale values forever — issue
        // #323.
        let was_authenticated = self
            .encryption_handler
            .lock_or_recover()
            .as_ref()
            .map(|h| h.is_authenticated())
            .unwrap_or(true);

        let result = match self.encryption_handler.lock_or_recover().as_mut() {
            Some(handler) => handler.authenticate(password),
            None => return Ok(true), // Not encrypted, always "authenticated"
        };

        if let Ok(true) = result {
            if !was_authenticated {
                // Transitioned from "encrypted, not authenticated" to
                // "authenticated". Drop every cached object so subsequent
                // `load_object` calls re-parse through the path that now
                // runs `decrypt_strings_in_object` on the uncompressed
                // string values. The `/Encrypt` dictionary is not in this
                // cache path (it is resolved independently), so clearing
                // is always safe.
                self.object_cache.lock_or_recover().clear();
                log::debug!(
                    "authenticate(): object cache cleared after successful authentication \
                     to force re-decryption of any pre-auth cached objects"
                );
            }
        }

        result
    }

    /// Check if the PDF is encrypted.
    ///
    /// Returns `true` if the PDF has an `/Encrypt` entry in its trailer,
    /// regardless of whether it has been authenticated.
    pub fn is_encrypted(&self) -> bool {
        // Check if encryption handler is already initialized
        if self.encryption_handler.lock_or_recover().is_some() {
            return true;
        }
        // Check trailer for /Encrypt entry without initializing
        self.trailer
            .as_dict()
            .and_then(|d| d.get("Encrypt"))
            .is_some()
    }

    /// Check if the PDF is encrypted but has NOT been successfully authenticated.
    ///
    /// This returns `true` when the document requires a password that has not
    /// yet been provided. Extraction methods use this to return a clear error
    /// instead of silently producing empty output.
    fn is_encrypted_and_unauthenticated(&self) -> bool {
        if let Some(handler) = self.encryption_handler.lock_or_recover().as_ref() {
            !handler.is_authenticated()
        } else {
            // Handler not yet initialized — check if /Encrypt exists
            // If it does, we don't know auth state yet, so return false
            // (ensure_encryption_initialized will handle it)
            false
        }
    }

    /// Initialize the file's handler, which tries the empty password first
    /// (ISO 32000-1 §7.6.3.4). Distinguish a locked PDF from an invalid or
    /// unsupported security dictionary without repeating authentication.
    pub fn requires_password(&self) -> Result<bool> {
        self.ensure_encryption_initialized()?;
        Ok(self.is_encrypted_and_unauthenticated())
    }

    /// Guard that returns `Err(Error::EncryptedPdf)` if the PDF is encrypted
    /// and not authenticated. Call this at the top of extraction methods.
    fn require_authenticated(&self) -> Result<()> {
        if self.requires_password()? {
            return Err(Error::EncryptedPdf);
        }
        Ok(())
    }

    /// True once the empty user password has been tried and the document is
    /// still locked. Text extraction degrades to empty output in this case
    /// (matching pdftotext/PyMuPDF) rather than erroring; `page_count` and
    /// write paths keep using [`Self::require_authenticated`].
    fn is_encrypted_unreadable(&self) -> bool {
        let _ = self.ensure_encryption_initialized();
        self.is_encrypted_and_unauthenticated()
    }

    /// Get the PDF version.
    ///
    /// Returns a tuple (major, minor) representing the PDF version.
    /// For example, PDF 1.7 returns (1, 7).
    pub fn version(&self) -> (u8, u8) {
        self.version
    }

    /// Get a reference to the trailer dictionary.
    ///
    /// The trailer dictionary contains important document metadata including:
    /// - /Root: Reference to the catalog dictionary
    /// - /Info: Reference to the document info dictionary (optional)
    /// - /Size: Number of entries in the cross-reference table
    /// - /Encrypt: Encryption dictionary (if encrypted)
    /// - /ID: File identifier array
    pub fn trailer(&self) -> &Object {
        &self.trailer
    }

    /// Return references to every leaf page, in document order, with a single
    /// page-tree traversal.
    ///
    /// Optimised for the common flat-tree case: when a `Pages` node's
    /// `Count` matches `Kids.len()`, every kid is a leaf and we can take
    /// the references straight from the array without loading each leaf.
    /// Only when the tree is multi-level do we recurse and load child nodes.
    pub(crate) fn all_page_refs(&self) -> Result<Vec<ObjectRef>> {
        let catalog = self.catalog()?;
        let catalog_dict = catalog.as_dict().ok_or_else(|| Error::InvalidObjectType {
            expected: "Dictionary".to_string(),
            found: catalog.type_name().to_string(),
        })?;
        let pages_ref = catalog_dict
            .get("Pages")
            .and_then(|p| p.as_reference())
            .ok_or_else(|| Error::InvalidPdf("Catalog missing /Pages entry".to_string()))?;

        let mut out: Vec<ObjectRef> = Vec::new();
        let mut visited: HashSet<ObjectRef> = HashSet::new();
        self.collect_page_refs(pages_ref, &mut out, &mut visited, 0)?;
        Ok(out)
    }

    fn collect_page_refs(
        &self,
        node_ref: ObjectRef,
        out: &mut Vec<ObjectRef>,
        visited: &mut HashSet<ObjectRef>,
        depth: usize,
    ) -> Result<()> {
        if depth >= MAX_PAGE_DEPTH {
            return Err(Error::RecursionLimitExceeded(MAX_PAGE_DEPTH as u32));
        }
        if !visited.insert(node_ref) {
            return Ok(());
        }
        let node = self.load_object(node_ref)?;
        let dict = match node.as_dict() {
            Some(d) => d,
            None => return Ok(()),
        };

        let kids = match dict.get("Kids").and_then(|k| k.as_array()) {
            Some(k) => k,
            None => {
                // Leaf reached (no /Kids — assume Page).
                out.push(node_ref);
                return Ok(());
            }
        };

        // Fast path: flat subtree — every kid is a leaf when /Count == kids.len().
        let count = dict.get("Count").and_then(|c| c.as_integer()).unwrap_or(-1);
        if count >= 0 && (count as usize) == kids.len() {
            for kid in kids {
                if let Some(kid_ref) = kid.as_reference() {
                    out.push(kid_ref);
                }
            }
            return Ok(());
        }

        // Mixed tree — recurse into each kid.
        for kid in kids {
            if let Some(kid_ref) = kid.as_reference() {
                self.collect_page_refs(kid_ref, out, visited, depth + 1)?;
            }
        }
        Ok(())
    }

    /// Scan the file to find an object by its header.
    ///
    /// This is a fallback method used when an object is not in the xref table
    /// but is referenced by critical structures (like Pages from Catalog).
    /// Some PDFs have incomplete xref tables that are missing entries for
    /// objects that actually exist in the file.
    fn scan_for_object(&self, obj_ref: ObjectRef) -> Result<u64> {
        // Check cached scan results first
        {
            let scan_cache = self.scanned_object_offsets.lock_or_recover();
            if let Some(offsets) = scan_cache.as_ref() {
                if let Some(&offset) = offsets.get(&obj_ref.id) {
                    return Ok(offset);
                }
                return Err(Error::ObjectNotFound(obj_ref.id, obj_ref.gen));
            }
        }

        // First xref miss: scan the entire file once and build a complete offset map
        log::info!(
            "Building object offset map from file scan (triggered by object {} {})",
            obj_ref.id,
            obj_ref.gen
        );

        let content = &self.source_bytes;
        let mut offsets = HashMap::new();

        // Scan for all "N G obj" patterns in the file
        let mut pos = 0;
        while pos < content.len() {
            // Look for digit at a line start (after newline or at file start)
            let valid_start = pos == 0 || content[pos - 1] == b'\n' || content[pos - 1] == b'\r';
            if !valid_start || !content[pos].is_ascii_digit() {
                pos += 1;
                continue;
            }

            // Try to parse "N G obj" starting at pos
            let start = pos;
            // Parse object number (digits)
            while pos < content.len() && content[pos].is_ascii_digit() {
                pos += 1;
            }
            if pos >= content.len() || content[pos] != b' ' {
                continue;
            }
            let obj_num_str = std::str::from_utf8(&content[start..pos]).unwrap_or("");
            let obj_num: u32 = match obj_num_str.parse() {
                Ok(n) => n,
                Err(_) => continue,
            };

            pos += 1; // skip space

            // Parse generation number (digits)
            let gen_start = pos;
            while pos < content.len() && content[pos].is_ascii_digit() {
                pos += 1;
            }
            if pos >= content.len() || content[pos] != b' ' {
                continue;
            }
            let _gen_str = std::str::from_utf8(&content[gen_start..pos]).unwrap_or("");

            pos += 1; // skip space

            // Check for "obj" keyword
            if pos + 3 <= content.len() && &content[pos..pos + 3] == b"obj" {
                let after_obj = pos + 3;
                // Verify "obj" is followed by whitespace, newline, or '<'
                let valid_end = after_obj >= content.len() || {
                    let c = content[after_obj];
                    c == b'\n' || c == b'\r' || c == b' ' || c == b'\t' || c == b'<'
                };
                if valid_end {
                    offsets.entry(obj_num).or_insert(start as u64);
                    pos = after_obj;
                    continue;
                }
            }
            // Reset pos to just after the start to avoid infinite loop
            pos = start + 1;
        }

        log::info!("File scan found {} objects", offsets.len());

        let result = offsets.get(&obj_ref.id).copied();
        *self.scanned_object_offsets.lock_or_recover() = Some(offsets);

        match result {
            Some(offset) => Ok(offset),
            None => Err(Error::ObjectNotFound(obj_ref.id, obj_ref.gen)),
        }
    }

    /// One-time sweep over every known object stream (`/Type /ObjStm`),
    /// used to recover from xref tables that mis-mark compressed objects as
    /// free.
    ///
    /// Some PDF producers emit an xref where a compressed object's slot is
    /// type 0 (free) instead of type 2 (compressed → stream#). The object
    /// is physically stored inside an `ObjStm`, but `scan_for_object` can't
    /// find it because it has no standalone `N G obj` marker in the body.
    ///
    /// The recovery: iterate every uncompressed candidate, peek at the
    /// dictionary, and for those that are `/Type /ObjStm`, parse the stream
    /// and cache everything inside (overwriting any stale `Object::Null`
    /// entries from earlier free-entry short-circuits).
    ///
    /// Runs at most once per document — guarded by `objstm_recovery_done`.
    /// Cost is amortised across every recovered object.
    fn recover_from_object_streams(&self) {
        use crate::objstm::parse_object_stream_with_decryption;

        {
            let done = self.objstm_recovery_done.lock_or_recover();
            if *done {
                return;
            }
        }

        log::debug!("Sweeping object streams to recover xref-flagged-free objects");

        // Find ObjStm candidates by raw pattern search in the file body.
        //
        // Why not iterate xref entries here: the xref is precisely what we
        // don't trust in this recovery path — its offsets may be wrong
        // its type tags may be lying about what each slot contains. A raw
        // search for `N G obj ... /Type /ObjStm` finds every object stream
        // the producer actually wrote, independent of how the xref
        // describes them.
        //
        let candidates = find_objstm_candidates(&self.source_bytes);

        let mut objstms_found = 0usize;
        let mut recovered = 0usize;
        for (stream_obj_num, offset) in &candidates {
            let stream_ref = ObjectRef::new(*stream_obj_num, 0);
            let stream_obj = match self.load_uncompressed_object(stream_ref, *offset) {
                Ok(obj) => obj,
                Err(_) => continue,
            };

            let is_objstm = stream_obj
                .as_dict()
                .and_then(|d| d.get("Type"))
                .and_then(|t| t.as_name())
                .is_some_and(|n| n == "ObjStm");
            if !is_objstm {
                continue;
            }
            objstms_found += 1;

            // Parse the stream body. ISO 32000-2:2020 §7.6.3 says ObjStm
            // shall NOT be individually encrypted, so skip decryption here
            // — mirrors the default branch in `load_compressed_object`.
            let objects_map = match parse_object_stream_with_decryption(&stream_obj, None, 0, 0) {
                Ok(m) => m,
                Err(e) => {
                    log::debug!(
                        "Skipping ObjStm {} during recovery sweep (parse failed: {})",
                        stream_obj_num,
                        e
                    );
                    continue;
                }
            };

            let mut cache = self.object_cache.lock_or_recover();
            for (obj_num, object) in objects_map {
                let cache_ref = ObjectRef::new(obj_num, 0);
                // Only overwrite entries we'd otherwise have resolved to
                // Null (the free-entry short-circuit caches Null). Never
                // clobber a real object loaded through the normal path.
                match cache.get(&cache_ref) {
                    Some(Object::Null) | None => {
                        cache.insert(cache_ref, object);
                        recovered += 1;
                    }
                    _ => {}
                }
            }
        }

        log::debug!(
            "Object-stream recovery sweep: {} candidate positions, {} ObjStms, {} objects cached",
            candidates.len(),
            objstms_found,
            recovered
        );

        *self.objstm_recovery_done.lock_or_recover() = true;
    }

    /// Load an object by its reference.
    ///
    /// This function:
    /// 1. Checks the object cache first
    /// 2. If not cached, looks up the byte offset in the xref table
    /// 3. Seeks to that offset and parses the object
    /// 4. Caches the result for future access
    /// 5. If object not in xref but is critical, scans file for it
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The object reference is not in the xref table and file scan fails
    /// - The object is not in use (free object)
    /// - Seeking to the object offset fails
    /// - Parsing the object fails
    /// - A circular reference is detected
    /// - The recursion depth limit is exceeded
    pub fn load_object(&self, obj_ref: ObjectRef) -> Result<Object> {
        log::debug!("Loading object {} gen {}", obj_ref.id, obj_ref.gen);

        // Check recursion depth (per-thread counter; no lock needed)
        {
            let depth = RECURSION_DEPTH.with(|d| *d.borrow());
            if depth >= MAX_RECURSION_DEPTH {
                log::error!(
                    "Recursion depth limit exceeded ({}) while loading object {} gen {}",
                    MAX_RECURSION_DEPTH,
                    obj_ref.id,
                    obj_ref.gen
                );
                return Err(Error::RecursionLimitExceeded(MAX_RECURSION_DEPTH));
            }
        }

        // Check for circular references (per-thread stack; concurrent threads
        // resolving the same object do NOT appear as a false cycle)
        if RESOLVING_STACK.with(|s| s.borrow().contains(&obj_ref)) {
            log::error!(
                "Circular reference detected for object {} gen {} (depth: {})",
                obj_ref.id,
                obj_ref.gen,
                RECURSION_DEPTH.with(|d| *d.borrow())
            );
            return Err(Error::CircularReference(obj_ref));
        }

        // Check cache first (warm path: fully parallel, no serialization).
        let cached_opt = self.object_cache.lock_or_recover().get(&obj_ref).cloned();
        if let Some(cached) = cached_opt {
            return Ok(cached);
        }

        // Serialize cache misses to avoid loading the same object twice.
        // Acquire ONLY at the top-level entry (recursion depth 0); a
        // recursive call from this same thread (nested-ref resolution)
        // already holds the guard, so re-acquiring would self-deadlock —
        // skip it. Held for the remainder of this top-level resolution.
        let _load_guard = if RECURSION_DEPTH.with(|d| *d.borrow()) == 0 {
            let guard = self.load_lock.lock_or_recover();
            // Double-checked: another thread may have loaded and cached
            // this object while we were blocked on the guard.
            if let Some(cached) = self.object_cache.lock_or_recover().get(&obj_ref).cloned() {
                return Ok(cached);
            }
            Some(guard)
        } else {
            None
        };

        // Look up in xref table
        let entry = match self.xref.get(obj_ref.id) {
            Some(entry) => entry,
            None => {
                // Object not in xref table - try scanning the file as fallback
                // This handles PDFs with incomplete/corrupted xref tables
                let available: Vec<u32> = self.xref.entries.keys().copied().take(20).collect();
                log::warn!(
                    "Object {} not in xref table. Total entries: {}. First 20 objects: {:?}",
                    obj_ref.id,
                    self.xref.len(),
                    available
                );

                // Try to scan the file for this object
                match self.scan_for_object(obj_ref) {
                    Ok(offset) => {
                        // Found it! Load directly from this offset
                        log::info!(
                            "Successfully found object {} via file scan at offset {}",
                            obj_ref.id,
                            offset
                        );

                        // Mark as being resolved (per-thread cycle detection)
                        let _resolving = Resolving::enter(obj_ref);
                        return self.load_uncompressed_object(obj_ref, offset);
                    }
                    Err(_) => {
                        // PDF Spec §7.3.10: missing object reference "shall be treated as null"
                        log::warn!("Object {} gen {} not found (xref + file scan failed), treating as Null per §7.3.10", obj_ref.id, obj_ref.gen);
                        self.object_cache
                            .lock_or_recover()
                            .insert(obj_ref, Object::Null);
                        return Ok(Object::Null);
                    }
                }
            }
        };

        log::debug!(
            "  → Found in xref: type={:?}, offset={}, gen={}, in_use={}",
            entry.entry_type,
            entry.offset,
            entry.generation,
            entry.in_use
        );

        // Check if object is in use
        if !entry.in_use {
            log::debug!(
                "Object {} is marked as free (not in use). This may be due to a corrupted xref table.",
                obj_ref.id
            );

            // xref flags the object free, but this may be xref corruption
            // rather than an actual deletion. Run two recovery paths before
            // falling back to §7.3.10's null. The branches below apply
            // uniformly for all object ids (critical low-numbered catalog
            // objects and page objects in the thousands); previously low
            // ids took a separate "fall through to loading logic" path
            // that silently hit the Free arm of the entry_type match
            // still ended up Null.
            //
            // Recovery path 1 — standalone `N G obj` marker in the file
            // body. `scan_for_object` builds a whole-file offset map once
            // per document and caches it, so the amortised cost is a
            // single O(filesize) pass no matter how many free-marked
            // objects we probe.
            if let Ok(scanned_offset) = self.scan_for_object(obj_ref) {
                log::debug!(
                    "Object {} marked free in xref but found in file scan at offset {}; recovering",
                    obj_ref.id,
                    scanned_offset
                );
                let _resolving = Resolving::enter(obj_ref);
                return self.load_uncompressed_object(obj_ref, scanned_offset);
            }

            // Recovery path 2 — the object may be compressed inside a
            // `/Type /ObjStm`. Real-world producers have been seen to
            // mis-flag every compressed object's xref slot as free, so
            // sweep the object streams once and recheck the cache.
            self.recover_from_object_streams();
            if let Some(obj) = self.object_cache.lock_or_recover().get(&obj_ref).cloned() {
                if !matches!(obj, Object::Null) {
                    log::debug!("Object {} recovered from object-stream sweep", obj_ref.id);
                    return Ok(obj);
                }
            }

            // PDF Spec §7.3.10: free object treated as null
            log::warn!(
                "Free object {} gen {}, treating as Null per §7.3.10",
                obj_ref.id,
                obj_ref.gen
            );
            self.object_cache
                .lock_or_recover()
                .insert(obj_ref, Object::Null);
            return Ok(Object::Null);
        }

        // Mark as being resolved (per-thread cycle detection)
        let _resolving = Resolving::enter(obj_ref);

        // Handle different entry types
        use crate::xref::XRefEntryType;
        let entry_type = entry.entry_type;
        let entry_offset = entry.offset;
        let entry_gen = entry.generation;
        match entry_type {
            XRefEntryType::Compressed => {
                // Type 2 entry: object is in an object stream
                // entry.offset = stream object number
                // entry.generation = index within stream
                log::debug!(
                    "  → Compressed object in stream {}, index {}",
                    entry_offset,
                    entry_gen
                );
                self.load_compressed_object(obj_ref, entry_offset as u32, entry_gen)
            }
            XRefEntryType::Uncompressed => {
                // Type 1 entry: traditional uncompressed object
                log::debug!("  → Uncompressed object at offset {}", entry_offset);
                self.load_uncompressed_object(obj_ref, entry_offset)
            }
            XRefEntryType::Free => {
                // Free object - shouldn't happen since we check in_use above
                // PDF Spec §7.3.10: treat as null
                log::warn!(
                    "Object {} has type Free despite in_use=true, treating as Null",
                    obj_ref.id
                );
                self.object_cache
                    .lock_or_recover()
                    .insert(obj_ref, Object::Null);
                Ok(Object::Null)
            }
        }
    }

    /// Follow the chain of indirect references only, without expanding names
    /// or children. A loop is not a destination (ISO 32000-1 §12.3.2).
    pub(crate) fn destination_target(&self, first: ObjectRef) -> Result<Object> {
        let mut current = first;
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(current) {
                return Err(Error::CircularReference(current));
            }
            match self.load_object(current)? {
                Object::Reference(next) => current = next,
                target => return Ok(target),
            }
        }
    }

    /// Resolve references within an object recursively.
    ///
    /// This utility method resolves indirect references within an object,
    /// handling nested dictionaries and arrays up to a specified depth.
    /// Useful for processing complex PDF structures where properties
    /// may be stored as indirect references.
    ///
    /// # Arguments
    ///
    /// * `obj` - The object to resolve references within
    /// * `max_depth` - Maximum recursion depth to prevent infinite loops
    ///
    /// # Returns
    ///
    /// The object with all references resolved up to max_depth levels.
    /// If a reference cannot be resolved, it is left as-is.
    pub fn resolve_references(&self, obj: &Object, max_depth: usize) -> Result<Object> {
        if max_depth == 0 {
            return Ok(obj.clone());
        }

        match obj {
            Object::Reference(obj_ref) => {
                // Resolve the reference
                match self.load_object(*obj_ref) {
                    Ok(resolved) => {
                        // Recursively resolve within the resolved object
                        self.resolve_references(&resolved, max_depth - 1)
                    }
                    Err(e) => {
                        log::warn!("Failed to resolve reference {:?}: {}", obj_ref, e);
                        Ok(obj.clone()) // Return the unresolved reference
                    }
                }
            }

            Object::Dictionary(dict) => {
                // Resolve references within each value
                let mut resolved_dict = std::collections::HashMap::new();
                for (key, value) in dict.iter() {
                    let resolved_value = self.resolve_references(value, max_depth - 1)?;
                    resolved_dict.insert(key.clone(), resolved_value);
                }
                Ok(Object::Dictionary(resolved_dict))
            }

            Object::Array(arr) => {
                // Resolve references within each element
                let resolved_arr: Result<Vec<Object>> = arr
                    .iter()
                    .map(|item| self.resolve_references(item, max_depth - 1))
                    .collect();
                Ok(Object::Array(resolved_arr?))
            }

            // For all other types, just return a clone
            _ => Ok(obj.clone()),
        }
    }

    /// Resolve a single-level indirect reference (PDF spec §7.3.10).
    ///
    /// If `obj` is `Object::Reference(...)`, loads and returns the target object.
    /// For any other object type, returns a clone unchanged. This is the
    /// canonical way to handle "any value may be a direct or indirect reference"
    /// throughout the parser.
    fn resolve_obj_ref(&self, obj: &Object) -> Object {
        if let Some(obj_ref) = obj.as_reference() {
            match self.load_object(obj_ref) {
                Ok(resolved) => resolved,
                Err(e) => {
                    log::warn!("Failed to resolve indirect reference {:?}: {}", obj_ref, e);
                    obj.clone()
                }
            }
        } else {
            obj.clone()
        }
    }

    /// Peek at an XObject's /Subtype without loading the full object.
    /// Returns true if the XObject is a Form XObject, false if Image or unknown.
    /// For compressed objects or on any error, returns true (conservative — will load fully).
    pub fn is_form_xobject(&self, obj_ref: ObjectRef) -> bool {
        // Check negative cache first (known non-Form XObjects)
        {
            if self
                .image_xobject_cache
                .lock_or_recover()
                .contains(&obj_ref)
            {
                return false;
            }
        }

        // If already in object cache, check directly
        let cached_opt = self.object_cache.lock_or_recover().get(&obj_ref).cloned();
        if let Some(cached) = cached_opt {
            let is_form = cached
                .as_dict()
                .and_then(|d| d.get("Subtype"))
                .and_then(|s| s.as_name())
                == Some("Form");
            if !is_form {
                self.image_xobject_cache.lock_or_recover().insert(obj_ref);
            }
            return is_form;
        }

        // Look up in xref table
        let entry = match self.xref.get(obj_ref.id) {
            Some(e) => e,
            None => return true, // conservative fallback
        };

        // Only peek uncompressed objects — compressed ones require full load
        use crate::xref::XRefEntryType;
        if entry.entry_type != XRefEntryType::Uncompressed || !entry.in_use {
            return true; // conservative fallback
        }

        let Some(data) = self.bytes_at(entry.offset, 1024) else {
            return true;
        };

        match own_subtype(data) {
            Some(b"Form") => true,
            // Image, PS, or anything else — not a Form
            Some(_) => {
                self.image_xobject_cache.lock_or_recover().insert(obj_ref);
                false
            }
            // Not found in the first 1KB — conservative fallback
            None => true,
        }
    }

    /// Load an uncompressed object (Type 1 xref entry).
    fn load_uncompressed_object(&self, obj_ref: ObjectRef, offset: u64) -> Result<Object> {
        self.load_uncompressed_object_impl(obj_ref, offset, false)
    }

    /// Promote labels in rowspan-sparse columns so they sort at the top
    /// of their data-row block instead of landing mid-group.
    ///
    /// A "label" here is a span in an X-cluster that contains far fewer
    /// spans than the most populous X-cluster (i.e., it spans multiple
    /// rows of the adjacent data column). Labels are typically vertically
    /// centred in their block, so a strict Y sort places them between
    /// the rows they describe. This post-processor detects the pattern
    /// and rewrites each label's effective sort Y to sit just above the
    /// topmost data row it visually covers.
    ///
    /// Data rows are partitioned between adjacent labels at the midpoint
    /// of their Y coordinates (nearest-label assignment). The topmost
    /// data row in a label's partition becomes the anchor for promotion.
    ///
    /// Nothing is mutated if there are no sparse columns or not enough
    /// data rows to confidently infer row-grouping (min 6 rows in the
    /// dense reference column).
    /// Identify span indices that look like multi-row-spanning labels —
    /// sparse-X-column spans whose Y values sit inside the data Y range
    /// of the dense columns on the page. These are the same spans that
    /// `reorder_rowspan_labels` would promote to the top of their row
    /// block, except this function returns them **before** the spatial
    /// table detector's retain filter has a chance to drop them from
    /// the flow span list.
    ///
    /// The retain filter in `extract_text_with_options` removes every
    /// span whose bbox is contained in a detected table's bbox. On CJK
    /// reference-data PDFs the test-name label column is
    /// narrow and vertically centred within each multi-row data block,
    /// so its spans are inside the table bbox and would be dropped
    /// without replacement — the spatial table extractor does not emit
    /// these labels as `TableCell`s either. Preserving the identified
    /// labels through the retain filter lets `reorder_rowspan_labels`
    /// promote them to their proper reading-order position alongside
    /// the surviving flow spans.
    ///
    /// Returns a `HashSet` of indices into the provided `spans` slice.
    /// Callers must use the returned indices **before** any reordering
    /// or retention mutates the slice.
    pub(crate) fn identify_multi_row_labels(
        spans: &[crate::layout::TextSpan],
    ) -> std::collections::HashSet<usize> {
        use std::collections::{BTreeSet, HashMap as StdHashMap, HashSet};

        let mut out: HashSet<usize> = HashSet::new();
        if spans.len() < 10 {
            return out;
        }

        // Cluster by X proximity (15pt gap threshold) — same heuristic
        // as `reorder_rowspan_labels`.
        let mut by_x: Vec<usize> = (0..spans.len()).collect();
        by_x.sort_by(|&a, &b| crate::utils::safe_float_cmp(spans[a].bbox.x, spans[b].bbox.x));
        const X_GAP: f32 = 15.0;
        let mut columns: Vec<Vec<usize>> = Vec::new();
        let mut cur: Vec<usize> = Vec::new();
        let mut last_x = f32::NEG_INFINITY;
        for &idx in &by_x {
            let x = spans[idx].bbox.x;
            if !cur.is_empty() && x - last_x > X_GAP {
                columns.push(std::mem::take(&mut cur));
            }
            cur.push(idx);
            last_x = x;
        }
        if !cur.is_empty() {
            columns.push(cur);
        }
        if columns.len() < 2 {
            return out;
        }

        let max_count = columns.iter().map(|c| c.len()).max().unwrap_or(0);
        if max_count < 6 {
            return out;
        }

        // Sort columns by span count descending to pick the dense clusters.
        let mut col_order: Vec<usize> = (0..columns.len()).collect();
        col_order.sort_by(|&a, &b| columns[b].len().cmp(&columns[a].len()));
        let dense_cols_count = columns.iter().filter(|c| c.len() * 2 > max_count).count();

        let band_of = |y: f32| (y / crate::utils::ROW_BAND_TOLERANCE_PT).round() as i32;
        let data_bands: BTreeSet<i32> = if dense_cols_count >= 3 {
            let top: Vec<&Vec<usize>> = col_order.iter().take(3).map(|&i| &columns[i]).collect();
            let mut support: StdHashMap<i32, usize> = StdHashMap::new();
            for col in &top {
                let bands: HashSet<i32> = col.iter().map(|&i| band_of(spans[i].bbox.y)).collect();
                for b in bands {
                    *support.entry(b).or_insert(0) += 1;
                }
            }
            support
                .into_iter()
                .filter(|(_, c)| *c >= 3)
                .map(|(b, _)| b)
                .collect()
        } else if dense_cols_count == 2 {
            let a: HashSet<i32> = columns[col_order[0]]
                .iter()
                .map(|&i| band_of(spans[i].bbox.y))
                .collect();
            let b: HashSet<i32> = columns[col_order[1]]
                .iter()
                .map(|&i| band_of(spans[i].bbox.y))
                .collect();
            a.intersection(&b).copied().collect()
        } else {
            columns[col_order[0]]
                .iter()
                .map(|&i| band_of(spans[i].bbox.y))
                .collect()
        };

        if data_bands.len() < 4 {
            return out;
        }

        let band_pt = crate::utils::ROW_BAND_TOLERANCE_PT;
        let data_top = (*data_bands.iter().next_back().unwrap() as f32) * band_pt + band_pt / 2.0;
        let data_bot = (*data_bands.iter().next().unwrap() as f32) * band_pt - band_pt / 2.0;

        // Collect sparse-column spans that sit inside the data Y range
        // and belong to a column with >= 2 members in that range.
        for col in &columns {
            if col.len() < 2 || col.len() * 2 >= max_count {
                continue;
            }
            let in_data: Vec<usize> = col
                .iter()
                .copied()
                .filter(|&i| {
                    let y = spans[i].bbox.y;
                    y > data_bot && y < data_top
                })
                .collect();
            if in_data.len() >= 2 {
                out.extend(in_data);
            }
        }

        out
    }

    /// Sort spans top-to-bottom then left-to-right, with each span keyed to
    /// the row it is printed on rather than to its own baseline.
    ///
    /// See `crate::utils::snap_baselines_to_rows` for why the baseline alone
    /// is not a row key on a line that mixes font sizes.
    fn sort_spans_by_snapped_rows(spans: &mut [crate::layout::TextSpan]) {
        let all: Vec<usize> = (0..spans.len()).collect();
        let row_baseline = crate::utils::snap_baselines_to_rows(spans, &all);
        let mut order: Vec<usize> = all;
        order.sort_by(|&a, &b| {
            crate::utils::row_band_then_x(
                row_baseline[a],
                spans[a].bbox.x,
                row_baseline[b],
                spans[b].bbox.x,
            )
            .then_with(|| crate::utils::safe_float_cmp(spans[b].bbox.y, spans[a].bbox.y))
        });
        let reordered: Vec<crate::layout::TextSpan> =
            order.into_iter().map(|i| spans[i].clone()).collect();
        spans.clone_from_slice(&reordered);
    }

    pub(crate) fn reorder_rowspan_labels(spans: &mut Vec<crate::layout::TextSpan>) {
        use std::collections::HashMap;

        if spans.len() < 10 {
            return;
        }

        // Cluster by X proximity (15pt gap threshold). Walk spans ordered
        // by left edge; start a new cluster whenever the gap exceeds the
        // threshold.
        let mut by_x: Vec<usize> = (0..spans.len()).collect();
        by_x.sort_by(|&a, &b| crate::utils::safe_float_cmp(spans[a].bbox.x, spans[b].bbox.x));
        const X_GAP: f32 = 15.0;
        let mut columns: Vec<Vec<usize>> = Vec::new();
        let mut cur: Vec<usize> = Vec::new();
        let mut last_x = f32::NEG_INFINITY;
        for &idx in &by_x {
            let x = spans[idx].bbox.x;
            if !cur.is_empty() && x - last_x > X_GAP {
                columns.push(std::mem::take(&mut cur));
            }
            cur.push(idx);
            last_x = x;
        }
        if !cur.is_empty() {
            columns.push(cur);
        }
        if columns.len() < 2 {
            return;
        }

        // Max column size is our reference for "dense".
        let max_count = columns.iter().map(|c| c.len()).max().unwrap_or(0);
        if max_count < 6 {
            return;
        }

        // Sort columns by span count descending so we can pick the top
        // dense cluster for anchor detection.
        let mut col_order: Vec<usize> = (0..columns.len()).collect();
        col_order.sort_by(|&a, &b| columns[b].len().cmp(&columns[a].len()));

        // A column is "dense" when it holds a strict majority of the
        // most populous column's spans. Pages with multiple dense data
        // columns (three or more) let us derive the data-row range by
        // intersecting their Y bands — headers and sub-headers populate
        // only a subset of columns at their Y and fall out.
        let dense_cols_count = columns.iter().filter(|c| c.len() * 2 > max_count).count();

        // Most populous column, used for anchor Y lookups regardless.
        let dense_col = &columns[col_order[0]];
        let mut dense_ys: Vec<f32> = dense_col.iter().map(|&i| spans[i].bbox.y).collect();
        dense_ys.sort_by(|a, b| crate::utils::safe_float_cmp(*b, *a));

        // Compute the set of Y bands that count as "data". When several
        // dense columns are available, require a band to have support in
        // the top three; otherwise fall back to the single dense column's
        // own Y values.
        let band_of = |y: f32| (y / crate::utils::ROW_BAND_TOLERANCE_PT).round() as i32;
        use std::collections::{BTreeSet, HashMap as StdHashMap, HashSet};

        let data_bands: BTreeSet<i32> = if dense_cols_count >= 3 {
            let top: Vec<&Vec<usize>> = col_order.iter().take(3).map(|&i| &columns[i]).collect();
            let mut support: StdHashMap<i32, usize> = StdHashMap::new();
            for col in &top {
                let bands: HashSet<i32> = col.iter().map(|&i| band_of(spans[i].bbox.y)).collect();
                for b in bands {
                    *support.entry(b).or_insert(0) += 1;
                }
            }
            support
                .into_iter()
                .filter(|(_, c)| *c >= 3)
                .map(|(b, _)| b)
                .collect()
        } else if dense_cols_count == 2 {
            let a: HashSet<i32> = columns[col_order[0]]
                .iter()
                .map(|&i| band_of(spans[i].bbox.y))
                .collect();
            let b: HashSet<i32> = columns[col_order[1]]
                .iter()
                .map(|&i| band_of(spans[i].bbox.y))
                .collect();
            a.intersection(&b).copied().collect()
        } else {
            dense_col
                .iter()
                .map(|&i| band_of(spans[i].bbox.y))
                .collect()
        };

        if data_bands.len() < 4 {
            return;
        }
        let band_pt = crate::utils::ROW_BAND_TOLERANCE_PT;
        let data_top = (*data_bands.iter().next_back().unwrap() as f32) * band_pt + band_pt / 2.0;
        let data_bot = (*data_bands.iter().next().unwrap() as f32) * band_pt - band_pt / 2.0;

        // Y-bands occupied by the dense column. Genuine rowspan labels are
        // vertically centred *between* data rows, so their Y-band must NOT
        // appear in this set. Spans whose Y aligns with the dense column are
        // line-continuation text on the same logical line, not labels.
        let dense_bands: HashSet<i32> = dense_col
            .iter()
            .map(|&i| band_of(spans[i].bbox.y))
            .collect();

        // Numbered reference/bibliography lists render the leading marker
        // ("1.", "2.", "3.") in a narrow column to the left of the body
        // text. That marker column is sparse (one per entry) and its markers
        // sit between body rows, so they look exactly like rowspan labels to
        // the heuristic below — but they are NOT: each number belongs to its
        // own entry and promoting them scrambles the reference order. Detect
        // the pattern (>=3 numbered markers sharing a tight left-edge cluster
        // and spread down >=3 distinct rows = a vertical numbered list) and
        // exclude those markers from label promotion.
        let is_numbered_marker = |i: usize| -> bool {
            let t = spans[i].text.trim_start();
            let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
            (1..=3).contains(&digits) && t[digits..].starts_with(['.', ')'])
        };
        let numbered_excluded: HashSet<usize> = {
            let markers: Vec<usize> = (0..spans.len())
                .filter(|&i| is_numbered_marker(i))
                .collect();
            if markers.len() >= 3 {
                let mut xs: Vec<f32> = markers.iter().map(|&i| spans[i].bbox.x).collect();
                xs.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
                let median_x = xs[xs.len() / 2];
                let cluster: Vec<usize> = markers
                    .iter()
                    .copied()
                    .filter(|&i| (spans[i].bbox.x - median_x).abs() <= 6.0)
                    .collect();
                let rows: HashSet<i32> =
                    cluster.iter().map(|&i| band_of(spans[i].bbox.y)).collect();
                if cluster.len() >= 3 && rows.len() >= 3 {
                    cluster.into_iter().collect()
                } else {
                    HashSet::new()
                }
            } else {
                HashSet::new()
            }
        };

        // Collect "label" candidates: spans that sit in a "sparse"
        // column — one that holds meaningfully fewer spans than the
        // most populous column. A candidate only qualifies when it
        // sits strictly inside the data Y range AND the sparse column
        // it belongs to has at least two entries inside that range —
        // single-span sparse cells are almost always stray annotations,
        // not labels.
        let mut labels: Vec<usize> = Vec::new();
        for col in &columns {
            if col.len() < 2 || col.len() * 2 >= max_count {
                continue;
            }
            let in_data: Vec<usize> = col
                .iter()
                .copied()
                .filter(|&i| {
                    let y = spans[i].bbox.y;
                    // Exclude spans on the same Y-band as the dense column:
                    // those are line-continuation text, not rowspan labels.
                    // Also exclude numbered-list markers (reference numbers),
                    // which would otherwise be hoisted out of reading order.
                    y > data_bot
                        && y < data_top
                        && !dense_bands.contains(&band_of(y))
                        && !numbered_excluded.contains(&i)
                })
                .collect();
            if in_data.len() >= 2 {
                labels.extend(in_data);
            }
        }
        if labels.is_empty() {
            return;
        }

        // A stub label is a word. The clustering reasons in table terms — a
        // sparse column against a dense one — and on prose it finds that shape
        // anyway: a mathematics page whose lines are cut into many runs by
        // inline symbols offered three single glyphs of a display equation as
        // its sparse column, and promoting them to the head of their block
        // reordered the paragraph around them, so a trailing line came out
        // ahead of the line it continues (`criterionThe ridge regression ...`).
        //
        // ISO 32000-1:2008 §14.8.4.3.4 makes a table's row (TR) the element
        // that holds its cells (TD), and a stub cell carries the row's name —
        // text, not a lone glyph. Requiring most candidates to be more than one
        // character keeps the promotion on the shape it was written for.
        let multi_char = labels
            .iter()
            .filter(|&&i| spans[i].text.trim().chars().count() > 1)
            .count();
        if multi_char * 2 <= labels.len() {
            return;
        }
        labels.sort_by(|&a, &b| crate::utils::safe_float_cmp(spans[b].bbox.y, spans[a].bbox.y));

        // Labels that sit at near-identical Y values almost always
        // annotate the same logical row block (e.g. a test-name in the
        // "name" column alongside a unit "×10⁹/L" in the "unit" column,
        // both vertically centred in the same 6-row group). Cluster
        // labels by Y proximity so each logical block is promoted as a
        // unit.
        const CLUSTER_GAP: f32 = 10.0;
        let mut clusters: Vec<Vec<usize>> = Vec::new();
        let mut cur: Vec<usize> = Vec::new();
        let mut last_y = f32::NAN;
        for &idx in &labels {
            let y = spans[idx].bbox.y;
            if !cur.is_empty() && (last_y - y).abs() > CLUSTER_GAP {
                clusters.push(std::mem::take(&mut cur));
            }
            cur.push(idx);
            last_y = y;
        }
        if !cur.is_empty() {
            clusters.push(cur);
        }
        let cluster_ys: Vec<f32> = clusters
            .iter()
            .map(|c| c.iter().map(|&i| spans[i].bbox.y).sum::<f32>() / c.len() as f32)
            .collect();

        // For each cluster, compute the midpoint partition boundaries
        // against its immediate neighbour clusters and find the topmost
        // dense-column Y that falls inside the partition. Promote every
        // member of the cluster to the same anchor so they sort together
        // at the top of their row block.
        let mut promoted: HashMap<usize, f32> = HashMap::new();
        for (k, cluster) in clusters.iter().enumerate() {
            let c_y = cluster_ys[k];
            let upper = if k > 0 {
                (cluster_ys[k - 1] + c_y) / 2.0
            } else {
                f32::INFINITY
            };
            let lower = if k + 1 < clusters.len() {
                (c_y + cluster_ys[k + 1]) / 2.0
            } else {
                f32::NEG_INFINITY
            };
            let upper_clamped = upper.min(data_top);
            let lower_clamped = lower.max(data_bot - 1.0);
            let mut anchor = f32::NEG_INFINITY;
            for &y in &dense_ys {
                if y <= upper_clamped && y > lower_clamped && y > anchor {
                    anchor = y;
                }
            }
            if anchor.is_finite() {
                for &i in cluster {
                    promoted.insert(i, anchor + 1.0);
                }
            }
        }
        if promoted.is_empty() {
            return;
        }

        // Re-sort spans using the promoted Ys for labels and, for everything
        // else, the baseline of the row the span is printed on. Keep the
        // row-aware comparator so the ordering stays consistent with the rest
        // of the pipeline.
        //
        // The unpromoted spans take their key from `snap_baselines_to_rows`
        // rather than `bbox.y`: this re-sort covers the whole page, so reading
        // the raw baseline here would undo the row grouping the caller just
        // established and split a mixed-size row apart again.
        let all: Vec<usize> = (0..spans.len()).collect();
        let row_baseline = crate::utils::snap_baselines_to_rows(spans, &all);
        let mut order: Vec<usize> = all;
        order.sort_by(|&a, &b| {
            let ya = promoted.get(&a).copied().unwrap_or(row_baseline[a]);
            let yb = promoted.get(&b).copied().unwrap_or(row_baseline[b]);
            // Band and x come from the promoted key — that is what lifts a
            // label to the head of its row block. The final baseline tiebreak
            // must come from the baseline the page actually draws: a promoted
            // key is `anchor + 1.0`, an offset chosen to land inside the
            // anchor's band, and it is bookkeeping rather than a position. Let
            // it break the tie and it outranks a real baseline — a wrapped
            // table cell's continuation line, promoted to `anchor + 1.0` and
            // sharing its column's x exactly, sorted ahead of the line it
            // continues and split that row apart.
            crate::utils::row_band_then_x(ya, spans[a].bbox.x, yb, spans[b].bbox.x)
                .then_with(|| crate::utils::safe_float_cmp(spans[b].bbox.y, spans[a].bbox.y))
        });
        let reordered: Vec<crate::layout::TextSpan> =
            order.into_iter().map(|i| spans[i].clone()).collect();
        *spans = reordered;
    }

    /// Recursively decrypt every `Object::String` inside `obj` using the
    /// per-object key derived from `obj_num`/`gen_num`. Streams are left
    /// untouched — they are decrypted lazily at read time through
    /// `decode_stream_with_encryption`. The `/Encrypt` dictionary itself
    /// must never be passed to this function; its strings are key material,
    /// not ciphertext.
    ///
    /// Per ISO 32000-1:2008 §7.6.2, strings inside encrypted-document
    /// objects are individually encrypted with the standard encryption
    /// algorithm. Parsed string tokens hold raw ciphertext and must be
    /// decrypted before downstream consumers (widget text, form field
    /// values, outlines, document info) can read them.
    fn decrypt_strings_in_object(
        handler: &EncryptionHandler,
        obj: &mut Object,
        obj_num: u32,
        gen_num: u32,
    ) {
        match obj {
            Object::String(bytes) => match handler.decrypt_string(bytes, obj_num, gen_num) {
                Ok(decrypted) => *bytes = decrypted,
                Err(e) => {
                    log::debug!(
                        "String decryption failed for object {} {}: {}",
                        obj_num,
                        gen_num,
                        e
                    );
                }
            },
            Object::Array(items) => {
                for item in items {
                    Self::decrypt_strings_in_object(handler, item, obj_num, gen_num);
                }
            }
            Object::Dictionary(dict) => {
                for value in dict.values_mut() {
                    Self::decrypt_strings_in_object(handler, value, obj_num, gen_num);
                }
            }
            Object::Stream { dict, .. } => {
                // Stream *data* is decrypted separately in
                // `decode_stream_with_encryption`. Its dict may still
                // contain encrypted strings (e.g., /Metadata).
                for value in dict.values_mut() {
                    Self::decrypt_strings_in_object(handler, value, obj_num, gen_num);
                }
            }
            _ => {}
        }
    }

    /// Put the filters of a stream and their parameters in the place of
    /// references to them. Any value can be an indirect object (ISO 32000-1
    /// §7.3.10), but the decoders read only the dictionary. A compressed
    /// stream with `/Filter 12 0 R` passed for plain data, and the text of
    /// its page vanished without an error. A target that is a stream of its
    /// own (`/JBIG2Globals`) keeps its reference: its key depends on it.
    fn settle_filters(&self, obj: &mut Object) {
        // The standard names ten filters, the longest list of parameters
        // has eight entries. Anything longer than 16 is neither.
        const ENTRIES: usize = 16;
        fn settle(pdf: &PdfDocument, value: &mut Object, depth: u8) {
            if let Object::Reference(id) = *value {
                match pdf.load_object(id) {
                    Ok(Object::Stream { .. }) | Err(_) => return,
                    Ok(target) => *value = target,
                }
            }
            let Some(depth) = depth.checked_sub(1) else {
                return;
            };
            match value {
                Object::Reference(_) => settle(pdf, value, depth),
                Object::Array(items) if items.len() <= ENTRIES => {
                    items.iter_mut().for_each(|v| settle(pdf, v, depth));
                }
                Object::Dictionary(dict) if dict.len() <= ENTRIES => {
                    dict.values_mut().for_each(|v| settle(pdf, v, depth));
                }
                _ => {}
            }
        }
        if let Object::Stream { dict, .. } = obj {
            for key in ["Filter", "DecodeParms"] {
                // A reference to a list of references to dictionaries of
                // references is the longest chain with a meaning.
                if let Some(value) = dict.get_mut(key) {
                    settle(self, value, 3);
                }
            }
        }
    }

    fn bytes_at(&self, offset: u64, limit: usize) -> Option<&[u8]> {
        let bytes = self.source_bytes.get(usize::try_from(offset).ok()?..)?;
        Some(&bytes[..bytes.len().min(limit)])
    }

    /// Implementation with recursion guard to prevent infinite loops.
    fn load_uncompressed_object_impl(
        &self,
        obj_ref: ObjectRef,
        offset: u64,
        already_corrected: bool,
    ) -> Result<Object> {
        // ISO 32000-1 §7.3.10: the header ends with the keyword obj. The
        // dictionary can follow immediately, including on a CR-only line.
        // Never decode a potentially multi-megabyte line to read two numbers.
        const MAX_BYTES: usize = 100 * 1024 * 1024;
        let next = self.object_offsets.partition_point(|&at| at <= offset);
        let limit = self
            .object_offsets
            .get(next)
            .and_then(|at| usize::try_from(at - offset).ok())
            .unwrap_or(MAX_BYTES);
        let bytes = self
            .bytes_at(offset, limit.min(MAX_BYTES))
            .ok_or(Error::UnexpectedEof)?;
        let Some((number, generation, data)) = object_header(bytes) else {
            if !already_corrected {
                if let Ok(corrected) = self
                    .find_object_header_backwards(obj_ref, offset)
                    .or_else(|_| self.scan_for_object(obj_ref))
                {
                    return self.load_uncompressed_object_impl(obj_ref, corrected, true);
                }
            }
            return Err(Error::ParseError {
                offset: offset as usize,
                reason: "Expected an indirect object header".into(),
            });
        };

        // Parse the object number and generation from header. If either
        // fails to parse as a number, the xref-reported offset is pointing
        // into the middle of a previous object's tail (e.g. xref says 12345
        // but the real `N G obj` header starts at 12348 because three bytes
        // of CR/LF/terminator got mis-accounted for by the producer — a
        // pattern seen in the wild). Fall back to the whole-file scan
        // cache: if scan recorded a different offset for this id, retry
        // from there before giving up.
        let obj_num_parsed = number.parse::<u32>();
        let gen_num_parsed = generation.parse::<u16>();
        if !already_corrected && (obj_num_parsed.is_err() || gen_num_parsed.is_err()) {
            if let Ok(scan_offset) = self.scan_for_object(obj_ref) {
                if scan_offset != offset {
                    log::debug!(
                        "Header parse failed at xref offset {} (number={:?}); retrying at scan-reported offset {}",
                        offset,
                        number,
                        scan_offset
                    );
                    return self.load_uncompressed_object_impl(obj_ref, scan_offset, true);
                }
            }
        }
        let obj_num: u32 = obj_num_parsed.map_err(|_| Error::ParseError {
            offset: offset as usize,
            reason: format!("Invalid object number in header: {}", number),
        })?;
        let gen_num: u16 = gen_num_parsed.map_err(|_| Error::ParseError {
            offset: offset as usize,
            reason: format!("Invalid generation number in header: {}", generation),
        })?;

        // Verify object reference matches (warn but don't fail on mismatch)
        if obj_num != obj_ref.id || gen_num != obj_ref.gen {
            log::warn!(
                "Object reference mismatch at offset {}: expected {} {} obj, found {} {} obj",
                offset,
                obj_ref.id,
                obj_ref.gen,
                obj_num,
                gen_num
            );
        }

        // parse_object stops at the first complete value. In particular a
        // stream uses /Length before falling back to endstream, so binary
        // data containing the bytes "endobj" do not truncate the object.
        // Corrupted objects degrade to Null so extraction can continue on
        // partial PDFs rather than aborting.
        let mut obj = match parse_object(data) {
            Ok((_, parsed_obj)) => parsed_obj,
            Err(e) => {
                let error_kind = match &e {
                    nom::Err::Incomplete(_) => "Incomplete data",
                    nom::Err::Error(err) | nom::Err::Failure(err) => match err.code {
                        nom::error::ErrorKind::Eof => "Unexpected EOF",
                        nom::error::ErrorKind::Tag => "Expected tag not found",
                        nom::error::ErrorKind::Fail => "Parse failed",
                        _ => "Parse error",
                    },
                };
                log::warn!(
                    "Object {} at offset {} is corrupted ({}), using Null placeholder. \
                     This may result in missing content from the PDF.",
                    obj_ref.id,
                    offset,
                    error_kind
                );
                Object::Null
            }
        };

        // Decrypt string values inside this uncompressed object before
        // caching. Skip the /Encrypt dict (its entries are key material)
        // and the non-authenticated case (no key derived yet). Strings
        // inside compressed objects ride along with the ObjStm payload
        // and are already in clear text per ISO 32000-1:2008 §7.6.2.
        let is_encrypt_dict = *self.encrypt_dict_ref.lock_or_recover() == Some(obj_ref);
        if !is_encrypt_dict {
            let handler_guard = self.encryption_handler.lock_or_recover();
            if let Some(handler) = handler_guard.as_ref() {
                if handler.is_authenticated() {
                    Self::decrypt_strings_in_object(
                        handler,
                        &mut obj,
                        obj_ref.id,
                        obj_ref.gen as u32,
                    );
                }
            }
        }

        self.settle_filters(&mut obj);

        // Cache the object
        self.object_cache
            .lock_or_recover()
            .insert(obj_ref, obj.clone());

        Ok(obj)
    }

    /// Load a compressed object from an object stream (Type 2 xref entry).
    ///
    /// # Arguments
    ///
    /// * `obj_ref` - The object reference being loaded
    /// * `stream_obj_num` - The object number of the object stream
    /// * `index_in_stream` - The index within the stream (unused but provided for completeness)
    fn load_compressed_object(
        &self,
        obj_ref: ObjectRef,
        stream_obj_num: u32,
        _index_in_stream: u16,
    ) -> Result<Object> {
        use crate::objstm::parse_object_stream_with_decryption;

        log::debug!(
            "[load_compressed_debug] Loading obj {} from stream {}",
            obj_ref.id,
            stream_obj_num
        );

        // Per PDF §7.6.3, object streams (/Type /ObjStm) shall NOT be individually
        // encrypted. Encryption initialization is therefore not required to read an
        // ObjStm: the unencrypted parse path below is always attempted first. If
        // initialization fails (e.g. unsupported algorithm, no legacy-crypto feature),
        // log and continue — the handler will be None and we'll use the no-decryption
        // path, which is exactly what the spec mandates for ObjStm content.
        if let Err(e) = self.ensure_encryption_initialized() {
            log::debug!(
                "Encryption init skipped for ObjStm {} load ({}); will parse without decryption",
                stream_obj_num,
                e
            );
        }

        // Load the object stream
        let stream_ref = ObjectRef::new(stream_obj_num, 0);
        let stream_obj = self.load_uncompressed_object(stream_ref, {
            // Look up the stream's offset in the xref table
            let stream_entry = match self.xref.get(stream_obj_num) {
                Some(entry) => entry,
                None => {
                    // PDF Spec §7.3.10: treat as null
                    log::warn!(
                        "Object stream {} not in xref, treating compressed object {} as Null",
                        stream_obj_num,
                        obj_ref.id
                    );
                    self.object_cache
                        .lock_or_recover()
                        .insert(obj_ref, Object::Null);
                    return Ok(Object::Null);
                }
            };

            if stream_entry.entry_type != crate::xref::XRefEntryType::Uncompressed {
                return Err(Error::InvalidPdf(format!(
                    "object stream {} is not an uncompressed object",
                    stream_obj_num
                )));
            }

            stream_entry.offset
        })?;

        // Parse all objects from the stream.
        //
        // Per ISO 32000-2:2020 Section 7.6.3, object streams (/Type /ObjStm)
        // cross-reference streams (/Type /XRef) shall NOT be individually encrypted.
        // The stream data is only compressed, not encrypted. Many PDF producers
        // (including many real-world producers) follow this rule even under
        // PDF 1.x, so attempting AES decryption on the raw stream bytes fails
        // because the data length is not a multiple of the AES block size (16).
        //
        // We therefore always parse object streams WITHOUT decryption. If a
        // future PDF is encountered where the producer DID encrypt the ObjStm
        // (non-standard), the unencrypted parse will fail and we fall back to
        // trying with decryption.
        let handler_ref = self.encryption_handler.lock_or_recover();
        let objects_map = if handler_ref.is_some() {
            // First try without decryption (spec-compliant path)
            match parse_object_stream_with_decryption(&stream_obj, None, 0, 0) {
                Ok(map) => map,
                Err(_no_decrypt_err) => {
                    // Fallback: try with decryption for non-standard producers
                    let handler = handler_ref.as_ref().unwrap();
                    let decrypt_fn = |data: &[u8]| -> Result<Vec<u8>> {
                        handler.decrypt_stream(data, stream_obj_num, 0)
                    };
                    parse_object_stream_with_decryption(
                        &stream_obj,
                        Some(&decrypt_fn),
                        stream_obj_num,
                        0,
                    )?
                }
            }
        } else {
            parse_object_stream_with_decryption(&stream_obj, None, 0, 0)?
        };
        drop(handler_ref);

        // Extract the requested object
        let obj = match objects_map.get(&obj_ref.id) {
            Some(o) => o.clone(),
            None => {
                // PDF Spec §7.3.10: treat as null
                log::warn!(
                    "Object {} not found in object stream {}, treating as Null",
                    obj_ref.id,
                    stream_obj_num
                );
                Object::Null
            }
        };

        // Cache all objects from the stream for future access
        // IMPORTANT: Only cache objects whose xref entry points to THIS stream.
        // In incremental updates, the same object number may exist in multiple streams,
        // and we must not cache a stale version from an older stream.
        for (obj_num, object) in objects_map {
            let cache_ref = ObjectRef::new(obj_num, 0);
            let should_cache = if let Some(entry) = self.xref.get(obj_num) {
                // Only cache if the xref says this object belongs to this stream
                entry.entry_type == crate::xref::XRefEntryType::Compressed
                    && entry.offset == stream_obj_num as u64
            } else {
                // Object not in xref at all -- safe to cache as it's only in this stream
                true
            };
            if should_cache {
                self.object_cache
                    .lock_or_recover()
                    .insert(cache_ref, object);
            } else {
                log::debug!(
                    "[cache_debug] NOT caching obj {} from stream {} (xref points elsewhere)",
                    obj_num,
                    stream_obj_num
                );
            }
        }

        Ok(obj)
    }

    /// Find object header by searching backwards from a given offset.
    ///
    /// Some PDF generators create xref tables with incorrect offsets that point
    /// to the object body instead of the header. This function searches backwards
    /// from the xref offset to find the actual "N G obj" header.
    ///
    /// We search up to 100 bytes backwards, looking for a line that matches
    /// the expected object header format.
    fn find_object_header_backwards(&self, obj_ref: ObjectRef, wrong_offset: u64) -> Result<u64> {
        // Don't search before the start of the file
        if wrong_offset == 0 {
            return Err(Error::ParseError {
                offset: wrong_offset as usize,
                reason: "Cannot search backwards from offset 0".to_string(),
            });
        }

        // Search up to 100 bytes backwards (reasonable for most PDFs)
        let search_distance = std::cmp::min(100, wrong_offset);
        let search_start = wrong_offset - search_distance;

        let buffer = self
            .bytes_at(search_start, search_distance as usize + 100)
            .ok_or(Error::UnexpectedEof)?;

        // Build the expected header pattern as bytes (NOT string to avoid UTF-8 corruption)
        let expected_header = format!("{} {} obj", obj_ref.id, obj_ref.gen);
        let pattern_bytes = expected_header.as_bytes();

        // Search for the byte pattern directly (avoids UTF-8 conversion issues with binary data)
        // Find the match closest to wrong_offset (prefer before, but allow small offsets after)
        let mut best_match: Option<(usize, i64)> = None; // (position, distance_from_wrong)

        for (i, window) in buffer.windows(pattern_bytes.len()).enumerate() {
            if window == pattern_bytes {
                let candidate_offset = search_start + i as u64;
                let distance = (candidate_offset as i64) - (wrong_offset as i64);

                // Accept matches within -100 to +10 bytes of wrong_offset
                // (xref might be slightly off by a few bytes)
                if (-100..=10).contains(&distance) {
                    // Prefer the match closest to wrong_offset
                    let is_better = best_match
                        .as_ref()
                        .is_none_or(|(_, best_dist)| distance.abs() < best_dist.abs());

                    if is_better {
                        best_match = Some((i, distance));
                    }
                }
            }
        }

        if let Some((pos, distance)) = best_match {
            let absolute_offset = search_start + pos as u64;
            log::debug!(
                "Found object header '{}' at offset {} ({:+} bytes from xref at {})",
                expected_header,
                absolute_offset,
                distance,
                wrong_offset
            );
            return Ok(absolute_offset);
        }

        // Try with whitespace variations (space, double-space, tab between obj_id and gen)
        let patterns = [
            format!("{} {} obj", obj_ref.id, obj_ref.gen).into_bytes(),
            format!("{}  {} obj", obj_ref.id, obj_ref.gen).into_bytes(),
            format!("{}\t{} obj", obj_ref.id, obj_ref.gen).into_bytes(),
            format!("{} {}\tobj", obj_ref.id, obj_ref.gen).into_bytes(),
        ];

        for pattern in &patterns {
            let mut best_match: Option<(usize, i64)> = None;

            for (i, window) in buffer.windows(pattern.len()).enumerate() {
                if window == pattern.as_slice() {
                    let candidate_offset = search_start + i as u64;
                    let distance = (candidate_offset as i64) - (wrong_offset as i64);

                    if (-100..=10).contains(&distance) {
                        let is_better = best_match
                            .as_ref()
                            .is_none_or(|(_, best_dist)| distance.abs() < best_dist.abs());

                        if is_better {
                            best_match = Some((i, distance));
                        }
                    }
                }
            }

            if let Some((pos, distance)) = best_match {
                let absolute_offset = search_start + pos as u64;
                log::debug!(
                    "Found object header '{}' at offset {} ({:+} bytes, pattern match)",
                    expected_header,
                    absolute_offset,
                    distance
                );
                return Ok(absolute_offset);
            }
        }

        Err(Error::ParseError {
            offset: wrong_offset as usize,
            reason: format!(
                "Could not find object header '{}' within {} bytes before offset",
                expected_header, search_distance
            ),
        })
    }

    /// Get the document catalog (root object).
    ///
    /// The catalog is the root of the document's object hierarchy.
    /// It contains references to the page tree, outlines, etc.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The /Root entry is present but is not a reference
    /// - Loading the catalog object fails
    /// - The trailer omits /Root **and** no `/Type /Catalog` object can be
    ///   found by scanning (the issue #509 recovery path: a missing /Root is
    ///   not itself fatal — the Catalog is discovered by object scan, as
    ///   Poppler / PDFium do — but it does error if that scan also fails)
    pub fn catalog(&self) -> Result<Object> {
        let trailer_dict = self
            .trailer
            .as_dict()
            .ok_or_else(|| Error::InvalidPdf("Trailer is not a dictionary".to_string()))?;

        if let Some(root_obj) = trailer_dict.get("Root") {
            let root_ref = root_obj
                .as_reference()
                .ok_or_else(|| Error::InvalidPdf("/Root is not a reference".to_string()))?;
            return self.load_object(root_ref);
        }

        // The trailer omits /Root. A Linearized file's sparse end-of-file
        // trailer legitimately does this; discover the Catalog
        // by scanning indirect objects for /Type /Catalog, as Poppler /
        // PDFium do.
        self.find_catalog_by_scan().ok_or_else(|| {
            Error::InvalidPdf(
                "Trailer omits /Root and no /Type /Catalog object could be found by scanning"
                    .to_string(),
            )
        })
    }

    /// Scan indirect objects for the document Catalog (`/Type /Catalog`).
    ///
    /// Used only as a fallback when the trailer omits `/Root`.
    /// Bounded so a pathological xref can't turn this into an unbounded
    /// scan; the Catalog is virtually always one of the first objects.
    ///
    /// The smallest `MAX_SCAN` object numbers are scanned, ascending.
    /// `all_object_numbers()` is `HashMap`-backed, so iterating it directly
    /// would be nondeterministic — a bounded scan over an arbitrary subset
    /// can miss the Catalog on different runs. `smallest_object_numbers`
    /// makes discovery deterministic, scans low-numbered objects first
    /// (where the Catalog conventionally lives), and bounds the candidate
    /// set *before* sorting so a pathological xref stays O(n log MAX_SCAN).
    fn find_catalog_by_scan(&self) -> Option<Object> {
        const MAX_SCAN: usize = 4096;
        let nums = self.xref.smallest_object_numbers(MAX_SCAN);
        let mut checked = 0usize;
        for num in nums {
            if checked >= MAX_SCAN {
                break;
            }
            let generation = match self.xref.get(num) {
                Some(e) if e.in_use => e.generation,
                _ => continue,
            };
            checked += 1;
            if let Ok(obj) = self.load_object(ObjectRef::new(num, generation)) {
                if obj
                    .as_dict()
                    .and_then(|d| d.get("Type"))
                    .and_then(|t| t.as_name())
                    == Some("Catalog")
                {
                    log::info!(
                        "Catalog discovered by object scan: {} {} obj",
                        num,
                        generation
                    );
                    return Some(obj);
                }
            }
        }
        None
    }

    /// Get the structure tree (logical structure) of the document.
    ///
    /// Tagged PDFs contain a structure tree that defines the logical structure
    /// and reading order of the document. This is the PDF-spec-compliant way
    /// to determine reading order.
    ///
    /// Returns `Ok(Some(StructTreeRoot))` if the document has a structure tree,
    /// `Ok(None)` if it's not a tagged PDF, or an error if parsing fails.
    pub fn structure_tree(&self) -> Result<Option<crate::structure::StructTreeRoot>> {
        crate::structure::parse_structure_tree(self)
    }

    /// Returns the document's structure tree **only when it is trustworthy for
    /// reading-order purposes**, per ISO 32000-1:2008 §14.8.2.3.1 and §14.7.1.
    ///
    /// A `/StructTreeRoot` encodes the producer's *logical structure order* — a
    /// depth-first traversal of the tag hierarchy — which is authoritative for
    /// reading order independent of glyph geometry (§14.7.1). It is trusted when
    /// the document is `/Marked` (Tagged PDF) **or** the catalog directly
    /// references a `/StructTreeRoot` (PDF 1.3/1.4 tagged files predate the
    /// `/MarkInfo` dictionary; §7.7.2) — matching the historical gate so output
    /// for non-suspect documents is byte-for-byte unchanged — **and**
    /// `/MarkInfo /Suspects` is not `true`. A `true` `/Suspects` flag is the
    /// spec-sanctioned signal (the `/TagSuspect /Ordering` mechanism,
    /// §14.8.2.3.1) that page content order may not match logical structure
    /// order, so the tree is rejected and callers fall back to geometric order.
    ///
    /// Shares `structure_tree_cache`, so this costs a single cached parse.
    pub(crate) fn struct_tree_trustworthy(&self) -> Option<Arc<crate::structure::StructTreeRoot>> {
        let mark = self.mark_info().unwrap_or_default();
        // Suspect documents: geometric reading order is spec-correct
        // (§14.8.2.3.1). This is the only behavioural change versus the legacy
        // inline gate, which never consulted /Suspects.
        if mark.suspects {
            return None;
        }
        let cached = self.structure_tree_cache.lock_or_recover().clone();
        match cached {
            Some(tree) => tree,
            None => {
                let has_struct_tree_root = self
                    .catalog()
                    .ok()
                    .and_then(|cat| cat.as_dict().map(|d| d.contains_key("StructTreeRoot")))
                    .unwrap_or(false);
                let tree = if mark.marked || has_struct_tree_root {
                    self.structure_tree().ok().flatten().map(Arc::new)
                } else {
                    None
                };
                *self.structure_tree_cache.lock_or_recover() = Some(tree.clone());
                tree
            }
        }
    }

    /// Returns the document's structure tree whenever it is **available**,
    /// independent of `/MarkInfo /Suspects`.
    ///
    /// The `/Suspects` flag (§14.7.1) signals that the producer's *reading
    /// order* may be unreliable, so `struct_tree_trustworthy` rejects the
    /// tree for ordering. `/ActualText`, however, is content replacement
    /// (§14.9.4) and remains trustworthy: a producer that bothered to
    /// supply the replacement text for a glyph run is asserting what
    /// that run is *meant* to read as, regardless of whether sibling
    /// reading-order tags are reliable. This accessor lets the
    /// ActualText pipeline honour the producer's intent on Suspects=true
    /// documents while geometric reading order takes over the ordering
    /// problem.
    ///
    /// Shares `structure_tree_cache` with `struct_tree_trustworthy`, so
    /// both predicates cost a single cached parse.
    pub(crate) fn struct_tree_marked(&self) -> Option<Arc<crate::structure::StructTreeRoot>> {
        let cached = self.structure_tree_cache.lock_or_recover().clone();
        match cached {
            Some(tree) => tree,
            None => {
                let mark = self.mark_info().unwrap_or_default();
                let has_struct_tree_root = self
                    .catalog()
                    .ok()
                    .and_then(|cat| cat.as_dict().map(|d| d.contains_key("StructTreeRoot")))
                    .unwrap_or(false);
                let tree = if mark.marked || has_struct_tree_root {
                    self.structure_tree().ok().flatten().map(Arc::new)
                } else {
                    None
                };
                *self.structure_tree_cache.lock_or_recover() = Some(tree.clone());
                tree
            }
        }
    }

    /// Returns the cached [`ActualTextIndex`] for this document.
    ///
    /// Builds the index lazily on first call, then serves cached copies.
    /// Returns `None` for untagged documents and for tagged documents
    /// whose structure tree carries no `/ActualText`.
    ///
    /// Decoupled from `/MarkInfo /Suspects` — see [`struct_tree_marked`].
    pub(crate) fn actualtext_index(&self) -> Option<Arc<crate::structure::ActualTextIndex>> {
        if let Some(cached) = self.actualtext_index_cache.lock_or_recover().clone() {
            return cached;
        }
        let tree = self.struct_tree_marked();
        let built = tree.and_then(|t| {
            let idx = crate::structure::traversal::build_actualtext_index(&t);
            if idx.is_empty() {
                None
            } else {
                Some(Arc::new(idx))
            }
        });
        *self.actualtext_index_cache.lock_or_recover() = Some(built.clone());
        built
    }

    /// Find the document's default CMYK output-intent profile.
    ///
    /// Per ISO 32000-1:2008 §14.11.5, an `/OutputIntents` array in the
    /// catalog advertises the colour characteristics of the target
    /// output device. Each entry is a dictionary; the `DestOutputProfile`
    /// key (when present) references an ICC profile stream identifying
    /// the intended press / display calibration.
    ///
    /// This method returns the **first CMYK** `DestOutputProfile` it
    /// finds (N = 4) — the usual match for "here is how my CMYK ink
    /// should look" on PDF/X files. Callers can use it as a fallback
    /// profile for plain `/DeviceCMYK` images that lack their own ICC
    /// colour space.
    ///
    /// Returns `None` when no output intent exists, no CMYK entry is
    /// present, or the profile stream can't be parsed as ICC.
    pub fn output_intent_cmyk_profile(&self) -> Option<std::sync::Arc<crate::color::IccProfile>> {
        // Memoise the (potentially expensive) decode + parse: hot rendering
        // paths consult this accessor once per paint, and qcms / lcms2
        // header validation + LUT decode on a hundreds-of-KB profile is
        // not free. `Some(None)` means "checked once, no usable CMYK
        // OutputIntent"; a subsequent call must NOT re-walk the catalog.
        if let Some(cached) = self
            .output_intent_cmyk_profile_cache
            .lock_or_recover()
            .as_ref()
        {
            return cached.clone();
        }
        let resolved = self.compute_output_intent_cmyk_profile();
        *self.output_intent_cmyk_profile_cache.lock_or_recover() = Some(resolved.clone());
        resolved
    }

    /// True when the document catalog declares an `/OutputIntents`
    /// array, regardless of whether the contained profile bytes
    /// successfully parse. Coupled with
    /// [`Self::output_intent_cmyk_profile`] returning `None`, this
    /// distinguishes "no OutputIntent requested" (acceptable silent
    /// fallback) from "OutputIntent requested but unusable" (degraded
    /// press output that callers should warn about). Tracks upstream
    /// issue yfedoseev/pdf_oxide#712 on swallowed profile-parse
    /// diagnostics.
    pub fn has_output_intents_declaration(&self) -> bool {
        let Ok(catalog) = self.catalog() else {
            return false;
        };
        let Some(cat_dict) = catalog.as_dict() else {
            return false;
        };
        let Some(intents_obj) = cat_dict.get("OutputIntents") else {
            return false;
        };
        let intents_obj = match intents_obj {
            Object::Reference(r) => match self.load_object(*r) {
                Ok(o) => o,
                Err(_) => return false,
            },
            other => other.clone(),
        };
        matches!(intents_obj, Object::Array(_))
    }

    fn compute_output_intent_cmyk_profile(
        &self,
    ) -> Option<std::sync::Arc<crate::color::IccProfile>> {
        let catalog = self.catalog().ok()?;
        let cat_dict = catalog.as_dict()?;

        let intents_obj = cat_dict.get("OutputIntents")?;
        let intents_obj = match intents_obj {
            Object::Reference(r) => self.load_object(*r).ok()?,
            _ => intents_obj.clone(),
        };
        let intents_arr = match &intents_obj {
            Object::Array(a) => a.clone(),
            _ => return None,
        };

        for entry in intents_arr {
            let entry = match entry {
                // Skip a broken entry rather than aborting the whole array (§7.3.10).
                Object::Reference(r) => match self.load_object(r) {
                    Ok(o) => o,
                    Err(e) => {
                        log::warn!("OutputIntents entry {r} could not be loaded ({e:?}); skipping");
                        continue;
                    }
                },
                other => other,
            };
            let entry_dict = match entry.as_dict() {
                Some(d) => d.clone(),
                None => continue,
            };
            let profile_obj = match entry_dict.get("DestOutputProfile") {
                Some(p) => p.clone(),
                None => continue,
            };
            let profile_label = match &profile_obj {
                Object::Reference(r) => format!("DestOutputProfile {r}"),
                _ => "inline DestOutputProfile".to_string(),
            };
            let profile_stream = match profile_obj {
                Object::Reference(r) => {
                    match self.load_object(r) {
                        Ok(o) => o,
                        Err(e) => {
                            log::warn!("OutputIntent {profile_label} could not be loaded ({e:?}); skipping");
                            continue;
                        }
                    }
                }
                other => other,
            };

            let Object::Stream { dict, .. } = &profile_stream else {
                continue;
            };
            let n = match dict.get("N").and_then(|o| o.as_integer()) {
                Some(4) => 4u8, // only CMYK; ignore RGB/Gray output intents here
                _ => continue,
            };
            let bytes = match profile_stream.decode_stream_data() {
                Ok(b) => b,
                Err(e) => {
                    log::warn!(
                        "OutputIntent {profile_label} stream failed to decode ({e:?}); skipping"
                    );
                    continue;
                }
            };
            match crate::color::IccProfile::parse(bytes, n) {
                Some(prof) => return Some(std::sync::Arc::new(prof)),
                None => {
                    log::warn!(
                        "OutputIntent {profile_label} is not a valid N=4 ICC profile; skipping"
                    )
                }
            }
        }
        None
    }

    /// Get the MarkInfo dictionary from the document catalog.
    ///
    /// The MarkInfo dictionary indicates whether the document conforms to
    /// Tagged PDF conventions and whether the structure tree might contain
    /// suspect (unreliable) content.
    ///
    /// Per ISO 32000-1:2008 Section 14.7.1, the MarkInfo dictionary contains:
    /// - `/Marked` - Whether the document conforms to Tagged PDF conventions
    /// - `/Suspects` - Whether the document contains suspect content
    /// - `/UserProperties` - Whether the document uses user properties
    ///
    /// # Returns
    ///
    /// Returns `MarkInfo` with the parsed values, or default values if
    /// the MarkInfo dictionary is not present.
    pub fn mark_info(&self) -> Result<crate::structure::MarkInfo> {
        let catalog = self.catalog()?;
        let catalog_dict = match catalog.as_dict() {
            Some(d) => d,
            None => return Ok(crate::structure::MarkInfo::default()),
        };

        // Get /MarkInfo dictionary
        let mark_info_obj = match catalog_dict.get("MarkInfo") {
            Some(obj) => obj,
            None => return Ok(crate::structure::MarkInfo::default()),
        };

        // Resolve reference if needed
        let mark_info_obj = if let Some(r) = mark_info_obj.as_reference() {
            self.load_object(r)?
        } else {
            mark_info_obj.clone()
        };

        let mark_info_dict = match mark_info_obj.as_dict() {
            Some(d) => d,
            None => return Ok(crate::structure::MarkInfo::default()),
        };

        // Parse boolean fields with defaults of false
        let marked = mark_info_dict
            .get("Marked")
            .and_then(|o: &crate::object::Object| o.as_bool())
            .unwrap_or(false);

        let suspects = mark_info_dict
            .get("Suspects")
            .and_then(|o: &crate::object::Object| o.as_bool())
            .unwrap_or(false);

        let user_properties = mark_info_dict
            .get("UserProperties")
            .and_then(|o: &crate::object::Object| o.as_bool())
            .unwrap_or(false);

        Ok(crate::structure::MarkInfo {
            marked,
            suspects,
            user_properties,
        })
    }

    /// Get the number of pages in the document.
    ///
    /// This function:
    /// 1. Loads the catalog (root object)
    /// 2. Follows the /Pages reference to the page tree root
    /// 3. Extracts the /Count value from the page tree
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The catalog cannot be loaded
    /// - The /Pages entry is missing or invalid
    /// - The page tree root does not contain a /Count entry
    pub fn page_count(&self) -> Result<usize> {
        // Standard /Count reader, then a manual page-tree scan on failure.
        let primary: Result<usize> = match self.get_page_count_standard() {
            Ok(count) => {
                log::debug!("Page count from /Count: {}", count);
                Ok(count)
            }
            Err(Error::EncryptedPdf) => return Err(Error::EncryptedPdf),
            Err(e) => {
                // For encrypted PDFs any failure to read the page tree means we
                // cannot access the content, so surface it immediately.
                if self.is_encrypted() {
                    log::warn!("Page count failed for encrypted PDF: {}", e);
                    return Err(Error::EncryptedPdf);
                }
                log::warn!("Failed to get page count from /Count: {}", e);
                log::info!("Falling back to scanning page tree");
                match self.get_page_count_by_scanning() {
                    Ok(count) => {
                        log::info!("Page count from scanning: {}", count);
                        Ok(count)
                    }
                    Err(scan_err) => {
                        log::error!("Both methods failed. Standard: {}, Scan: {}", e, scan_err);
                        Err(e) // Return original error
                    }
                }
            }
        };

        // Enumerator rescue. A count of 0 from the /Count-based readers on a
        // non-encrypted document is almost always a page tree they could not
        // resolve - `/Pages` packed inside an object stream, or a deeply nested
        // `/Pages` -> `/Pages` -> `/Page` tree - not a genuinely empty document.
        // The /Count readers and `all_page_refs` (which walks `/Pages` -> `/Kids`
        // via `collect_page_refs`) both MISS such a tree; `get_page` still reaches
        // every page through its own per-page traversal / `collect_all_pages` bulk
        // walk, so count by agreeing with what it can actually reach. Gated on a
        // primary result of 0, so every document the standard reader counts
        // normally is unchanged.
        if matches!(primary, Ok(0)) && !self.is_encrypted() {
            // The /Count readers - and `all_page_refs`, which walks
            // `/Pages` -> `/Kids` via `collect_page_refs` - miss a page tree
            // packed inside an object stream. `get_page` still resolves every
            // such page through its own per-page traversal / `collect_all_pages`
            // bulk walk, so count by probing it: the definitive agreement with
            // the pages the rest of the API can actually reach. `get_page` never
            // calls back into `page_count` (no recursion) and caches each page
            // (repeat probes are cheap). For an ObjStm-packed tree each `get_page`
            // can fall back to a full object scan, so counting this way is
            // O(n * objects) - bounded by the sanity cap, and only ever on an
            // already-broken document. Only runs when the primary count is 0, so
            // normally-counted documents are byte-identical.
            let mut n = 0usize;
            while n < 1_000_000 && self.page(n).is_ok() {
                n += 1;
            }
            if n > 0 {
                log::info!("Page /Count was 0; enumerated {} pages via get_page", n);
                return Ok(n);
            }
        }
        primary
    }

    /// The physical page in default user space. When the page tree omits its
    /// required MediaBox, use the same Letter rectangle as the rasterizer.
    pub fn get_page_media_box(&self, page_index: usize) -> Result<(f32, f32, f32, f32)> {
        Ok(self.page_media_box(page_index)?.unwrap_or(Self::LETTER))
    }

    /// US Letter in PDF points at 72 points per inch.
    pub const LETTER: (f32, f32, f32, f32) = (0.0, 0.0, 612.0, 792.0);

    /// None means that neither the page nor its ancestors declare a MediaBox
    /// (ISO 32000-1 §7.7.3.4). Preserve errors resolving the page itself.
    pub fn page_media_box(&self, page_index: usize) -> Result<Option<(f32, f32, f32, f32)>> {
        let page = self.page(page_index)?;
        let page_dict = page
            .as_dict()
            .ok_or_else(|| Error::InvalidPdf("Page is not a dictionary".to_string()))?;

        // Resolve indirect reference if present — PDF spec §7.3.10 permits any value
        // to be an indirect reference, e.g. `/MediaBox 174 0 R` where 174 0 R is `[0 0 612 792]`.
        let Some(media_box_obj_raw) = page_dict.get("MediaBox") else {
            return Ok(None);
        };
        let media_box_obj = self.resolve_obj_ref(media_box_obj_raw);
        let media_box = media_box_obj
            .as_array()
            .ok_or_else(|| Error::InvalidPdf("MediaBox not found or not an array".to_string()))?;

        if media_box.len() < 4 {
            return Err(Error::InvalidPdf(
                "MediaBox must have at least 4 elements".to_string(),
            ));
        }

        fn to_f32(obj: &Object) -> f32 {
            match obj {
                Object::Integer(v) => *v as f32,
                Object::Real(v) => *v as f32,
                _ => 0.0,
            }
        }

        // §7.3.10: *any* element of the rectangle array may itself be an
        // indirect reference (pdf.js issue7872 stores `/MediaBox
        // [4 0 R 5 0 R 6 0 R 7 0 R]`). Resolve each element before
        // coercing — otherwise an unresolved Reference reads as 0.0 and
        // the page collapses to a zero-area box that clips all content.
        let (x0, y0, x1, y1) = (
            to_f32(&self.resolve_obj_ref(&media_box[0])),
            to_f32(&self.resolve_obj_ref(&media_box[1])),
            to_f32(&self.resolve_obj_ref(&media_box[2])),
            to_f32(&self.resolve_obj_ref(&media_box[3])),
        );
        if !(x1 - x0).is_finite() || !(y1 - y0).is_finite() {
            return Ok(None);
        }

        // §7.9.5 (`docs/spec/pdf.md:6443`): "Although rectangles are
        // conventionally specified by their lower-left and upper-right
        // corners, it is acceptable to specify any two diagonally opposite
        // corners. Applications that process PDF should be prepared to
        // normalize such rectangles in situations where specific corners are
        // required."
        //
        // Every caller of this function requires specific corners — each one
        // computes `urx - llx` for a width — so a box written `[612 792 0 0]`
        // yielded a negative extent that propagated into pixmap allocation
        // (`Pixmap::new` fails and the page does not render at all), clip
        // rectangles and coordinate mapping. Normalising here rather than at
        // the ten-odd call sites means no caller has to know the file may
        // have used the other diagonal; `Rect::new` already does the same for
        // rectangles built from a width and a height.
        Ok(Some((x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1))))
    }

    /// The region of a page a reader can see: its CropBox reduced to the
    /// MediaBox, as absolute normalised corners `(llx, lly, urx, ury)`.
    ///
    /// ISO 32000-1:2008 Table 30 (`docs/spec/pdf.md:5761`): the CropBox "shall
    /// define the visible region of default user space. When the page is
    /// displayed or printed, its contents shall be clipped (cropped) to this
    /// rectangle"; its default is the MediaBox. §14.11.2 (`:40128`): a crop box
    /// that extends beyond the medium is "effectively reduced to \[its\]
    /// intersection with the media box".
    ///
    /// A CropBox that misses the medium entirely, or is written as a
    /// degenerate rectangle, describes nothing to show; the MediaBox stands in
    /// so a malformed entry never blanks a page. The renderer draws the same
    /// region (`page_render_box`), which is what keeps the text a document
    /// yields in step with the page it shows.
    pub fn get_page_visible_box(&self, page_index: usize) -> Result<(f32, f32, f32, f32)> {
        let (mx0, my0, mx1, my1) = self.get_page_media_box(page_index)?;
        let page = self.page(page_index)?;
        let Some(crop) = page
            .as_dict()
            .and_then(|d| d.get("CropBox"))
            .map(|o| self.resolve_obj_ref(o))
            .as_ref()
            .and_then(|o| o.as_array().map(|a| a.to_owned()))
            .filter(|a| a.len() >= 4)
        else {
            return Ok((mx0, my0, mx1, my1));
        };
        let coord = |o: &Object| match self.resolve_obj_ref(o) {
            Object::Integer(v) => Some(v as f32),
            Object::Real(v) => Some(v as f32),
            _ => None,
        };
        let (Some(a), Some(b), Some(c), Some(d)) = (
            coord(&crop[0]),
            coord(&crop[1]),
            coord(&crop[2]),
            coord(&crop[3]),
        ) else {
            return Ok((mx0, my0, mx1, my1));
        };
        // §7.9.5: either diagonal may be given, so normalise the corners.
        let (cx0, cy0, cx1, cy1) = (a.min(c), b.min(d), a.max(c), b.max(d));
        let (x0, y0, x1, y1) = (cx0.max(mx0), cy0.max(my0), cx1.min(mx1), cy1.min(my1));
        if x1 <= x0 || y1 <= y0 {
            return Ok((mx0, my0, mx1, my1));
        }
        Ok((x0, y0, x1, y1))
    }

    /// Page `/Rotate` normalised to one of `{0, 90, 180, 270}`
    /// (ISO 32000-1 §7.7.3.3); `0` when absent or invalid.
    ///
    /// Pure inspection (no feature gate) for the auto-extraction
    /// classifier (#517 case I — transformed-bbox coverage / OCR
    /// orientation). Resolves via [`get_page`](Self::get_page), so the
    /// inheritable `/Rotate` attribute (ISO 32000-1 §7.7.3.4) is walked
    /// up the page tree — a `/Rotate` set on an ancestor `/Pages` node
    /// is honoured, not just one on the leaf page object.
    pub fn get_page_rotation(&self, page_index: usize) -> Result<i32> {
        let page = self.page(page_index)?;
        let dict = page
            .as_dict()
            .ok_or_else(|| Error::InvalidPdf("Page is not a dictionary".to_string()))?;
        let raw = match dict.get("Rotate") {
            Some(r) => match self.resolve_obj_ref(r) {
                Object::Integer(v) => v as i32,
                Object::Real(v) => v as i32,
                _ => 0,
            },
            None => 0,
        };
        // `/Rotate` shall be a multiple of 90 (ISO 32000-1 §7.7.3.3);
        // a non-multiple is invalid → `0` (per this fn's contract),
        // NOT silently floored (e.g. 135 must not become 90).
        let n = ((raw % 360) + 360) % 360;
        Ok(if n % 90 == 0 { n } else { 0 })
    }

    /// Get page count using the standard /Count field
    fn get_page_count_standard(&self) -> Result<usize> {
        // Load catalog
        let catalog = self.catalog()?;
        let catalog_dict = catalog.as_dict().ok_or_else(|| Error::InvalidObjectType {
            expected: "Dictionary".to_string(),
            found: catalog.type_name().to_string(),
        })?;

        // Get /Pages reference
        let pages_ref = catalog_dict
            .get("Pages")
            .ok_or_else(|| Error::InvalidPdf("Catalog missing /Pages entry".to_string()))?
            .as_reference()
            .ok_or_else(|| Error::InvalidPdf("/Pages is not a reference".to_string()))?;

        // Load page tree root
        let pages_obj = self.load_object(pages_ref)?;
        let pages_dict = match pages_obj.as_dict() {
            Some(d) => d,
            None => {
                // If the page tree root resolved to Null it usually means the
                // PDF is encrypted and the page tree could not be decrypted.
                // Surface the real error instead of silently reporting 0 pages.
                if matches!(pages_obj, crate::object::Object::Null) && self.is_encrypted() {
                    return Err(Error::EncryptedPdf);
                }
                log::warn!(
                    "Page tree root is {} (expected Dictionary), treating as 0 pages",
                    pages_obj.type_name()
                );
                return Ok(0);
            }
        };

        // Get /Count
        let count = pages_dict
            .get("Count")
            .ok_or_else(|| Error::InvalidPdf("Page tree missing /Count entry".to_string()))?
            .as_integer()
            .ok_or_else(|| Error::InvalidPdf("/Count is not an integer".to_string()))?;

        // Validate /Count against PDF spec limits (Annex C.2: max 8,388,607 indirect objects)
        const MAX_PAGES: i64 = 8_388_607;
        if !(0..=MAX_PAGES).contains(&count) {
            log::warn!(
                "/Count value {} is unreasonable (max {}), falling back to tree scan",
                count,
                MAX_PAGES
            );
            return self.get_page_count_by_scanning();
        }

        // Sanity check: /Count can't exceed total objects in the file
        let max_objects = self.xref.len();
        if (count as usize) > max_objects {
            log::warn!(
                "/Count {} exceeds total objects {}, falling back to tree scan",
                count,
                max_objects
            );
            return self.get_page_count_by_scanning();
        }

        Ok(count as usize)
    }

    /// Get page count by scanning the page tree (fallback method)
    fn get_page_count_by_scanning(&self) -> Result<usize> {
        // Load catalog
        let catalog = self.catalog()?;
        let catalog_dict = catalog.as_dict().ok_or_else(|| Error::InvalidObjectType {
            expected: "Dictionary".to_string(),
            found: catalog.type_name().to_string(),
        })?;

        // Get /Pages reference
        let pages_ref = catalog_dict
            .get("Pages")
            .ok_or_else(|| Error::InvalidPdf("Catalog missing /Pages entry".to_string()))?
            .as_reference()
            .ok_or_else(|| Error::InvalidPdf("/Pages is not a reference".to_string()))?;

        Ok(self.page_leaves(pages_ref).len())
    }

    /// Follow /Kids in file order, ignoring the potentially broken /Count.
    /// A page has a single parent (ISO 32000-1 §7.7.3). Visiting an indirect
    /// object twice would double-count shared subtrees or loop on a cycle.
    pub(crate) fn page_leaves(&self, root: ObjectRef) -> Vec<ObjectRef> {
        self.collect_leaves(root, usize::MAX)
    }

    pub(crate) fn get_page_ref(&self, page_index: usize) -> Result<ObjectRef> {
        if self.annotation_pages.get().is_none() {
            let catalog = self.catalog()?;
            let root = catalog
                .as_dict()
                .and_then(|d| d.get("Pages"))
                .and_then(Object::as_reference)
                .ok_or_else(|| Error::InvalidPdf("Catalog missing /Pages reference".into()))?;
            self.annotation_pages
                .get_or_init(|| self.collect_leaves(root, MAX_PAGE_DEPTH));
        }
        self.annotation_pages
            .get()
            .and_then(|pages| pages.get(page_index))
            .copied()
            .ok_or_else(|| Error::InvalidPdf(format!("Page {} not found", page_index)))
    }

    fn collect_leaves(&self, root: ObjectRef, max_depth: usize) -> Vec<ObjectRef> {
        let mut pending = vec![(root, 0)];
        let mut seen = HashSet::new();
        let mut leaves = Vec::new();
        while let Some((node, depth)) = pending.pop() {
            if depth >= max_depth || !seen.insert(node) {
                continue;
            }
            let Ok(object) = self.load_object(node) else {
                continue;
            };
            let Some(dict) = object.as_dict() else {
                continue;
            };
            match dict.get("Type").and_then(Object::as_name) {
                Some("Page") => leaves.push(node),
                Some("Pages") => {
                    if let Some(kids) = dict.get("Kids").and_then(Object::as_array) {
                        pending.extend(
                            kids.iter()
                                .rev()
                                .filter_map(Object::as_reference)
                                .map(|r| (r, depth + 1)),
                        );
                    }
                }
                _ => {}
            }
        }
        leaves
    }

    /// Whether the file had to be scanned to reconstruct its cross-reference table.
    #[doc(hidden)]
    pub fn xref_reconstructed(&self) -> bool {
        self.xref_reconstructed
    }

    /// Get a page object by index (0-based).
    ///
    /// # Arguments
    ///
    /// * `page_index` - Zero-based page index
    ///
    /// # Returns
    ///
    /// The page dictionary object.
    ///
    /// # Errors
    ///
    /// Returns an error if the page index is out of bounds or if the page
    /// tree structure is invalid.
    pub fn get_page(&self, page_index: usize) -> Result<Object> {
        Ok(Object::clone(&*self.page(page_index)?))
    }

    /// `get_page` without a copy. A page can name a hundred fonts and pictures.
    pub fn page(&self, page_index: usize) -> Result<Arc<Object>> {
        // Check page cache first — page tree is static per §7.7.3.2
        if let Some(cached) = self.page_cache.lock_or_recover().get(&page_index).cloned() {
            return Ok(cached);
        }

        // Defer bulk page tree walk until enough pages are accessed.
        const LAZY_THRESHOLD: usize = 64;
        let cache_misses = self.page_cache.lock_or_recover().len();

        if !self.page_cache_populated.load(Ordering::Acquire) && cache_misses >= LAZY_THRESHOLD {
            self.page_cache_populated.store(true, Ordering::Release);
            if let Err(e) = self.populate_page_cache() {
                log::warn!(
                    "Bulk page tree walk failed ({}), falling back to per-page traversal",
                    e
                );
            }
            // Check cache after bulk population
            if let Some(cached) = self.page_cache.lock_or_recover().get(&page_index).cloned() {
                return Ok(cached);
            }
        }

        // Per-page tree traversal: walks only the branches needed to find target page
        let catalog = self.catalog()?;
        let catalog_dict = catalog.as_dict().ok_or_else(|| Error::InvalidObjectType {
            expected: "Dictionary".to_string(),
            found: catalog.type_name().to_string(),
        })?;

        let pages_ref = catalog_dict
            .get("Pages")
            .ok_or_else(|| Error::InvalidPdf("Catalog missing /Pages entry".to_string()))?
            .as_reference()
            .ok_or_else(|| Error::InvalidPdf("/Pages is not a reference".to_string()))?;

        let mut inherited = HashMap::new();

        let page = match self.get_page_from_tree(pages_ref, page_index, &mut 0, &mut inherited) {
            Ok(page) => {
                if let Some(dict) = page.as_dict() {
                    log::debug!("Collected page {}, keys: {:?}", page_index, dict.keys());
                    if let Some(contents) = dict.get("Contents") {
                        log::debug!("  -> /Contents: {:?}", contents);
                    }
                    if let Some(rotate) = dict.get("Rotate") {
                        log::debug!("  -> /Rotate: {:?}", rotate);
                    }
                }
                Ok(page)
            }
            Err(e) => {
                if matches!(
                    e,
                    Error::InvalidPdf(_)
                        | Error::InvalidObjectType { .. }
                        | Error::CircularReference(_)
                        | Error::ObjectNotFound(_, _)
                ) {
                    log::warn!(
                        "Page tree traversal failed ({}), trying fallback scan method",
                        e
                    );
                    self.get_page_by_scanning(page_index)
                } else {
                    Err(e)
                }
            }
        }?;

        let page = Arc::new(page);
        self.page_cache
            .lock_or_recover()
            .insert(page_index, Arc::clone(&page));
        Ok(page)
    }

    /// Walk the page tree once and populate page_cache for ALL pages.
    /// This avoids O(n²) cost when pages are accessed sequentially.
    fn populate_page_cache(&self) -> Result<()> {
        let catalog = self.catalog()?;
        let catalog_dict = catalog.as_dict().ok_or_else(|| Error::InvalidObjectType {
            expected: "Dictionary".to_string(),
            found: catalog.type_name().to_string(),
        })?;

        let pages_ref = catalog_dict
            .get("Pages")
            .ok_or_else(|| Error::InvalidPdf("Catalog missing /Pages entry".to_string()))?
            .as_reference()
            .ok_or_else(|| Error::InvalidPdf("/Pages is not a reference".to_string()))?;

        let mut page_index = 0usize;
        let mut inherited = HashMap::new();
        self.collect_all_pages(
            pages_ref,
            &mut page_index,
            &mut inherited,
            &mut HashSet::new(),
            0,
        )?;
        log::debug!("Populated page cache with {} pages", page_index);
        Ok(())
    }

    /// Recursively walk the page tree and collect all pages into page_cache.
    fn collect_all_pages(
        &self,
        node_ref: ObjectRef,
        page_index: &mut usize,
        inherited: &mut HashMap<String, Object>,
        visited: &mut HashSet<ObjectRef>,
        depth: usize,
    ) -> Result<()> {
        if depth >= MAX_PAGE_DEPTH {
            return Err(Error::RecursionLimitExceeded(MAX_PAGE_DEPTH as u32));
        }
        if !visited.insert(node_ref) {
            return Err(Error::CircularReference(node_ref));
        }

        let node = self.load_object(node_ref)?;
        let node_dict = match node.as_dict() {
            Some(d) => d,
            None => return Ok(()), // Skip non-dict nodes gracefully
        };

        let node_type = node_dict
            .get("Type")
            .and_then(|obj| obj.as_name())
            .unwrap_or("");

        match node_type {
            "Page" => {
                // Apply inherited attributes
                let mut page_dict = node_dict.clone();
                for attr_name in &["Resources", "MediaBox", "CropBox", "Rotate"] {
                    if !page_dict.contains_key(*attr_name) {
                        if let Some(inherited_value) = inherited.get(*attr_name) {
                            log::debug!(
                                "Page {} inheriting {}: {:?}",
                                *page_index,
                                attr_name,
                                inherited_value
                            );
                            page_dict.insert(attr_name.to_string(), inherited_value.clone());
                        }
                    }
                }
                log::debug!(
                    "Collected page {}, keys: {:?}",
                    *page_index,
                    page_dict.keys()
                );
                if let Some(contents) = page_dict.get("Contents") {
                    log::debug!("  -> /Contents: {:?}", contents);
                }
                if let Some(rotate) = page_dict.get("Rotate") {
                    log::debug!("  -> /Rotate: {:?}", rotate);
                }
                self.page_cache
                    .lock_or_recover()
                    .insert(*page_index, Arc::new(Object::Dictionary(page_dict)));
                *page_index += 1;
            }
            "Pages" => {
                // Save inherited state so siblings don't see each other's overrides
                let saved = inherited.clone();

                // Nearest ancestor's attributes override more distant ones (PDF spec §7.7.3.4).
                // insert() is correct here because we snapshot/restore `inherited` around
                // the recursion, so this node's values apply only to its subtree.
                for attr_name in &["Resources", "MediaBox", "CropBox", "Rotate"] {
                    if let Some(attr_value) = node_dict.get(*attr_name) {
                        log::debug!(
                            "Pages node at {:?} providing inheritable {}: {:?}",
                            node_ref,
                            attr_name,
                            attr_value
                        );
                        inherited.insert(attr_name.to_string(), attr_value.clone());
                    }
                }

                if let Some(kids) = node_dict.get("Kids").and_then(|obj| obj.as_array()) {
                    for kid in kids {
                        if let Some(kid_ref) = kid.as_reference() {
                            if let Err(e) = self.collect_all_pages(
                                kid_ref,
                                page_index,
                                inherited,
                                visited,
                                depth + 1,
                            ) {
                                log::warn!(
                                    "Error collecting page from tree: {}, skipping branch",
                                    e
                                );
                            }
                        }
                    }
                }

                *inherited = saved;
            }
            _ => {} // Unknown node type, skip
        }

        Ok(())
    }

    /// Get a page by scanning all objects in the PDF (fallback for broken page trees)
    /// This method is used when the standard page tree traversal fails due to malformed structure.
    fn get_page_by_scanning(&self, target_index: usize) -> Result<Object> {
        let mut current_index = 0;

        // Prime the ObjStm recovery cache up front when the xref looks
        // unreliable. Without this, the first pass below iterates only
        // `xref.all_object_numbers()` — which misses compressed objects
        // whose xref slots have been mis-flagged free. The sweep is a
        // one-shot, guarded by `objstm_recovery_done`, so this is cheap
        // if recovery already happened.
        self.recover_from_object_streams();

        // Collect all object numbers first to avoid borrow checker issues.
        // Sort for deterministic iteration order (HashMap iteration is
        // non-deterministic). We union the xref-listed ids with the object
        // ids recovered from the ObjStm sweep so that pages compressed in
        // streams whose xref slots were mis-flagged free still get visited.
        let mut obj_nums: Vec<u32> = self.xref.all_object_numbers().collect();
        for r in self.object_cache.lock_or_recover().keys() {
            obj_nums.push(r.id);
        }
        obj_nums.sort_unstable();
        obj_nums.dedup();

        // First pass: look for objects with /Type /Page
        for &obj_num in &obj_nums {
            if let Ok(obj) = self.load_object(ObjectRef {
                id: obj_num,
                gen: 0,
            }) {
                if let Some(dict) = obj.as_dict() {
                    if let Some(type_obj) = dict.get("Type") {
                        if let Some(type_name) = type_obj.as_name() {
                            if type_name == "Page" {
                                if current_index == target_index {
                                    return Ok(obj);
                                }
                                current_index += 1;
                            }
                        }
                    }
                }
            }
        }

        // Second pass: heuristic detection for pages without /Type entry.
        // Runs as a complement to pass 1 — counts page-like dicts that lack
        // a /Type entry alongside the /Type /Page matches, so that PDFs
        // whose corruption stripped /Type from some page dicts still reach
        // the full page count. Previously this pass only ran when pass 1
        // found zero pages, which meant any partial pass-1 match (e.g. 200
        // of 253 pages) would silently short pass 2 and fail.
        let mut heuristic_index = current_index;
        for &obj_num in &obj_nums {
            if let Ok(obj) = self.load_object(ObjectRef {
                id: obj_num,
                gen: 0,
            }) {
                if let Some(dict) = obj.as_dict() {
                    let has_no_type = dict.get("Type").is_none();
                    // Also handle /Type that is an unresolvable reference (Null)
                    let type_is_null = dict.get("Type").is_some_and(|t| matches!(t, Object::Null));
                    if (has_no_type || type_is_null)
                        && (dict.contains_key("MediaBox")
                            || dict.contains_key("Contents")
                            || (dict.contains_key("Resources") && dict.contains_key("Parent")))
                    {
                        log::debug!(
                            "Heuristic page candidate: object {} (page-like keys without valid /Type)",
                            obj_num
                        );
                        if heuristic_index == target_index {
                            return Ok(obj);
                        }
                        heuristic_index += 1;
                    }
                }
            }
        }
        current_index = heuristic_index;

        // Third pass: try resolving /Kids from catalog's /Pages root directly
        if current_index == 0 {
            if let Ok(catalog) = self.catalog() {
                if let Some(catalog_dict) = catalog.as_dict() {
                    if let Some(pages_ref) =
                        catalog_dict.get("Pages").and_then(|p| p.as_reference())
                    {
                        if let Ok(pages_obj) = self.load_object(pages_ref) {
                            if let Some(pages_dict) = pages_obj.as_dict() {
                                if let Some(kids) =
                                    pages_dict.get("Kids").and_then(|k| k.as_array())
                                {
                                    let mut kids_index = 0;
                                    for kid in kids {
                                        if let Some(kid_ref) = kid.as_reference() {
                                            // Skip self-referencing kids (cycle detection)
                                            if kid_ref == pages_ref {
                                                continue;
                                            }
                                            if let Ok(kid_obj) = self.load_object(kid_ref) {
                                                if let Some(kid_dict) = kid_obj.as_dict() {
                                                    // Skip intermediate /Pages nodes
                                                    let is_pages_node = kid_dict
                                                        .get("Type")
                                                        .and_then(|t| t.as_name())
                                                        .is_some_and(|n| n == "Pages");
                                                    if is_pages_node {
                                                        continue;
                                                    }
                                                    if kids_index == target_index {
                                                        log::debug!("Found page {} via direct /Kids resolution of object {}", target_index, kid_ref.id);
                                                        return Ok(kid_obj);
                                                    }
                                                    kids_index += 1;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        Err(Error::InvalidPdf(format!(
            "Page index {} not found by scanning",
            target_index
        )))
    }

    /// Recursively traverse page tree to find a specific page.
    ///
    /// PDF Spec: ISO 32000-1:2008, Section 7.7.3.3 - Page Objects
    /// Implements attribute inheritance for /Resources, /MediaBox, /CropBox, /Rotate.
    ///
    /// Inheritable attributes from parent Pages nodes are collected as we traverse down
    /// the tree. When a Page is found, inherited attributes are merged in (only if the
    /// Page doesn't already have them - child values override parent values).
    fn get_page_from_tree(
        &self,
        node_ref: ObjectRef,
        target_index: usize,
        current_index: &mut usize,
        inherited: &mut HashMap<String, Object>,
    ) -> Result<Object> {
        self.get_page_from_tree_inner(
            node_ref,
            target_index,
            current_index,
            inherited,
            &mut HashSet::new(),
            0,
        )
    }

    fn get_page_from_tree_inner(
        &self,
        node_ref: ObjectRef,
        target_index: usize,
        current_index: &mut usize,
        inherited: &mut HashMap<String, Object>,
        visited: &mut HashSet<ObjectRef>,
        depth: usize,
    ) -> Result<Object> {
        if depth >= MAX_PAGE_DEPTH {
            return Err(Error::RecursionLimitExceeded(MAX_PAGE_DEPTH as u32));
        }
        if !visited.insert(node_ref) {
            return Err(Error::CircularReference(node_ref));
        }
        let node = self.load_object(node_ref)?;
        let node_dict = match node.as_dict() {
            Some(d) => d,
            None => {
                // Null or non-dict node in page tree — skip it
                log::warn!(
                    "Page tree node {} is {} (expected Dictionary), skipping",
                    node_ref.id,
                    node.type_name()
                );
                return Err(Error::InvalidPdf(format!(
                    "Page tree node {} is not a dictionary",
                    node_ref.id
                )));
            }
        };

        // Check if this is a page or pages node
        let node_type = node_dict
            .get("Type")
            .and_then(|obj| obj.as_name())
            .ok_or_else(|| Error::InvalidPdf("Page tree node missing /Type".to_string()))?;

        match node_type {
            "Pages" if *current_index < target_index => {
                // Skip entire subtree if /Count shows target is past this node.
                if let Some(count) = node_dict
                    .get("Count")
                    .and_then(|c| c.as_integer())
                    .filter(|&c| c > 0)
                {
                    let count = count as usize;
                    if *current_index + count <= target_index {
                        *current_index += count;
                        return Err(Error::InvalidPdf(format!(
                            "Page index {} not found in tree",
                            target_index
                        )));
                    }
                }
            }
            _ => {}
        }

        match node_type {
            "Page" => {
                if *current_index == target_index {
                    // Apply inherited attributes to this page
                    // PDF Spec: "If not present in the page dictionary, the value is inherited
                    // from an ancestor node in the page tree"
                    let mut page_dict = node_dict.clone();

                    // Inheritable attributes per PDF Spec Table 30:
                    // - Resources (required, can be inherited)
                    // - MediaBox (required, can be inherited)
                    // - CropBox (optional, can be inherited)
                    // - Rotate (optional, can be inherited)
                    let inheritable_attrs = ["Resources", "MediaBox", "CropBox", "Rotate"];

                    for attr_name in &inheritable_attrs {
                        // Only inherit if page doesn't already have this attribute
                        if !page_dict.contains_key(*attr_name) {
                            if let Some(inherited_value) = inherited.get(*attr_name) {
                                log::debug!(
                                    "Page {} inheriting /{} from ancestor Pages node",
                                    target_index,
                                    attr_name
                                );
                                page_dict.insert(attr_name.to_string(), inherited_value.clone());
                            }
                        }
                    }

                    Ok(Object::Dictionary(page_dict))
                } else {
                    *current_index += 1;
                    Err(Error::InvalidPdf(format!(
                        "Page index {} not found in tree",
                        target_index
                    )))
                }
            }
            "Pages" => {
                // This is an intermediate Pages node with kids
                // Collect inheritable attributes from this node to pass to children
                let inheritable_attrs = ["Resources", "MediaBox", "CropBox", "Rotate"];

                // ISO 32000-1:2008 §7.7.3.4 Table 30: an inheritable attribute
                // is taken from the NEAREST ancestor that specifies it.
                //
                // This walked root-first with `entry().or_insert_with()`, which
                // keeps the value already in the map — the FIRST one seen, i.e.
                // the most distant ancestor. The root won and every intermediate
                // node was ignored. (The comment claimed the opposite, which is
                // why it read as correct.)
                //
                // `insert` is right once the map is snapshotted and restored
                // around the recursion, so a node's values apply to its own
                // subtree and not to its siblings' — which is exactly what the
                // eager walker `collect_all_pages` already does. The two now
                // agree, so a page no longer resolves differently depending on
                // which walker ran, and that in turn removes the observable
                // dependence on how many pages had been touched first.
                let saved = inherited.clone();

                for attr_name in &inheritable_attrs {
                    if let Some(attr_value) = node_dict.get(*attr_name) {
                        inherited.insert(attr_name.to_string(), attr_value.clone());
                    }
                }

                // Try to get /Kids array; if missing, this is a malformed PDF
                let kids = match node_dict.get("Kids").and_then(|obj| obj.as_array()) {
                    Some(k) => k,
                    None => {
                        log::warn!("Malformed PDF: Pages node missing /Kids array");
                        // Malformed PDF: Pages node has no /Kids array
                        // Gracefully return without error to allow other recovery paths
                        // The scanning method will find pages eventually
                        return Err(Error::InvalidPdf(
                            "Pages node missing /Kids array - try fallback method".to_string(),
                        ));
                    }
                };

                for kid in kids {
                    let kid_ref = kid.as_reference().ok_or_else(|| {
                        Error::InvalidPdf("Kid in /Kids array is not a reference".to_string())
                    })?;

                    match self.get_page_from_tree_inner(
                        kid_ref,
                        target_index,
                        current_index,
                        inherited,
                        visited,
                        depth + 1,
                    ) {
                        Ok(page) => return Ok(page),
                        Err(Error::CircularReference(obj_ref)) => {
                            log::warn!(
                                "Circular reference in page tree at object {}, skipping",
                                obj_ref
                            );
                            continue;
                        }
                        Err(Error::RecursionLimitExceeded(_)) => {
                            log::warn!("Recursion limit exceeded in page tree, skipping branch");
                            continue;
                        }
                        Err(_) => continue,
                    }
                }

                // No kid under this node held the target page, so this node's
                // contribution must not leak to its siblings.
                *inherited = saved;
                Err(Error::InvalidPdf(format!(
                    "Page index {} not found",
                    target_index
                )))
            }
            _ => Err(Error::InvalidPdf(format!(
                "Unknown page tree node type: {}",
                node_type
            ))),
        }
    }

    /// Circular references and recursion limit errors are handled gracefully
    /// with warning messages in the output.
    ///
    /// # Extract text from a page
    ///
    /// pdf_oxide exposes three plain-text surfaces with different strengths
    /// (#554). Pick by document shape:
    ///
    /// - `extract_text(page)` (this method) — glyph-walk assembly with
    ///   row-aware ordering, inline table rendering, and artifact filtering.
    ///   The most discoverable default; strongest on single-column prose.
    /// - `to_plain_text(page, opts)` / `to_plain_text_all(opts)` — runs the
    ///   full pipeline (reading-order strategy incl. XY-cut). Best on
    ///   multi-column / complex layouts where reading order matters.
    /// - `to_markdown_all(opts)` then strip markup — preserves structure
    ///   (headings, lists, tables) and often scores highest on heavily
    ///   structured documents; lossiest for pure prose.
    ///
    /// No single mode wins on every PDF; when extraction quality is critical
    /// and the layout is unknown, compare `to_plain_text_all` and
    /// markdown-stripped output and keep whichever is better for your corpus.
    pub fn extract_text(&self, page_index: usize) -> Result<String> {
        // Enable table extraction so that tabular content is preserved as
        // space-padded, column-aligned rows (see Table::render_text).
        let options = crate::converters::ConversionOptions {
            extract_tables: true,
            ..Default::default()
        };
        self.extract_text_with_options(page_index, &options)
    }

    /// Extract text from a page with specific options (v0.3.16).
    pub fn extract_text_with_options(
        &self,
        page_index: usize,
        options: &crate::converters::ConversionOptions,
    ) -> Result<String> {
        // Diagnostics raised by the producers that hold no document land
        // in a thread-local sink; scope them to this call so a document
        // read earlier on this thread cannot claim them.
        let _sink = self.sink_scope();
        let (spans, side) = self.layout_spans(page_index)?;
        let mut text = self.body_text_from_spans(page_index, spans, options)?;
        self.append_slanted(page_index, side, options, &mut text);
        Ok(text)
    }

    /// Plain text for the loader, which places diagonal lines separately.
    pub fn body_text(&self, page_index: usize) -> Result<String> {
        let _sink = self.sink_scope();
        let (spans, _, _) = self.page_layout(page_index)?;
        self.body_text_from_spans(page_index, spans, &Default::default())
    }

    fn body_text_from_spans(
        &self,
        page_index: usize,
        base_spans: Vec<TextSpan>,
        options: &crate::converters::ConversionOptions,
    ) -> Result<String> {
        // Vertical CJK (tategaki, ISO 32000-1 §9.7.4.3 vertical writing mode):
        // glyphs run top-to-bottom in columns that progress right-to-left, so
        // the horizontal row-major assembler shreds the reading order. When the
        // page is geometrically vertical, read it column-major instead.
        if let Some(vertical) = Self::try_assemble_vertical_cjk(&base_spans) {
            return Ok(vertical);
        }
        let spans = Self::merge_interleaved_rtl_lines(&base_spans).unwrap_or(base_spans);
        self.assemble_text_from_spans(page_index, spans, options)
    }

    /// [`Self::map_dominant_rotation_into_reading_frame`] with the
    /// mapped/unchanged distinction collapsed, for the call sites that only
    /// want "spans as a reader sees them".
    ///
    /// Every library text surface goes through this — via
    /// [`Self::assemble_text_from_spans`] or the converter pipelines. Applying
    /// the frame at one call site made the same page read correctly through
    /// `extract_text` and incorrectly through `to_markdown` / `to_html` /
    /// `to_plain_text`. Callers must apply `ConversionOptions` region filters
    /// BEFORE this: region rects are page-space coordinates, and the map
    /// rewrites the geometry they select against.
    /// The page's spans in the frame the text reads in, together with the
    /// frame itself when one was applied.
    ///
    /// Callers that go on to compare these spans against any other page-space
    /// geometry must map that geometry with the returned frame; the two are
    /// only comparable in the same frame.
    /// Detected tables in the same frame as the caller's page spans.
    fn tables_in_frame(
        mut tables: Vec<crate::structure::Table>,
        frame: Option<ReadingFrame>,
    ) -> Vec<crate::structure::Table> {
        if let Some(f) = frame {
            for t in &mut tables {
                f.map_table(t);
            }
        }
        tables
    }

    fn spans_in_reading_frame(
        &self,
        page_index: usize,
        spans: Vec<crate::layout::TextSpan>,
    ) -> (Vec<crate::layout::TextSpan>, Option<ReadingFrame>) {
        match self.map_dominant_rotation_into_reading_frame(page_index, spans) {
            Ok((mapped, frame)) => (mapped, Some(frame)),
            Err(original) => (original, None),
        }
    }

    /// Map a dominant-rotation page's spans into their rotated reading
    /// frame so the standard horizontal assembler applies.
    ///
    /// Returns `Ok(mapped)` when the page is unrotated (`/Rotate 0` — on
    /// rotated pages `postprocess_spans` already handles content rotation,
    ///) and at least half its non-whitespace spans share one
    /// quadrant text rotation; the mapped spans are horizontal in the
    /// frame a reader turns the page into, with `rotation_degrees` cleared
    /// so downstream passes treat them as the upright text they now are.
    /// Returns `Err(spans)` — the input unchanged — on every other page,
    /// keeping output byte-identical there.
    ///
    /// Only used for plain-text assembly, where no coordinates leak to the
    /// caller (region rects leak IN, so they are filtered out before this
    /// runs); coordinate-bearing APIs (`extract_words`) reorder in the
    /// rotated frame but report true page-space bboxes instead (see
    /// `crate::pipeline::page_reading_order`).
    fn map_dominant_rotation_into_reading_frame(
        &self,
        page_index: usize,
        spans: Vec<crate::layout::TextSpan>,
    ) -> std::result::Result<
        (Vec<crate::layout::TextSpan>, ReadingFrame),
        Vec<crate::layout::TextSpan>,
    > {
        if self.get_page_rotation(page_index).unwrap_or(0) != 0 {
            return Err(spans);
        }
        let Some(deg) = crate::utils::dominant_rotation(&spans) else {
            return Err(spans);
        };
        // Same quadrant mapping as the word path: 90° text reads upright
        // under a /Rotate-90-style display transform, -90° under 270,
        // 180° under 180. Mirrored / free-angle runs have no frame.
        let rot = if (deg - 90.0).abs() < 0.5 {
            90
        } else if (deg - 180.0).abs() < 0.5 {
            180
        } else if (deg + 90.0).abs() < 0.5 {
            270
        } else {
            return Err(spans);
        };
        log::debug!(
            "page {page_index}: dominant text rotation {deg}° — assembling text in rotated frame"
        );
        let (llx, lly, urx, ury) = self
            .get_page_media_box(page_index)
            .unwrap_or((0.0, 0.0, 612.0, 792.0));
        let (w, h) = (urx - llx, ury - lly);
        let frame = ReadingFrame {
            rot,
            llx,
            lly,
            w,
            h,
        };
        let mut spans = spans;
        for s in &mut spans {
            frame.map_span_origin(s);
        }
        Ok((spans, frame))
    }

    /// Returns column-major text when the page is a vertical-CJK (tategaki)
    /// layout, or `None` for every other page (so horizontal documents are
    /// byte-for-byte unchanged).
    ///
    /// Detection is purely geometric: among CJK glyph spans, count how many
    /// neighbour pairs are stacked *vertically* (same column, one glyph-height
    /// apart) versus *horizontally* (same row, one glyph-width apart). Vertical
    /// writing is declared only when CJK is the clear majority of the page and
    /// vertical adjacencies dominate horizontal ones — so horizontal CJK
    /// (Chinese/Japanese prose set left-to-right) never triggers it. Assembly
    /// then orders spans by column right-to-left (X descending, banded to the
    /// glyph width) and top-to-bottom within a column (Y descending), matching
    /// how the script is read.
    fn try_assemble_vertical_cjk(spans: &[TextSpan]) -> Option<String> {
        fn is_cjk(c: char) -> bool {
            matches!(
                c as u32,
                0x3040..=0x30FF      // Hiragana + Katakana
                | 0x3400..=0x4DBF    // CJK Ext A
                | 0x4E00..=0x9FFF    // CJK Unified
                | 0xF900..=0xFAFF    // CJK Compatibility
                | 0xFF66..=0xFF9F    // Halfwidth Katakana
            )
        }
        let cjk: Vec<&TextSpan> = spans
            .iter()
            .filter(|s| s.text.chars().any(is_cjk))
            .collect();
        if cjk.len() < 8 {
            return None;
        }
        // Tategaki signature: vertical writing positions each glyph on its own
        // origin, so a genuine vertical-CJK page is composed of SINGLE-glyph
        // spans. Horizontal CJK is emitted as multi-character runs (a whole
        // word/line per show op). The column-major geometry below assumes glyph
        // cells; on run-level spans the nearest neighbour of a run is the run on
        // the line above/below (vertical), so a horizontal page is mis-detected
        // as vertical and its reading order is shredded. Require single-glyph
        // CJK spans to be the majority before treating the page as vertical;
        // otherwise fall back to the horizontal assembler (the pre-vertical-CJK
        // behaviour, so a missed detection never regresses against it).
        let single_glyph_cjk = cjk
            .iter()
            .filter(|s| {
                let t = s.text.trim();
                t.chars().count() == 1 && t.chars().all(is_cjk)
            })
            .count();
        if single_glyph_cjk * 2 < cjk.len() {
            return None;
        }
        // CJK must be the clear majority of the page's non-space glyphs.
        let total_chars: usize = spans
            .iter()
            .map(|s| s.text.chars().filter(|c| !c.is_whitespace()).count())
            .sum();
        let cjk_chars: usize = cjk
            .iter()
            .map(|s| s.text.chars().filter(|c| is_cjk(*c)).count())
            .sum();
        if total_chars == 0 || cjk_chars * 2 < total_chars {
            return None;
        }

        // Glyph cell width from the median-ish span box (CJK glyphs are square);
        // used to band columns when sorting column-major below.
        let mut widths: Vec<f32> = cjk
            .iter()
            .map(|s| s.bbox.width)
            .filter(|w| *w > 0.0)
            .collect();
        if widths.is_empty() {
            return None;
        }
        widths.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        let gw = widths[widths.len() / 2];

        // Discriminate vertical (tategaki) from horizontal CJK by each glyph's
        // NEAREST-neighbour direction (capped for O(n²) cost). The earlier
        // all-pairs `vert > horiz` count mis-classified grid-aligned HORIZONTAL
        // CJK — genkō-yōshi regulatory/academic text aligns glyphs in both rows
        // and columns, so vertical and horizontal adjacencies are about equal
        // and noise tipped the page to "vertical", scrambling its reading order
        // and collapsing line breaks. A glyph's single closest neighbour is the
        // next glyph in its own line: horizontally adjacent for horizontal text
        // (intra-row pitch < inter-row leading), vertically adjacent for
        // tategaki (intra-column pitch < inter-column gutter). Only assemble
        // column-major when vertical nearest-neighbours clearly dominate
        // (> 2×). Otherwise fall back to the normal horizontal path — which is
        // also the pre-vertical-CJK (≤ 0.3.61) behaviour, so a missed detection
        // never regresses against that baseline.
        let sample = &cjk[..cjk.len().min(250)];
        let (mut vert, mut horiz) = (0usize, 0usize);
        for (i, a) in sample.iter().enumerate() {
            let (mut best, mut bdx, mut bdy) = (f32::MAX, 0.0f32, 0.0f32);
            for (j, b) in sample.iter().enumerate() {
                if i == j {
                    continue;
                }
                let dx = a.bbox.x - b.bbox.x;
                let dy = a.bbox.y - b.bbox.y;
                let d2 = dx * dx + dy * dy;
                if d2 < best {
                    best = d2;
                    bdx = dx.abs();
                    bdy = dy.abs();
                }
            }
            // Classify the nearest neighbour's dominant axis (ties → neither).
            if bdy > bdx {
                vert += 1;
            } else if bdx > bdy {
                horiz += 1;
            }
        }
        // Require a clear vertical majority; ambiguous or horizontal → None.
        if vert == 0 || vert <= horiz * 2 {
            return None;
        }

        // Column-major order: X descending (right-to-left), banded to the glyph
        // width so a column's sub-pixel X jitter does not split it, then Y
        // descending (top-to-bottom) within the column.
        let band = (gw * 0.5).max(1.0);
        let mut ordered: Vec<&TextSpan> = spans.iter().collect();
        ordered.sort_by(|a, b| {
            let ca = (a.bbox.x / band).round() as i32;
            let cb = (b.bbox.x / band).round() as i32;
            cb.cmp(&ca)
                .then(crate::utils::safe_float_cmp(b.bbox.y, a.bbox.y))
        });
        Some(ordered.iter().map(|s| s.text.as_str()).collect())
    }

    /// Apply caller-specified region filters to a span set: drop spans matching
    /// any `exclude_regions` (under `exclude_regions_mode`), then keep only spans
    /// inside `include_region` if one is set. Exclusion runs first so it takes
    /// precedence. Shared by the plain-text, markdown, and HTML conversion paths
    /// so `ConversionOptions` region filtering behaves identically across every
    /// text surface. A no-op when neither field is set.
    fn apply_region_filters(
        base_spans: Vec<crate::layout::TextSpan>,
        options: &crate::converters::ConversionOptions,
    ) -> Vec<crate::layout::TextSpan> {
        use crate::layout::SpatialCollectionFiltering;
        let mut spans = base_spans;
        if !options.exclude_regions.is_empty() {
            spans = spans.exclude_rects(&options.exclude_regions, options.exclude_regions_mode);
        }
        if let Some((ref region, mode)) = options.include_region {
            spans = spans.filter_by_rect(region, mode);
        }
        spans
    }

    fn assemble_text_from_spans(
        &self,
        page_index: usize,
        base_spans: Vec<crate::layout::TextSpan>,
        options: &crate::converters::ConversionOptions,
    ) -> Result<String> {
        if self.is_encrypted_unreadable() {
            log::warn!("PDF is encrypted and could not be decrypted; returning empty text");
            return Ok(String::new());
        }

        let base_spans = Self::apply_region_filters(base_spans, options);
        // Dominant text-matrix rotation (a landscape table typeset on a
        // portrait page): the row-major assembler groups lines in the
        // portrait frame and interleaves every rotated row. Assemble such
        // pages in their rotated reading frame instead — after the region
        // filters, whose rects select in page space, and before table
        // detection, which consumes the geometry this maps.
        let (base_spans, reading_frame) = self.spans_in_reading_frame(page_index, base_spans);
        // Struct-tree-scope `/ActualText` is applied per branch below
        // — the structure-order assembler handles it natively via the
        // per-page action map, and the geometric branch applies the
        // raw-span applier on its own input. Pre-applying here would
        // double-process: the structure-order path would see already-
        // mutated spans and lose run-position information, dropping
        // sibling MCIDs of a nested scope (CRITICAL-1 shape).

        // Structure tree: use it for reading order only when it is trustworthy
        // per the shared predicate (§14.8.2.3.1) — the document is /Marked or
        // the catalog references a /StructTreeRoot (PDF 1.4 documents such as
        // hello_structure.pdf predate /MarkInfo but are still tagged, §14.7.1),
        // AND /MarkInfo /Suspects is not true. Suspect documents fall through to
        // the geometric `else` arm below, the spec-correct behaviour.
        let cached_tree = self.struct_tree_trustworthy();
        let widget_spans = self.widget_spans_in_frame(page_index, reading_frame);

        // Table detection uses base spans only (no widget spans).
        let tables = if options.extract_tables {
            // text_fallback=false: extract_text preserves the pre-v0.3.47 behaviour
            // where line-less pages return no tables. Only the structured-output
            // converters (to_markdown, to_html) opt in to text-only spatial fallback.
            Self::tables_in_frame(
                self.extract_page_tables(page_index, &base_spans, options, false, None),
                reading_frame,
            )
        } else {
            Vec::new()
        };

        let mut all_spans = base_spans;
        Self::append_dedup_widget_spans(&mut all_spans, widget_spans);

        if all_spans.is_empty() {
            let page = self.page(page_index)?;
            let page_dict = page.as_dict().ok_or_else(|| Error::ParseError {
                offset: 0,
                reason: "Page is not a dictionary".to_string(),
            })?;
            let no_content_text = if self.page_cannot_have_text(page_dict) {
                true
            } else {
                // Also check content stream for BT/Do operators (SIMD-fast scan).
                match self.cached_page_content(page_index) {
                    Ok(ref content_data) => !Self::may_contain_text(content_data),
                    Err(_) => false, // Can't read content stream — be conservative
                }
            };
            if no_content_text {
                let mut text = String::new();
                self.append_non_widget_annotation_text(page_index, &mut text);
                return Ok(text);
            }
        }

        let text = if let Some(ref struct_tree) = cached_tree {
            // Build per-page traversal cache once, then O(1) lookup per page.
            if self.structure_content_cache.lock_or_recover().is_none() {
                let all_content = crate::structure::traverse_structure_tree_all_pages(struct_tree);
                *self.structure_content_cache.lock_or_recover() = Some(all_content);
            }
            self.extract_text_structure_order_cached_with_spans(
                page_index,
                all_spans,
                options.include_artifacts,
            )?
        } else {
            // Untagged or Suspects=true PDF: use page content
            // (geometric) order. Apply struct-tree-scope `/ActualText`
            // here — the structure-order assembler above handles it
            // natively for the trustworthy branch. Suspects=true
            // documents still get their producer-supplied replacement
            // because `actualtext_index()` is decoupled from
            // `struct_tree_marked` (§14.9.4 is content replacement,
            // not a reading-order signal).
            let mut spans = all_spans;
            self.apply_actualtext_to_spans(page_index, &mut spans);

            // Exclude spans that are inside detected tables, BUT
            // preserve multi-row-spanning label columns.
            // The spatial table extractor clusters data cells into
            // table cells but does NOT emit the sparse label column
            // that sits vertically centred within each multi-row data
            // block (common on CJK lab-report reference tables like
            // WS/T 779). Those labels would otherwise be dropped
            // entirely from the output: the retain below would remove
            // them because their bbox is inside the table,
            // `table.render_text()` would not re-emit them because the
            // extractor never captured them as cells. Before running
            // the retain filter we identify these rowspan labels (same
            // heuristic `reorder_rowspan_labels` uses) and keep them in
            // the span list so `reorder_rowspan_labels` below can
            // promote them to the top of their row block.
            if !tables.is_empty() {
                // Absorb floating-point accumulation error in the
                // difference between a span's directly-computed
                // bbox.right (origin + width, small accumulation)
                // and a table bbox.right (min/max reduction across
                // many cell edges, larger accumulation). Without
                // this slack, a span whose real geometry is inside
                // the table by construction but whose f32 right-edge
                // exceeds the table's f32 right-edge by ~0.01–0.05pt
                // gets wrongly kept in the flow stream, producing
                // duplicated output. 0.1pt is well below any
                // visually meaningful PDF layout distance.
                const RETAIN_TOLERANCE: f32 = 0.1;

                // Build the set of cell text strings that every detected
                // table will render via `table.render_text()`. Labels
                // whose exact text already appears as a cell in some
                // table are already covered by the inline-table flush
                // below, so we must NOT also preserve them in the flow
                // span list (it would produce duplicate output).
                let mut table_cell_texts: std::collections::HashSet<&str> =
                    std::collections::HashSet::new();
                for t in &tables {
                    for row in &t.rows {
                        for cell in &row.cells {
                            let trimmed = cell.text.trim();
                            if !trimmed.is_empty() {
                                table_cell_texts.insert(trimmed);
                            }
                        }
                    }
                }

                // For tagged PDFs, collect the MCIDs that are actually owned by
                // table cells. When a span's MCID is NOT in this set, the span is
                // NOT part of the table even if it lies inside the table's bbox
                // (e.g. a paragraph physically adjacent to a table that was tagged
                // as a sibling <P> element, not as a <TD>). Filtering such spans
                // by bbox alone would silently drop real content.
                // Falls back to bbox-only filtering when no MCIDs are present
                // (untagged PDFs or spatial-detection tables).
                // Only tables with a bbox reach the inline flush below; a
                // cell of an unflushed table renders nowhere and must not
                // absorb anything — whether ownership is decided by MCID or
                // by geometry.
                let table_cell_mcids: HashSet<u32> = tables
                    .iter()
                    .filter(|t| t.bbox.is_some())
                    .flat_map(|t| {
                        t.rows
                            .iter()
                            .flat_map(|r| r.cells.iter().flat_map(|c| c.mcids.iter().copied()))
                    })
                    .collect();
                // Flatten every flushed cell once (bbox plus the cell, whose
                // text and member spans drive the ownership test below) and
                // index it into coarse y-bands, so the per-span containment
                // test below scans only the cells in the span's y-band
                // instead of every cell on the page (was O(spans x cells) on
                // untagged table pages). A cell that contains a span
                // necessarily shares the span's y-band, so this is
                // byte-identical to the full scan.
                let flushed_cells: Vec<(
                    crate::geometry::Rect,
                    &crate::structure::table_extractor::TableCell,
                )> = tables
                    .iter()
                    .filter(|t| t.bbox.is_some())
                    .flat_map(|t| {
                        t.rows
                            .iter()
                            .flat_map(|r| r.cells.iter().filter_map(|c| c.bbox.map(|b| (b, c))))
                    })
                    .collect();
                // Same-text cell lookup for the fallback path: a span that no
                // cell bbox contains can still be absorbed by a cell whose
                // exact text it carries, as long as that cell's budget is
                // untouched.
                let mut cell_text_index: std::collections::HashMap<&str, Vec<usize>> =
                    std::collections::HashMap::new();
                for (ci, (_, c)) in flushed_cells.iter().enumerate() {
                    let text = c.text.trim();
                    if !text.is_empty() {
                        cell_text_index.entry(text).or_default().push(ci);
                    }
                }
                const CELL_Y_BIN: f32 = 18.0;
                let cell_bin = |y: f32| (y / CELL_Y_BIN).floor() as i32;
                let mut cell_y_index: std::collections::HashMap<i32, Vec<usize>> =
                    std::collections::HashMap::new();
                for (ci, (b, _)) in flushed_cells.iter().enumerate() {
                    for bin in cell_bin(b.y)..=cell_bin(b.y + b.height) {
                        cell_y_index.entry(bin).or_default().push(ci);
                    }
                }
                // Per-cell token budgets. `render_text()` emits each cell's
                // content exactly once, so a cell can absorb dropped spans
                // totalling at most the material it was built from. Bbox
                // containment alone cannot decide a drop: a rowspan-merged
                // cell's bbox can cover far more spans than its text was
                // built from (a schedule column's tall cell covering
                // hundreds of repeated marks while holding six lines of
                // them), and an empty cell re-emits nothing at all (a value
                // column without row rules becomes one tall empty cell whose
                // bbox swallows every figure in the column). A span leaves
                // the flow only by consuming its tokens from a covering
                // cell's budget — the fragment-level form of the same rule
                // the text fallback needs: membership cannot see
                // multiplicity.
                //
                // Budgets are denominated in the cell's member-span tokens,
                // not its rendered text: the cell builders rewrite text
                // while joining spans (sub-em gaps and CJK/fullwidth pairs
                // glue two spans with no separator, column-spanning decimals
                // split "12.11" into "12 11"), so the rendered text is not a
                // token superset of the spans the cell was built from. The
                // member spans are, by construction — they are clones of the
                // same flow spans this filter walks. A cell recorded without
                // member spans falls back to its rendered text.
                let mut cell_remaining: Vec<std::collections::HashMap<&str, usize>> = flushed_cells
                    .iter()
                    .map(|(_, c)| {
                        let mut m = std::collections::HashMap::new();
                        if c.spans.is_empty() {
                            for tok in c.text.split_whitespace() {
                                *m.entry(tok).or_insert(0) += 1;
                            }
                        } else {
                            for sp in &c.spans {
                                for tok in sp.text.split_whitespace() {
                                    *m.entry(tok).or_insert(0) += 1;
                                }
                            }
                        }
                        m
                    })
                    .collect();
                // The detector runs on `extract_words` output, so a budget
                // token can itself be a glued compound of several flow spans
                // drawn with no gap ("12,3" + "45" -> "12,345"). A contained
                // span may therefore consume a substring of one budget
                // token; the unmatched remainder returns to the budget so
                // the sibling fragments can follow. Absorption stays bounded
                // by the material the cell was built from. The text-fallback
                // path keeps whole-token matching: it has no containment
                // evidence, so fragments would let distant same-substring
                // text vanish.
                fn take_one(
                    work: &mut std::collections::HashMap<&str, usize>,
                    tok: &str,
                    allow_fragment: bool,
                ) -> bool {
                    if let Some(r) = work.get_mut(tok) {
                        if *r > 0 {
                            *r -= 1;
                            return true;
                        }
                    }
                    if !allow_fragment {
                        return false;
                    }
                    // Shortest host wins: splits are deterministic (HashMap
                    // iteration order is not) and minimal.
                    let Some(host) = work
                        .iter()
                        .filter(|(k, n)| **n > 0 && k.len() > tok.len() && k.contains(tok))
                        .map(|(k, _)| *k)
                        .min_by_key(|k| (k.len(), *k))
                    else {
                        return false;
                    };
                    *work.get_mut(host).unwrap() -= 1;
                    let start = host.find(tok).unwrap();
                    let before = &host[..start];
                    let after = &host[start + tok.len()..];
                    if !before.is_empty() {
                        *work.entry(before).or_insert(0) += 1;
                    }
                    if !after.is_empty() {
                        *work.entry(after).or_insert(0) += 1;
                    }
                    true
                }

                /// The mirror of `take_one`'s containment case: one span token
                /// may be the **concatenation of several** budget tokens.
                ///
                /// The two sides split words at different distances — word
                /// clustering breaks at roughly 1.8 pt while the flow assembler
                /// only inserts a space at about 7.2 pt for 10 pt Courier — so a
                /// cell yielding `{"abc", "def"}` faces a flow span of
                /// `"abcdef"`. Containment alone cannot absorb that: no budget
                /// token contains the longer span token, so the span was kept
                /// and its glyphs were emitted a second time alongside the
                /// table's own rendering.
                ///
                /// Consumes the covering sequence only if the whole token is
                /// covered exactly, so nothing is spent on a partial match.
                fn take_concatenation(
                    work: &mut std::collections::HashMap<&str, usize>,
                    tok: &str,
                ) -> bool {
                    // Deterministic: longest available prefix first, ties by
                    // text. HashMap iteration order is not stable and this
                    // decides what the page emits.
                    fn cover<'a>(
                        work: &mut std::collections::HashMap<&'a str, usize>,
                        rest: &str,
                        taken: &mut Vec<&'a str>,
                    ) -> bool {
                        if rest.is_empty() {
                            return true;
                        }
                        let mut candidates: Vec<&'a str> = work
                            .iter()
                            .filter(|(k, n)| **n > 0 && !k.is_empty() && rest.starts_with(**k))
                            .map(|(k, _)| *k)
                            .collect();
                        candidates.sort_by_key(|k| (std::cmp::Reverse(k.len()), *k));
                        for cand in candidates {
                            if let Some(slot) = work.get_mut(cand) {
                                *slot -= 1;
                            }
                            taken.push(cand);
                            if cover(work, &rest[cand.len()..], taken) {
                                return true;
                            }
                            taken.pop();
                            *work.entry(cand).or_insert(0) += 1;
                        }
                        false
                    }

                    let mut taken: Vec<&str> = Vec::new();
                    cover(work, tok, &mut taken)
                }
                // Test plus decrement, in one place so the containment and
                // text-fallback paths cannot drift apart — they must draw on
                // the SAME accounting. All-or-nothing: a span either fits
                // the cell's remaining budget whole or leaves it untouched.
                fn try_consume(
                    remaining: &mut std::collections::HashMap<&str, usize>,
                    span_tokens: &[(&str, usize)],
                    allow_fragment: bool,
                ) -> bool {
                    let mut work = remaining.clone();
                    for (tok, n) in span_tokens {
                        for _ in 0..*n {
                            if !take_one(&mut work, tok, allow_fragment)
                                && !(allow_fragment && take_concatenation(&mut work, tok))
                            {
                                return false;
                            }
                        }
                    }
                    *remaining = work;
                    true
                }

                let preserved_label_indices: std::collections::HashSet<usize> =
                    Self::identify_multi_row_labels(&spans)
                        .into_iter()
                        .filter(|&idx| {
                            // Only preserve labels whose text is NOT
                            // already emitted by any table's
                            // `render_text()`. This is what makes the
                            // #329 fix safe on pages where the spatial
                            // extractor captured the sparse label
                            // column as cells — we let the table
                            // render them and drop them from flow.
                            // On pages like WS/T 779 where the label
                            // column is a genuine multi-row-spanning
                            // column that the extractor did NOT
                            // capture, the set is empty and every
                            // identified label stays in flow where
                            // `reorder_rowspan_labels` below can
                            // promote it.
                            let t = spans[idx].text.trim();
                            !t.is_empty() && !table_cell_texts.contains(t)
                        })
                        .collect();

                // One pass covers both cases: with no preserved labels the
                // index test is simply never true.
                //
                // A cell-covered span leaves the flow by consuming its tokens
                // from the covering cell's budget. A text-fallback span
                // (matching a cell's exact text without lying inside any cell
                // — the ascent-overshoot geometry the fallback exists for)
                // claims a same-text cell whose budget is still whole. Both
                // paths draw on the SAME per-cell budgets, so a cell that
                // absorbed its own spans cannot also be claimed from a
                // distance: with split accounting, a page carrying one
                // repeated label per row dropped three spans against two
                // rendering cells.
                //
                // Once every cell that could absorb a text is spoken for,
                // further spans matching it stay in the flow, because
                // `render_text()` will not emit them again. Membership cannot
                // see multiplicity. Spans no cell can absorb stay in the
                // flow: better to duplicate than to silently drop.
                let mut kept: Vec<crate::layout::TextSpan> = Vec::with_capacity(spans.len());
                for (i, s) in spans.drain(..).enumerate() {
                    if preserved_label_indices.contains(&i) {
                        kept.push(s);
                        continue;
                    }
                    if !table_cell_mcids.is_empty() {
                        // Tagged PDF: MCID decides ownership precisely. A span
                        // with no MCID (widget/annotation) stays in flow —
                        // better to duplicate than to silently drop.
                        if s.mcid.is_some_and(|m| table_cell_mcids.contains(&m)) {
                            continue;
                        }
                        kept.push(s);
                        continue;
                    }
                    // Inner scope: every borrow of `s.text` ends before the
                    // span is moved into `kept`.
                    let dropped = {
                        let trimmed = s.text.trim();
                        // A span rarely carries more than a few tokens; a
                        // linear-scan Vec beats allocating a HashMap per span.
                        let mut span_tokens: Vec<(&str, usize)> = Vec::new();
                        for tok in trimmed.split_whitespace() {
                            if let Some(entry) = span_tokens.iter_mut().find(|(t, _)| *t == tok) {
                                entry.1 += 1;
                            } else {
                                span_tokens.push((tok, 1));
                            }
                        }
                        // Probe only the cells in the span's y-band (±1 bin
                        // guards the containment tolerance). Equivalent to
                        // scanning every cell.
                        let slo = cell_bin(s.bbox.y) - 1;
                        let shi = cell_bin(s.bbox.y + s.bbox.height) + 1;
                        let mut decided = false;
                        'cells: for bin in slo..=shi {
                            let Some(cands) = cell_y_index.get(&bin) else {
                                continue;
                            };
                            for &ci in cands {
                                let (cell_bbox, _) = &flushed_cells[ci];
                                if !Self::contains_rect_with_tolerance(
                                    cell_bbox,
                                    &s.bbox,
                                    RETAIN_TOLERANCE,
                                ) {
                                    continue;
                                }
                                if try_consume(&mut cell_remaining[ci], &span_tokens, true) {
                                    // Dropped: the cell re-emits it.
                                    decided = true;
                                    break 'cells;
                                }
                            }
                        }
                        // Fallback: text-based match. The bbox check above
                        // uses a tight 0.1pt tolerance and rejects spans whose
                        // font ascent extends slightly above the cell's ink
                        // box (issue 484: "FY 15 1st Q TTL" labels in the JAL
                        // traffic table). Require spatial proximity so body
                        // text that coincidentally matches a cell's text
                        // elsewhere on the page is not dropped.
                        if !decided && !trimmed.is_empty() && cell_text_index.contains_key(trimmed)
                        {
                            let near_table = tables.iter().any(|t| {
                                t.bbox.is_some_and(|tb| {
                                    let cx = s.bbox.x + s.bbox.width / 2.0;
                                    let cy = s.bbox.y + s.bbox.height / 2.0;
                                    cx >= tb.x - RETAIN_TOLERANCE
                                        && cx <= tb.x + tb.width + RETAIN_TOLERANCE
                                        && cy >= tb.y - RETAIN_TOLERANCE
                                        && cy <= tb.y + tb.height + RETAIN_TOLERANCE
                                })
                            });
                            if near_table {
                                for &ci in &cell_text_index[trimmed] {
                                    if try_consume(&mut cell_remaining[ci], &span_tokens, false) {
                                        // Dropped: this unclaimed cell re-emits it.
                                        decided = true;
                                        break;
                                    }
                                }
                            }
                        }
                        decided
                    };
                    if !dropped {
                        kept.push(s);
                    }
                }
                spans = kept;
            }

            // Row-aware ordering: quantize Y into bands and sort band-
            // descending, then X ascending within a band. Strict Y sorting
            // would interleave cells from the same tabular row whose Y
            // values differ by typographic jitter (common in CJK layouts,
            // superscripts, and centered multi-line labels).
            //
            // Skip for multi-column pages: extract_spans() already applied
            // XY-cut column ordering. Re-sorting with row-aware would interleave
            // left/right columns line-by-line, splicing words from adjacent
            // columns into each other. A topological block order (a precede
            // relation over text blocks) handles genuine multi-region pages (a
            // two-column body/footer, a sidebar beside the body) that a flat
            // row-aware (y,x) sort interleaves. The gate (substantial, text-dense,
            // dominant side-by-side blocks) rejects single-column pages, tables,
            // TOCs and forms; it de-interleaves real two-column bodies and
            // sidebar+body layouts. topological_block_order runs unconditionally;
            // it self-gates to None unless the page has dominant side-by-side
            // text-dense blocks (see its side_by_side gate), so single-column,
            // table, and TOC pages are byte-identical.
            //
            // Item 2 (M2): first lift a narrow, sparse, body-aligned marginalia
            // rail (manuscript line numbers / a folio rail) OUT of the body, so
            // the column dispatch below sees a clean body. A rail otherwise
            // injects a spurious second corridor (disqualifying prose detection)
            // and a sparse block (defeating the topological side-by-side gate),
            // and a flat (y,x) sort then weaves its numerals into the prose. The
            // rail is re-appended at the end of the reading order after the
            // ladder, before the artifact retain. No-op (None) on ordinary pages
            // → byte-identical.
            let marginalia_trailing: Vec<crate::layout::TextSpan> =
                if let Some(idx) = Self::lift_marginalia_column(&spans) {
                    let idxset: std::collections::HashSet<usize> = idx.into_iter().collect();
                    let mut keep = Vec::with_capacity(spans.len());
                    let mut marg = Vec::new();
                    for (i, s) in std::mem::take(&mut spans).into_iter().enumerate() {
                        if idxset.contains(&i) {
                            marg.push(s);
                        } else {
                            keep.push(s);
                        }
                    }
                    marg.sort_by(|a, b| {
                        crate::utils::row_aware_span_cmp(a.bbox.y, a.bbox.x, b.bbox.y, b.bbox.x)
                    });
                    spans = keep;
                    marg
                } else {
                    Vec::new()
                };

            let mut topo_applied = false;
            if let Some(reordered) = Self::topological_block_order(&spans) {
                spans = reordered;
                topo_applied = true;
            }
            if topo_applied {
                // Topological block order replaced the row-aware sort.
            } else if let Some(ordered) = Self::sidebar_body_reading_order(&spans) {
                // Narrow metadata SIDEBAR + wide body (e.g. an MDPI first page
                // whose left rail carries Citation:/Received:/Accepted:/Copyright
                // furniture). The row-aware (y,x) sort otherwise threads that rail
                // INTO the body paragraphs at matching Y-bands; segregating it so
                // each region reads contiguously matches a block-based extractor
                // and stops the rail-into-body interleave. Already used by the
                // md/html/structured paths; this wires the SAME ordering into the
                // plain-text path. Tightly gated (≥30 spans, narrow sidebar with
                // ≥2 furniture labels), so it is a no-op (None) on ordinary pages.
                spans = ordered;
            } else if let Some(gutter_x) = Self::prose_two_column_gutter(&spans).or_else(|| {
                // The fallback detector is not consulted when the page's only
                // multi-column signal is a table. A data grid's own inter-column
                // gap is a real empty vertical corridor: the corridor sweep finds
                // it, and neither half of a numeric grid classifies Table/Form (a
                // column of short numerals reads Reference, a labelled half reads
                // Prose), so the class gate admits it. `reorder_column_major_with_bands`
                // then cuts every row of the grid at that x and each row's
                // right-hand cells surface a whole column-run below the label they
                // belong to. ISO 32000-1:2008 §14.8.4.3.4 makes a row (TR) the
                // element that holds its data cells (TD): a grid row is one
                // reading unit and must not be split across a page gutter.
                //
                // `multicol_signal_is_tabular` measures the left edges of the lines
                // OUTSIDE the detected tables — a single dominant cluster means
                // single-column prose with a grid on it, which the row-aware band
                // branch below linearises correctly. It is the same predicate that
                // branch already consults; it simply has to be consulted before the
                // corridor sweep as well. Only the fallback detector is gated:
                // `prose_two_column_gutter` is content-balance gated and keeps
                // deciding genuine two-column bodies on its own, table or no table.
                //
                // `multicol_signal_is_tabular` measures each Y band's MINIMUM
                // left edge, and a Y band crosses the whole page: on a
                // two-column page both columns fall in one band and the minimum
                // is the left column's margin on every shared line, so the right
                // column is invisible to it and a genuine two-column body reads
                // as one dominant left edge. It therefore suppresses the gutter
                // on exactly the pages this branch exists to serve — a
                // two-column journal page with a full-measure figure under the
                // columns, where the figure's cells and the centred folio leave
                // `prose_two_column_gutter` no page-wide corridor to find, and
                // the columns are then read straight across, tearing a wrapped
                // word in half at every line. `two_column_starts_outside_tables`
                // counts the page's column STARTS instead, and lets a body with
                // exactly two of them through. It only ever opens the gate: a
                // page where the classifier still declines falls through to the
                // row-aware branch below exactly as before.
                (tables.is_empty()
                    || !Self::multicol_signal_is_tabular(&spans, &tables)
                    || Self::two_column_starts_outside_tables(&spans, &tables))
                .then(|| Self::classifier_column_gutter(&spans))
                .flatten()
            }) {
                // Genuine two-column prose (content-balance gated — forms /
                // TOC / tables / figures are rejected), OR a ragged
                // reference list / dense results body that the clean corridor
                // sweep and `is_multi_column_page` MISS but the per-column region
                // classifier confirms (`classifier_column_gutter`). Both read
                // column-major with band separation: full-width rows (titles,
                // mid-body section headings, footers — spans crossing the gutter)
                // are emitted at their vertical position, between the column runs
                // around them, so they are never split across the gutter
                // (§14.8.3). This branch is tried BEFORE the single-column
                // row-aware path so a 2-column reference page (which fails
                // `is_multi_column_page`) is reordered instead of interleaved;
                // both gutter detectors return None on single-column pages, which
                // then fall through to the row-aware branch unchanged.
                Self::reorder_column_major_with_bands(&mut spans, gutter_x);
                // NB: do NOT run reorder_same_line_runs here. The column emit
                // already orders each column by (y desc, x asc); a same-line
                // X-sort would re-merge vertically-adjacent lines whenever the
                // body leading (e.g. ~9pt) is tighter than same_line_threshold
                // (min_fs·1.2 ≈ 10.8pt), pulling a new left-margin reference
                // ahead of the previous reference's indented continuation
                // (bibliography interleave) or shattering wrapped hyphenated
                // lines in dense two-column bodies.
            } else if !Self::is_multi_column_page(&spans)
                || (!tables.is_empty()
                    && Self::multicol_signal_is_tabular(&spans, &tables)
                    && !Self::two_column_starts_outside_tables(&spans, &tables))
            {
                // Either a genuine single-column page, OR a single-column page
                // whose only multi-column geometric signal comes from a TABLE
                // (a data grid whose column-aligned cells trip
                // `is_multi_column_page`). In the latter case the genuine
                // two-column branches (topological / prose-gutter / classifier)
                // above all declined, so the page is NOT a two-column body; the
                // multi-column false positive is purely tabular. The correct
                // reading order is then the row-aware (y desc, x asc) band sort
                // — it linearises both the surrounding prose AND the table rows.
                // Without it the page keeps raw content-stream order, which on
                // these journal pages interleaves the table's column-major cell
                // stream INTO the prose paragraph (PMC8078162 §3.1). Gated on a
                // detected table whose region accounts for the multi-column
                // signal (`multicol_signal_is_tabular`), so genuine two-column
                // pages — which the column branches catch first, and which carry
                // no page-dominating table — are unaffected.
                //
                // `multicol_signal_is_tabular` cannot see a right column that
                // shares its bands with the left one (it keeps each band's
                // MINIMUM left edge), so on a two-column body with a
                // full-measure ruled table across it — a regulation page whose
                // columns run above and below a resistance table — it reports
                // the signal as tabular even though the prose around the table
                // plainly starts at two column positions. The column branches
                // above decline such a page because the table's rows and its
                // centred caption straddle the gutter, and the row-aware sort
                // then reads the two columns straight across, cutting a wrapped
                // word at every line (`must be config-` / `ured`). Reading
                // across a gutter is never right for a two-column body: ISO
                // 32000-1:2008 §14.8.2.3 Page Content Order (`docs/spec/pdf.md`
                // lines 37221-37234) makes the writer responsible for a
                // content-stream order that "should normally ... proceed from
                // top to bottom (and, in a multiple-column layout, from column
                // to column)", and this page's stream is column-major, which is
                // why that order is kept below when this branch declines. So
                // the tabular override is withheld whenever the content outside
                // the tables starts at exactly two column positions
                // (`two_column_starts_outside_tables` — the same corrective the
                // classifier gate above applies).
                spans.sort_by(|a, b| {
                    let cmp =
                        crate::utils::row_aware_span_cmp(a.bbox.y, a.bbox.x, b.bbox.y, b.bbox.x);
                    if cmp != std::cmp::Ordering::Equal {
                        return cmp;
                    }
                    a.sequence.cmp(&b.sequence)
                });

                // Promote multi-row-spanning labels (sparse-column spans
                // vertically centred across several dense-column data rows)
                // to sort at the top of their row block.
                //
                // Only where the page actually has a table. The promotion
                // reasons in table terms — a sparse stub column against dense
                // data columns — and clusters spans by their left edge to find
                // them. On prose it finds clusters anyway: a mathematics page
                // whose lines are cut into many runs by inline symbols gave a
                // densest cluster starting mid-measure, and three glyphs of a
                // display equation were promoted to the head of their block.
                // That reordered the paragraph around them, and a trailing
                // line came out ahead of the line it continues —
                // `criterionThe ridge regression ...`.
                Self::reorder_rowspan_labels(&mut spans);

                // Restore intra-line reading order after the row-aware band sort.
                // Off-baseline glyphs (e.g. superscripts/subscripts) can land in
                // adjacent bands and be emitted out of X order; fix that per line.
                Self::reorder_same_line_runs(&mut spans);
            }

            // Re-append the lifted marginalia rail at the end of the body
            // reading order (Item 2 / M2). Done before the artifact retain so
            // any artifact-marked rail spans are still dropped.
            spans.extend(marginalia_trailing);

            // OCR fallback for scanned PDFs

            // Drop content marked /Artifact (PDF Spec ISO 32000-1:2008
            // §14.8.2.2 — headers, footers, page numbers, decorations) —
            // unless the caller opted in via `options.include_artifacts`
            // (default true). Untagged-PDF running-header detection
            // runs at document level and feeds the same artifact_type flag.
            if !options.include_artifacts {
                spans.retain(|s| s.artifact_type.is_none());
            }

            // RTL correction
            Self::reverse_rtl_visual_order_runs(&mut spans);

            // Filter out invalid spans
            spans.retain(|s| {
                s.bbox.x.is_finite()
                    && s.bbox.y.is_finite()
                    && s.bbox.width.is_finite()
                    && s.bbox.height.is_finite()
                    && s.font_size.is_finite()
            });

            // Merge subscript/superscript spans into their base spans so that
            // tokens like "k1" and "k2" appear as single words rather than
            // as isolated fragments interleaved with other spans (pdfa_004).
            Self::merge_sub_superscript_spans(&mut spans);

            // Inline table insertion.
            //
            // Tables were previously rendered in a single block appended
            // at the end of the page text, after all flow spans. That
            // matches how `extract_text` historically worked but it means
            // tabular content appears far away from the prose that
            // surrounds it in reading order — on product data sheets
            // like ORAFOL 5900 the "Physical and Chemical Properties"
            // label/value rows showed up 20+ lines below the section
            // they belong to, which the reporter of #315 perceived as
            // the content being dropped entirely.
            //
            // Instead, maintain a sorted queue of tables keyed by their
            // top-Y (the larger Y coordinate of the table's bbox, per PDF
            // user-space conventions where Y grows upward). As we walk
            // the flow spans in row-aware reading order, whenever the
            // next span's top-Y falls below the top-Y of the queue's
            // leading table, we flush that table's rendered text at
            // that point, then continue. A final pass at the end emits
            // any tables whose top-Y is below all remaining spans (or
            // that have no flow spans at all).
            //
            // Tables are emitted at most once regardless of how many
            // spans sit above them, preserving existing behaviour
            // semantics while inlining the rendering at its spatial
            // reading-order position.
            let mut pending_tables: Vec<(f32, &crate::structure::table_extractor::Table)> = tables
                .iter()
                .filter_map(|t| t.bbox.map(|b| (b.y + b.height, t)))
                .collect();
            // Sort descending by top-Y so `pop()` returns the next table
            // to emit in reading order (larger Y first).
            pending_tables.sort_by(|(a, _), (b, _)| crate::utils::safe_float_cmp(*b, *a));

            let flush_table =
                |text: &mut String, table: &crate::structure::table_extractor::Table| {
                    if !text.is_empty() && !text.ends_with('\n') {
                        text.push('\n');
                    }
                    text.push('\n');
                    text.push_str(&table.render_text());
                    if !text.ends_with('\n') {
                        text.push('\n');
                    }
                };

            let mut text = String::with_capacity(spans.len() * 20);
            let mut prev_span: Option<TextSpan> = None;

            for span in &spans {
                // Flush any tables that sit above this span in PDF
                // reading order (their top-Y is greater than or equal
                // to the span's top-Y, meaning they should appear first).
                while let Some(&(table_top_y, table)) = pending_tables.last() {
                    let span_top_y = span.bbox.y + span.bbox.height;
                    if table_top_y >= span_top_y {
                        flush_table(&mut text, table);
                        pending_tables.pop();
                        // Reset prev_span so the flow-text glue logic
                        // doesn't try to stitch the table's rendered
                        // block together with the next flow span.
                        prev_span = None;
                    } else {
                        break;
                    }
                }

                // Close a soft-hyphen wrap here, at the seam, because this is
                // the last point where the geometry exists. §14.8.2.2.3 makes
                // U+00AD a break offered *inside* a word, and §9.4.2 puts the
                // only evidence of where the line actually ended in the glyph
                // positions — which are gone by the time the text is assembled.
                //
                // Two signals have to coincide, and together they separate a
                // real wrap from a re-ordered scan: the baseline drops by about
                // one line, and the continuation returns left of where the
                // previous run ended.
                //
                // Measured over the 2008-document corpus: of 1272 seams with a
                // letter either side of a marker, this accepts 34 and every one
                // is a genuine wrap (`admini-stration`, `усло-виях`,
                // `gezamen-lijke`), while rejecting all 23 false joins the
                // scrambled scans offer (`con-the`, `locomo-she`, `im-by`).
                // Accepted wraps sit at 1.08-1.40 em of baseline drop; the false
                // ones at -0.29 to +0.59 em, which is OCR band jitter rather
                // than a line advance.
                //
                // Judged later, on assembled text, only character adjacency
                // survives — which is why the earlier attempt to decide this in
                // `join_soft_hyphen_wraps` could not be made safe.
                if let Some(prev) = &prev_span {
                    if Self::apply_soft_hyphen_seam(&mut text, prev, span) {
                        prev_span = Some(span.clone());
                        continue;
                    }
                }

                if let Some(prev) = &prev_span {
                    let prev_end_x = prev.bbox.x + prev.bbox.width;
                    let span_end_x = span.bbox.x + span.bbox.width;
                    // Containment check: skip a span only if it is geometrically
                    // contained within the previous span AND has identical text.
                    // Without the text comparison, distinct lines that happen to
                    // overlap spatially (e.g., due to small Tm-scaled offsets)
                    // would be silently dropped.
                    let y_same = (prev.bbox.y - span.bbox.y).abs() < 2.0;
                    if y_same
                        && span.bbox.x >= prev.bbox.x - 0.5
                        && span_end_x <= prev_end_x + 0.5
                        && span.text == prev.text
                    {
                        continue;
                    }

                    let y_diff = (prev.bbox.y - span.bbox.y).abs();
                    let gap = span.bbox.x - prev_end_x;
                    let delta_x = span.bbox.x - prev.bbox.x;

                    // Korean mid-eojeol soft wrap (SEG-KO): keep a Hangul word whole
                    // when it wrapped mid-syllable. The wrap surfaces either as a
                    // y-line break OR (when the two halves share a baseline band) as a
                    // large backward X jump, so it is gated at each break site below.
                    let hangul_midword_wrap = Self::hangul_midword_line_wrap(&text, prev, span);
                    // A blank run is on no axis at all. It has no glyphs, so
                    // there is no displacement for §9.4.4 to interpret and
                    // nothing to say which direction it ran in — its
                    // `rotation_degrees` records the matrix that happened to be
                    // in force, not evidence about the page.
                    //
                    // Producers emit them freely, and a rotated watermark
                    // scatters them across the rows it crosses. A table row read
                    // `R-+  t/tdr }/Wr t/rt`; two blank 90-degree spans from the
                    // watermark sat between the label and its first cell, and
                    // the axis test fired twice — once entering them, once
                    // leaving — leaving the label alone on its line and its
                    // cells on the next.
                    //
                    // So an axis change is only a line break between two runs
                    // that both carry ink.
                    //
                    // Exempt from THIS test only. Making a blank cross-axis run
                    // transparent to line breaking altogether was tried and is
                    // worse: the run then bridges the two inked runs on either
                    // side of it, and a rotated page stamp joined the body text
                    // that followed it — `Downloaded from ... 2019` acquired
                    // `<! f (2 %d/t %d/d`. The vertical test below still gets to
                    // decide, which is what keeps them apart.
                    let both_carry_ink =
                        !prev.text.trim().is_empty() && !span.text.trim().is_empty();
                    if both_carry_ink && (prev.rotation_degrees - span.rotation_degrees).abs() > 0.5
                    {
                        // Two runs on different writing axes are not one line.
                        // §9.4.4 puts the glyph displacement along the writing
                        // direction the text matrix sets, so a matrix that
                        // differs in rotation starts a new run by definition.
                        //
                        // The gap arithmetic below cannot see this. It reads an
                        // axis-aligned `bbox.width`, which for a run on a
                        // diagonal baseline is the width of a box drawn round
                        // that diagonal rather than an advance along it. On a
                        // perspective diagram whose labels sit at 20.3, 25.3,
                        // 30.4 and 35.5 degrees, their boxes overlap, the gap
                        // comes out negative, and the runs concatenated with no
                        // separator at all — `Opt_Decoder` + `Opt_Heads` became
                        // `Opt_DecoderOpt_Heads`.
                        //
                        // `pipeline/converters/mod.rs`already guards this for the
                        // converter path; the shared assembly behind `.text`
                        // and the extractors never consulted `rotation_degrees`.
                        //
                        // One newline is not enough when the line ends on a
                        // wrap hyphen. `dehyphenate_line_breaks` rejoins
                        // `<lowercase>-` across a *single* line break, so the
                        // break this guard inserts was itself the seam it was
                        // rejoined over: a body line ending `Soekarno-` was
                        // de-hyphenated onto the rotated left-margin stamp that
                        // followed it, deleting the hyphen, destroying the
                        // proper noun `Soekarno-Hatta`, and inventing the token
                        // `Soekarnojbell`.
                        //
                        // A run on another writing axis is never the
                        // continuation of a hyphenated word, so end the
                        // paragraph rather than the line. A blank line is not a
                        // seam that pass will cross.
                        let ends_on_a_wrap_hyphen = {
                            let t = text.trim_end_matches([' ', '\t']);
                            let mut back = t.chars().rev();
                            back.next() == Some('-')
                                && back.next().is_some_and(|c| c.is_ascii_lowercase())
                        };
                        if !text.ends_with('\n') {
                            text.push('\n');
                        }
                        if ends_on_a_wrap_hyphen && !text.ends_with("\n\n") {
                            text.push('\n');
                        }
                    } else if y_diff > Self::same_line_threshold(prev, span) {
                        let font_size = prev.font_size.max(span.font_size).max(10.0);
                        let line_height = font_size * 1.2;
                        let num_breaks = (y_diff / line_height).round() as usize;
                        if !(hangul_midword_wrap && num_breaks == 1) {
                            for _ in 0..num_breaks.clamp(1, 3) {
                                text.push('\n');
                            }
                        }
                    } else if y_diff >= prev.font_size.max(span.font_size).max(1.0)
                        && gap < FORWARD_GAP_K * prev.font_size.max(span.font_size).max(1.0)
                    {
                        // Stacked single-spaced lines (1.0..1.2 em leading), not a
                        // kerned run. Checked before `gap < -1.0` so an indented
                        // new paragraph (+1.0..1.5 em right of the previous line's
                        // origin while starting left of its right edge) does not
                        // fall into the `gap < -1.0` dead zone and glue onto the
                        // previous line (`points.Although`, `crystals.One`).
                        //
                        // One em is the bound: a real line advance is at least
                        // that (normal leading is ~1.1-1.2 em) and a superscript
                        // shift is less (a footnote marker raised over a 7.04 pt
                        // comma sits at 0.82 em, two stacked 7.24 pt labels at
                        // 1.10 em). The gap bound leaves wide-gap column boundaries
                        // to the arm below.
                        if !hangul_midword_wrap && !text.ends_with('\n') {
                            text.push('\n');
                        }
                    } else if gap < -1.0 {
                        let fs = span.font_size.max(prev.font_size).max(6.0);
                        if gap < -(fs * 20.0) {
                            if !hangul_midword_wrap && !text.ends_with('\n') {
                                text.push('\n');
                            }
                        } else if delta_x < -fs * 3.0 {
                            // Same visual line, but the current span starts well to the LEFT of the
                            // previous span's start — i.e., the upstream ordering is non-monotonic in X.
                            // This commonly occurs with multi-column layouts or XY-cut artifacts where
                            // spans from different visual rows fall within the same Y tolerance band
                            // (see `same_line_threshold`).
                            //
                            // Without inserting a separator, these spans would be concatenated
                            // (e.g. `instancesinstancesinstances` from adjacent table headers).
                            // Treat this backward X jump as a logical break and emit a newline.
                            if !text.ends_with('\n') {
                                text.push('\n');
                            }
                        } else if gap < -fs * 3.0 && y_diff > fs * 0.5 && delta_x <= fs * 0.5 {
                            // Soft-wrapped next line (carriage return). Three
                            // signals must coincide so inline math/super-scripts
                            // and chart labels are NOT mistaken for a wrap:
                            //   • `gap < -fs*3` — the previous span ended far to
                            //     the RIGHT of where this one starts, i.e. the
                            //     line filled and wrapped (adjacent math glyphs
                            //     have a near-zero gap, so they are excluded);
                            //   • `y_diff > fs*0.5` — a real baseline drop (a
                            //     super/sub-script shift is smaller);
                            //   • `delta_x <= fs*0.5` — it returned to ~the line's
                            //     left margin.
                            // Its leading sits UNDER `same_line_threshold`
                            // (single-spaced body at ~1.0 em vs the 1.2 em
                            // threshold) so the y-newline branch above never
                            // fired, leaving the line-final and line-initial words
                            // glued together. A line break encodes no space (ISO
                            // 32000 §9.4.2 — positioning is geometric); synthesize
                            // one as a newline, which the downstream join /
                            // `normalize_text` collapses to a space and
                            // de-hyphenates.
                            if !hangul_midword_wrap && !text.ends_with('\n') {
                                text.push('\n');
                            }
                        } else if y_diff > 1.0
                            && delta_x <= 0.5
                            && gap < -fs
                            && !prev.rtl_draw_logical
                            && !span.rtl_draw_logical
                            && !crate::text::bidi::looks_rtl(&prev.text)
                            && !crate::text::bidi::looks_rtl(&span.text)
                        {
                            // Backtracking span with a real baseline offset,
                            // under the soft-wrap thresholds above: displayed
                            // math draws a fraction's denominator AFTER the
                            // relation sign that follows the numerator, so
                            // the next span starts at-or-left-of the previous
                            // span's ORIGIN with an overlap far beyond
                            // kerning (a denominator sits ~2 em back at a
                            // ~0.3 em baseline offset; stacked column cells
                            // land at delta_x ≈ 0 a row-pitch down). Bare
                            // concatenation fused these into tokens like
                            // "=dt" — break the line instead. Same-baseline
                            // kerned runs (y_diff ≈ 0) and forward-advancing
                            // subscripts (gap > -1 em) never reach here.
                            if !hangul_midword_wrap && !text.ends_with('\n') {
                                text.push('\n');
                            }
                        } else if prev.font_name != span.font_name
                            && span_end_x > prev_end_x + 0.5
                            && !text.ends_with(' ')
                            && !text.ends_with('\n')
                        {
                            text.push(' ');
                        } else if delta_x > fs * 1.5
                            && !text.ends_with(' ')
                            && !text.ends_with('\n')
                            && !Self::is_reliable_kerning_overlap(prev, span, gap)
                        {
                            // Inflated-width overlap recovery.
                            // A negative raw gap here usually comes from a
                            // font whose `/Widths` array is missing
                            // `FontInfo::new` fell back to the 550/1000-em
                            // constant, which over-reports each glyph's
                            // advance and drags `prev_end_x` past the real
                            // start of the next span. When the two spans'
                            // actual origins (`delta_x`) are separated by
                            // more than 1.5 em, they cannot both belong to
                            // the same word — the overlap is a width-table
                            // artifact, not real kerning — so insert a
                            // space to preserve the word boundary. This
                            // rescues cases like "STATION" + "FREEDOM"
                            // "UTILIZATION" + "CONFERENCE" in the NASA
                            // Apollo report header where raw gaps of
                            // -1.75 pt and -12.75 pt sit alongside
                            // delta_x values of 56 pt and 78 pt.
                            text.push(' ');
                        } else if gap < -fs * 3.0
                            && delta_x.abs() <= fs * 0.5
                            && !hangul_midword_wrap
                            && !prev.rtl_draw_logical
                            && !span.rtl_draw_logical
                            && !text.ends_with(' ')
                            && !text.ends_with('\n')
                        {
                            // Two runs drawn over the SAME horizontal extent
                            // from the SAME origin — an overlaid pair of chart
                            // legend labels, or a stamped duplicate. The
                            // current span restarts within half an em of the
                            // previous span's ORIGIN while overlapping its ink
                            // by more than three em: that is neither kerning
                            // nor a wrap, it is a second line of text drawn in
                            // the same place, and §9.4.3 makes it two runs.
                            //
                            // Nothing above this point claims the shape, so
                            // the pair concatenated. It only became reachable
                            // when the leaf sort stopped comparing baselines
                            // with an exact float equality: two labels whose
                            // tops differ by 8.6e-4 pt used to fall into
                            // separate groups and keep draw order, and now
                            // interleave by x.
                            //
                            // A superscript or subscript always advances
                            // forward, so `gap < -3 em` excludes it outright;
                            // the widest kerning overlap this file admits
                            // anywhere is `gap > -fs`, three times narrower; a
                            // fraction denominator sits ~2 em back, failing
                            // the half-em origin test; and CJK glyphs advance
                            // an em at a time and never overlap backwards.
                            text.push('\n');
                        }
                    } else if y_diff > 2.0
                        && gap > FORWARD_GAP_K * prev.font_size.max(span.font_size).max(1.0)
                    {
                        // Forward-gap guard: pairs newly admitted to same-line
                        // handling by the widened threshold get a column/field-
                        // boundary check against FORWARD_GAP_K * max(fs).
                        // the constant's doc comment for calibration notes.
                        if !text.ends_with('\n') {
                            text.push('\n');
                        }
                    } else if prev.font_name != span.font_name
                        && gap > 0.5
                        && gap < prev.font_size.max(span.font_size).max(6.0) * 3.0
                        && !text.ends_with(' ')
                        && !text.ends_with('\n')
                    {
                        // Same-line font transition with a meaningful
                        // positive gap. Cross-font runs that survive the
                        // upstream `cross_font_word_glue` merge (i.e.
                        // both sides are multi-char) are word boundaries
                        // even when the gap is too small for the generic
                        // `should_insert_space` threshold (0.15 × fs) —
                        // e.g. roman → italic transitions in academic
                        // paper headers sit at ~2.7 pt at 10.9 pt body.
                        text.push(' ');
                    } else if Self::should_insert_space(prev, span) {
                        text.push(' ');
                    } else {
                        let fs = span.font_size.max(prev.font_size).max(6.0);
                        if gap > fs * 3.0 {
                            text.push('\n');
                        }
                    }
                }

                Self::push_span_text(&mut text, span);
                prev_span = Some(span.clone());
            }

            // Drain any tables that sit below all flow spans (or the
            // page had no flow spans at all). Without this final
            // pass they would be silently dropped now that the
            // end-of-page `for table in tables` block has been
            // removed.
            while let Some((_, table)) = pending_tables.pop() {
                flush_table(&mut text, table);
            }
            // Close soft-hyphen wraps now the line seams exist: the span
            // writer could not tell a mid-word wrap from a marker to keep.
            Self::join_soft_hyphen_wraps(&text)
        };

        // Annotation text is already included via annotation_content_spans() in
        // extract_spans() — do NOT call append_non_widget_annotation_text() here,
        // as that would emit every annotation a second time.

        // Filter leaked PDF metadata
        let final_text = Self::filter_leaked_metadata(&text);

        // Normalize Kangxi Radicals
        let final_text = Self::normalize_kangxi_radicals(&final_text);

        // Normalize Arabic Presentation Forms
        let final_text = Self::normalize_arabic_presentation_forms(&final_text);

        // Apply whitespace cleanup
        let cleaned_text = crate::converters::whitespace::cleanup_plain_text(&final_text);

        // For tagged PDFs, the structure-tree traversal at line 4306 already
        // captures all table-cell content via MCIDs. Appending tables here
        // would double-emit that content (structure-tree text + table render),
        // dropping precision. For untagged PDFs, tables are inlined via
        // pending_tables above, so this block is never reached (cached_tree
        // is None → condition would be false). The block is removed.

        // #317 UTF-8 mojibake repair: a run of Latin-1 Supplement chars
        // whose raw bytes form valid UTF-8 decoding to non-Latin-1 code
        // points is almost certainly a double-encoded non-Latin string
        // (Cyrillic, Greek, CJK, Arabic, Hebrew, …) that surfaced
        // because the producing font had no ToUnicode CMap and the
        // /Differences / AGL lookup returned the UTF-8 byte sequence
        // re-interpreted as Latin-1. Re-decode those runs in place.
        let cleaned_text = Self::repair_utf8_mojibake(&cleaned_text);

        // Optionally expand Latin ligature characters to their component letters.
        let cleaned_text = if options.expand_ligatures {
            cleaned_text
                .replace('\u{FB00}', "ff")
                .replace('\u{FB01}', "fi")
                .replace('\u{FB02}', "fl")
                .replace('\u{FB03}', "ffi")
                .replace('\u{FB04}', "ffl")
                .replace(['\u{FB05}', '\u{FB06}'], "st")
        } else {
            cleaned_text
        };

        // Drop stray spaces a producer inserted between a CJK ideograph and an
        // embedded ASCII number (e.g. "公元前 1000 年" → "公元前1000年").
        let cleaned_text = crate::extractors::text::strip_cjk_digit_boundary_spaces(&cleaned_text);

        // Drop a space the word-break heuristic injected inside a prime-notation
        // number (e.g. "0′′ .28" / "0′′. 28" → "0′′.28").
        let cleaned_text =
            crate::extractors::text::strip_prime_decimal_boundary_spaces(&cleaned_text);

        Ok(cleaned_text)
    }

    /// Walk `input` and repair runs of Latin-1 Supplement characters
    /// whose raw byte values form a valid UTF-8 sequence whose decoded
    /// codepoints include at least one non-Latin-1 character.
    ///
    /// This undoes the most common shape of "Cyrillic served as
    /// Latin-1" mojibake that surfaces on PDFs whose fonts have no
    /// ToUnicode CMap. The decoded-codepoint gate (≥ U+0100 somewhere
    /// in the decoded run) ensures genuine Latin-1 content like
    /// "Résumé" — which also decodes as valid UTF-8 but stays entirely
    /// within U+0000..U+00FF — is left alone.
    fn repair_utf8_mojibake(input: &str) -> String {
        // Fast-path: if the string contains no Latin-1 Supplement codepoints
        // (U+0080..=U+00FF), there is nothing to repair. This avoids the
        // O(n) `Vec<char>` allocation on every ASCII-only page.
        if !input.chars().any(|c| matches!(c as u32, 0x80..=0xFF)) {
            return input.to_string();
        }
        let mut out = String::with_capacity(input.len());
        let chars: Vec<char> = input.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let mut j = i;
            while j < chars.len() {
                let cc = chars[j] as u32;
                if (0x80..=0xFF).contains(&cc) {
                    j += 1;
                } else {
                    break;
                }
            }
            if j - i >= 2 {
                let bytes: Vec<u8> = chars[i..j].iter().map(|&c| c as u8).collect();
                if let Ok(decoded) = std::str::from_utf8(&bytes) {
                    if decoded.chars().any(|c| c as u32 > 0xFF) {
                        out.push_str(decoded);
                        i = j;
                        continue;
                    }
                }
            }
            out.push(chars[i]);
            i += 1;
        }
        out
    }

    /// Determine if a space should be inserted between two text spans.
    ///
    /// According to PDF spec (ISO 32000-1:2008 Section 9.3.3), word spacing
    /// only applies to actual space characters (0x20). Many PDFs (especially
    /// academic papers) use precise positioning instead of space characters.
    /// This function detects such gaps and inserts spaces heuristically.
    ///
    /// # Algorithm
    /// 1. Check if spans are on the same line (Y positions similar)
    /// 2. Calculate horizontal gap between end of prev span and start of current span
    /// 3. Insert space if gap exceeds threshold (0.25 × font size)
    ///
    /// # Arguments
    /// * `prev` - Previous text span
    /// * `current` - Current text span
    ///
    /// Filter leaked PDF internal metadata from extracted text.
    ///
    /// Some PDFs embed inline ColorSpace definitions (CalRGB, CalGray, Lab) that
    /// get parsed as text content. This removes known metadata patterns like
    /// "WhitePoint [ ... ]", "BlackPoint [ ... ]", "Gamma [ ... ]", "Matrix [ ... ]".
    fn filter_leaked_metadata(text: &str) -> String {
        // Known PDF metadata keys that should never appear in extracted text.
        // These come from CalRGB/CalGray/Lab color space dictionaries.
        const METADATA_PATTERNS: &[&str] = &[
            "WhitePoint",
            "BlackPoint",
            "Gamma",
            "Matrix",
            "CalRGB",
            "CalGray",
        ];

        // Quick check: if none of the patterns appear, return as-is
        if !METADATA_PATTERNS.iter().any(|p| text.contains(p)) {
            return text.to_string();
        }

        // Filter line-by-line: remove lines that look like PDF metadata
        let mut result = String::with_capacity(text.len());
        for line in text.lines() {
            let trimmed = line.trim();
            // Skip lines matching "MetadataKey [ ... ]" or "MetadataKey [ ... ] ..."
            let is_metadata = METADATA_PATTERNS.iter().any(|pattern| {
                if let Some(rest) = trimmed.strip_prefix(pattern) {
                    // Must be followed by whitespace and bracket, or end of line
                    let rest = rest.trim_start();
                    rest.is_empty()
                        || rest.starts_with('[')
                        || rest.starts_with('/')
                        || rest.starts_with('<')
                } else {
                    false
                }
            });

            if !is_metadata {
                if !result.is_empty() {
                    result.push('\n');
                }
                result.push_str(line);
            }
        }

        result
    }

    /// Normalize Kangxi Radical characters to CJK Unified Ideographs.
    ///
    /// Some PDF fonts/CMaps emit Kangxi Radicals (U+2F00–U+2FD5) or CJK Radicals
    /// Supplement (U+2E80–U+2EFF) instead of the standard CJK Unified Ideographs.
    /// While visually similar, these are different Unicode codepoints and will break
    /// text search, string matching, and NLP pipelines.
    fn normalize_kangxi_radicals(text: &str) -> String {
        // Quick check: if no characters in the Kangxi/Supplement range, return as-is
        if !text.chars().any(|c| {
            let cp = c as u32;
            (0x2E80..=0x2EFF).contains(&cp) || (0x2F00..=0x2FD5).contains(&cp)
        }) {
            return text.to_string();
        }

        text.chars()
            .map(|c| crate::text::kangxi::kangxi_to_unified(c).unwrap_or(c))
            .collect()
    }

    /// Reverse visual-order RTL character runs to logical reading order.
    ///
    /// Some PDFs position Arabic/Hebrew characters individually left-to-right
    /// (visual order). For correct text extraction, runs of single-character
    /// RTL spans on the same line are collected, reversed, and merged into
    /// a single span to produce correct logical reading order.
    fn reverse_rtl_visual_order_runs(spans: &mut Vec<TextSpan>) {
        use crate::text::rtl_detector::is_rtl_text;

        // The extractor resolves a run while its glyph positions and
        // replacement boundaries are still available. Only the legacy
        // whole-line path can still have an unresolved presentation span.
        for span in spans.iter_mut() {
            let mut total = 0usize;
            let mut rtl_count = 0usize;
            let mut has_presentation_form = false;
            for c in span.text.chars() {
                if c.is_whitespace() {
                    continue;
                }
                total += 1;
                let cp = c as u32;
                if is_rtl_text(cp) {
                    rtl_count += 1;
                }
                if (0xFB50..=0xFDFF).contains(&cp) || (0xFE70..=0xFEFF).contains(&cp) {
                    has_presentation_form = true;
                }
            }
            // #557: Pass 0 only applies to a *whole-line* visual-order span —
            // one span holding several words separated by internal whitespace,
            // in the order the content stream drew them (rightmost first). When
            // the extractor instead emits one span PER WORD (the common
            // CID-TrueType case, e.g. ArabicCIDTrueType.pdf), each word's
            // characters are already in logical order, so char-reversing them
            // here corrupts them. Their right-to-left *word* order is fixed
            // separately by the span-run reversal pass below. Gate on internal
            // whitespace so per-word logical spans are left untouched.
            let has_internal_whitespace = span.text.trim().chars().any(|c| c.is_whitespace());
            if !span.rtl_draw_logical
                && has_presentation_form
                && has_internal_whitespace
                && total >= 4
                && rtl_count * 2 > total
            {
                span.text = Self::reverse_rtl_keeping_marks(&span.text);
            }
        }

        // #557 Pass 0.5: per-word RTL span ORDER. The row-aware sort placed
        // spans left-to-right (x ascending), but a right-to-left script reads
        // the words in the opposite direction. For each maximal run of
        // consecutive same-line spans that is purely RTL (every non-space span
        // holds RTL letters and no Latin letters), reverse the run's order so
        // the words come out in logical reading order. Each word's characters
        // are left as-is (they are already logical — see Pass 0's gate).
        let is_space = |s: &TextSpan| s.text.trim().is_empty();
        let is_rtl_word = |s: &TextSpan| {
            let mut has_rtl = false;
            for c in s.text.chars() {
                if c.is_ascii_alphabetic() {
                    return false; // Latin letter → not a pure-RTL word
                }
                if is_rtl_text(c as u32) {
                    has_rtl = true;
                }
            }
            has_rtl
        };
        let mut i = 0;
        while i < spans.len() {
            if !is_rtl_word(&spans[i]) {
                i += 1;
                continue;
            }
            let y = spans[i].bbox.y;
            let start = i;
            let mut end = i + 1;
            while end < spans.len()
                && (spans[end].bbox.y - y).abs() < 2.0
                && (is_rtl_word(&spans[end]) || is_space(&spans[end]))
            {
                end += 1;
            }
            // Trim trailing space spans so separators stay between words.
            let mut last = end;
            while last > start + 1 && is_space(&spans[last - 1]) {
                last -= 1;
            }
            if last - start >= 2 {
                spans[start..last].reverse();
            }
            i = end;
        }

        if spans.len() < 4 {
            return;
        }

        // Iterate forward; drain consumed runs so subsequent indices stay valid
        let mut i = 0;
        while i < spans.len() {
            // Check if this span starts an RTL single-char run
            let is_short_rtl = !spans[i].rtl_draw_logical
                && spans[i].text.chars().count() <= 2
                && spans[i].text.chars().any(|c| is_rtl_text(c as u32));

            if !is_short_rtl {
                i += 1;
                continue;
            }

            // Find the end of this RTL run (consecutive short spans on same line)
            let run_start = i;
            let y = spans[i].bbox.y;
            let mut j = i + 1;
            while j < spans.len() {
                let y_same = (spans[j].bbox.y - y).abs() < 2.0;
                let is_short = spans[j].text.chars().count() <= 2;
                let has_rtl_or_space = spans[j]
                    .text
                    .chars()
                    .all(|c| is_rtl_text(c as u32) || c == ' ');
                if y_same && is_short && has_rtl_or_space {
                    j += 1;
                } else {
                    break;
                }
            }
            let run_end = j;
            let run_len = run_end - run_start;

            // Only process runs of 4+ spans (avoid false positives)
            if run_len >= 4 {
                // Collect span texts in reverse order (visual LTR → logical RTL).
                // Preserve space spans as word separators.
                let mut reversed_text = String::new();
                for span in spans[run_start..run_end].iter().rev() {
                    reversed_text.push_str(&span.text);
                }

                // Merge into first span, expand bbox to cover entire run
                let last_span = &spans[run_end - 1];
                let new_width = (last_span.bbox.x + last_span.bbox.width) - spans[run_start].bbox.x;
                spans[run_start].text = reversed_text;
                spans[run_start].bbox.width = new_width;

                // Remove the rest of the run
                spans.drain(run_start + 1..run_end);

                i = run_start + 1;
            } else {
                i = run_end;
            }
        }
    }

    /// Normalize Arabic Presentation Forms to base Unicode characters.
    ///
    /// Arabic PDFs often use presentation forms (U+FE70-U+FEFF for Forms-B,
    /// U+FB50-U+FDFF for Forms-A) which represent contextual glyph shapes.
    /// For text extraction, these should be normalized to base characters.
    fn normalize_arabic_presentation_forms(text: &str) -> String {
        // Quick check: skip if no Arabic presentation form characters
        if !text.chars().any(|c| {
            let cp = c as u32;
            (0xFB50..=0xFDFF).contains(&cp) || (0xFE70..=0xFEFF).contains(&cp)
        }) {
            return text.to_string();
        }

        text.chars()
            .map(|c| {
                let cp = c as u32;
                // Arabic Presentation Forms-B (U+FE70-U+FEFF): contextual forms
                // Each base letter has isolated/final/initial/medial forms
                let base = match cp {
                    // Hamza forms
                    0xFE80 => 0x0621,
                    // Alef with Madda
                    0xFE81 | 0xFE82 => 0x0622,
                    // Alef with Hamza Above
                    0xFE83 | 0xFE84 => 0x0623,
                    // Waw with Hamza
                    0xFE85 | 0xFE86 => 0x0624,
                    // Alef with Hamza Below
                    0xFE87 | 0xFE88 => 0x0625,
                    // Yeh with Hamza
                    0xFE89..=0xFE8C => 0x0626,
                    // Alef
                    0xFE8D | 0xFE8E => 0x0627,
                    // Beh
                    0xFE8F..=0xFE92 => 0x0628,
                    // Teh Marbuta
                    0xFE93 | 0xFE94 => 0x0629,
                    // Teh
                    0xFE95..=0xFE98 => 0x062A,
                    // Theh
                    0xFE99..=0xFE9C => 0x062B,
                    // Jeem
                    0xFE9D..=0xFEA0 => 0x062C,
                    // Hah
                    0xFEA1..=0xFEA4 => 0x062D,
                    // Khah
                    0xFEA5..=0xFEA8 => 0x062E,
                    // Dal
                    0xFEA9 | 0xFEAA => 0x062F,
                    // Thal
                    0xFEAB | 0xFEAC => 0x0630,
                    // Reh
                    0xFEAD | 0xFEAE => 0x0631,
                    // Zain
                    0xFEAF | 0xFEB0 => 0x0632,
                    // Seen
                    0xFEB1..=0xFEB4 => 0x0633,
                    // Sheen
                    0xFEB5..=0xFEB8 => 0x0634,
                    // Sad
                    0xFEB9..=0xFEBC => 0x0635,
                    // Dad
                    0xFEBD..=0xFEC0 => 0x0636,
                    // Tah
                    0xFEC1..=0xFEC4 => 0x0637,
                    // Zah
                    0xFEC5..=0xFEC8 => 0x0638,
                    // Ain
                    0xFEC9..=0xFECC => 0x0639,
                    // Ghain
                    0xFECD..=0xFED0 => 0x063A,
                    // Feh
                    0xFED1..=0xFED4 => 0x0641,
                    // Qaf
                    0xFED5..=0xFED8 => 0x0642,
                    // Kaf
                    0xFED9..=0xFEDC => 0x0643,
                    // Lam
                    0xFEDD..=0xFEE0 => 0x0644,
                    // Meem
                    0xFEE1..=0xFEE4 => 0x0645,
                    // Noon
                    0xFEE5..=0xFEE8 => 0x0646,
                    // Heh
                    0xFEE9..=0xFEEC => 0x0647,
                    // Waw
                    0xFEED | 0xFEEE => 0x0648,
                    // Alef Maksura
                    0xFEEF | 0xFEF0 => 0x0649,
                    // Yeh
                    0xFEF1..=0xFEF4 => 0x064A,
                    // Lam-Alef ligatures → expand to two characters
                    0xFEF5 | 0xFEF6 => {
                        // Lam + Alef with Madda
                        return '\u{0644}'; // Just return Lam; Alef is separate
                    }
                    0xFEF7 | 0xFEF8 => {
                        return '\u{0644}'; // Lam + Alef with Hamza Above
                    }
                    0xFEF9 | 0xFEFA => {
                        return '\u{0644}'; // Lam + Alef with Hamza Below
                    }
                    0xFEFB | 0xFEFC => {
                        return '\u{0644}'; // Lam + Alef
                    }
                    // Tatweel (kashida)
                    0xFE70 => 0x064B, // Fathatan isolated
                    0xFE71 => 0x064B, // Tatweel + Fathatan
                    0xFE72 => 0x064C, // Dammatan isolated
                    0xFE74 => 0x064D, // Kasratan isolated
                    0xFE76 => 0x064E, // Fatha isolated
                    0xFE77 => 0x064E, // Fatha medial
                    0xFE78 => 0x064F, // Damma isolated
                    0xFE79 => 0x064F, // Damma medial
                    0xFE7A => 0x0650, // Kasra isolated
                    0xFE7B => 0x0650, // Kasra medial
                    0xFE7C => 0x0651, // Shadda isolated
                    0xFE7D => 0x0651, // Shadda medial
                    0xFE7E => 0x0652, // Sukun isolated
                    0xFE7F => 0x0652, // Sukun medial
                    _ => cp,          // Pass through unchanged
                };
                char::from_u32(base).unwrap_or(c)
            })
            .collect()
    }

    /// Returns the Y tolerance (in points) for treating two spans as
    /// belonging to the same visual line during text assembly.
    ///
    /// The threshold scales with the larger font size so mixed-size runs
    /// (for example superscripts and subscripts) are not split by a fixed
    /// absolute tolerance.
    fn same_line_threshold(prev: &TextSpan, current: &TextSpan) -> f32 {
        let max_fs = prev.font_size.max(current.font_size).max(1.0);
        let min_fs = prev.font_size.min(current.font_size).max(1.0);
        // Continuous formula — avoids the step discontinuity at the 4×
        // ratio boundary. Examples:
        //   same-size 12 pt body: max(12×1.2, 12×0.3) = 14.4 pt ← 1.2× leading
        //   heading+body 24+10 pt: max(10×1.2, 24×0.3) = 12.0 pt ← keeps para break
        //   superscript 12+6 pt: max(6×1.2, 12×0.3) = 7.2 pt ← same line
        // Prior formula was max_fs×0.5 for normal ratios; new formula uses 1.2× of the
        // smaller font, which is wider and reduces false newlines for normal leading.
        // Formula: max(min_fs * 1.2, max_fs * 0.3)
        (min_fs * 1.2).max(max_fs * 0.3)
    }

    /// True when a line break falls *inside* a Hangul word (eojeol) that wrapped
    /// mid-syllable — Korean breaks anywhere, not only at word boundaries, so a
    /// mid-eojeol wrap carries no separator in the source and the two halves
    /// must rejoin with nothing ("집고양" ⏎ "이의" → "집고양이의"). An
    /// eojeol-BOUNDARY wrap keeps its explicit inter-eojeol space, so `text`
    /// ends with ' ' and this returns false (the break still separates).
    /// Scoped to Hangul (not Chinese/Japanese) to avoid the CJK
    /// line-break-collapse regressions seen in v0.3.62.
    fn hangul_midword_line_wrap(text: &str, prev: &TextSpan, span: &TextSpan) -> bool {
        let is_hangul = |c: char| (0xAC00..=0xD7AF).contains(&(c as u32));
        !text.ends_with(' ')
            && prev.text.chars().next_back().is_some_and(is_hangul)
            && span.text.chars().next().is_some_and(is_hangul)
    }

    /// Returns `true` if `inner` is contained within `outer`,
    /// allowing `eps` points of floating-point slack on all four
    /// edges. Used at the table-retain sites to absorb ~0.02pt drift
    /// in span right-edges relative to table bboxes computed from
    /// min/max reductions over many cell edges.
    fn contains_rect_with_tolerance(
        outer: &crate::geometry::Rect,
        inner: &crate::geometry::Rect,
        eps: f32,
    ) -> bool {
        inner.left() >= outer.left() - eps
            && inner.right() <= outer.right() + eps
            && inner.top() >= outer.top() - eps
            && inner.bottom() <= outer.bottom() + eps
    }

    /// Returns `true` if a tentative left-to-right X-ordering of `run`
    /// contains a horizontal gap exceeding
    /// `SAME_LINE_REORDER_MAX_GAP_FACTOR * max(font_size)` between any
    /// two consecutive spans. Used by [`reorder_same_line_runs`] to
    /// reject candidate runs that are vertically close but horizontally
    /// disjoint (e.g. tightly-set footer/header rows split across the
    /// page).
    ///
    /// The slice is not mutated; the X-order is computed on a local
    /// copy of `(left_x, right_x, font_size)` triples.
    fn run_has_large_x_gap(run: &[TextSpan]) -> bool {
        if run.len() < 2 {
            return false;
        }

        let mut edges: Vec<(f32, f32, f32)> = run
            .iter()
            .map(|s| (s.bbox.x, s.bbox.x + s.bbox.width, s.font_size))
            .collect();

        edges.sort_by(|a, b| crate::utils::safe_float_cmp(a.0, b.0));

        for pair in edges.windows(2) {
            let prev = pair[0];
            let cur = pair[1];

            let gap = cur.0 - prev.1;
            if gap <= 0.0 {
                continue;
            }

            let max_fs = prev.2.max(cur.2).max(1.0);
            if gap > SAME_LINE_REORDER_MAX_GAP_FACTOR * max_fs {
                return true;
            }
        }

        false
    }

    /// True when a candidate run contains spans whose X-extents OVERLAP — the
    /// signature of two (or more) distinct text lines that the same-line Y
    /// tolerance merged into one band, NOT a single line. A real line lays its
    /// spans out left-to-right with non-overlapping advances; only stacked lines
    /// (leading just under `same_line_threshold`, e.g. a two-line title or a
    /// running head sitting above the line below it) put two spans at the same
    /// horizontal position. X-sorting such a band interleaves the two lines word
    /// by word, so the caller must leave it in row order instead. Mirrors
    /// [`run_has_large_x_gap`] for the opposite defect.
    fn run_has_x_overlap(run: &[TextSpan]) -> bool {
        if run.len() < 2 {
            return false;
        }

        let mut edges: Vec<(f32, f32, f32)> = run
            .iter()
            .map(|s| (s.bbox.x, s.bbox.x + s.bbox.width, s.font_size))
            .collect();

        edges.sort_by(|a, b| crate::utils::safe_float_cmp(a.0, b.0));

        for pair in edges.windows(2) {
            let prev = pair[0];
            let cur = pair[1];

            // prev.right - cur.left > 0 ⇒ the next span starts before the previous
            // one ends (horizontal overlap). Half an em of overlap is well beyond
            // kerning/italic side-bearing and only happens across stacked lines.
            let overlap = prev.1 - cur.0;
            let max_fs = prev.2.max(cur.2).max(1.0);
            if overlap > 0.5 * max_fs {
                return true;
            }
        }

        false
    }

    /// True when a run is structurally two-or-more stacked text LINES: it has at
    /// least two distinct Y levels that EACH carry at least two spans. This
    /// separates a real two-line title / running-head block (many words on each
    /// of two baselines) — where de-interleaving is correct — from a single span
    /// that merely overlaps a line in X (a drop cap, a `©`/`c` mark, a lone
    /// super-script), where the existing X-sort already does the right thing and
    /// reordering by Y would misplace the stray glyph.
    fn run_is_stacked_lines(run: &[TextSpan]) -> bool {
        if run.len() < 4 {
            return false; // need ≥2 lines × ≥2 spans
        }
        let mut rows: Vec<(f32, f32)> = run.iter().map(|s| (s.bbox.y, s.font_size)).collect();
        rows.sort_by(|a, b| crate::utils::safe_float_cmp(b.0, a.0));

        let mut multi_rows = 0usize;
        let mut anchor_y = f32::NAN;
        let mut count = 0usize;
        for (y, fs) in rows {
            if anchor_y.is_nan() || (anchor_y - y).abs() <= 0.5 * fs.max(1.0) {
                if anchor_y.is_nan() {
                    anchor_y = y;
                }
                count += 1;
            } else {
                if count >= 2 {
                    multi_rows += 1;
                }
                anchor_y = y;
                count = 1;
            }
        }
        if count >= 2 {
            multi_rows += 1;
        }
        multi_rows >= 2
    }

    /// Re-sort same-line spans by X after row-aware band sorting.
    ///
    /// Row-aware sorting can place off-baseline glyphs such as superscripts or
    /// subscripts in adjacent Y bands before their base glyphs. This helper finds
    /// candidate runs with the existing same-line threshold, then tentatively views
    /// each candidate in X order. If that tentative X order contains a large gap,
    /// the candidate is treated as disjoint footer/header/field content and is
    /// left in the existing row-aware order.
    ///
    /// At the slice level no spans are merged or dropped; successful candidates are
    /// only permuted. Downstream text assembly may then emit the reordered spans
    /// into one visual line, which is the user-observable effect.
    fn reorder_same_line_runs(spans: &mut [TextSpan]) {
        let mut i = 0;

        while i < spans.len() {
            let mut j = i + 1;

            while j < spans.len() {
                let anchor = &spans[i];
                let prev = &spans[j - 1];
                let cur = &spans[j];

                let to_prev = (cur.bbox.y - prev.bbox.y).abs();
                let to_anchor = (cur.bbox.y - anchor.bbox.y).abs();

                let tol_prev = Self::same_line_threshold(prev, cur);
                let tol_anchor = Self::same_line_threshold(anchor, cur);

                if to_prev > tol_prev || to_anchor > tol_anchor {
                    break;
                }

                j += 1;
            }

            if j - i > 1 {
                if Self::run_has_large_x_gap(&spans[i..j]) {
                    // Candidate spans are vertically close but not horizontally
                    // contiguous (disjoint header/footer columns). Do not X-sort
                    // them into a fake line; preserve the row-aware order.
                    i = j;
                    continue;
                }

                if Self::run_has_x_overlap(&spans[i..j]) && Self::run_is_stacked_lines(&spans[i..j])
                {
                    // Spans OVERLAP horizontally AND form ≥2 lines of ≥2 spans each:
                    // two stacked lines the Y tolerance merged into one band (a
                    // two-line title, a running head above the line below it). A
                    // flat X-sort interleaves them word by word. De-interleave by
                    // ordering on (Y-descending, then X) so each real line stays
                    // contiguous and in reading order. The stacked-lines gate keeps
                    // a lone overlapping glyph (drop cap, `©`, super-script) on the
                    // normal X-sort path below.
                    spans[i..j].sort_by(|a, b| {
                        crate::utils::safe_float_cmp(b.bbox.y, a.bbox.y)
                            .then(crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x))
                            .then(a.sequence.cmp(&b.sequence))
                    });
                    i = j;
                    continue;
                }

                spans[i..j].sort_by(|a, b| {
                    let cmp = crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x);
                    if cmp != std::cmp::Ordering::Equal {
                        return cmp;
                    }
                    a.sequence.cmp(&b.sequence)
                });
            }

            i = j;
        }
    }

    /// Distinguish a genuine tight-kerning overlap of a single word drawn as
    /// two same-font runs ("PLANAL"+"TINA") from an inflated-width artifact.
    ///
    /// A font with no `/Widths` array falls back to a uniform 550/1000-em
    /// advance for every glyph, which over-reports each glyph's width and drags
    /// the previous span's right edge past where the next span really starts —
    /// a fake overlap that the assembler must break with a space (the NASA
    /// "STATION"+"FREEDOM" header case). A genuine kerning overlap, by
    /// contrast, has real per-glyph metrics that VARY across the run, a modest
    /// overlap (well under one em), the same font on both sides, and word
    /// characters at the join. When those hold the two runs are one word and no
    /// space must be synthesized. This works purely on the assembled text — the
    /// spans are left unmerged, so page layout and table detection are
    /// unaffected (a span merge here would shift XY-cut/table statistics).
    fn is_reliable_kerning_overlap(prev: &TextSpan, span: &TextSpan, gap: f32) -> bool {
        let fs = prev.font_size.max(span.font_size).max(1.0);
        let prev_last = prev.text.chars().next_back();
        let next_first = span.text.chars().next();
        gap < 0.0
            && gap > -fs
            && prev.font_name == span.font_name
            && prev.font_weight == span.font_weight
            && prev.is_italic == span.is_italic
            && prev_last.is_some_and(|c| c.is_alphanumeric())
            && next_first.is_some_and(|c| c.is_alphanumeric())
            // A lowercase→uppercase transition at the join is a word/sentence
            // boundary ("...with"+"Gp53", "Alg"+"The"), never the middle of a
            // single word split by kerning — real intra-word splits continue in
            // the same case tier ("PLANAL"+"TINA", "eigenv"+"alue"). Excluding
            // it keeps the two overlapping runs as separate words with a space.
            && !(prev_last.is_some_and(|c| c.is_lowercase())
                && next_first.is_some_and(|c| c.is_uppercase()))
            && {
                // Real proportional font metrics take many distinct per-glyph
                // advances; a missing-/Widths fallback emits ONE uniform
                // advance, and coarse/artifact width tables only a couple.
                // Require at least THREE distinct advances so a genuine
                // proportional run ("PLANAL": 6.67/5.56/7.22) is accepted while
                // a 1- or 2-value fallback table (which manufactures fake
                // overlaps between separate words) is not.
                let mut distinct: [i32; 3] = [i32::MIN, i32::MIN, i32::MIN];
                let mut n = 0usize;
                for w in prev.char_widths.iter().map(|w| (w * 100.0).round() as i32) {
                    if !distinct[..n].contains(&w) {
                        if n < 3 {
                            distinct[n] = w;
                        }
                        n += 1;
                        if n >= 3 {
                            break;
                        }
                    }
                }
                n >= 3
            }
    }

    /// # Returns
    /// `true` if a space should be inserted between the spans
    fn should_insert_space(prev: &TextSpan, current: &TextSpan) -> bool {
        // Get font size (use the larger of the two)
        // Scale the space threshold by the SMALLER of the two runs.
        //
        // A space between two runs is set in one of their two fonts, and the
        // failure modes are not symmetric: too large a threshold fuses two
        // words into one the page never draws, while too small a one merely
        // separates what was already separate. On an OCR'd scan whose words
        // carry independently estimated sizes — `And` at 13.12 pt beside
        // `welcomes` at 8.97 — the larger size raised the threshold above the
        // real gap and produced `Andwelcomes`; likewise `little` (6.28) and
        // `fishes` (8.08) became `littlefishes`.
        //
        // Fall back to the larger when either size is missing, so a span with
        // no font size cannot drive the threshold to the floor and split
        // everything.
        let font_size = if prev.font_size > 0.0 && current.font_size > 0.0 {
            prev.font_size.min(current.font_size).max(1.0)
        } else {
            prev.font_size.max(current.font_size).max(1.0)
        };

        // Same-line gate. Uses the shared threshold so the assembly
        // loop's same-line decision and the space-insertion decision
        // cannot disagree about where a line ends.
        let y_diff = (prev.bbox.y - current.bbox.y).abs();
        if y_diff > Self::same_line_threshold(prev, current) {
            return false; // Different lines - no space needed
        }

        // CJK scripts (Chinese, Japanese, Korean) do not use spaces between
        // words. If both the tail of prev and the head of current are CJK characters,
        // inserting a space would produce incorrect tokenisation.
        let prev_tail = prev.text.chars().next_back();
        let curr_head = current.text.chars().next();
        let is_cjk = |c: char| {
            matches!(
                c as u32,
                0x3040..=0x309F   // Hiragana
                | 0x30A0..=0x30FF // Katakana
                | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
                | 0x4E00..=0x9FFF // CJK Unified Ideographs
                | 0xAC00..=0xD7AF // Hangul Syllables
                | 0x20000..=0x2A6DF // CJK Unified Ideographs Extension B
                | 0xFF00..=0xFFEF // Halfwidth and Fullwidth Forms
                | 0x3000..=0x303F // CJK Symbols and Punctuation
            )
        };
        if prev_tail.is_some_and(is_cjk) && curr_head.is_some_and(is_cjk) {
            return false;
        }

        // Complex Brahmic / South-East-Asian scripts (Devanagari, Bengali,
        // Tamil, Telugu, …, Thai, Khmer): an inter-glyph gap *inside* a word is
        // not a word break. These scripts render dependent vowel signs
        // (matras), conjuncts, and reordered glyphs with their own positional
        // advances, so the Latin-tuned proportional-gap test below fires inside
        // a syllable cluster (e.g. a Bengali consonant following a wide matra
        // sits ~0.7em from it). Word boundaries in conforming text are carried
        // by an explicit SPACE glyph — ISO 32000-1 §14.8.2.5 requires the
        // spacing characters that separate words to be present — so a heuristic
        // space here only double-counts a boundary the explicit space already
        // marks. Suppress it when both sides are the *same* complex script;
        // this mirrors the CJK guard above (CJK uses no inter-word space at
        // all, these scripts carry it explicitly).
        {
            use crate::text::complex_script_detector::detect_complex_script;
            let prev_script = prev_tail.and_then(|c| detect_complex_script(c as u32));
            let curr_script = curr_head.and_then(|c| detect_complex_script(c as u32));
            if let (Some(p), Some(c)) = (prev_script, curr_script) {
                if p == c {
                    return false;
                }
            }
        }

        // Emoji / pictographic → letter boundary: a wide pictographic glyph
        // (e.g. 📄) abuts the next token, so the proportional-gap test below
        // would drop the inter-token space (`📄README` instead of `📄 README`).
        // Word boundaries are reader latitude (ISO 32000-1:2008 §9.10); keep the
        // space. The alphabetic-follower requirement excludes combined ZWJ/VS
        // emoji sequences (whose next char is a selector or another pictograph).
        if prev_tail.is_some_and(crate::extractors::text::is_pictographic)
            && curr_head.is_some_and(char::is_alphabetic)
        {
            return true;
        }

        // Calculate horizontal gap
        let prev_end_x = prev.bbox.x + prev.bbox.width;
        let gap = current.bbox.x - prev_end_x;

        // CJK script ↔ non-CJK boundary: pdftotext (and the GT it produces)
        // inserts a space wherever a CJK *script* glyph (ideograph, kana, or
        // hangul) meets a Latin/digit character on the same line, regardless
        // of how tightly the two were typeset. Without this, mixed-script
        // content like "神鹰集团" + "2015" collapses into one token
        // "神鹰集团2015", which never matches GT's separate "神鹰集团"
        // "2015" tokens (issue 484, pr-136).
        //
        // IMPORTANT: this MUST exclude fullwidth ASCII variants (U+FF01..FF5E
        // — ＜＞＝＠ etc.) and CJK Symbols and Punctuation (U+3000..303F) even
        // though they are technically "CJK characters". Those are *operator*
        // glyphs that sit inline with adjacent digits and Latin in CJK
        // technical documents — pdftotext keeps "60000≤Q＜80000"
        // "20＜μ≤30" as compound tokens (issue 484, issue-336). Forcing a
        // boundary space there destroys the compound and regresses Jaccard.
        let is_cjk_script = |c: char| {
            matches!(
                c as u32,
                0x3040..=0x309F      // Hiragana
                | 0x30A0..=0x30FF    // Katakana
                | 0x3400..=0x4DBF    // CJK Unified Ideographs Extension A
                | 0x4E00..=0x9FFF    // CJK Unified Ideographs
                | 0xAC00..=0xD7AF    // Hangul Syllables
                | 0x20000..=0x2A6DF  // CJK Unified Ideographs Extension B
                | 0xFF66..=0xFF9F    // Halfwidth Katakana
            )
        };
        let crosses_cjk_boundary = match (prev_tail, curr_head) {
            (Some(p), Some(c)) => is_cjk_script(p) != is_cjk_script(c),
            _ => false,
        };
        // ASCII punctuation hugs the preceding token in every script —
        // pdftotext's GT renders "する." with no space and "神鹰，2015"
        // with no space before the comma either. Suppress the boundary
        // forced-space when the transitioning glyph IS the punctuation;
        // the space-threshold path below still handles real gaps.
        let is_clause_punct = |c: char| {
            matches!(
                c,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}'
                // Indic danda / double danda (sentence terminators that hug the
                // preceding token like a Latin full stop). The danda lives in the
                // Devanagari block but is shared by Bengali, Gurmukhi, etc., so a
                // Bengali sentence + danda would otherwise read as a script
                // transition and take a geometric space ("প্রাণী ।").
                | '\u{0964}' | '\u{0965}'
                // Arabic comma / semicolon / question mark (RTL clause punctuation).
                | '\u{060C}' | '\u{061B}' | '\u{061F}'
            )
        };
        let punct_at_boundary = curr_head.is_some_and(is_clause_punct)
            || prev_tail.is_some_and(|c| matches!(c, '(' | '[' | '{'));
        // Hangul↔digit is NOT a word boundary: a Korean numeral hugs its
        // Sino-Korean counter ("1만년" = 10,000 years, "약 1만년"). Unlike a
        // Chinese ideograph meeting a Latin year ("神鹰集团" + "2015", which
        // pdftotext splits, issue 484), Korean keeps the digit and counter as
        // one token, so forcing a space here over-segments the eojeol.
        let is_hangul = |c: char| (0xAC00..=0xD7AF).contains(&(c as u32));
        let hangul_digit_boundary = match (prev_tail, curr_head) {
            (Some(p), Some(c)) => {
                (is_hangul(p) && c.is_ascii_digit()) || (p.is_ascii_digit() && is_hangul(c))
            }
            _ => false,
        };
        if crosses_cjk_boundary
            && !punct_at_boundary
            && !hangul_digit_boundary
            && gap > -0.5
            && gap < font_size * 5.0
        {
            return true;
        }

        // Space threshold: 0.15 × font size
        // Typical space width is ~0.25em, so 0.15em catches gaps > 60% of a space.
        // This aligns with the text extractor's font-aware threshold (~50% of space width).
        let space_threshold = font_size * 0.15;

        // Insert space if gap is significant. Previously the upper bound was
        // `gap < font_size * 5.0` on the rationale that very large gaps mean
        // "column boundary, no space needed" — but downstream the caller
        // concatenates the two spans together when this returns false, so
        // "column boundary" actually rendered as `3.80%4.41%` on wide rate
        // tables (issue 487 pr-138-example.pdf). Drop the upper bound so any
        // gap above the inter-glyph threshold gets at least a single space.
        //
        // Clause punctuation hugs the preceding word in Brahmic scripts. The
        // producer leaves a wide advance after a Bengali/Devanagari syllable
        // (matra/akhand positioning), so the geometric test would float a danda
        // ("প্রাণী ।") or a comma ("रोशनी ,") off as its own token. Scope this to
        // a *complex-script* previous glyph (or an Indic danda) so the universal
        // Latin/math/form paths — where the same suppression interacts badly with
        // the forward-gap line-break heuristic — stay byte-for-byte unchanged.
        {
            use crate::text::complex_script_detector::detect_complex_script;
            let prev_is_complex = prev_tail
                .and_then(|c| detect_complex_script(c as u32))
                .is_some();
            let curr_is_indic_punct =
                curr_head.is_some_and(|c| matches!(c, '\u{0964}' | '\u{0965}'));
            if curr_head.is_some_and(is_clause_punct) && (prev_is_complex || curr_is_indic_punct) {
                return false;
            }
        }
        gap > space_threshold
    }

    /// Stacked two-line column/table-header cell detector, applied ONLY on the
    /// structure-tree (tagged-content) assembly path — never the main flow.
    ///
    /// A tagged table can draw a header cell as two stacked rows ("Comparison"
    /// over "rate"). When the structure-tree assembler linearizes the cell's
    /// spans it sees them as consecutive, horizontally OVERLAPPING (negative
    /// gap) spans whose baseline drop stayed just under `same_line_threshold`,
    /// so it treats them as one line and — because the gap is negative —
    /// `should_insert_space` returns false and they fuse ("Comparisonrate").
    /// A negative gap combined with a genuine baseline shift is two stacked
    /// tokens, never intra-word kerning (which shares a baseline), so a space
    /// is warranted.
    ///
    /// This deliberately lives OUTSIDE `should_insert_space`: the main flow
    /// (untagged PDFs, e.g. LaTeX math) already routes backtracking
    /// baseline-shifted runs — a fraction's numerator over its denominator —
    /// through dedicated newline branches before the space decision, and adding
    /// this rule there fragments equations. Scoping it to the tagged path keeps
    /// those inputs byte-identical while fixing stacked header cells.
    fn stacked_cell_needs_space(prev: &TextSpan, current: &TextSpan) -> bool {
        let font_size = prev.font_size.max(current.font_size).max(1.0);
        let y_diff = (prev.bbox.y - current.bbox.y).abs();
        let gap = current.bbox.x - (prev.bbox.x + prev.bbox.width);
        // Under the caller's same-line band (else the caller line-breaks), a
        // real baseline shift (> 0.5 em) with horizontal overlap (negative gap)
        // is a stacked cell. Both sides must be alphanumeric word content, not
        // punctuation/symbol runs.
        gap < -0.5
            && y_diff > font_size * 0.5
            && prev
                .text
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric())
            && current
                .text
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric())
    }

    /// Detect a span whose text is `N.M` (all-digit groups around one dot) and whose
    /// bbox.width is >40% larger than char_widths imply. This pattern occurs in
    /// sailing-score / competition-table PDFs where two adjacent columns (e.g. Q8=1,
    /// F9=10) are stored as a single Tj text run "1.10" spanning both column cells.
    /// Reference ground truth tokenises them as separate words; we must split at the dot.
    pub(crate) fn is_column_spanning_decimal(span: &TextSpan) -> bool {
        let text = &span.text;
        let dot_pos = match text.find('.') {
            Some(p) if p > 0 && p < text.len() - 1 => p,
            _ => return false,
        };
        if text[dot_pos + 1..].contains('.') {
            return false;
        }
        if !text[..dot_pos].chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        if !text[dot_pos + 1..].chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        let char_count = text.chars().count();
        // Signal 1: sparse char_widths array. When the font's glyph
        // iteration produces fewer advance-width entries than there are
        // characters in the decoded string, the span was assembled from two
        // (or more) concatenated Tj runs whose widths come from different
        // points in the glyph table. This is the exact pattern issue 487
        // nougat_018 sailing-score grids hit: each score cell is emitted as
        // a single Tj like `1.10` with `char_widths=[w]` while the PDF
        // semantically means "1" followed by "10" in adjacent score
        // columns. bbox.width can still be tight here (the producer set
        // it to cover just the rendered glyph run), so the existing
        // bbox-inflation check below misses these. Catch them via the
        // sparse-cw signal directly.
        if !span.char_widths.is_empty() && span.char_widths.len() < char_count {
            return true;
        }
        let expected_width = if !span.char_widths.is_empty() {
            let cw_sum: f32 = span.char_widths.iter().sum();
            cw_sum * (char_count as f32 / span.char_widths.len() as f32)
        } else if span.font_size > 0.0 {
            // Digits are narrower than average; 0.50em per char is a safe
            // upper bound for all-digit strings (avoids the 0.60 fallback
            // producing false negatives on column-spanning sailing scores
            // when char_widths is empty, e.g. word_spans from extract_words).
            span.font_size * 0.50 * char_count as f32
        } else {
            return false;
        };
        // Use absolute gap (bbox_w - expected) rather than a ratio so that
        // 5-char spans like "12.11" (gap ≈ 1.1×fs) are caught along with
        // 4-char spans like "1.10" (gap ≈ 1.4×fs). 1.0×font_size is a safe
        // lower bound: normal text rarely has >1em of hidden whitespace.
        let gap = span.bbox.width - expected_width;
        span.font_size > 0.0 && gap > span.font_size * 1.0
    }

    /// When a CID font's glyph iteration produces fewer advance-width entries than
    /// `decode_text_to_unicode` produces unicode chars, `char_widths.len()` < char count.
    /// This indicates two concatenated text runs stored in one Tj operator (e.g. "Theorem1.7"
    /// where "Theorem" widths come from the font's glyph table and "1.7" doesn't have
    /// matching glyph entries). Return the byte offset at which to insert a space,
    /// or None if no split is appropriate.
    pub(crate) fn char_widths_boundary_split(span: &TextSpan) -> Option<usize> {
        let cw_len = span.char_widths.len();
        if cw_len == 0 {
            return None;
        }
        let char_count = span.text.chars().count();
        if cw_len >= char_count {
            return None;
        }
        // Find the byte offset of the (cw_len)-th character
        let (boundary_byte, boundary_char) = span.text.char_indices().nth(cw_len)?;
        let prev_char = span.text[..boundary_byte].chars().next_back()?;
        // Don't insert if either side is already a space
        if boundary_char == ' ' || prev_char == ' ' {
            return None;
        }
        // Non-ASCII chars at the boundary are encoding artifacts (e.g. Polish diacritics
        // in Latin-2 / CP1250 fonts producing one fewer char_width entry). Only split
        // when the boundary char is ASCII, indicating a genuine text-run concatenation.
        if !boundary_char.is_ascii() {
            return None;
        }
        // Split at letter→digit boundary (e.g. "Theorem1.7") or lower→upper ASCII
        // case boundary (e.g. "BigText" from concatenated CID runs "Big"+"Text").
        // Upper→lower transitions are excluded: a ligature spanning an upper→lower
        // boundary within a compound word (e.g. "officeMax" with "fl" ligature)
        // would otherwise produce a false split.
        if (prev_char.is_alphabetic() && boundary_char.is_ascii_digit())
            || (prev_char.is_ascii_lowercase() && boundary_char.is_ascii_uppercase())
        {
            Some(boundary_byte)
        } else {
            None
        }
    }

    /// Merge subscript and superscript spans into their base span.
    ///
    /// In math-heavy untagged PDFs, subscript glyphs (e.g. the "1" in "k₁") are
    /// stored as separate `TextSpan` entries at a slightly lower/higher baseline than
    /// the base character, and non-adjacent in reading order. The text assembly loop
    /// emits them as isolated tokens ("k … 1") rather than the expected word ("k1").
    ///
    /// A span is classified as a subscript/superscript when ALL of the following hold:
    ///  - 1–3 ASCII alphanumeric chars (digit or letter, no punctuation)
    ///  - font_size < 85 % of the page's maximum font size
    ///  - There exists a preceding "base" span whose right edge (x + width) is within
    ///    ±0.6 × sub_fs of the subscript's left edge (x-adjacent)
    ///  - The vertical offset between base and sub is in [8 %, 85 %] of base_fs
    ///    (distinguishes true sub/superscripts from same-line small caps)
    ///
    /// Matched subscript/superscript spans have their text appended to the base
    /// are removed from `spans`.
    fn merge_sub_superscript_spans(spans: &mut Vec<TextSpan>) {
        let n = spans.len();
        if n < 2 {
            return;
        }
        let max_fs = spans.iter().map(|s| s.font_size).fold(0f32, f32::max);
        if max_fs <= 0.0 {
            return;
        }

        // Item 5b (M4): an INDEX CLUSTER is a comma-joined run of digits that the
        // producer set as a single subscript/superscript — an F-statistic's
        // degrees of freedom (`4,176` in `F4,176`) or a multi-affiliation marker
        // (`1,2`). These exceed the 3-char limit and contain a comma, so the plain
        // sub-char gate rejected them, stranding `F`, `4`, `176` as separate
        // tokens. Recognised here so the comma cluster merges back into its base.
        let is_index_cluster = |t: &str| -> bool {
            t.chars().count() >= 3
                && t.contains(',')
                && t.chars().all(|c| c.is_ascii_digit() || c == ',')
                && !t.starts_with(',')
                && !t.ends_with(',')
        };

        // For each candidate sub/superscript span, record which base span to merge into.
        let mut to_merge: Vec<(usize, usize)> = Vec::new(); // (base_idx, sub_idx)
        let mut already_sub: std::collections::HashSet<usize> = std::collections::HashSet::new();

        for i in 0..n {
            let sub = &spans[i];
            // Char-count gate (not byte-count): U+00B2/B3/B9 are 2-byte
            // UTF-8 sequences and U+2070..U+209F are 3-byte, so the
            // earlier byte-length check would have dropped a legitimate
            // 3-digit Unicode subscript like "₁₂₃" (9 bytes).
            if sub.text.is_empty() || (sub.text.chars().count() > 3 && !is_index_cluster(&sub.text))
            {
                continue;
            }
            // Accept the raw ASCII the extractor produces AND the
            // already-substituted Unicode super/subscript codepoints
            // (apply_super_sub_script_substitutions runs upstream).
            // Without the U+00B2/B3/B9 + U+2070..U+209F gate, a
            // chemistry formula like "H₂O" would lose the subscript
            // span from this merge, leaving "H ₂ O" in the output.
            let is_sub_char = |c: char| {
                c.is_ascii_alphanumeric()
                    || matches!(c, '\u{00B2}' | '\u{00B3}' | '\u{00B9}')
                    || ('\u{2070}'..='\u{209F}').contains(&c)
            };
            // M4 (item 5c): a span the producer explicitly raised/lowered with the
            // Text Rise operator (ISO 32000-1 §9.3.7 `Ts`) is an authoritative
            // sub/superscript even when it is NOT shrunk and is not in the ASCII /
            // Unicode sub-glyph set (e.g. a math operator superscript). `text_rise`
            // is stored as the Ts/font-size ratio, so |ratio| ≥ 0.10 marks a real
            // shift. Such a span bypasses the charset and font-size gates below; the
            // x/y proximity gates in the base search still apply, so a genuinely
            // detached different-row marker is not over-merged.
            let ts_flagged = sub.text_rise.abs() >= 0.10;
            if !ts_flagged && !sub.text.chars().all(is_sub_char) && !is_index_cluster(&sub.text) {
                continue;
            }
            // Must be clearly smaller than the dominant font on this page (unless
            // the producer flagged it via Ts).
            if !ts_flagged && sub.font_size >= max_fs * 0.80 {
                continue;
            }
            let sub_fs = sub.font_size;
            let sub_x = sub.bbox.x;
            let sub_y = sub.bbox.y;

            // A purely NUMERIC sub-run (digits, optionally comma-joined) at a
            // base's advance edge is an inline super/subscript even when its
            // bbox shares the base's baseline. Some producers raise a glyph with
            // a small font but emit it on the SAME text-line baseline (the
            // visual rise lives in the glyph's own bbox, not the line's), so the
            // extractor records y_diff_abs ≈ 0. The 12 %-of-em vertical lower
            // bound (which screens out same-line small caps) would then strand
            // the marker — e.g. the isotope label `123` in `[123I]FP-CIT`, or an
            // author-affiliation marker `1,2`. Small caps are never bare digits,
            // so dropping the lower bound for numeric subs is safe; the smaller-
            // font, x-edge, valid-base, and upper-y gates still apply.
            let sub_is_numeric =
                sub.text.chars().all(|c| c.is_ascii_digit() || c == ',') && !ts_flagged;

            // Search backwards for the best-matching base span.
            let search_limit = 30.min(i);
            let mut best: Option<(usize, f32)> = None; // (idx, |x_dist|)

            for j in (i.saturating_sub(search_limit)..i).rev() {
                if already_sub.contains(&j) {
                    continue;
                }
                let base = &spans[j];
                // Base must be at least 25 % larger than the sub (sub_fs ≤ 0.80×base_fs),
                // UNLESS the producer flagged the sub via Ts (then it may be the same
                // size as its base — the rise itself, not the size, marks it).
                if !ts_flagged && base.font_size < sub_fs * 1.25 {
                    continue;
                }
                // Base span must be a valid subscript host:
                //   • 1-char bases (single math variable: k, γ, ρ, H, ∆, …)
                //   • 2-char bases that are NOT two lowercase-ASCII letters
                //     (accepts "Pr", "εp", "ρε" but rejects "of", "to")
                //   • longer bases ENDING in an acronym — a run of ≥2 trailing
                //     uppercase ASCII letters (e.g. a wide body span
                //     "…activation of VPAC", or "CA1"'s "CA"). Receptor/region
                //     names (VPAC, CA, PAC, GABA, NMDA, …) carry a subscript on
                //     their trailing acronym, but the producer emits the whole
                //     wrapped line as one span, so the ≤2-char gate stranded the
                //     subscript and the row-band sort glued it onto a later word
                //     ("…of VPAC receptors … pyramidal1"). The subscript text is
                //     appended to the base's END, which is exactly the acronym, so
                //     it reconstructs "VPAC1". The x-edge gate below still requires
                //     the sub to sit at the base's advance edge, and the trailing
                //     run being UPPERCASE keeps ordinary prose (which ends in a
                //     lowercase letter or punctuation) from ever matching.
                // Multi-char lowercase-only strings like "and", "let", "sup"
                // are English words or common operators; their adjacent digit
                // spans are handled by the assembly loop and char_widths_boundary_split.
                let chars: Vec<char> = base.text.chars().collect();
                let ends_in_acronym = || {
                    let trailing_upper = chars
                        .iter()
                        .rev()
                        .take_while(|c| c.is_ascii_uppercase())
                        .count();
                    trailing_upper >= 2
                };
                let is_valid_base = match chars.len() {
                    1 => true,
                    2 => chars.iter().any(|c| !c.is_ascii_lowercase()),
                    _ => ends_in_acronym(),
                };
                if !is_valid_base {
                    continue;
                }
                let base_right = base.bbox.x + base.bbox.width;
                let x_dist = sub_x - base_right;
                let y_diff_abs = (base.bbox.y - sub_y).abs();

                // Use em-relative x_dist thresholds.
                // Real sub/superscript glyphs land within ±[−0.1×base_fs, 0.25×base_fs]
                // of the base's advance edge; absolute bounds were wrong for non-12pt fonts.
                let base_fs = base.font_size.max(1.0);
                let x_lo = -0.1 * base_fs;
                let x_hi = 0.25 * base_fs;
                if x_dist < x_lo || x_dist > x_hi {
                    continue;
                }
                // Vertical offset must be in the sub/superscript range.
                // Lower bound 12 % of base_fs ensures same-line small caps are excluded.
                // Upper bound 75 % excludes large line-to-line y differences (e.g.
                // author affiliation numbers on a different baseline row).
                // Numeric subs (digits/commas) may sit on the base baseline, so
                // skip the small-caps lower bound for them; all other subs keep it.
                let y_lo = if sub_is_numeric {
                    0.0
                } else {
                    base.font_size * 0.12
                };
                if y_diff_abs < y_lo || y_diff_abs > base.font_size * 0.75 {
                    continue;
                }
                let score = x_dist.abs();
                if best.is_none() || score < best.unwrap().1 {
                    best = Some((j, score));
                }
            }

            if let Some((base_idx, _)) = best {
                to_merge.push((base_idx, i));
                already_sub.insert(i);
            }
        }

        if to_merge.is_empty() {
            return;
        }

        // Collect (base_idx, sub_idx, sub_text, sub_right_edge, sub_char_widths, sub_fs)
        // before mutating spans.
        let ops: Vec<(usize, usize, String, f32, Vec<f32>, f32)> = to_merge
            .iter()
            .map(|pair| {
                let (bi, si) = *pair;
                let sub = &spans[si];
                (
                    bi,
                    si,
                    sub.text.clone(),
                    sub.bbox.x + sub.bbox.width,
                    sub.char_widths.clone(),
                    sub.font_size,
                )
            })
            .collect();

        // Apply: append sub text to base; extend bbox and char_widths to cover the sub.
        //
        // Extending bbox: the assembly loop uses span widths for gap calculations — keeping
        // the original width would make the gap to the following span appear too large.
        //
        // Extending char_widths: char_widths_boundary_split fires whenever cw_len < char_count.
        // After merging sub text, char_count grows but cw_len stays the same, which would
        // cause the split to re-separate the merged token (e.g. "k1" → "k 1"). Adding
        // estimated widths for the sub characters prevents this.
        for (base_idx, _, sub_text, sub_right, sub_cw, sub_fs) in &ops {
            let base = &mut spans[*base_idx];
            base.text.push_str(sub_text);
            let base_right = base.bbox.x + base.bbox.width;
            if *sub_right > base_right {
                base.bbox.width = sub_right - base.bbox.x;
            }
            if !base.char_widths.is_empty() {
                let sub_char_count = sub_text.chars().count();
                if !sub_cw.is_empty() {
                    base.char_widths.extend_from_slice(sub_cw);
                } else {
                    // Estimate sub char widths at 0.50 em per character.
                    let w = sub_fs * 0.50;
                    for _ in 0..sub_char_count {
                        base.char_widths.push(w);
                    }
                }
            }
        }

        // Drop the merged sub/superscript spans in one pass.
        let to_remove: std::collections::HashSet<usize> =
            ops.iter().map(|(_, si, _, _, _, _)| *si).collect();
        let mut idx = 0usize;
        spans.retain(|_| {
            let keep = !to_remove.contains(&idx);
            idx += 1;
            keep
        });
    }

    /// Append span text to `out`, splitting merged runs for cleaner word tokenisation.
    /// Priority 0: spans whose text is entirely `\n`/`\r` are line-break signals.
    /// Priority 1: column-spanning decimal (nougat_018 sailing tables).
    /// Priority 2: char_widths boundary split (pdfa_004 CID-font merge artifacts).
    #[inline]
    pub(crate) fn push_span_text(out: &mut String, span: &TextSpan) {
        // A span whose entire text is one or more newline/CR characters is a
        // ToUnicode line-break signal. Treat it as a logical newline separator rather
        // than emitting the raw control characters verbatim as visible content.
        if !span.text.is_empty() && span.text.chars().all(|c| c == '\n' || c == '\r') {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            return;
        }
        if Self::is_column_spanning_decimal(span) {
            let dot = span.text.find('.').unwrap();
            Self::push_str_without_soft_hyphens(out, &span.text[..dot]);
            out.push(' ');
            Self::push_str_without_soft_hyphens(out, &span.text[dot + 1..]);
        } else if let Some(split) = Self::char_widths_boundary_split(span) {
            Self::push_str_without_soft_hyphens(out, &span.text[..split]);
            out.push(' ');
            Self::push_str_without_soft_hyphens(out, &span.text[split..]);
        } else {
            Self::push_str_without_soft_hyphens(out, &span.text);
        }
    }

    /// Append `s` to `out`, dropping U+00AD (SOFT HYPHEN) **only where it marks
    /// a hyphenation point**: between two alphabetic characters.
    ///
    /// §14.8.2.2.3 treats a soft hyphen as an incidental artifact of layout,
    /// which is what licenses removing it — but only where it is one. Annex D
    /// note 5 is explicit that it is not always: "The hyphen character is also
    /// encoded as 255 in WinAnsiEncoding. The meaning of this duplicate code
    /// shall be 'soft hyphen,' but it shall be **typographically the same as
    /// hyphen**." A producer using that code draws a visible hyphen, so
    /// removing it deletes a character the reader sees.
    ///
    /// Stripping unconditionally did exactly that. A part number `SS<shy>2541
    /// <shy>03<shy>M` became `SS254103M` and a date `2023<shy>06<shy>15`
    /// became `20230615`; both render with visible hyphens and poppler and
    /// MuPDF both keep them. It also fired on a 0xAD byte that was the low half
    /// of a GBK sequence, and on a maths font that maps U+00AD to a large
    /// parenthesis, deleting one side of the delimiter pair.
    ///
    /// Requiring a letter on both sides keeps every one of those and still
    /// removes the hyphenation marker in `ultrasonographi<shy>cally`, which is
    /// the case the rule exists for. A digit, a symbol, a space or a
    /// misdecoded byte on either side means this is not a word being
    /// hyphenated.
    ///
    /// One shape is exempt: a soft hyphen that *terminates* the fragment and
    /// directly follows a hyphen-minus. There the soft hyphen is the wrap
    /// marker and the `-` is part of the word — a typesetter breaking an
    /// already-hyphenated compound writes `Cross-<soft>` / `sectional`.
    /// Dropping the marker here leaves a bare `Cross-`, which the rejoiner
    /// downstream then reads as the wrap marker and removes, fusing the two
    /// halves into `Crosssectional`. Keeping it lets the rejoiner take its
    /// soft-hyphen branch, which strips the marker and preserves the hyphen;
    /// the marker cannot survive a join, and a fragment that is never joined
    /// keeps a character the page itself declares invisible.
    #[inline]
    /// Close soft-hyphen line wraps in assembled output.
    ///
    /// U+00AD marks a break offered *inside* a word (ISO 32000-1:2008
    /// §14.8.2.2.3), so wherever one survives with a letter on each side —
    /// with only the whitespace the line assembler inserted in between — the
    /// two halves are one word and the marker plus that whitespace go away.
    ///
    /// This has to happen on assembled text rather than per span: the span
    /// writer sees `"wonder\u{AD}"` and `"ful"` as separate fragments and
    /// cannot tell a mid-word wrap from a marker it must keep, and the space
    /// that stands in for the line break is added later still. A soft hyphen
    /// whose neighbours are not both letters is left alone — it is a glyph or
    /// a misdecoded byte, not hyphenation.
    /// Act on a soft-hyphen seam between `prev` and `span`, and report whether
    /// `span` has been consumed.
    ///
    /// `text` is the output assembled so far. On a wrap the marker and the
    /// span are both written here and the caller moves on; otherwise `text` is
    /// left ready for the caller's own cascade to append the span.
    fn apply_soft_hyphen_seam(text: &mut String, prev: &TextSpan, span: &TextSpan) -> bool {
        let marker_seam = text
            .strip_suffix('\u{00AD}')
            .is_some_and(|t| t.ends_with(char::is_alphabetic))
            && span.text.starts_with(char::is_alphabetic);
        if !marker_seam {
            return false;
        }
        let em = prev.font_size.max(span.font_size).max(6.0);
        let drop = prev.bbox.y - span.bbox.y;
        let seam_gap = span.bbox.x - (prev.bbox.x + prev.bbox.width);
        match Self::soft_hyphen_seam(em, drop, seam_gap) {
            SoftHyphenSeam::Close => {
                text.pop();
                Self::push_span_text(text, span);
                true
            }
            SoftHyphenSeam::Keep => {
                // The marker has to survive, so put a separator where the
                // assembler was about to put nothing.
                //
                // Downstream, `push_str_without_soft_hyphens` reads an empty
                // seam as proof that the two runs are contiguous glyphs and
                // drops the marker. On a re-ordered scan that inference is
                // false: the next run in reading order can begin 40 pt to the
                // *left* of where this one ended, and the string is adjacent
                // only because nothing was inserted. A space makes the seam
                // non-empty, which is the truth the geometry reports.
                text.push(' ');
                false
            }
            SoftHyphenSeam::Contiguous => {
                // Annex D Note 5 (`docs/spec/pdf.md`:41814): WinAnsi code 255
                // is a soft hyphen whose *meaning* is a discretionary break,
                // but which "shall be typographically the same as hyphen".
                // Such a marker is a painted glyph with a real advance, so
                // mid-line it is a character the page draws and joining across
                // it deletes one — `Campus<shy>Main` became `CampusMain` where
                // every reference extractor keeps the marker. A marker with no
                // advance was never drawn; that is a true break opportunity and
                // the existing rule closes it.
                if Self::soft_hyphen_was_painted(prev) {
                    let cut = text.len() - '\u{00AD}'.len_utf8();
                    text.truncate(cut);
                    Self::push_span_text(text, span);
                    text.insert(cut, '\u{00AD}');
                    return true;
                }
                false
            }
        }
    }

    /// Whether the soft hyphen ending `prev` was actually painted.
    ///
    /// `char_widths` holds per-character advances in user-space points and is
    /// only trustworthy when it matches the text length, which is the same
    /// condition `to_chars` applies before using it.
    fn soft_hyphen_was_painted(prev: &TextSpan) -> bool {
        prev.char_widths.len() == prev.text.chars().count()
            && prev.char_widths.last().is_some_and(|w| *w > 0.0)
    }

    /// Classify a soft-hyphen seam from the geometry either side of it.
    ///
    /// `em` is the larger of the two font sizes, `drop` the baseline fall from
    /// the previous run to this one, and `seam_gap` the horizontal distance
    /// from where the previous run ended to where this one starts (negative
    /// when the new run begins to the left).
    ///
    /// Measured over the 2008-document corpus: of 1272 seams with a letter
    /// either side of a marker, `Close` accepts 34 and every one is a genuine
    /// wrap (`admini-stration`, `усло-виях`, `gezamen-lijke`), while the
    /// scrambled scans' false joins (`con-the`, `con-and`, `locomo-she`,
    /// `im-by`, `Dur-per`) all fall to `Keep`. Real wraps sit at 1.08-1.40 em
    /// of baseline drop; the false ones at -0.29 to +0.59 em, which is OCR
    /// band jitter rather than a line advance.
    ///
    /// Length cannot separate the cases — the bad joins came from fragments of
    /// two to seven characters and a legitimate wrap (`modali-` + `ties`) is
    /// six — and neither can case, since the false continuations are lowercase
    /// too.
    fn soft_hyphen_seam(em: f32, drop: f32, seam_gap: f32) -> SoftHyphenSeam {
        if drop >= em * 0.6 && drop <= em * 1.6 && seam_gap < -em {
            return SoftHyphenSeam::Close;
        }
        // One baseline, and the next run starts where this one ended: the file
        // split a word across two runs and the marker sits at the split.
        if drop.abs() <= em * 0.35 && seam_gap > -em * 0.35 && seam_gap < em * 0.6 {
            return SoftHyphenSeam::Contiguous;
        }
        SoftHyphenSeam::Keep
    }

    fn join_soft_hyphen_wraps(s: &str) -> String {
        if !s.contains('\u{00AD}') {
            return s.to_string();
        }
        let mut out = String::with_capacity(s.len());
        let chars: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c != '\u{00AD}' || !out.chars().next_back().is_some_and(|p| p.is_alphabetic()) {
                out.push(c);
                i += 1;
                continue;
            }
            // Skip the whitespace standing in for the wrap: spaces and tabs,
            // and at most one newline, so a marker at a real line end still
            // closes but paragraph breaks are never swallowed.
            let mut j = i + 1;
            let mut newlines = 0;
            while j < chars.len() {
                match chars[j] {
                    ' ' | '\t' | '\r' => j += 1,
                    '\n' if newlines == 0 => {
                        newlines += 1;
                        j += 1;
                    }
                    _ => break,
                }
            }
            // Whether the halves belong together depends on what separates
            // them. Adjacent fragments are contiguous glyphs on one line, so
            // they are one word whatever the case. Once whitespace intervenes
            // it stands in for a line wrap, and only a **lowercase**
            // continuation is the rest of the broken word — an uppercase one
            // starts a new sentence, a heading, or the next column of a scan.
            // `TextPostProcessor::rejoin_hyphenated_words` has always drawn
            // the line here for the same reason; dropping the test glued
            // "pre" to "The" across a multi-column scan.
            // Only fragments that are genuinely contiguous. Once any
            // whitespace intervenes, whether the halves belong together is a
            // question about the page's geometry — is the continuation the next
            // line of the *same column*? — and that information is gone by the
            // time this runs on assembled text.
            //
            // Guessing from the characters alone is not good enough. A
            // lowercase continuation was the guess, and on a re-ordered scan
            // the fragment that follows a marker is lowercase but unrelated:
            // one page gained `conthe`, `conand`, `rewas`, `locomoshe`,
            // `sesper`, `Durper` and `introalone`, none of which it contains.
            // Length cannot separate the cases either — the bad joins came from
            // fragments of two to seven characters, and a legitimate wrap
            // ("modali-" + "ties") is six.
            //
            // v0.3.77 did not close these, and neither does MuPDF, pdfium,
            // poppler, pypdf or pdfminer: on the document above the previous
            // release agreed with pymupdf and pypdf exactly, and closing the
            // wrap moved us away from all three. So the conservative reading is
            // also the one the panel corroborates.
            // Never join here. The `adjacent` case this used to close is
            // precisely the one that CANNOT be a wrap: contiguous characters
            // with nothing between them sit on one line, so no break occurred
            // and Annex D Note 5 (`docs/spec/pdf.md`:41814) makes the marker a
            // painted hyphen. `Campus<shy>Main` became `CampusMain` here, and
            // v0.3.77 plus all five reference extractors keep it.
            //
            // A genuine wrap has whitespace between its halves, which the
            // adjacency test already excluded — so this branch never closed a
            // real wrap. Wraps are closed upstream, at the span seam, where the
            // geometry that identifies them still exists.
            let continues = false;
            if continues {
                i = j;
            } else {
                out.push(c);
                i += 1;
            }
        }
        out
    }

    fn push_str_without_soft_hyphens(out: &mut String, s: &str) {
        // Close a hyphenation point that straddles two fragments.
        //
        // A fragment-final soft hyphen is ambiguous on its own: it is either a
        // word split across two spans of the SAME line, where the halves must
        // join directly ("ultrasonographi" + "cally"), or the wrap marker at a
        // line end, which `TextPostProcessor::rejoin_hyphenated_words` needs in
        // order to rejoin the next line without a space. The fragment cannot
        // tell them apart, but the seam can: a line break or a space is pushed
        // into `out` between fragments, so a soft hyphen still sitting at the
        // end of `out` means the next fragment is directly adjacent to it.
        //
        // Deciding here keeps both cases right. Stripping it eagerly in the
        // loop below instead — which is what this used to do — silently
        // deleted the wrap marker, and a word broken across a line came back
        // as "wonder ful".
        if s.starts_with(char::is_alphabetic) {
            // Same rule as `join_soft_hyphen_wraps` below: once whitespace
            // separates the halves it stands in for a line wrap, and only a
            // lowercase continuation is the rest of the broken word.
            // Look back past any spaces the assembler inserted where the file
            // had a line break. A soft hyphen is by definition a break offered
            // *inside* a word (§14.8.2.2.3), so a space following one is
            // layout rather than a word boundary, and the halves still belong
            // together. A newline is left alone: line structure still exists
            // there, and `rejoin_hyphenated_words` decides whether the two
            // lines are one paragraph.
            // Nothing to do. This used to drop the marker whenever the two
            // fragments had nothing between them, which is the third and last
            // copy of a rule that cannot be expressed over characters:
            // `prin<shy>` + `from` is textually identical to `wonder<shy>` +
            // `ful`, and only the geometry tells them apart.
            //
            // The geometry-bearing caller decides now.
            // `apply_soft_hyphen_seam` pops the marker itself when the
            // baseline drop and the carriage return say a line wrapped, so by
            // the time a fragment reaches here every genuine wrap is already
            // closed and anything left is a hyphen the page drew.
        }

        if !s.contains('\u{00AD}') {
            out.push_str(s);
            return;
        }
        let keeps_wrap_marker = {
            let mut cs = s.chars().rev();
            cs.next() == Some('\u{00AD}') && cs.next() == Some('-')
        };
        let body = if keeps_wrap_marker {
            &s[..s.len() - '\u{00AD}'.len_utf8()]
        } else {
            s
        };
        // Every soft hyphen still in the body is kept: one *inside a single
        // span* is never a line
        // wrap: a span is one run drawn on one line, so no break occurs at
        // that point and the glyph was painted. Annex D Note 5
        // (`docs/spec/pdf.md`:41814) says WinAnsi code 255 "shall be
        // typographically the same as hyphen", so a painted one is a
        // character the page draws and dropping it deletes content --
        // `Campus<shy>Main` became `CampusMain`.
        //
        // Only a **seam** between two spans can be a wrap, and
        // `apply_soft_hyphen_seam` decides those from the geometry, which
        // is the only place the evidence exists.
        //
        // Measured over the 2008-document corpus: v0.3.77 kept 20 in-span
        // markers across 6 documents and this dropped every one of them.
        // poppler, MuPDF, pdfium, pypdf and pdfminer all keep them.
        out.push_str(body);
        if keeps_wrap_marker {
            out.push('\u{00AD}');
        }
    }

    /// #557a: append a span's text to the structure-tree assembly, reversing a
    /// PURE-RTL run (every non-space char is an Arabic/Hebrew letter, no Latin)
    /// from visual to logical order. The tagged/struct-tree path collapses each
    /// run to a single span and never reaches `reverse_rtl_visual_order_runs`,
    /// so visually-stored RTL (e.g. issue10301 Hebrew "גבא") otherwise leaked
    /// out reversed. A single-direction run's logical order is just its reverse,
    /// so no glyph geometry is needed for the pure-RTL case.
    fn push_span_text_bidi(out: &mut String, span: &TextSpan, rtl_run: bool) {
        use crate::text::rtl_detector::is_rtl_text;
        // A span whose glyphs were drawn right-to-left (logical storage — the
        // producer positioned each glyph individually at decreasing x, ISO
        // 32000-1 §14.8.2.3.3 method 1; detected by `detect_rtl_draw_direction`)
        // already carries its CHARACTERS in LOGICAL order. The visual→logical
        // character reversal below assumes VISUAL storage and would corrupt
        // them, so emit the text verbatim — the letters are already correct.
        // (Word ORDER within such a span is left as the reading-order sort
        // produced it: a producer may emit words logically or visually within
        // the same document, so a blanket word reversal would corrupt the
        // logical ones.) A visual string that has already been put into
        // reading order also has its first character at the right.
        if span.rtl_draw_logical || Self::has_rtl_origins(span) {
            Self::push_span_text(out, span);
            return;
        }
        let mut rtl = 0usize;
        let mut has_latin = false;
        for c in span.text.chars() {
            if c.is_whitespace() {
                continue;
            }
            if c.is_ascii_alphabetic() {
                has_latin = true;
                break;
            }
            if is_rtl_text(c as u32) {
                rtl += 1;
            }
        }
        if rtl >= 2 && !has_latin {
            let mut tmp = span.clone();
            // Strip producer-inserted SPACEs that fall *between two Arabic
            // letters* inside a single show string. ISO 32000-1 §14.8.2.3.3
            // states a reverse-order show string "shall not contain interior
            // SPACEs" — a word break is signalled by a SPACE at the string
            // boundary (here, a separate span), never inside it. Arabic is
            // cursive, so an interior space splits letters that the script
            // joins; it is never a word boundary in the pure-text
            // representation (§14.8.2.5). Restricted to Arabic (cursive): a
            // non-cursive script such as Hebrew can legitimately carry a
            // space-separated pair in one show string, so it is left alone.
            tmp.text =
                Self::reverse_rtl_keeping_marks(&Self::strip_interior_arabic_spaces(&span.text));
            Self::push_span_text(out, &tmp);
        } else if rtl_run && Self::is_reversible_rtl_neutral_span(&span.text) {
            // A neutral-only span (separator / terminator punctuation plus
            // spaces — no strong letters and no digits) embedded in a pure-RTL
            // run carries its glyphs in *visual* (content-stream draw) order.
            // Per UAX #9 the neutrals inherit the surrounding right-to-left
            // direction (rules N1/N2), so their logical order is the reverse of
            // the visual sequence: a visual "<space><comma>" drawn between two
            // Hebrew words becomes "<comma><space>", re-attaching the comma to
            // the preceding word. The pure-RTL words around it are reversed by
            // the branch above; without this the punctuation stayed stranded on
            // the wrong side of the inter-word space.
            let mut tmp = span.clone();
            tmp.text = span.text.chars().rev().collect();
            Self::push_span_text(out, &tmp);
        } else if rtl_run && Self::is_reversible_rtl_numeric_span(&span.text) {
            // A neutral+numeric span (e.g. a Hebrew-context " ,2009-" or " 600-")
            // embedded in a pure-RTL run carries its glyphs in *visual*
            // (content-stream draw) order. Reverse it to logical order while
            // keeping each digit run forward (UAX #9 rule L2): visual " ,2009-"
            // → logical "-2009, ", re-attaching the hyphen to the number and the
            // comma to the preceding word, without ever flipping 2009 → 9002.
            let mut tmp = span.clone();
            tmp.text = crate::text::bidi::reverse_rtl_keep_numbers(&span.text);
            Self::push_span_text(out, &tmp);
        } else {
            Self::push_span_text(out, span);
        }
    }

    /// Whether `text` is a neutral+numeric span eligible for number-preserving
    /// RTL visual→logical reversal in [`push_span_text_bidi`]: every non-space
    /// char is a [reorderable neutral](Self::is_rtl_reorderable_neutral), an
    /// ASCII hyphen-minus, or a digit (ASCII / Arabic-Indic U+0660–0669 /
    /// Extended Arabic-Indic U+06F0–06F9); it contains **exactly one** maximal
    /// digit run (so a date range `2009-2010` or an ORCID is never reversed),
    /// at least one movable neutral/hyphen, and the number-preserving reversal
    /// actually changes it (else the cheaper verbatim path is byte-identical).
    fn is_reversible_rtl_numeric_span(text: &str) -> bool {
        let is_digit = |c: char| {
            c.is_ascii_digit()
                || ('\u{0660}'..='\u{0669}').contains(&c)
                || ('\u{06F0}'..='\u{06F9}').contains(&c)
        };
        let mut has_movable = false;
        let mut digit_runs = 0usize;
        let mut in_digit = false;
        for c in text.chars() {
            if is_digit(c) {
                if !in_digit {
                    digit_runs += 1;
                    in_digit = true;
                }
                continue;
            }
            in_digit = false;
            if c.is_whitespace() {
                continue;
            }
            if c == '-' || Self::is_rtl_reorderable_neutral(c) {
                has_movable = true;
                continue;
            }
            return false; // strong letter, bracket, quote, etc. → not eligible
        }
        digit_runs == 1 && has_movable && crate::text::bidi::reverse_rtl_keep_numbers(text) != text
    }

    /// Remove ASCII SPACE (U+0020) characters that sit *between two Arabic
    /// letters* within a single show string — producer-inserted spurious
    /// spaces that split a cursive word (e.g. `قِ ل` inside `القِطّ`).
    ///
    /// Per ISO 32000-1 §14.8.2.3.3 a show string "shall not contain interior
    /// SPACEs"; a genuine word break is a SPACE at a string boundary (a
    /// separate span in this pipeline). Combining marks between the space and
    /// its neighbouring base letter are seen through, so a mark sitting next to
    /// the space does not hide the Arabic letter on that side. Leading and
    /// trailing spaces (real word-break candidates) and spaces flanked by
    /// anything other than two Arabic letters are preserved verbatim, so the
    /// fast path returns the input unchanged when there is nothing to strip.
    fn strip_interior_arabic_spaces(text: &str) -> String {
        use crate::text::rtl_detector::{is_arabic_letter, is_rtl_diacritic};
        if !text.contains(' ') {
            return text.to_string();
        }
        // First non-mark char in `it` is an Arabic letter? (marks are seen
        // through so a diacritic next to the space does not hide its base.)
        fn arabic_letter_past_marks<'a>(it: impl Iterator<Item = &'a char>) -> bool {
            for &c in it {
                if is_rtl_diacritic(c as u32) {
                    continue;
                }
                return is_arabic_letter(c as u32);
            }
            false
        }
        let chars: Vec<char> = text.chars().collect();
        // Interior spaces flanked by Arabic letters on both sides.
        let qualifying: Vec<usize> = (0..chars.len())
            .filter(|&i| {
                chars[i] == ' '
                    && arabic_letter_past_marks(chars[..i].iter().rev())
                    && arabic_letter_past_marks(chars[i + 1..].iter())
            })
            .collect();
        if qualifying.is_empty() {
            return text.to_string();
        }
        // SHATTER case (§14.8.2.3.3: a show-string must not contain interior
        // SPACEs). When a space sits between a MAJORITY of adjacent Arabic-letter
        // pairs, the producer exploded one cursive word into separate glyphs
        // (e.g. `فصيلة` drawn as `ة لي ص ف`); every interior space is spurious, so
        // strip them all. The density test (qualifying ≥ half the inter-letter
        // gaps) tells this apart from ordinary multi-word text, whose spaces are
        // sparse real word breaks (the right_to_left_01 class) — those stay.
        let arabic_letters = chars
            .iter()
            .filter(|&&c| is_arabic_letter(c as u32))
            .count();
        let gaps = arabic_letters.saturating_sub(1).max(1);
        if qualifying.len() >= 2 && qualifying.len() * 2 >= gaps {
            let drop: std::collections::HashSet<usize> = qualifying.iter().copied().collect();
            return chars
                .iter()
                .enumerate()
                .filter_map(|(i, &c)| (!drop.contains(&i)).then_some(c))
                .collect();
        }
        // Sparse case: a lone spurious cursive-join space. A span with several
        // sparse Arabic-flanked spaces is ordinary multi-word text whose spaces
        // are real word breaks — leave them intact.
        if qualifying.len() != 1 {
            return text.to_string();
        }
        let drop = qualifying[0];
        // Joining-type discriminator (§14.8.2.3.3). The cursive join already
        // breaks AFTER a right-joining-only letter (ا د ذ ر ز و …), so a space
        // there renders identically whether it is a genuine word break or a
        // producer artefact — the two are indistinguishable. Stripping it would
        // risk concatenating two real words (`دار اب` → `داراب`). Only a space
        // after a dual-joining letter unambiguously broke a join that should
        // not break, so restrict the strip to that case and keep the space when
        // the preceding base letter (seen past any combining marks) is
        // right-joining.
        let preceding_right_joining = chars[..drop]
            .iter()
            .rev()
            .find(|&&c| !is_rtl_diacritic(c as u32))
            .is_some_and(|&c| crate::text::rtl_detector::is_right_joining_arabic(c as u32));
        if preceding_right_joining {
            return text.to_string();
        }
        chars
            .iter()
            .enumerate()
            .filter_map(|(i, &c)| (i != drop).then_some(c))
            .collect()
    }

    /// Emit the inter-line newline(s) between two vertically separated spans in
    /// the struct-order assembler. A normal line gap maps to one to three
    /// newlines proportional to the vertical distance (`y_diff / line_height`,
    /// clamped) so multi-line paragraph spacing survives. When `single_break`
    /// is set — two consecutive cells of a tagged table on different rows — a
    /// single newline is emitted instead: table rows are stacked block rows,
    /// not free-leading paragraphs (ISO 32000-1 §14.8.4.3.4), and the geometric
    /// row pitch (~1.7× leading) would otherwise insert a spurious blank line
    /// between every row.
    fn push_line_breaks(
        text: &mut String,
        prev: &TextSpan,
        span: &TextSpan,
        y_diff: f32,
        single_break: bool,
    ) {
        if single_break {
            text.push('\n');
            return;
        }
        let font_size = prev.font_size.max(span.font_size).max(10.0);
        let line_height = font_size * 1.2;
        let num_breaks = (y_diff / line_height).round() as usize;
        for _ in 0..num_breaks.clamp(1, 3) {
            text.push('\n');
        }
    }

    /// Whether every span in this marked-content element is part of a *pure*
    /// right-to-left run: at least one Arabic/Hebrew letter is present and no
    /// Latin letter is. Mirrors the gating in [`order_mcid_spans`] (the branch
    /// that sorts pure-RTL spans right-to-left). Used to decide whether
    /// neutral-only punctuation spans inside the run must be reversed from
    /// visual to logical order by [`push_span_text_bidi`].
    fn mcid_run_is_pure_rtl(spans: &[crate::layout::TextSpan]) -> bool {
        use crate::text::rtl_detector::is_rtl_text;
        let has_rtl = spans
            .iter()
            .any(|s| s.text.chars().any(|c| is_rtl_text(c as u32)));
        let has_latin = spans
            .iter()
            .any(|s| s.text.chars().any(|c| c.is_ascii_alphabetic()));
        has_rtl && !has_latin
    }

    /// Is `c` a direction-neutral punctuation mark whose order inside an RTL
    /// run is a pure transposition — safe to reverse with the surrounding RTL
    /// neutrals? Restricted to separators and terminators (comma, full stop,
    /// semicolon, colon, exclamation, question, and their Arabic/Hebrew
    /// equivalents). Deliberately excludes paired brackets and quotation marks
    /// (which need UAX #9 L4 mirroring, handled elsewhere), digits, and any
    /// character that anchors an embedded left-to-right sub-run.
    fn is_rtl_reorderable_neutral(c: char) -> bool {
        matches!(
            c,
            ',' | '.' | ';' | ':' | '!' | '?'
                | '\u{05BE}' // Hebrew maqaf
                | '\u{05C3}' // Hebrew sof pasuq
                | '\u{060C}' // Arabic comma
                | '\u{061B}' // Arabic semicolon
                | '\u{061F}' // Arabic question mark
                | '\u{06D4}' // Arabic full stop
        )
    }

    /// Whether `text` is a neutral-only span eligible for the RTL visual→logical
    /// reversal in [`push_span_text_bidi`]: every character is whitespace or a
    /// [reorderable neutral](Self::is_rtl_reorderable_neutral), it contains at
    /// least one such punctuation mark, and it is at least two characters long
    /// (so there is an order to fix). A lone punctuation glyph or a bare space
    /// run reverses to itself and is left untouched.
    fn is_reversible_rtl_neutral_span(text: &str) -> bool {
        let mut has_punct = false;
        let mut count = 0usize;
        for c in text.chars() {
            count += 1;
            if c.is_whitespace() {
                continue;
            }
            if Self::is_rtl_reorderable_neutral(c) {
                has_punct = true;
                continue;
            }
            return false; // letter, digit, bracket, quote, or other → not eligible
        }
        has_punct && count >= 2
    }

    /// Reverse a pure-RTL run from visual to logical order while keeping each
    /// Arabic/Hebrew combining mark attached to its base letter.
    ///
    /// A naive `chars().rev()` reverses by Unicode scalar value, so a base
    /// letter's diacritics (which follow it in logical order — kasra/shadda
    /// U+0650/U+0651, Hebrew points U+05B0..) jump *in front* of the base and
    /// float off as standalone marks. Grouping each base char with the
    /// combining marks that trail it, then reversing the group order (each
    /// group's internal order preserved), keeps marks bound to their base.
    fn reverse_rtl_keeping_marks(text: &str) -> String {
        // A run assembled from separate glyphs can reach this pass
        // without a buffer-level verdict. UAX #9 L2 keeps numbers and
        // the separators between their digits in forward order.
        if text.chars().any(char::is_numeric) {
            return crate::text::bidi::logical_run(text, &[]);
        }
        // Keep this earlier, span-only operation for runs with no
        // geometric verdict. Mixed runs are resolved by the extractor.
        let mut out = String::with_capacity(text.len());
        let mut end = text.len();
        for (i, c) in text.char_indices().rev() {
            if i == 0 || !crate::text::rtl_detector::is_rtl_diacritic(c as u32) {
                out.push_str(&text[i..end]);
                end = i;
            }
        }
        out
    }

    /// Parse font size from a /DA (Default Appearance) string.
    ///
    /// DA strings follow the format: `"/FontName size Tf ..."` (e.g., `"/Helv 12 Tf 0 g"`).
    /// Returns the font size preceding the `Tf` operator, or a default of 10.0 if not found.
    pub(crate) fn parse_font_size_from_da(da: &str) -> f32 {
        let tokens: Vec<&str> = da.split_whitespace().collect();
        for i in 0..tokens.len() {
            if tokens[i] == "Tf" && i > 0 {
                if let Ok(size) = tokens[i - 1].parse::<f32>() {
                    if size > 0.0 {
                        return size;
                    }
                }
            }
        }
        10.0 // default
    }

    /// Extract widget annotation values as TextSpans positioned at their /Rect locations.
    ///
    /// Converts each widget annotation's field value into a `TextSpan` with the annotation's
    /// bounding box. These spans merge naturally with content stream spans and get positioned
    /// correctly by existing layout algorithms.
    /// Widget annotation spans in the same frame as the caller's page spans.
    ///
    /// A widget's `/Rect` is page-space (ISO 32000-1:2008 §12.5.2), so on a page
    /// whose spans were mapped into a rotated reading frame the two are not
    /// comparable: appending unmapped widget spans to mapped page spans puts
    /// two coordinate frames in one vector, and the field value sorts into a
    /// position belonging to some other field.
    fn widget_spans_in_frame(
        &self,
        page_index: usize,
        frame: Option<ReadingFrame>,
    ) -> Vec<TextSpan> {
        let mut spans = self.extract_widget_spans(page_index);
        if let Some(f) = frame {
            for s in &mut spans {
                f.map_span_origin(s);
            }
        }
        spans
    }

    /// Append widget spans while skipping any widget whose text duplicates text
    /// already painted by the page content stream inside the same widget `/Rect`
    /// (e.g. pdflatex/Acrobat pushbuttons whose caption is both drawn in the page
    /// stream and stored in `/MK /CA` or `/AP /N`).
    fn append_dedup_widget_spans(spans: &mut Vec<TextSpan>, widget_spans: Vec<TextSpan>) {
        if widget_spans.is_empty() {
            return;
        }
        let norm = |s: &str| -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") };
        let base_len = spans.len();
        for w in widget_spans {
            let w_norm = norm(&w.text);
            if w_norm.is_empty() {
                continue;
            }
            let wx0 = w.bbox.x - 2.0;
            let wx1 = w.bbox.x + w.bbox.width + 2.0;
            let wy0 = w.bbox.y - 2.0;
            let wy1 = w.bbox.y + w.bbox.height + 2.0;
            let mut overlapping: Vec<&TextSpan> = spans[..base_len]
                .iter()
                .filter(|s| {
                    !s.text.trim().is_empty()
                        && s.bbox.x < wx1
                        && s.bbox.x + s.bbox.width > wx0
                        && s.bbox.y < wy1
                        && s.bbox.y + s.bbox.height > wy0
                })
                .collect();
            let already_painted = overlapping.iter().any(|s| norm(&s.text) == w_norm)
                || (overlapping.len() >= 2 && {
                    overlapping.sort_by(|a, b| crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x));
                    let parts: Vec<&str> = overlapping
                        .iter()
                        .map(|s| s.text.trim())
                        .filter(|t| !t.is_empty())
                        .collect();
                    norm(&parts.join(" ")) == w_norm || norm(&parts.join("")) == w_norm
                });
            if !already_painted {
                spans.push(w);
            }
        }
    }

    /// Returns true when an annotation or widget dictionary is hidden via its
    /// `/F` flags (ISO 32000-1 §12.5.3: Invisible 0x1, Hidden 0x2, NoView 0x20,
    /// direct or indirect) or its `/OC` optional-content entry (§12.5.2).
    /// Fails closed if an indirect `/F` reference cannot be resolved.
    pub(crate) fn annotation_is_hidden(
        &self,
        dict: &std::collections::HashMap<String, Object>,
    ) -> bool {
        if let Some(f_obj) = dict.get("F") {
            match self.deref_object(f_obj) {
                Some(Object::Integer(f)) if f & (0x1 | 0x2 | 0x20) != 0 => return true,
                None => return true,
                _ => {}
            }
        }
        if let Some(oc) = dict.get("OC") {
            if crate::optional_content::annotation_is_excluded(oc, self, self.default_off()) {
                return true;
            }
        }
        false
    }

    fn extract_widget_spans(&self, page_index: usize) -> Vec<TextSpan> {
        use crate::extractors::forms::field_flags;
        use crate::geometry::Rect;

        let page_obj = match self.page(page_index) {
            Ok(o) => o,
            Err(_) => return Vec::new(),
        };
        let page_dict = match page_obj.as_dict() {
            Some(d) => d,
            None => return Vec::new(),
        };

        // Get /Annots array (may be direct or indirect)
        let annots_arr = match page_dict.get("Annots") {
            Some(Object::Array(arr)) => arr.clone(),
            Some(Object::Reference(r)) => match self.load_object(*r) {
                Ok(Object::Array(arr)) => arr,
                _ => return Vec::new(),
            },
            _ => return Vec::new(),
        };

        let mut spans = Vec::new();
        let base_sequence = 1_000_000; // high sequence number so widget spans sort after content spans at same Y

        for (idx, annot_obj) in annots_arr.iter().enumerate() {
            let annot_ref = match annot_obj {
                Object::Reference(r) => *r,
                _ => continue,
            };
            let dict = match self.load_object(annot_ref) {
                Ok(obj) => match obj.as_dict() {
                    Some(d) => d.clone(),
                    None => continue,
                },
                Err(_) => continue,
            };

            // Only process Widget annotations
            let subtype = match dict.get("Subtype").and_then(|s| s.as_name()) {
                Some(s) => s.to_string(),
                None => continue,
            };
            if !subtype.eq_ignore_ascii_case("widget") {
                continue;
            }

            // Check /F flags (direct or indirect) and /OC optional-content visibility.
            if self.annotation_is_hidden(&dict) {
                continue;
            }

            // Parse /Rect [x1, y1, x2, y2] → Rect { x, y, width, height }
            let rect = match dict.get("Rect") {
                Some(Object::Array(arr)) if arr.len() == 4 => {
                    let mut coords = [0.0f32; 4];
                    let mut ok = true;
                    for (i, item) in arr.iter().enumerate() {
                        match item {
                            Object::Integer(n) => coords[i] = *n as f32,
                            Object::Real(f) => coords[i] = *f as f32,
                            _ => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if !ok {
                        continue;
                    }
                    let x = coords[0].min(coords[2]);
                    let y = coords[1].min(coords[3]);
                    let w = (coords[2] - coords[0]).abs();
                    let h = (coords[3] - coords[1]).abs();
                    if w < 0.1 || h < 0.1 {
                        continue;
                    } // skip zero-area rects
                    Rect::new(x, y, w, h)
                }
                Some(Object::Reference(r)) => match self.load_object(*r) {
                    Ok(Object::Array(arr)) if arr.len() == 4 => {
                        let mut coords = [0.0f32; 4];
                        let mut ok = true;
                        for (i, item) in arr.iter().enumerate() {
                            match item {
                                Object::Integer(n) => coords[i] = *n as f32,
                                Object::Real(f) => coords[i] = *f as f32,
                                _ => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        if !ok {
                            continue;
                        }
                        let x = coords[0].min(coords[2]);
                        let y = coords[1].min(coords[3]);
                        let w = (coords[2] - coords[0]).abs();
                        let h = (coords[3] - coords[1]).abs();
                        if w < 0.1 || h < 0.1 {
                            continue;
                        }
                        Rect::new(x, y, w, h)
                    }
                    _ => continue,
                },
                _ => continue,
            };

            // Get field type via /FT (with parent-chain inheritance)
            let ft = dict
                .get("FT")
                .and_then(|o| o.as_name())
                .map(|s| s.to_string())
                .or_else(|| self.resolve_inherited_ft(&dict));

            // Get field flags /Ff (with parent-chain inheritance)
            let ff = dict
                .get("Ff")
                .and_then(|o| match o {
                    Object::Integer(i) => Some(*i as u32),
                    _ => None,
                })
                .or_else(|| self.resolve_inherited_ff(&dict));
            let ff = ff.unwrap_or(0);

            // Text from an appearance stream is painted; every other value
            // is a text string of the file.
            let mut painted = false;
            // Determine display text based on field type
            let display_text = match ft.as_deref() {
                Some("Tx") => {
                    // Text field: use /V string value
                    if ff & field_flags::PASSWORD != 0 {
                        // Password field: render as asterisks
                        Some("********".to_string())
                    } else {
                        let value = Self::parse_string_value_static(dict.get("V"))
                            .or_else(|| self.resolve_inherited_field_value(&dict));
                        match value {
                            Some(v) if !v.trim().is_empty() => {
                                // Bound the value to the widget's visual
                                // capacity. Multi-line text-area fields
                                // can hold scrollable content far larger
                                // than the bbox visually renders; per
                                // spec §12.7.4.3 `/V` is the field's
                                // data, but `extract_text` semantics
                                // target what would be visible on the
                                // page. Truncate keeps the rendered
                                // portion and drops the overflow.
                                Some(Self::truncate_to_widget_capacity(
                                    v.trim().to_string(),
                                    &rect,
                                ))
                            }
                            _ => {
                                // Fallback: try AP stream text. Truncate
                                // to bbox capacity — some PDFs reuse a
                                // single Form XObject for many widgets'
                                // `/AP /N`, pointing every widget's
                                // appearance at the page-background
                                // content; without the cap each widget
                                // would extract that content once.
                                painted = true;
                                self.extract_text_from_ap_stream(page_index, &dict)
                                    .and_then(|t| {
                                        let t = t.trim().to_string();
                                        if t.is_empty() {
                                            return None;
                                        }
                                        Some(Self::truncate_to_widget_capacity(t, &rect))
                                    })
                            }
                        }
                    }
                }
                Some("Btn") => {
                    if ff & field_flags::PUSH_BUTTON != 0 {
                        // Push button: caption is in /MK /CA per PDF Spec
                        // ISO 32000-1:2008 §12.5.6.19 (Appearance Characteristics
                        // Dictionary). Extracting it lets screen readers
                        // text-extraction consumers see the button label.
                        dict.get("MK")
                            .and_then(|mk| mk.as_dict())
                            .and_then(|mk| Self::parse_string_value_static(mk.get("CA")))
                            .and_then(|s| {
                                let t = s.trim().to_string();
                                if t.is_empty() {
                                    None
                                } else {
                                    Some(t)
                                }
                            })
                    } else {
                        // Checkbox or radio button
                        let value = Self::parse_string_value_static(dict.get("V"))
                            .or_else(|| self.resolve_inherited_field_value(&dict));
                        let is_checked = match &value {
                            Some(v) => {
                                let v_lower = v.to_ascii_lowercase();
                                v_lower != "off" && !v_lower.is_empty()
                            }
                            None => false,
                        };
                        if is_checked {
                            // A checked box is meaningful state worth surfacing.
                            Some("[x]".to_string())
                        } else {
                            // An UNCHECKED box carries no text. Emitting "[ ]"
                            // here injected noise that pdftotext/PyMuPDF never
                            // produce — the dominant cause of pdf_oxide being
                            // the sole outlier on AcroForm-heavy PDFs in the
                            // cross-corpus sweep (CORPUS-1). Emit nothing.
                            None
                        }
                    }
                }
                Some("Ch") => {
                    // Choice field (ISO 32000-1 §12.7.4.4 Table 231): resolve
                    // /Opt [export, display] pairs (with /Parent inheritance) so
                    // selected /V export values emit the user-visible display
                    // label rather than an internal export code. Fall back to
                    // /I selected indices when /V is absent.
                    self.extract_choice_display_text(&dict)
                }
                Some("Sig") => {
                    // Signature field: skip (no user-visible text)
                    None
                }
                _ => {
                    // Unknown field type: try /V as text
                    Self::parse_string_value_static(dict.get("V"))
                        .or_else(|| self.resolve_inherited_field_value(&dict))
                        .and_then(|v| {
                            let t = v.trim().to_string();
                            if t.is_empty() {
                                None
                            } else {
                                Some(t)
                            }
                        })
                }
            };

            let text = match display_text {
                Some(t) if !t.is_empty() => t,
                _ => {
                    // CORPUS-5: a widget with no extractable /V value (notably a
                    // signature field, /FT /Sig) often carries its VISIBLE text
                    // in the /AP/N appearance stream (e.g. "Firmato
                    // elettronicamente da ..."). pdftotext / PyMuPDF surface it;
                    // fall back to the appearance stream so it isn't dropped.
                    // Fields that DO yield a /V value take the arm above, so this
                    // never double-extracts.
                    painted = true;
                    match self.extract_text_from_ap_stream(page_index, &dict) {
                        Some(ap) if !ap.trim().is_empty() => ap.trim().to_string(),
                        _ => continue,
                    }
                }
            };

            // Parse font size from /DA string
            let font_size = {
                let da = dict
                    .get("DA")
                    .and_then(|o| match o {
                        Object::String(s) => Some(Self::decode_pdf_text_string(s)),
                        _ => None,
                    })
                    .or_else(|| self.resolve_inherited_da(&dict));

                match da {
                    Some(da_str) => {
                        let size = Self::parse_font_size_from_da(&da_str);
                        if size <= 0.0 {
                            // Auto-size: estimate from rect height
                            (rect.height * 0.7).clamp(6.0, 24.0)
                        } else {
                            size
                        }
                    }
                    None => {
                        // No DA at all: estimate from rect height
                        (rect.height * 0.7).clamp(6.0, 24.0)
                    }
                }
            };
            // A text string of the file is stored in reading order (§7.9.2.2).
            let rtl_draw_logical = !painted && text.chars().any(crate::text::bidi::rtl_letter);

            spans.push(TextSpan {
                provenance: None,
                artifact_type: None,
                text,
                bbox: rect,
                font_name: String::new(),
                font_size,
                font_weight: crate::layout::text_block::FontWeight::Normal,
                is_italic: false,
                is_monospace: false,
                color: crate::layout::text_block::Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                },
                mcid: None,
                mcid_scope: None,
                sequence: base_sequence + idx,
                split_boundary_before: false,
                offset_semantic: false,
                char_spacing: 0.0,
                word_spacing: 0.0,
                horizontal_scaling: 100.0,
                primary_detected: false,
                char_widths: vec![],
                char_x_offsets: Vec::new(),
                heading_level: None,
                rotation_degrees: 0.0,
                wmode: 0,
                text_rise: 0.0,
                rtl_draw_logical,
                rtl_keep_order: false,
                mirrored: false,
                page_rotation_applied: 0,
                is_invisible: false,
            });
        }

        spans
    }

    /// Build TextSpan objects from the /Contents field of content-bearing annotations.
    ///
    /// Sticky note (/Subtype/Text), FreeText, Stamp, and markup annotations carry
    /// human-readable text in their /Contents field. Widget annotations are already
    /// handled by `extract_widget_spans`; Popup annotations hold no independent
    /// content (their text belongs to the parent annotation).
    fn annotation_content_spans(&self, page_index: usize) -> Vec<TextSpan> {
        use crate::geometry::Rect;

        let page_obj = match self.page(page_index) {
            Ok(o) => o,
            Err(_) => return Vec::new(),
        };
        let page_dict = match page_obj.as_dict() {
            Some(d) => d,
            None => return Vec::new(),
        };

        let annots_arr = match page_dict.get("Annots") {
            Some(Object::Array(arr)) => arr.clone(),
            Some(Object::Reference(r)) => match self.load_object(*r) {
                Ok(Object::Array(arr)) => arr,
                _ => return Vec::new(),
            },
            _ => return Vec::new(),
        };

        let mut spans: Vec<TextSpan> = Vec::new();
        let base_sequence = 2_000_000usize; // sort after widget spans

        for (idx, annot_obj) in annots_arr.iter().enumerate() {
            let Some(annot) = self.deref_object(annot_obj) else {
                continue;
            };
            let Some(dict) = annot.as_dict().cloned() else {
                continue;
            };

            let subtype = match dict.get("Subtype").and_then(|s| s.as_name()) {
                Some(s) => s.to_string(),
                None => continue,
            };
            let subtype_lc = subtype.to_ascii_lowercase();

            // Skip Widget (handled by extract_widget_spans) and Popup (no independent content).
            if subtype_lc == "widget" || subtype_lc == "popup" {
                continue;
            }

            // Skip invisible / hidden / NoView annotations and hidden /OC layers.
            if self.annotation_is_hidden(&dict) {
                continue;
            }

            // Only FreeText and Stamp have /Contents representing visible page text.
            // Text (sticky-note) /Contents is reviewer comment text shown in a pop-up
            // window, not rendered on the page — exclude it to avoid injecting popup
            // notes into the body text stream.
            // For FreeText/Stamp: try /Contents first; fall back to AP stream so that
            // Stamp annotations with empty /Contents but a rendered AP stream are included.
            let is_visible = matches!(subtype_lc.as_str(), "freetext" | "stamp");
            if !is_visible {
                continue;
            }

            let (text, from_string) = {
                let from_contents = if let Some(Object::String(s)) = dict.get("Contents") {
                    let decoded = Self::decode_pdf_text_string(s).trim().to_string();
                    if decoded.is_empty() {
                        None
                    } else {
                        Some(decoded)
                    }
                } else {
                    None
                };
                if let Some(t) = from_contents {
                    (t, true)
                } else {
                    match self.extract_text_from_ap_stream(page_index, &dict) {
                        Some(ap_text) if !ap_text.trim().is_empty() => {
                            (ap_text.trim().to_string(), false)
                        }
                        _ => continue,
                    }
                }
            };
            // A text string of the file is stored in reading order (§7.9.2.2);
            // only painted glyphs can be in visual order.
            let rtl_draw_logical = from_string && text.chars().any(crate::text::bidi::rtl_letter);

            // Use /Rect as the annotation's bounding box.
            // /Rect may be a direct array or an indirect reference to an array.
            let rect_obj = match dict.get("Rect") {
                Some(Object::Reference(r)) => match self.load_object(*r) {
                    Ok(o) => o,
                    Err(_) => continue,
                },
                Some(o) => o.clone(),
                None => continue,
            };
            let rect = match rect_obj.as_array() {
                Some(arr) if arr.len() == 4 => {
                    let mut coords = [0.0f32; 4];
                    let mut ok = true;
                    for (i, item) in arr.iter().enumerate() {
                        match item {
                            Object::Integer(n) => coords[i] = *n as f32,
                            Object::Real(f) => coords[i] = *f as f32,
                            _ => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if !ok {
                        continue;
                    }
                    let x = coords[0].min(coords[2]);
                    let y = coords[1].min(coords[3]);
                    let w = (coords[2] - coords[0]).abs();
                    let h = (coords[3] - coords[1]).abs();
                    Rect {
                        x,
                        y,
                        width: w.max(1.0),
                        height: h.max(1.0),
                    }
                }
                _ => continue,
            };

            spans.push(TextSpan {
                provenance: None,
                artifact_type: None,
                text,
                bbox: rect,
                font_name: String::new(),
                font_size: 12.0,
                font_weight: crate::layout::text_block::FontWeight::Normal,
                is_italic: false,
                is_monospace: false,
                color: crate::layout::text_block::Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                },
                mcid: None,
                mcid_scope: None,
                sequence: base_sequence + idx,
                split_boundary_before: false,
                offset_semantic: false,
                char_spacing: 0.0,
                word_spacing: 0.0,
                horizontal_scaling: 100.0,
                primary_detected: false,
                char_widths: vec![],
                char_x_offsets: Vec::new(),
                heading_level: None,
                rotation_degrees: 0.0,
                wmode: 0,
                text_rise: 0.0,
                rtl_draw_logical,
                rtl_keep_order: false,
                mirrored: false,
                page_rotation_applied: 0,
                is_invisible: false,
            });
        }

        spans
    }

    /// Walk /Parent chain to find inherited /Ff (field flags) value.
    fn resolve_inherited_ff(
        &self,
        dict: &std::collections::HashMap<String, Object>,
    ) -> Option<u32> {
        let mut parent_ref = match dict.get("Parent") {
            Some(Object::Reference(r)) => Some(*r),
            _ => return None,
        };
        let mut depth = 0;
        while let Some(pref) = parent_ref {
            if depth >= 10 {
                break;
            }
            depth += 1;
            if let Ok(parent_obj) = self.load_object(pref) {
                if let Some(parent_dict) = parent_obj.as_dict() {
                    if let Some(Object::Integer(ff)) = parent_dict.get("Ff") {
                        return Some(*ff as u32);
                    }
                    parent_ref = match parent_dict.get("Parent") {
                        Some(Object::Reference(r)) => Some(*r),
                        _ => None,
                    };
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        None
    }

    /// Walk /Parent chain (and AcroForm) to find inherited /DA (Default Appearance) string.
    pub(crate) fn resolve_inherited_da(
        &self,
        dict: &std::collections::HashMap<String, Object>,
    ) -> Option<String> {
        // First check parent chain
        let mut parent_ref = match dict.get("Parent") {
            Some(Object::Reference(r)) => Some(*r),
            _ => None,
        };
        let mut depth = 0;
        while let Some(pref) = parent_ref {
            if depth >= 10 {
                break;
            }
            depth += 1;
            if let Ok(parent_obj) = self.load_object(pref) {
                if let Some(parent_dict) = parent_obj.as_dict() {
                    if let Some(Object::String(da)) = parent_dict.get("DA") {
                        return Some(Self::decode_pdf_text_string(da));
                    }
                    parent_ref = match parent_dict.get("Parent") {
                        Some(Object::Reference(r)) => Some(*r),
                        _ => None,
                    };
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        // Fall back to AcroForm-level /DA
        if let Some(trailer_dict) = self.trailer.as_dict() {
            if let Some(root_ref) = trailer_dict.get("Root").and_then(|o| o.as_reference()) {
                if let Ok(root_obj) = self.load_object(root_ref) {
                    if let Some(root_dict) = root_obj.as_dict() {
                        let acroform = match root_dict.get("AcroForm") {
                            Some(Object::Reference(r)) => self.load_object(*r).ok(),
                            Some(obj) => Some(obj.clone()),
                            None => None,
                        };
                        if let Some(acroform_obj) = acroform {
                            if let Some(af_dict) = acroform_obj.as_dict() {
                                if let Some(Object::String(da)) = af_dict.get("DA") {
                                    return Some(Self::decode_pdf_text_string(da));
                                }
                            }
                        }
                    }
                }
            }
        }

        None
    }

    /// Append text from non-widget annotations on a page.
    ///
    /// Extracts text from FreeText annotations (text box contents), Stamp annotations
    /// (appearance stream text), and other non-widget annotation types.
    /// Widget annotations are handled separately via `extract_widget_spans()`.
    /// Skips hidden and invisible annotations per PDF spec flags.
    fn append_non_widget_annotation_text(&self, page_index: usize, text: &mut String) {
        // Lightweight annotation text extraction — avoids full get_annotations() overhead.
        // Only reads /Subtype, /V, /Contents, /F, and /Parent (for field value inheritance).
        // Uses get_page() which is cached after first access.
        let page_obj = match self.page(page_index) {
            Ok(o) => o,
            Err(_) => return,
        };
        let page_dict = match page_obj.as_dict() {
            Some(d) => d,
            None => return,
        };

        // Get /Annots array (may be direct or indirect)
        let annots_arr = match page_dict.get("Annots") {
            Some(Object::Array(arr)) => arr.clone(),
            Some(Object::Reference(r)) => match self.load_object(*r) {
                Ok(Object::Array(arr)) => arr,
                _ => return,
            },
            _ => return, // No annotations on this page
        };

        let mut annot_texts: Vec<String> = Vec::new();

        for annot_obj in &annots_arr {
            let len_before_annot = annot_texts.len();
            let annot_ref = match annot_obj {
                Object::Reference(r) => *r,
                _ => continue,
            };
            let dict = match self.load_object(annot_ref) {
                Ok(obj) => match obj.as_dict() {
                    Some(d) => d.clone(),
                    None => continue,
                },
                Err(_) => continue,
            };

            // Check /F flags (direct or indirect) and /OC optional-content visibility.
            if self.annotation_is_hidden(&dict) {
                continue;
            }

            let subtype = match dict.get("Subtype").and_then(|s| s.as_name()) {
                Some(s) => s.to_string(),
                None => continue,
            };
            let subtype_lower = subtype.to_ascii_lowercase();

            match subtype_lower.as_str() {
                "widget" => {
                    // Widgets are now handled by extract_widget_spans() as inline TextSpans.
                    // Skip them here to avoid duplicate text at the end of output.
                    continue;
                }
                "freetext" | "stamp" => {
                    if let Some(Object::String(s)) = dict.get("Contents") {
                        let decoded = Self::decode_pdf_text_string(s);
                        let trimmed = decoded.trim().to_string();
                        if !trimmed.is_empty() {
                            annot_texts.push(trimmed);
                        }
                    }
                }
                // Text (sticky-note) /Contents is reviewer popup comment text, not
                // visible page content — skip to avoid injecting popup notes.
                "text" => {}
                // Geometric shape annotations — per §12.5.6.2, their /Contents is
                // also popup/comment text, same as the markup group below.
                "line" | "circle" | "square" | "polygon" | "polyline" => {
                    // Skip — /Contents is popup comment text, not page content.
                }
                // Markup/comment annotations — per ISO 32000-1 §12.5.6.2 (Table 166),
                // the /Contents of all these subtypes is popup/comment text written
                // by a reviewer, NOT text displayed on the page. Exclude to avoid
                // injecting user annotation notes into the body text stream.
                // Per §12.5.6.2, all of these annotations' /Contents is popup/comment
                // text (displayed in a pop-up window), not rendered page content.
                // FileAttachment is explicitly in this category per §12.5.6.2 even
                // though §12.5.6.15 calls it "descriptive text" — the pop-up semantics
                // take precedence.
                "highlight" | "underline" | "strikeout" | "squiggly" | "caret"
                | "fileattachment" | "redact" | "ink" => {
                    // Skip — /Contents is popup comment text, not page content.
                }
                // Link /Contents is an accessibility alternate description (§12.5.6.5).
                // Treated as supplementary text on pages with no body content.
                "link" => {
                    if let Some(Object::String(s)) = dict.get("Contents") {
                        let decoded = Self::decode_pdf_text_string(s);
                        let trimmed = decoded.trim().to_string();
                        if !trimmed.is_empty() {
                            annot_texts.push(trimmed);
                        }
                    }
                }
                // Popup annotations — per §12.5.6.14 Table 183, the parent
                // annotation's /Contents overrides the popup's own /Contents.
                "popup" => {
                    // Try parent annotation's /Contents first (spec §12.5.6.14).
                    let mut got_text = false;
                    if let Some(parent_ref) = dict.get("Parent").and_then(|o| o.as_reference()) {
                        if let Ok(parent_obj) = self.load_object(parent_ref) {
                            if let Some(parent_dict) = parent_obj.as_dict() {
                                if let Some(Object::String(s)) = parent_dict.get("Contents") {
                                    let decoded = Self::decode_pdf_text_string(s);
                                    let trimmed = decoded.trim().to_string();
                                    if !trimmed.is_empty() {
                                        annot_texts.push(trimmed);
                                        got_text = true;
                                    }
                                }
                            }
                        }
                    }
                    // Fall back to the popup's own /Contents only when parent has none.
                    if !got_text {
                        if let Some(Object::String(s)) = dict.get("Contents") {
                            let decoded = Self::decode_pdf_text_string(s);
                            let trimmed = decoded.trim().to_string();
                            if !trimmed.is_empty() {
                                annot_texts.push(trimmed);
                            }
                        }
                    }
                }
                _ => {
                    // For any other annotation type, also try /Contents
                    if let Some(Object::String(s)) = dict.get("Contents") {
                        let decoded = Self::decode_pdf_text_string(s);
                        let trimmed = decoded.trim().to_string();
                        if !trimmed.is_empty() {
                            annot_texts.push(trimmed);
                        }
                    }
                }
            }

            // Fallback: if no text was extracted from /V or /Contents,
            // try extracting from the /AP/N (Normal Appearance) stream.
            let text_before = annot_texts.len();
            if text_before == len_before_annot {
                if let Some(ap_text) = self.extract_text_from_ap_stream(page_index, &dict) {
                    let trimmed = ap_text.trim().to_string();
                    if !trimmed.is_empty() {
                        annot_texts.push(trimmed);
                    }
                }
            }
        }

        if !annot_texts.is_empty() {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&annot_texts.join("\n"));
        }
    }

    /// Extract text from an annotation's Normal Appearance stream (/AP/N).
    ///
    /// AP streams are content streams with their own /Resources. This creates
    /// a temporary TextExtractor, loads fonts from the AP stream resources,
    /// and extracts text spans from the decoded stream data.
    fn extract_text_from_ap_stream(
        &self,
        page_index: usize,
        annot_dict: &std::collections::HashMap<String, Object>,
    ) -> Option<String> {
        use crate::extractors::TextExtractor;

        // Get /AP dictionary
        let ap_obj = annot_dict.get("AP")?;
        let ap = if let Some(r) = ap_obj.as_reference() {
            self.load_object(r).ok()?
        } else {
            ap_obj.clone()
        };
        let ap_dict = ap.as_dict()?;

        // Get /N (Normal appearance) — can be a stream ref or a dictionary of states
        let n_obj = ap_dict.get("N")?;
        let (n_stream, n_ref) = match n_obj {
            Object::Reference(r) => (self.load_object(*r).ok()?, *r),
            _ => return None, // N must be a reference to a stream
        };

        // Verify it's a stream (has a dict with stream data)
        let n_dict = n_stream.as_dict()?;

        // Decode the AP/N stream
        let stream_data = match self.decode_stream_with_encryption(&n_stream, n_ref) {
            Ok(data) => data,
            Err(_) => return None,
        };

        // Quick check: does the stream contain text operators?
        if !Self::may_contain_text(&stream_data) {
            return None;
        }

        // Create a temporary text extractor for this AP stream
        let mut extractor = TextExtractor::new();
        extractor.set_appearance(page_index, n_ref);

        // Load fonts from the AP/N stream's own /Resources. No resources on
        // the AP stream — try the annotation's /DR or parent page resources
        // — means we can't decode fonts, so bail.
        {
            let resources = n_dict.get("Resources")?;
            let res_obj = if let Some(r) = resources.as_reference() {
                self.load_object(r)
                    .ok()
                    .unwrap_or_else(|| resources.clone())
            } else {
                resources.clone()
            };
            extractor.set_resources(res_obj.clone());
            extractor.set_document(self);
            let _ = self.load_fonts(&res_obj, &mut extractor);
        }

        // Extract text spans from the AP stream
        let spans = extractor.extract_text_spans(&stream_data).ok()?;
        if spans.is_empty() {
            return None;
        }

        // Collect span text
        let text: String = spans
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if text.trim().is_empty() {
            return None;
        }
        Some(text)
    }

    /// Char-count capacity for what physically fits inside a widget
    /// bbox at body font sizes. Per PDF spec §12.7.4.3 the field's
    /// value is `/V`; the appearance stream is visual rendering
    /// only. When we fall back to AP extraction the result must be
    /// bounded by what the widget could visually show — PDFs that
    /// reuse a single Form XObject for many widgets' `/AP /N` would
    /// otherwise dump the shared content once per widget, and
    /// scrollable multi-line text fields hold far more characters
    /// in `/V` than ever render at once.
    ///
    /// Heuristic: ~14 chars per cm² at body font sizes. At PDF
    /// 72 dpi (1 pt = 0.0353 cm), the formula
    /// `capacity = 0.0175 * w_pt * h_pt + 64` applies; the constant
    /// term absorbs short labels where the area estimate alone is
    /// too tight to even hold the field's name.
    fn widget_text_capacity(bbox: &crate::geometry::Rect) -> usize {
        let area = bbox.width.max(0.0) * bbox.height.max(0.0);
        (0.0175 * area) as usize + 64
    }

    /// Truncate `text` to the widget's visual capacity. If `text`
    /// already fits, returns it unchanged. Used to bound AP-fallback
    /// extraction (and other content paths) so a single widget can't
    /// dump page-background prose or scrollable field internals into
    /// the page text.
    fn truncate_to_widget_capacity(text: String, bbox: &crate::geometry::Rect) -> String {
        let cap = Self::widget_text_capacity(bbox);
        let n = text.chars().count();
        if n <= cap {
            return text;
        }
        text.chars().take(cap).collect()
    }

    /// Walk /Parent chain to find inherited /FT (field type) value.
    fn resolve_inherited_ft(
        &self,
        dict: &std::collections::HashMap<String, Object>,
    ) -> Option<String> {
        let mut parent_ref = match dict.get("Parent") {
            Some(Object::Reference(r)) => Some(*r),
            _ => return None,
        };
        let mut depth = 0;
        while let Some(pref) = parent_ref {
            if depth >= 10 {
                break;
            }
            depth += 1;
            if let Ok(parent_obj) = self.load_object(pref) {
                if let Some(parent_dict) = parent_obj.as_dict() {
                    if let Some(ft) = parent_dict.get("FT").and_then(|o| o.as_name()) {
                        return Some(ft.to_string());
                    }
                    parent_ref = match parent_dict.get("Parent") {
                        Some(Object::Reference(r)) => Some(*r),
                        _ => None,
                    };
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        None
    }

    /// Resolve an inheritable field entry (such as `/Opt`, `/V`, `/I`) on the
    /// widget dictionary or its `/Parent` chain (ISO 32000-1 §12.7.3.1),
    /// dereferencing one indirect reference if present.
    pub(crate) fn resolve_inherited_field_object(
        &self,
        dict: &std::collections::HashMap<String, Object>,
        key: &str,
    ) -> Option<Object> {
        if let Some(obj) = dict.get(key) {
            return self.deref_object(obj);
        }
        let mut parent_ref = match dict.get("Parent") {
            Some(Object::Reference(r)) => Some(*r),
            _ => None,
        };
        let mut depth = 0;
        while let Some(pref) = parent_ref {
            if depth >= 10 {
                break;
            }
            depth += 1;
            let parent_obj = self.load_object(pref).ok()?;
            let parent_dict = parent_obj.as_dict()?;
            if let Some(obj) = parent_dict.get(key) {
                return self.deref_object(obj);
            }
            parent_ref = match parent_dict.get("Parent") {
                Some(Object::Reference(r)) => Some(*r),
                _ => None,
            };
        }
        None
    }

    /// Resolve the user-visible display text of an AcroForm Choice field
    /// (`/FT /Ch`, ISO 32000-1 §12.7.4.4 Table 231).
    ///
    /// Maps selected `/V` export values through `/Opt` `[export, display]`
    /// pairs so users see the rendered dropdown/listbox labels instead of raw
    /// export codes. Falls back to `/I` selected indices when `/V` is absent.
    fn extract_choice_display_text(
        &self,
        dict: &std::collections::HashMap<String, Object>,
    ) -> Option<String> {
        // Parse /Opt into (export_value, display_text) pairs.
        let options: Vec<(String, String)> = match self.resolve_inherited_field_object(dict, "Opt")
        {
            Some(Object::Array(arr)) => arr
                .iter()
                .filter_map(|entry| {
                    let resolved = self.deref_object(entry)?;
                    match resolved {
                        Object::Array(pair) if !pair.is_empty() => {
                            let export = self
                                .deref_object(&pair[0])
                                .and_then(|o| Self::parse_string_value_static(Some(&o)))?;
                            let display = pair
                                .get(1)
                                .and_then(|o| self.deref_object(o))
                                .and_then(|o| Self::parse_string_value_static(Some(&o)))
                                .unwrap_or_else(|| export.clone());
                            Some((export, display))
                        }
                        other => {
                            let text = Self::parse_string_value_static(Some(&other))?;
                            Some((text.clone(), text))
                        }
                    }
                })
                .collect(),
            _ => Vec::new(),
        };

        let map_value = |raw: String| -> Option<String> {
            let mapped = options
                .iter()
                .find(|(export, _)| export == &raw)
                .map(|(_, display)| display.as_str())
                .unwrap_or(raw.as_str());
            let trimmed = mapped.trim();
            if trimmed.is_empty() {
                let raw_trim = raw.trim();
                if raw_trim.is_empty() {
                    None
                } else {
                    Some(raw_trim.to_string())
                }
            } else {
                Some(trimmed.to_string())
            }
        };

        if let Some(v_obj) = self.resolve_inherited_field_object(dict, "V") {
            match v_obj {
                Object::Array(arr) => {
                    let items: Vec<String> = arr
                        .iter()
                        .filter_map(|item| {
                            let resolved = self.deref_object(item)?;
                            let raw = Self::parse_string_value_static(Some(&resolved))?;
                            map_value(raw)
                        })
                        .collect();
                    if !items.is_empty() {
                        return Some(items.join(", "));
                    }
                }
                other => {
                    if let Some(mapped) =
                        Self::parse_string_value_static(Some(&other)).and_then(map_value)
                    {
                        return Some(mapped);
                    }
                }
            }
        }

        // Fall back to /I selected indices into /Opt when /V is absent.
        if let Some(Object::Array(indices)) = (!options.is_empty())
            .then(|| self.resolve_inherited_field_object(dict, "I"))
            .flatten()
        {
            let items: Vec<String> = indices
                .iter()
                .filter_map(|idx_obj| match self.deref_object(idx_obj)? {
                    Object::Integer(i) if i >= 0 => options
                        .get(i as usize)
                        .map(|(_, display)| display.trim().to_string())
                        .filter(|s| !s.is_empty()),
                    _ => None,
                })
                .collect();
            if !items.is_empty() {
                return Some(items.join(", "));
            }
        }

        None
    }

    /// Walk /Parent chain to find inherited /V value (PDF spec 12.7.3.1).
    fn resolve_inherited_field_value(
        &self,
        dict: &std::collections::HashMap<String, Object>,
    ) -> Option<String> {
        let mut parent_ref = match dict.get("Parent") {
            Some(Object::Reference(r)) => Some(*r),
            _ => return None,
        };
        let mut depth = 0;
        while let Some(pref) = parent_ref {
            if depth >= 10 {
                break;
            }
            depth += 1;
            if let Ok(parent_obj) = self.load_object(pref) {
                if let Some(parent_dict) = parent_obj.as_dict() {
                    if let Some(v) = Self::parse_string_value_static(parent_dict.get("V")) {
                        return Some(v);
                    }
                    parent_ref = match parent_dict.get("Parent") {
                        Some(Object::Reference(r)) => Some(*r),
                        _ => None,
                    };
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        None
    }

    /// Parse a string value from a PDF object with proper PDF string decoding.
    /// Handles UTF-16BE (BOM \xFE\xFF) and PDFDocEncoding per ISO 32000-1 §7.9.2.2.
    fn parse_string_value_static(obj: Option<&Object>) -> Option<String> {
        match obj {
            Some(Object::String(s)) => Some(Self::decode_pdf_text_string(s)),
            Some(Object::Name(n)) => Some(n.clone()),
            Some(Object::Integer(i)) => Some(i.to_string()),
            Some(Object::Real(f)) => Some(f.to_string()),
            _ => None,
        }
    }

    /// Decode a PDF text string that may be UTF-16BE/LE (with BOM) or PDFDocEncoding.
    fn decode_pdf_text_string(bytes: &[u8]) -> String {
        if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
            // UTF-16BE with BOM
            let utf16_bytes = &bytes[2..];
            let utf16_pairs: Vec<u16> = utf16_bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
                .collect();
            String::from_utf16(&utf16_pairs)
                .unwrap_or_else(|_| String::from_utf8_lossy(bytes).to_string())
        } else if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
            // UTF-16LE with BOM
            let utf16_bytes = &bytes[2..];
            let utf16_pairs: Vec<u16> = utf16_bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
                .collect();
            String::from_utf16(&utf16_pairs)
                .unwrap_or_else(|_| String::from_utf8_lossy(bytes).to_string())
        } else {
            // PDFDocEncoding — superset of ISO Latin-1
            bytes
                .iter()
                .filter_map(|&b| crate::fonts::font_dict::pdfdoc_encoding_lookup(b))
                .collect()
        }
    }

    /// Check if decoded content stream data may contain text.
    ///
    /// Returns true if the stream contains either:
    /// - A BT (Begin Text) operator (text is directly in the page stream)
    /// - A Do operator (Form XObject invocation that may contain text)
    ///
    /// Per §9.4.3, text-showing operators shall only appear within BT...ET text
    /// objects. However, a page may contain text only inside Form XObjects
    /// referenced via `Do` operators, so we must also check for those.
    pub(crate) fn may_contain_text(data: &[u8]) -> bool {
        // SIMD-accelerated pre-check using memchr to find candidate positions
        // for BT (Begin Text) and Do (XObject invocation) operators.
        // ~50x faster than byte-by-byte scanning for large graphics-heavy pages.
        fn is_boundary(b: u8) -> bool {
            b.is_ascii_whitespace()
                || matches!(
                    b,
                    b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
                )
        }

        // Search for 'B' (BT) and 'D' (Do) candidates using SIMD memchr
        let len = data.len();
        let mut offset = 0;
        while offset + 1 < len {
            // Find next 'B' or 'D' byte
            match memchr::memchr2(b'B', b'D', &data[offset..]) {
                None => return false,
                Some(pos) => {
                    let i = offset + pos;
                    if i + 1 >= len {
                        return false;
                    }
                    // Check for BT operator
                    if data[i] == b'B' && data[i + 1] == b'T' {
                        let before_ok = i == 0 || is_boundary(data[i - 1]);
                        let after_ok = i + 2 >= len || is_boundary(data[i + 2]);
                        if before_ok && after_ok {
                            return true;
                        }
                    }
                    // Check for Do operator
                    if data[i] == b'D' && data[i + 1] == b'o' {
                        let before_ok = i == 0 || is_boundary(data[i - 1]);
                        let after_ok = i + 2 >= len || is_boundary(data[i + 2]);
                        if before_ok && after_ok {
                            return true;
                        }
                    }
                    offset = i + 1;
                }
            }
        }
        false
    }

    /// Check if a page definitely cannot produce any text based on its resources.
    ///
    /// Returns `true` if the page has no `/Font` resources and no Form XObjects
    /// (which could contain nested text). This allows skipping content stream
    /// decompression and parsing entirely for image-only/scanned pages.
    ///
    /// Returns `false` (conservative) if resources can't be inspected.
    fn page_cannot_have_text(&self, page_dict: &HashMap<String, Object>) -> bool {
        let resources = match page_dict.get("Resources") {
            Some(r) => {
                if let Some(ref_obj) = r.as_reference() {
                    match self.load_object(ref_obj) {
                        Ok(obj) => obj,
                        Err(_) => return false, // Can't resolve — be conservative
                    }
                } else {
                    r.clone()
                }
            }
            None => return true, // No resources at all → no text possible
        };

        let res_dict = match resources.as_dict() {
            Some(d) => d,
            None => return false,
        };

        // If the page has any /Font resources, it might produce text
        if let Some(font_obj) = res_dict.get("Font") {
            let font_dict = if let Some(ref_obj) = font_obj.as_reference() {
                self.load_object(ref_obj).ok()
            } else {
                Some(font_obj.clone())
            };
            if let Some(fd) = font_dict {
                if let Some(d) = fd.as_dict() {
                    if !d.is_empty() {
                        return false; // Has fonts → might have text
                    }
                }
            }
        }

        // Check XObjects: if any are Form type, they could contain nested text.
        // Uses lightweight is_form_xobject() peek instead of full load_object()
        // to avoid expensive I/O for image-heavy PDFs (e.g., Deutsche: 375MB images).
        if let Some(xobj_obj) = res_dict.get("XObject") {
            let xobj_dict_obj = if let Some(ref_obj) = xobj_obj.as_reference() {
                self.load_object(ref_obj).ok()
            } else {
                Some(xobj_obj.clone())
            };
            if let Some(xobj_dict_resolved) = xobj_dict_obj {
                if let Some(xobj_dict) = xobj_dict_resolved.as_dict() {
                    for xobj_ref in xobj_dict.values() {
                        if let Some(ref_obj) = xobj_ref.as_reference() {
                            // Use lightweight 1KB peek instead of full object load
                            if self.is_form_xobject(ref_obj) {
                                return false; // Form XObject could contain text
                            }
                        } else if let Some(d) = xobj_ref.as_dict() {
                            if d.get("Subtype").and_then(|s| s.as_name()) == Some("Form") {
                                return false;
                            }
                        }
                    }
                }
            }
        }

        // No fonts and no Form XObjects → page is image-only
        true
    }

    /// Returns the document's `/P` permission flags as a `PdfPermissions`
    /// struct if the document is encrypted; `None` otherwise.
    ///
    /// Per PDF spec §7.6.3.2 the `/P` flag is advisory — pdf_oxide
    /// does not enforce restrictions — but callers who want to
    /// enforce them (e.g., refuse copy-protected PDF extraction) can
    /// do so themselves by checking the returned permissions.
    ///
    /// # PDF spec basis
    ///
    /// §7.6.3.2 Table 22 (`/P` Standard Encryption Dictionary entry).
    /// Decoding is implemented in `encryption::permissions::PdfPermissions::from_p_flag`.
    pub fn permissions(&self) -> Option<crate::encryption::PdfPermissions> {
        // ensure_encryption_initialized may fail on malformed Encrypt
        // dicts — that's fine, no permissions surface for those.
        let _ = self.ensure_encryption_initialized();
        let handler = self.encryption_handler.lock_or_recover();
        let handler = handler.as_ref()?;
        Some(crate::encryption::PdfPermissions::from_p_flag(
            handler.raw_permissions(),
        ))
    }

    /// Order one MCID's spans for emission in the structure-order assemblers
    ///. A single marked-content element can carry spans across several
    /// visual lines; emitting them in raw extraction order can mis-order them,
    /// so sort by the canonical reading-order comparator. Skipped for single-
    /// span MCIDs and for any MCID containing RTL text (whose span order is
    /// handled by the bidi passes) — both stay byte-identical.
    fn order_mcid_spans(spans: &[crate::layout::TextSpan]) -> Vec<&crate::layout::TextSpan> {
        use crate::text::rtl_detector::is_rtl_text;
        let mut ordered: Vec<&crate::layout::TextSpan> = spans.iter().collect();
        if spans.len() <= 1 {
            return ordered;
        }
        let has_rtl = spans
            .iter()
            .any(|s| s.text.chars().any(|c| is_rtl_text(c as u32)));
        let has_latin = spans
            .iter()
            .any(|s| s.text.chars().any(|c| c.is_ascii_alphabetic()));
        if !has_rtl {
            // LTR multi-span MCID: left-to-right row-aware reading order.
            ordered.sort_by(|a, b| {
                crate::utils::row_aware_span_cmp(a.bbox.y, a.bbox.x, b.bbox.y, b.bbox.x)
            });
        } else if !has_latin {
            // #656/#657: pure-RTL MCID. The tagged struct-tree path never
            // reaches `reverse_rtl_visual_order_runs`, so without an explicit
            // span-order pass the words emerge in visual (reversed) sequence.
            // Emitting each row right-to-left (X descending) reconstructs
            // logical reading order from geometry, independent of whether the
            // producer stored the run visually or logically. Per-span glyph
            // order is corrected separately by `push_span_text_bidi`.
            ordered = Self::order_pure_rtl_spans(spans);
        }
        // Mixed RTL+Latin MCIDs keep raw order (full UAX #9 bidi deferred).
        ordered
    }

    /// Order a pure-RTL MCID's spans into logical reading order: group spans
    /// into visual lines using a **font-relative** vertical tolerance, then
    /// emit each line right-to-left (X descending).
    ///
    /// A fixed quantized row band (`row_aware_span_cmp_rtl` with the global
    /// `ROW_BAND_TOLERANCE_PT`) over-segments Arabic lines. Producers routinely
    /// draw zero-advance glyphs — hamza seats, shadda/kasra marks, and even
    /// whole consonants positioned by a separate zero-width show — 1–3 pt off
    /// the baseline. A coarse fixed band rounds those into adjacent rows, which
    /// then emit before or after the body of the line and scatter the run (the
    /// telltale leading run of stray alef/hamza glyphs). Banding by a tolerance
    /// proportional to the glyph size keeps one jittery line intact while still
    /// separating genuinely distinct lines, whose leading is ~1.2× the font
    /// size — comfortably beyond the tolerance. Per-span glyph order is fixed
    /// separately by [`push_span_text_bidi`]; this function only fixes the order
    /// in which spans are emitted.
    fn order_pure_rtl_spans(spans: &[crate::layout::TextSpan]) -> Vec<&crate::layout::TextSpan> {
        use crate::utils::safe_float_cmp;
        let mut by_y: Vec<&crate::layout::TextSpan> = spans.iter().collect();
        // Stable sort, Y descending (top of page first). Ties keep extraction
        // (content-stream) order; the X-descending pass below refines each line.
        by_y.sort_by(|a, b| safe_float_cmp(b.bbox.y, a.bbox.y));

        let mut out: Vec<&crate::layout::TextSpan> = Vec::with_capacity(spans.len());
        let mut line: Vec<&crate::layout::TextSpan> = Vec::new();
        let mut anchor_y = f32::NAN;
        let mut tol = 0.0f32;
        for s in by_y {
            let fs = if s.font_size.is_finite() && s.font_size > 1.0 {
                s.font_size
            } else {
                10.0
            };
            let starts_new_line =
                anchor_y.is_finite() && (!s.bbox.y.is_finite() || anchor_y - s.bbox.y > tol);
            if anchor_y.is_nan() || starts_new_line {
                if !line.is_empty() {
                    line.sort_by(|a, b| safe_float_cmp(b.bbox.x, a.bbox.x));
                    out.append(&mut line);
                }
                anchor_y = s.bbox.y;
                tol = 0.5 * fs;
            }
            line.push(s);
        }
        if !line.is_empty() {
            line.sort_by(|a, b| safe_float_cmp(b.bbox.x, a.bbox.x));
            out.append(&mut line);
        }
        out
    }

    /// Pre-pass for the cross-span Arabic GLYPH-interleave defect. Some producers
    /// draw one Arabic word as a multi-glyph body span PLUS separate zero-width
    /// mark / consonant spans positioned by their own show, each at its true x.
    /// The atom-level span sort ([`order_pure_rtl_spans`]) then orders those spans
    /// as whole units and reverses each independently, so a zero-width glyph whose
    /// x falls *inside* a sibling span's x-extent lands at a word edge instead of
    /// interleaved — `الثدييات` extracts as `ثالدييات`.
    ///
    /// Returns `Some(owned spans)` with each affected visual LINE collapsed into a
    /// single logical span shared by plain text and Markdown, or None
    /// (then the caller uses the original spans, byte-identical). Gated tightly:
    /// fires only on a pure-RTL line (no ASCII-alpha) that actually contains a
    /// zero-width span interleaved inside another — a page with no such interleave
    /// (BidiSample, ArabicCIDTrueType-logical, hebrew_mirrored) returns `None`.
    fn merge_interleaved_rtl_lines(
        spans: &[crate::layout::TextSpan],
    ) -> Option<Vec<crate::layout::TextSpan>> {
        use crate::utils::safe_float_cmp;
        if spans.len() < 2
            || !spans.iter().any(|s| s.bbox.width.abs() < 0.01)
            || !spans
                .iter()
                .any(|s| s.text.chars().any(crate::text::bidi::rtl_letter))
        {
            return None;
        }
        // Group into visual lines by a font-relative Y tolerance (mirrors
        // order_pure_rtl_spans banding).
        let mut by_y: Vec<&crate::layout::TextSpan> = spans.iter().collect();
        by_y.sort_by(|a, b| safe_float_cmp(b.bbox.y, a.bbox.y));
        let mut lines: Vec<Vec<&crate::layout::TextSpan>> = Vec::new();
        // Roll the line-break reference forward to the PREVIOUS span's y rather
        // than pinning it to the band's first (topmost) span. RTL producers seat
        // a line's glyphs across a few points of vertical jitter — combining
        // marks ride high, a line-final letter can sit a few points low (P2: a
        // width-0 final glyph at dy≈3pt below the baseline). Against a fixed top
        // anchor the line's own span furthest above the baseline sets the band
        // ceiling, so the lowest glyph can exceed `0.5·fs` and split onto its own
        // "line" — which then reverses and lands after the sentence terminator,
        // detaching the line's final letter. Comparing each span to its immediate
        // predecessor keeps a line whose internal step is < tol intact while a
        // real inter-line gap (leading ≈ one full em, well over tol) still opens
        // the next band.
        let mut prev_y = f32::NAN;
        let mut tol = 0.0f32;
        for s in by_y {
            let fs = if s.font_size.is_finite() && s.font_size > 1.0 {
                s.font_size
            } else {
                10.0
            };
            let new_line = prev_y.is_finite() && (!s.bbox.y.is_finite() || prev_y - s.bbox.y > tol);
            if prev_y.is_nan() || new_line {
                lines.push(Vec::new());
                tol = 0.5 * fs;
            }
            prev_y = s.bbox.y;
            lines.last_mut().unwrap().push(s);
        }

        let mut any_gated = false;
        let mut out: Vec<crate::layout::TextSpan> = Vec::with_capacity(spans.len());
        for line in &lines {
            if Self::rtl_line_needs_glyph_reorder(line) {
                any_gated = true;
                out.push(Self::merge_positioned_rtl_line(line));
            } else {
                out.extend(line.iter().map(|s| (*s).clone()));
            }
        }
        if any_gated {
            Some(out)
        } else {
            None
        }
    }

    /// True when a visual line exhibits the zero-width-glyph interleave defect:
    /// (1) pure-RTL — no span carries an ASCII-alphabetic char and at least one
    /// carries an RTL letter; AND (2) a zero-width span's x lies STRICTLY inside
    /// another span's `[x, x+width]` on the line. Both are required so ordinary
    /// pure-RTL text (no interleave) and any mixed-Latin line are left untouched.
    fn rtl_line_needs_glyph_reorder(line: &[&crate::layout::TextSpan]) -> bool {
        use crate::text::rtl_detector::is_rtl_text;
        if line.len() < 2 {
            return false;
        }
        let mut has_rtl = false;
        for s in line {
            for c in s.text.chars() {
                if c.is_ascii_alphabetic() {
                    return false; // mixed Latin — not our case
                }
                if is_rtl_text(c as u32) {
                    has_rtl = true;
                }
            }
        }
        if !has_rtl {
            return false;
        }
        line.iter().any(|m| {
            m.bbox.width.abs() < 0.01
                && line.iter().any(|b| {
                    !std::ptr::eq(*m, *b)
                        && b.bbox.width > 0.01
                        && m.bbox.x > b.bbox.x
                        && m.bbox.x < b.bbox.x + b.bbox.width
                })
        })
    }

    /// Assemble a marked line by glyph origin. The result has already
    /// been put in logical order and is shared by both converters.
    fn merge_positioned_rtl_line(line: &[&crate::layout::TextSpan]) -> crate::layout::TextSpan {
        use crate::text::rtl_detector::is_rtl_diacritic;
        use crate::utils::safe_float_cmp;
        // Explode to glyphs: split bases from combining marks, DROP shatter spaces
        // that are interior to a multi-glyph span, but record the x of each
        // STANDALONE space span — those are the producer's real word boundaries
        // (geometric gap-thresholding is unreliable for cursive Arabic, so we use
        // the producer's own segmentation instead).
        // A base keeps its origin, letter and advance; a blank its extent.
        let mut bases: Vec<(f32, char, f32)> = Vec::new();
        let mut marks: Vec<(f32, char)> = Vec::new();
        let mut word_space_x: Vec<f32> = Vec::new();
        let mut blanks: Vec<(f32, f32)> = Vec::new();
        for s in line {
            if !s.text.is_empty() && s.text.chars().all(|c| c.is_whitespace()) {
                word_space_x.push(s.bbox.x + s.bbox.width * 0.5);
                blanks.push((s.bbox.x, s.bbox.x + s.bbox.width));
                continue;
            }
            // Pre-collect the span's chars so a whitespace glyph can see its
            // non-mark neighbours (to tell a cursive-join shatter space from a
            // genuine word break).
            // This pass interleaves separately drawn marks by their physical
            // x. The width vector is still in paint order. Pair it with
            // visual characters before associating those marks, then let
            // the caller resolve the combined line once.
            let chars = s.to_chars();
            let span_chars: Vec<char> = if (s.rtl_draw_logical
                || crate::text::bidi::plain_hebrew(&s.text))
                && !Self::has_rtl_origins(s)
            {
                Self::reverse_rtl_keeping_marks(&s.text).chars().collect()
            } else {
                s.text.chars().collect()
            };
            for (idx, (tc, &c)) in chars.iter().zip(&span_chars).enumerate() {
                if c.is_whitespace() {
                    blanks.push((tc.bbox.x, tc.bbox.x + tc.bbox.width));
                    // ISO 32000-1 §14.8.2.3.3: a SPACE that borders a
                    // NON-CURSIVE token (clause punctuation / symbol — not an
                    // Arabic/Hebrew letter and not a digit) is a real word
                    // break, so record its x. A space flanked by cursive letters
                    // is the producer's intra-word shatter (dropped), and a
                    // space between digits is a thousands separator (dropped) —
                    // neither is a word boundary.
                    use crate::text::rtl_detector::{
                        is_arabic_letter, is_arabic_number, is_hebrew_letter,
                    };
                    let neighbour = |it: &mut dyn Iterator<Item = &char>| -> Option<char> {
                        it.copied()
                            .find(|&p| !p.is_whitespace() && !is_rtl_diacritic(p as u32))
                    };
                    let is_boundary_marker = |o: Option<char>| {
                        o.is_some_and(|p| {
                            let u = p as u32;
                            !is_arabic_letter(u)
                                && !is_hebrew_letter(u)
                                && !is_arabic_number(u)
                                && !p.is_ascii_digit()
                        })
                    };
                    let prev = neighbour(&mut span_chars[..idx].iter().rev());
                    let next = neighbour(&mut span_chars[idx + 1..].iter());
                    if s.rtl_draw_logical || is_boundary_marker(prev) || is_boundary_marker(next) {
                        word_space_x.push(tc.bbox.x + tc.bbox.width * 0.5);
                    }
                    continue; // not emitted as a glyph either way
                }
                if crate::text::bidi::mark(c) {
                    let x = if s.rtl_draw_logical && idx > 0 {
                        bases.last().map_or(tc.bbox.x, |&(origin, _, _)| origin)
                    } else {
                        tc.bbox.x
                    };
                    marks.push((x, c));
                } else {
                    bases.push((tc.bbox.x, c, tc.bbox.width));
                }
            }
        }
        if bases.is_empty() {
            return (*line[0]).clone();
        }
        bases.sort_by(|a, b| safe_float_cmp(a.0, b.0));
        // One search per mark, so that a long line stays linear: blanks by
        // their left edge, each with the farthest right edge among it and
        // those before it (a blank with an edge that is not a number holds
        // no origin), and the nearest letter on either side of each base.
        blanks.retain(|&(a, b)| !a.is_nan() && !b.is_nan());
        blanks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let reach: Vec<f32> = blanks
            .iter()
            .scan(f32::NEG_INFINITY, |far, &(_, b)| {
                *far = far.max(b);
                Some(*far)
            })
            .collect();
        let letter_before: Vec<Option<usize>> = bases
            .iter()
            .enumerate()
            .scan(None, |last, (i, &(_, c, _))| {
                if c.is_alphabetic() {
                    *last = Some(i);
                }
                Some(*last)
            })
            .collect();
        let mut letter_after: Vec<Option<usize>> = vec![None; bases.len() + 1];
        for i in (0..bases.len()).rev() {
            letter_after[i] = if bases[i].1.is_alphabetic() {
                Some(i)
            } else {
                letter_after[i + 1]
            };
        }
        // A combining mark may sit near the far edge of its base glyph.
        // Use the glyph whose advance contains the origin. Choosing the
        // closest left edge instead moves the mark to the next letter.
        let mut trailing: Vec<Vec<char>> = vec![Vec::new(); bases.len()];
        for (mx, mc) in &marks {
            // Matrix placement and adding advances can give adjacent
            // floating-point values for the same printed origin.
            let upper = mx + mx.abs().max(1.0) * 8.0 * f32::EPSILON;
            let end = bases.partition_point(|&(x, _, _)| x <= upper);
            let mut index = end.saturating_sub(1);
            // A combining mark has no base on a blank or a sign. Such a
            // mark is still drawn over a letter: a layout program sets a
            // word's last tanween a fraction of a point before the alef it
            // stands on, in the blank that parts it from the next word.
            // Then it belongs to the nearer letter, the one that ends before
            // its origin or the one that starts after it.
            let on_sign = end > 0 && {
                let (x, c, w) = bases[end - 1];
                // A digit or a dotted circle does carry marks of its own.
                let sign = c.is_ascii_punctuation()
                    || matches!(c, '«' | '»' | '،' | '؛' | '؟' | '۔' | '\u{66A}'..='\u{66D}')
                    || matches!(c, '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205E}');
                sign && *mx < x + w
            };
            let on_blank = {
                let starts = blanks.partition_point(|&(a, _)| a <= *mx);
                starts > 0 && *mx < reach[starts - 1]
            };
            if on_sign || on_blank {
                let before = end.checked_sub(1).and_then(|i| letter_before[i]);
                let after = letter_after[end];
                index = match (before, after) {
                    (Some(b), Some(a)) => {
                        let (x, _, w) = bases[b];
                        if bases[a].0 - mx < mx - (x + w) {
                            a
                        } else {
                            b
                        }
                    }
                    (Some(b), None) => b,
                    (None, Some(a)) => a,
                    (None, None) => index,
                };
            }
            trailing[index].push(*mc);
        }
        // Assemble visual clusters with their own marks. A word break
        // in this line survives because its logical span is never
        // reversed or stripped a second time by either converter.
        word_space_x.sort_by(f32::total_cmp);
        let mut text = String::new();
        let mut prev_x: Option<f32> = None;
        for (i, (bx, bc, _)) in bases.iter().enumerate() {
            if let Some(px) = prev_x {
                let next = word_space_x.partition_point(|&x| x <= px);
                if word_space_x.get(next).is_some_and(|x| x < bx) {
                    text.push(' ');
                }
            }
            text.push(*bc);
            for m in &trailing[i] {
                text.push(*m);
            }
            prev_x = Some(*bx);
        }
        // Build the merged span from the line's first span, spanning the line.
        let mut merged = (*line[0]).clone();
        let x_min = line.iter().map(|s| s.bbox.x).fold(f32::MAX, f32::min);
        let x_max = line
            .iter()
            .map(|s| s.bbox.x + s.bbox.width)
            .fold(f32::MIN, f32::max);
        merged.text = crate::text::bidi::logical_run(&text, &[]);
        merged.bbox.x = x_min;
        merged.bbox.width = (x_max - x_min).max(0.0);
        merged.char_widths = Vec::new();
        merged.char_x_offsets.clear();
        merged.rtl_draw_logical = true;
        merged
    }

    /// Word-level reading order for pure RTL lines after layout.
    /// Individual Arabic and mixed runs have already been resolved from
    /// the painting positions, including separately positioned marks.
    fn apply_rtl_logical_order_to_ordered_spans(spans: &mut [crate::pipeline::OrderedTextSpan]) {
        use crate::text::rtl_detector::is_rtl_text;
        use crate::utils::safe_float_cmp;

        let has_any_rtl = |s: &crate::pipeline::OrderedTextSpan| {
            s.span.text.chars().any(|c| is_rtl_text(c as u32))
        };
        if !spans.iter().any(has_any_rtl) {
            return; // fast path: pure-LTR page is byte-identical
        }

        // The converter pipeline's reading order can interleave the spans of a
        // single RTL line (the MCID/XYCut order is not strictly top-to-bottom),
        // which would break the consecutive line-grouping below — a display
        // heading then scatters into one `#` per fragment. On a page that is
        // dominantly right-to-left, re-sort by Y first so each visual line is
        // contiguous; Y-descending IS the reading order there. Mixed / LTR-
        // dominant pages keep the pipeline order so LTR runs are not disturbed.
        let rtl_letters = spans
            .iter()
            .flat_map(|s| s.span.text.chars())
            .filter(|c| is_rtl_text(*c as u32))
            .count();
        let latin_letters = spans
            .iter()
            .flat_map(|s| s.span.text.chars())
            .filter(|c| c.is_ascii_alphabetic())
            .count();
        if rtl_letters > latin_letters.max(1) * 2 {
            spans.sort_by(|a, b| safe_float_cmp(b.span.bbox.y, a.span.bbox.y));
        }

        let n = spans.len();
        let mut i = 0;
        while i < n {
            // Group the maximal run of spans on the same visual line, using the
            // same font-relative tolerance the converters use for line breaks.
            let anchor_y = spans[i].span.bbox.y;
            let mut j = i + 1;
            while j < n {
                let fs = spans[i]
                    .span
                    .font_size
                    .max(spans[j].span.font_size)
                    .max(1.0);
                if !spans[j].span.bbox.y.is_finite()
                    || (spans[j].span.bbox.y - anchor_y).abs() > 0.5 * fs
                {
                    break;
                }
                j += 1;
            }
            let line = &mut spans[i..j];

            let has_rtl = line.iter().any(has_any_rtl);
            let has_latin = line
                .iter()
                .any(|s| s.span.text.chars().any(|c| c.is_ascii_alphabetic()));
            if has_rtl && !has_latin {
                // Logical RTL order is rightmost glyph first.
                line.sort_by(|a, b| safe_float_cmp(b.span.bbox.x, a.span.bbox.x));
                // Snap every span on this line to a single baseline. RTL
                // producers jitter glyphs a few points off the baseline (hamza
                // seats, marks), and the converters break a line whenever the
                // Y delta between consecutive spans exceeds ~0.5em — which,
                // after the X-descending reorder, would shatter one line into
                // many spurious one-word "lines" (each then mis-promoted to a
                // heading). Collapsing the jitter keeps the line intact.
                for s in line.iter_mut() {
                    s.span.bbox.y = anchor_y;
                }
                for s in line.iter_mut() {
                    if s.span.rtl_draw_logical {
                        continue;
                    }
                    let mut rtl = 0usize;
                    let mut latin = false;
                    for c in s.span.text.chars() {
                        if c.is_whitespace() {
                            continue;
                        }
                        if c.is_ascii_alphabetic() {
                            latin = true;
                            break;
                        }
                        if is_rtl_text(c as u32) {
                            rtl += 1;
                        }
                    }
                    if rtl >= 2 && !latin && !Self::has_rtl_origins(&s.span) {
                        s.span.text = Self::reverse_rtl_keeping_marks(
                            &Self::strip_interior_arabic_spaces(&s.span.text),
                        );
                    } else if Self::is_reversible_rtl_neutral_span(&s.span.text) {
                        s.span.text = s.span.text.chars().rev().collect();
                    }
                }
            }
            i = j;
        }

        // The converters re-sort by `reading_order` before emitting, so the
        // span-order changes above (the Y pre-sort and the per-line X-descending
        // reorder) only take effect once that field reflects the new sequence.
        for (idx, s) in spans.iter_mut().enumerate() {
            s.reading_order = idx;
        }
    }

    ///
    /// Used by paths that operate on raw spans rather than ordered
    /// spans (`extract_page_text`, `extract_structured`,
    /// `extract_spans_with_reading_order`). Mutates each covered span's
    /// text to the replacement (run-first only) or clears it
    /// (continuation / suppress-only / non-first-page coverage); fully
    /// suppressed spans are removed.
    ///
    /// Untagged documents and pages with no coverage are no-ops.
    pub(crate) fn apply_actualtext_to_spans(
        &self,
        page_index: usize,
        spans: &mut Vec<crate::layout::TextSpan>,
    ) {
        let Some(idx) = self.actualtext_index() else {
            return;
        };
        if idx.covered_mcids.is_empty() {
            return;
        }
        let mc_wins: HashSet<u32> = self
            .mc_actualtext_mcids
            .lock_or_recover()
            .get(&page_index)
            .cloned()
            .unwrap_or_default();

        let default_scope = crate::structure::McidScope::Page(page_index as u32);
        // Visibility = "has at least one raw span at this (scope, mcid)".
        // glyph_text accumulates each key's rendered text for the §14.9.4
        // conformance gate (decline destructive replacements).
        let mut present: HashSet<(crate::structure::McidScope, u32)> = HashSet::new();
        let mut glyph_text: HashMap<(crate::structure::McidScope, u32), String> = HashMap::new();
        for s in spans.iter() {
            if let Some(m) = s.mcid {
                let scope = s.mcid_scope.clone().unwrap_or(default_scope.clone());
                present.insert((scope.clone(), m));
                glyph_text.entry((scope, m)).or_default().push_str(&s.text);
            }
        }
        // Walk the structure-tree's per-page MCID order so the
        // consecutive-run dedup matches the assemblers'.
        let mcid_order = self
            .struct_tree_marked()
            .map(|t| self.cached_mcid_order_for_page(&t, page_index as u32))
            .unwrap_or_default();
        let actions = Self::actualtext_actions_for_page(
            Some(&idx),
            &mcid_order,
            |scope, m| present.contains(&(scope.clone(), m)),
            &mc_wins,
            &glyph_text,
        );
        if actions.is_empty() {
            return;
        }

        // Apply actions to the raw spans. EmitAndSuppress mutates the
        // first span of the (scope, mcid) key; subsequent spans for
        // the same key are dropped (so a key with multiple spans
        // collapses to one span carrying the replacement). Suppress
        // drops every span with that key.
        let mut emit_used: HashSet<(crate::structure::McidScope, u32)> = HashSet::new();
        let mut drop_idx: Vec<usize> = Vec::new();
        for (i, s) in spans.iter_mut().enumerate() {
            let Some(m) = s.mcid else { continue };
            let scope = s.mcid_scope.clone().unwrap_or(default_scope.clone());
            let key = (scope, m);
            match actions.get(&key) {
                Some(ActualTextAction::EmitAndSuppress(repl)) => {
                    if emit_used.insert(key) {
                        s.text = repl.to_string();
                    } else {
                        s.text.clear();
                        drop_idx.push(i);
                    }
                }
                Some(ActualTextAction::Suppress) => {
                    s.text.clear();
                    drop_idx.push(i);
                }
                None => {}
            }
        }
        for &i in drop_idx.iter().rev() {
            spans.remove(i);
        }
    }

    /// Apply struct-tree-scope `/ActualText` to a vector of ordered
    /// spans, in place. Mirrors [`Self::apply_actualtext_to_spans`]
    /// over the converters' [`crate::pipeline::OrderedTextSpan`]
    /// shape; renumbers `reading_order` after dropping suppressed
    /// spans so downstream converters see a contiguous sequence.
    /// Tag ordered spans that fall within a `/Link` annotation's rectangle
    /// with its resolved URI, so the markdown/HTML converters can emit
    /// hyperlinks (ISO 32000-1 §12.5.6.5 Link annotations + §12.6.4.7 URI
    /// actions).
    ///
    /// A link rectangle is page-space. The spans may not be: a page whose text
    /// carries a dominant rotation is assembled in a rotated reading frame, and
    /// intersecting a page-space rectangle against a mapped span matches
    /// nothing, so every link on such a page was silently dropped. `frame`
    /// carries the map the spans went through, and the rectangles follow them
    /// into it.
    pub(crate) fn apply_link_annotations_to_ordered_spans(
        &self,
        page_index: usize,
        ordered: &mut Vec<crate::pipeline::OrderedTextSpan>,
        frame: Option<ReadingFrame>,
    ) {
        use crate::annotation_types::AnnotationSubtype;
        use crate::annotations::LinkAction;

        let annots = match self.get_annotations(page_index) {
            Ok(a) => a,
            Err(_) => return,
        };
        let mut links: Vec<([f32; 4], std::sync::Arc<str>)> = Vec::new();
        for a in &annots {
            if a.subtype_enum != AnnotationSubtype::Link {
                continue;
            }
            let uri = match &a.action {
                Some(LinkAction::Uri(u)) if !u.is_empty() => {
                    std::sync::Arc::<str>::from(u.as_str())
                }
                _ => continue,
            };
            if let Some(r) = a.rect {
                let (x0, y0) = (r[0].min(r[2]) as f32, r[1].min(r[3]) as f32);
                let (x1, y1) = (r[0].max(r[2]) as f32, r[1].max(r[3]) as f32);
                let rect = match frame {
                    Some(f) => {
                        let mapped =
                            f.map_rect(&crate::geometry::Rect::new(x0, y0, x1 - x0, y1 - y0));
                        [
                            mapped.x,
                            mapped.y,
                            mapped.x + mapped.width,
                            mapped.y + mapped.height,
                        ]
                    }
                    None => [x0, y0, x1, y1],
                };
                links.push((rect, uri));
            }
        }
        if links.is_empty() {
            return;
        }

        let is_cjk_unit = |c: char| {
            matches!(
                c,
                '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}'
            )
        };

        let mut any_split = false;
        let mut out: Vec<crate::pipeline::OrderedTextSpan> = Vec::with_capacity(ordered.len());

        for mut s in ordered.drain(..) {
            let b = s.span.bbox;
            let (sx0, sy0, sx1, sy1) = (b.x, b.y, b.x + b.width, b.y + b.height);
            // Collect all link rects overlapping this span, with vertical overlap
            // and total overlap area.
            let mut overlapping: Vec<([f32; 4], f32, f32, &std::sync::Arc<str>)> = Vec::new();
            for (r, uri) in &links {
                let wide = sx1.min(r[2]) - sx0.max(r[0]);
                let high = sy1.min(r[3]) - sy0.max(r[1]);
                if wide > 0.0 && high > 0.0 {
                    overlapping.push((*r, high, wide * high, uri));
                }
            }
            if overlapping.is_empty() {
                out.push(s);
                continue;
            }

            // Can we inspect per-word horizontal ownership to split partial-line
            // links? Keep rotated, vertical, mirrored, RTL, or ActualText spans
            // on the whole-span overlap rule.
            let can_split = s.span.rotation_degrees.abs() < 1.0
                && s.span.wmode == 0
                && !s.span.mirrored
                && s.actualtext_replacement.is_none()
                && !crate::text::bidi::looks_rtl(&s.span.text)
                && b.width > 0.0
                && b.width.is_finite();

            if can_split {
                let chars: Vec<(usize, char)> = s.span.text.char_indices().collect();
                let n = chars.len();
                // Compute per-character horizontal [x0, x1] bounds from exact
                // glyph offsets when present, else char_widths, else linear.
                let edges: Vec<(f32, f32)> =
                    if s.span.char_x_offsets.len() == n && s.span.char_widths.len() == n {
                        s.span
                            .char_x_offsets
                            .iter()
                            .zip(&s.span.char_widths)
                            .map(|(&x, &w)| (x, x + w.max(0.0)))
                            .collect()
                    } else if s.span.char_widths.len() == n {
                        let sum: f32 = s.span.char_widths.iter().sum();
                        let scale = if sum > 0.0 { b.width / sum } else { 0.0 };
                        let mut x = sx0;
                        s.span
                            .char_widths
                            .iter()
                            .map(|&w| {
                                let w_s = (w * scale).max(0.0);
                                let e = (x, x + w_s);
                                x += w_s;
                                e
                            })
                            .collect()
                    } else if n > 0 {
                        let step = b.width / n as f32;
                        (0..n)
                            .map(|i| (sx0 + step * i as f32, sx0 + step * (i + 1) as f32))
                            .collect()
                    } else {
                        Vec::new()
                    };

                // Group characters into atomic words (whitespace-delimited runs,
                // or single CJK ideographs): (byte_start, char_start, x0, x1, has_alnum).
                let mut words: Vec<(usize, usize, f32, f32, bool)> = Vec::new();
                let mut in_word = false;
                for (ci, &(bi, ch)) in chars.iter().enumerate() {
                    if ch.is_whitespace() {
                        in_word = false;
                    } else if is_cjk_unit(ch) {
                        words.push((bi, ci, edges[ci].0, edges[ci].1, true));
                        in_word = false;
                    } else if in_word {
                        if let Some(w) = words.last_mut() {
                            w.3 = w.3.max(edges[ci].1);
                            w.4 |= ch.is_alphanumeric();
                        }
                    } else {
                        words.push((bi, ci, edges[ci].0, edges[ci].1, ch.is_alphanumeric()));
                        in_word = true;
                    }
                }

                if words.len() >= 2 {
                    // Best link covering a word's midpoint, preferring the link
                    // with the largest vertical overlap on this baseline (so a
                    // neighbouring line's link reaching into descenders loses to
                    // this line's own link).
                    let word_owner = |wx0: f32, wx1: f32| -> Option<std::sync::Arc<str>> {
                        let mid = (wx0 + wx1) * 0.5;
                        overlapping
                            .iter()
                            .filter(|(r, _, _, _)| r[0] - 1.0 <= mid && mid <= r[2] + 1.0)
                            .max_by(|a, b| {
                                crate::utils::safe_float_cmp(a.1, b.1)
                                    .then_with(|| crate::utils::safe_float_cmp(a.2, b.2))
                            })
                            .map(|(_, _, _, uri)| (*uri).clone())
                    };

                    // Build runs of consecutive words sharing the same owner:
                    // (byte_start, char_start, owner, has_alnum).
                    // Never split off a bare punctuation-only sub-span (e.g. "<"),
                    // which downstream Markdown filtering would treat as noise.
                    let mut runs: Vec<(usize, usize, Option<std::sync::Arc<str>>, bool)> =
                        Vec::new();
                    for &(bi, ci, wx0, wx1, has_alnum) in &words {
                        let owner = word_owner(wx0, wx1);
                        if let Some(prev) = runs.last_mut() {
                            if !has_alnum {
                                continue;
                            }
                            if !prev.3 {
                                prev.2 = owner;
                                prev.3 = true;
                                continue;
                            }
                            if prev.2.as_deref() == owner.as_deref() {
                                continue;
                            }
                        }
                        runs.push((bi, ci, owner, has_alnum));
                    }

                    if runs.len() >= 2 {
                        // Keep any leading whitespace before the first word on run 0.
                        runs[0].0 = 0;
                        runs[0].1 = 0;
                        any_split = true;
                        let total_bytes = s.span.text.len();
                        let has_x = s.span.char_x_offsets.len() == n;
                        let has_w = s.span.char_widths.len() == n;
                        for ri in 0..runs.len() {
                            let (b_from, c_from, ref uri, _) = runs[ri];
                            let (b_to, c_to) = runs
                                .get(ri + 1)
                                .map(|r| (r.0, r.1))
                                .unwrap_or((total_bytes, n));
                            let mut part = s.clone();
                            part.span.text = s.span.text[b_from..b_to].to_string();
                            let seg_x0 = edges.get(c_from).map(|e| e.0).unwrap_or(sx0);
                            let seg_x1 = c_to
                                .checked_sub(1)
                                .and_then(|last| edges.get(last))
                                .map(|e| e.1)
                                .unwrap_or(sx1);
                            part.span.bbox.x = seg_x0;
                            part.span.bbox.width = (seg_x1 - seg_x0).max(0.1);
                            if has_x {
                                part.span.char_x_offsets =
                                    s.span.char_x_offsets[c_from..c_to].to_vec();
                            }
                            if has_w {
                                part.span.char_widths = s.span.char_widths[c_from..c_to].to_vec();
                            }
                            if ri > 0 {
                                part.span.split_boundary_before = false;
                            }
                            part.link_uri = uri.clone();
                            out.push(part);
                        }
                        continue;
                    }
                    if let [(_, _, owner, _)] = runs.as_slice() {
                        s.link_uri = owner.clone();
                        out.push(s);
                        continue;
                    }
                }
            }

            // Fallback (single-word, non-horizontal, RTL, or partial-word link):
            // the rectangle covering the largest area of the span wins.
            if let Some((_, _, _, uri)) = overlapping
                .iter()
                .max_by(|a, b| crate::utils::safe_float_cmp(a.2, b.2))
            {
                s.link_uri = Some((*uri).clone());
            }
            out.push(s);
        }

        if any_split {
            for (idx, span) in out.iter_mut().enumerate() {
                span.reading_order = idx;
            }
        }
        *ordered = out;
    }

    pub(crate) fn apply_actualtext_to_ordered_spans(
        &self,
        page_index: usize,
        ordered: &mut Vec<crate::pipeline::OrderedTextSpan>,
    ) {
        let Some(idx) = self.actualtext_index() else {
            return;
        };
        if idx.covered_mcids.is_empty() {
            return;
        }
        let mc_wins: HashSet<u32> = self
            .mc_actualtext_mcids
            .lock_or_recover()
            .get(&page_index)
            .cloned()
            .unwrap_or_default();

        let default_scope = crate::structure::McidScope::Page(page_index as u32);
        let mut present: HashSet<(crate::structure::McidScope, u32)> = HashSet::new();
        let mut glyph_text: HashMap<(crate::structure::McidScope, u32), String> = HashMap::new();
        for o in ordered.iter() {
            if let Some(m) = o.span.mcid {
                let scope = o.span.mcid_scope.clone().unwrap_or(default_scope.clone());
                present.insert((scope.clone(), m));
                glyph_text
                    .entry((scope, m))
                    .or_default()
                    .push_str(&o.span.text);
            }
        }
        let mcid_order = self
            .struct_tree_marked()
            .map(|t| self.cached_mcid_order_for_page(&t, page_index as u32))
            .unwrap_or_default();
        let actions = Self::actualtext_actions_for_page(
            Some(&idx),
            &mcid_order,
            |scope, m| present.contains(&(scope.clone(), m)),
            &mc_wins,
            &glyph_text,
        );
        if actions.is_empty() {
            return;
        }

        let mut emit_used: HashSet<(crate::structure::McidScope, u32)> = HashSet::new();
        for o in ordered.iter_mut() {
            let Some(m) = o.span.mcid else { continue };
            let scope = o.span.mcid_scope.clone().unwrap_or(default_scope.clone());
            let key = (scope, m);
            match actions.get(&key) {
                Some(ActualTextAction::EmitAndSuppress(repl)) => {
                    if emit_used.insert(key) {
                        o.span.text = repl.to_string();
                        o.actualtext_replacement = Some(repl.clone());
                    } else {
                        o.span.text.clear();
                        o.actualtext_replacement = Some(std::sync::Arc::from(""));
                    }
                }
                Some(ActualTextAction::Suppress) => {
                    o.span.text.clear();
                    o.actualtext_replacement = Some(std::sync::Arc::from(""));
                }
                None => {}
            }
        }

        ordered.retain(|o| !o.is_suppressed());
        for (i, o) in ordered.iter_mut().enumerate() {
            o.reading_order = i;
        }
    }

    /// Compute the per-page `MCID → ActualTextAction` map.
    ///
    /// Walks `mcid_order` (the structure-tree's per-page MCID sequence
    /// in pre-order) and groups consecutive covered MCIDs by the
    /// replacement they share. Each group emits ONE replacement at
    /// the first visible-and-not-MC-scope-wins MCID; the rest of the
    /// group is marked `Suppress` (raw glyphs dropped). MCIDs whose
    /// `(page, mcid)` lands in `suppress_only` are always `Suppress`
    /// (their replacement already fired on a different page).
    ///
    /// `visible(mcid)` returns `true` when at least one span carries
    /// the MCID and survives all upstream filters (artifact / OCG /
    /// region). A run with zero visible MCIDs is dropped entirely (no
    /// emission, no suppression — nothing to drop).
    ///
    /// MCIDs in `mc_wins` keep the in-stream MC-scope `/ActualText`
    /// replacement applied by the extractor and are exempt from the
    /// ancestor struct-tree scope; they do not break the run dedup —
    /// the run can still find a non-MC-wins MCID to emit at.
    /// §14.9.4 conformance test for a struct-tree `/ActualText` replacement.
    ///
    /// Per ISO 32000-1 §14.9.4 (pdf.md:39253) an `/ActualText` value "shall be
    /// used as a replacement … providing text that is *equivalent to what a
    /// person would see when viewing the content*"; per §14.8.2.4 NOTE 2
    /// (pdf.md:37380) a conforming reader *may choose* whether to use it. We
    /// decline a replacement that is **destructive**: it would suppress glyphs
    /// carrying alphanumeric (letter/digit, any script) content while itself
    /// carrying none — e.g. a producer tagging whole words with `" "` or `"-"`.
    /// Such a value is not "equivalent to what a person would see", so we keep
    /// the rendered glyphs (extracted via ToUnicode, §14.8.2.4) instead.
    /// Legitimate ActualText — the spec's hyphenation EXAMPLE `(c)`→`k-`,
    /// ligature/soft-hyphen substitution (NOTE 3), any real-character
    /// replacement — is alphanumeric and passes.
    fn actual_text_is_destructive(replacement: &str, covered_glyphs: &str) -> bool {
        covered_glyphs.chars().any(char::is_alphanumeric)
            && !replacement.chars().any(char::is_alphanumeric)
    }

    fn actualtext_actions_for_page<F: Fn(&crate::structure::McidScope, u32) -> bool>(
        idx: Option<&crate::structure::ActualTextIndex>,
        mcid_order: &[(crate::structure::McidScope, u32)],
        visible: F,
        mc_wins: &HashSet<u32>,
        glyph_text: &HashMap<(crate::structure::McidScope, u32), String>,
    ) -> HashMap<(crate::structure::McidScope, u32), ActualTextAction> {
        let mut out: HashMap<(crate::structure::McidScope, u32), ActualTextAction> = HashMap::new();
        let Some(idx) = idx else {
            return out;
        };
        if idx.covered_mcids.is_empty() {
            return out;
        }

        // Two-pass walk to support runs that span the input order
        // perfectly: collect (scope, mcid, replacement?) tuples for
        // covered MCIDs on this page (across all scopes that render on
        // it), then group consecutive replacements.
        //
        // Replacement = None for `suppress_only` entries and for
        // covered keys with no text (defensive — shouldn't happen
        // given the builder invariants).
        let mut entries = Vec::new();
        for (scope, m) in mcid_order {
            let key = (scope.clone(), *m);
            if !idx.covered_mcids.contains(&key) {
                continue;
            }
            if idx.suppress_only.contains(&key) {
                entries.push((scope.clone(), *m, None));
                continue;
            }
            let text = idx.mcid_to_actual_text.get(&key);
            entries.push((scope.clone(), *m, text));
        }

        // A separately marked word or letter is independently visible
        // when its own glyphs confirm the replacement. Do not extrapolate
        // that to placeholders or discretionary hyphens (§14.9.4).
        let confirmed = |i: usize, replacement: &str| {
            let (scope, id, _) = &entries[i];
            replacement.chars().any(char::is_alphanumeric)
                && glyph_text
                    .get(&(scope.clone(), *id))
                    .is_some_and(|ink| ink.trim() == replacement.trim())
        };

        // Walk entries and assign actions per consecutive same-
        // replacement run.
        let mut i = 0usize;
        while i < entries.len() {
            let repl_opt = entries[i].2;
            // Find the end of the consecutive run sharing this
            // replacement (None matches None — i.e. suppress-only runs
            // also collapse).
            let mut j = i + 1;
            // ISO 32000-1 §14.9.4 scopes ActualText to the bearing
            // structure element. The index shares one Arc per element.
            // Equal visible text in siblings still needs separate emissions.
            while j < entries.len()
                && match (entries[j].2, repl_opt) {
                    (Some(a), Some(b)) => {
                        Arc::ptr_eq(a, b) || (a == b && !confirmed(i, b) && !confirmed(j, a))
                    }
                    (None, None) => true,
                    _ => false,
                }
            {
                j += 1;
            }

            if let Some(repl) = repl_opt {
                // §14.9.4 conformance gate (pdf.md:39253 + NOTE 2 pdf.md:37380):
                // if this replacement would suppress alphanumeric glyphs while
                // carrying none itself, it is not "equivalent to what a person
                // would see" — decline it (emit no action for the run) so the
                // rendered glyphs survive. See `actual_text_is_destructive`.
                let run_glyphs: String = entries[i..j]
                    .iter()
                    .filter_map(|e| glyph_text.get(&(e.0.clone(), e.1)))
                    .map(String::as_str)
                    .collect();
                if Self::actual_text_is_destructive(repl, &run_glyphs) {
                    i = j;
                    continue;
                }
                // Find first emit-eligible entry (visible, not MC-wins).
                // MC-wins keys are skipped because their replacement
                // came from the extractor's in-stream BDC /ActualText.
                let mut emit_pick: Option<(crate::structure::McidScope, u32)> = None;
                for entry in &entries[i..j] {
                    if visible(&entry.0, entry.1) && !mc_wins.contains(&entry.1) {
                        emit_pick = Some((entry.0.clone(), entry.1));
                        break;
                    }
                }
                for entry in &entries[i..j] {
                    if mc_wins.contains(&entry.1) {
                        // MC-scope wins: do not touch this MCID at all.
                        // The extractor's inline replacement reaches
                        // output unmodified.
                        continue;
                    }
                    let key = (entry.0.clone(), entry.1);
                    if emit_pick.as_ref() == Some(&key) {
                        out.insert(key, ActualTextAction::EmitAndSuppress(Arc::clone(repl)));
                    } else {
                        out.insert(key, ActualTextAction::Suppress);
                    }
                }
            } else {
                // suppress_only run: every key is suppressed (no
                // emission). MC-wins MCIDs stay untouched.
                for entry in &entries[i..j] {
                    if mc_wins.contains(&entry.1) {
                        continue;
                    }
                    out.insert((entry.0.clone(), entry.1), ActualTextAction::Suppress);
                }
            }

            i = j;
        }
        out
    }

    /// The marked content of a page that stands beside what follows it by
    /// nature (`OrderedContent::goes_across`), from the traversal cache that
    /// the reading order of the page filled.
    pub(crate) fn cached_goes_across_for_page(
        &self,
        page_index: u32,
    ) -> std::collections::HashSet<(crate::structure::McidScope, u32)> {
        let cache = self.structure_content_cache.lock_or_recover();
        let content = cache.as_ref().and_then(|pages| pages.get(&page_index));
        content
            .into_iter()
            .flatten()
            .filter(|item| item.goes_across())
            .filter_map(|item| {
                let scope = item.mcid_scope.clone();
                let page = || crate::structure::McidScope::Page(item.page);
                Some((scope.unwrap_or_else(page), item.mcid?))
            })
            .collect()
    }

    /// Page's MCID reading order from the all-pages traversal cache
    /// (`structure_content_cache`, populated once). `build_context` previously
    /// re-walked the whole tree per page (≈ O(pages²) on a tagged document);
    /// the cached all-pages walk (#608) yields the same per-page order.
    pub(crate) fn cached_mcid_order_for_page(
        &self,
        struct_tree: &crate::structure::StructTreeRoot,
        page_index: u32,
    ) -> Vec<(crate::structure::McidScope, u32)> {
        if self.structure_content_cache.lock_or_recover().is_none() {
            let all_content = crate::structure::traverse_structure_tree_all_pages(struct_tree);
            *self.structure_content_cache.lock_or_recover() = Some(all_content);
        }
        self.structure_content_cache
            .lock_or_recover()
            .as_ref()
            .and_then(|c| c.get(&page_index))
            .map(|content| {
                content
                    .iter()
                    .filter_map(|c| {
                        // Word break markers have mcid=None; skip.
                        let m = c.mcid?;
                        // Page-scoped MCIDs default to Page(c.page) when
                        // the parser didn't capture a scope. New parses
                        // always populate `mcid_scope`; the unwrap_or
                        // is for legacy traversals only.
                        let scope = c
                            .mcid_scope
                            .clone()
                            .unwrap_or(crate::structure::McidScope::Page(c.page));
                        Some((scope, m))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Extract text from a Tagged PDF page using pre-computed structure traversal cache.
    ///
    /// This is the optimized version of `extract_text_structure_order` that uses
    /// the pre-built `structure_content_cache` for O(1) page content lookup instead
    /// of re-traversing the entire structure tree for each page.
    fn extract_text_structure_order_cached_with_spans(
        &self,
        page_index: usize,
        all_spans: Vec<TextSpan>,
        include_artifacts: bool,
    ) -> Result<String> {
        log::debug!(
            "Extracting text using cached structure order for page {}",
            page_index
        );

        if all_spans.is_empty() {
            let mut text = String::new();
            self.append_non_widget_annotation_text(page_index, &mut text);
            return Ok(text);
        }

        // Drop content marked /Artifact (PDF Spec ISO 32000-1:2008
        // §14.8.2.2 — headers, footers, page numbers, decorations) —
        // unless the caller opted in via `include_artifacts` (default
        // true). The geometric branch in `assemble_text_from_spans`
        // applies the same filter; tagged PDFs taking the structure-order
        // path must honour it too, otherwise artifact spans (including
        // any MC-scope `/ActualText` replacements inside an `/Artifact`
        // BDC) leak into output. Untagged-PDF running-header
        // detection runs at document level and feeds the same flag.
        let all_spans: Vec<TextSpan> = if include_artifacts {
            all_spans
        } else {
            all_spans
                .into_iter()
                .filter(|s| s.artifact_type.is_none())
                .collect()
        };

        // Step 2: Build (scope, MCID) → Vec<TextSpan> map.
        //
        // ISO 32000-1:2008 §14.7.4.2 makes an /MCID unique only "within its
        // content stream", so the bare id is not an identity: a page and a
        // Form XObject may each number theirs from 0. Bucketed by bare id, a
        // form's MCID 0 joined the page's MCID 0 and both were emitted at the
        // page element's slot — putting the form's text inside a table cell —
        // while the form's own structure element then found the id already
        // consumed and emitted nothing.
        let default_scope = crate::structure::McidScope::Page(page_index as u32);
        let mut mcid_map: HashMap<(crate::structure::McidScope, u32), Vec<TextSpan>> =
            HashMap::new();
        let mut spans_without_mcid: Vec<TextSpan> = Vec::new();

        for span in all_spans {
            if let Some(mcid) = span.mcid {
                let key = (
                    span.mcid_scope.clone().unwrap_or(default_scope.clone()),
                    mcid,
                );
                mcid_map.entry(key).or_default().push(span);
            } else {
                spans_without_mcid.push(span);
            }
        }

        // Step 3: Get pre-computed ordered content for this page (O(1) lookup)
        let ordered_content_owned: Vec<crate::structure::OrderedContent>;
        let ordered_content = {
            let cache = self.structure_content_cache.lock_or_recover();
            ordered_content_owned = cache
                .as_ref()
                .and_then(|c| c.get(&(page_index as u32)))
                .cloned()
                .unwrap_or_default();
            &ordered_content_owned as &[crate::structure::OrderedContent]
        };

        // Resolve struct-tree-scope `/ActualText` via the mcid-driven
        // action map (see `actualtext_actions_for_page`). The index is
        // built once per document (cached). For untagged documents the
        // map stays empty and the assembler behaves exactly as before.
        let at_index = self.actualtext_index();
        // MC-scope-wins precedence set: MCIDs whose BDC carried inline
        // `/ActualText` keep the in-stream replacement (most specific
        // declaration) and are exempt from ancestor struct-tree
        // emissions.
        let mc_wins: HashSet<u32> = self
            .mc_actualtext_mcids
            .lock_or_recover()
            .get(&page_index)
            .cloned()
            .unwrap_or_default();
        let default_scope = crate::structure::McidScope::Page(page_index as u32);
        let mcid_order: Vec<(crate::structure::McidScope, u32)> = ordered_content
            .iter()
            .filter_map(|c| {
                c.mcid
                    .map(|m| (c.mcid_scope.clone().unwrap_or(default_scope.clone()), m))
            })
            .collect();
        // A reference and the glyphs it names can disagree about scope without
        // colliding: a producer that draws part of a page through a Form
        // XObject numbers one continuous id space across both and references it
        // with bare integers, which resolve to the page's own stream. Match
        // such a reference to the run it names, but only where the bare id is
        // numbered once on each side — see `unambiguous_mcid_scopes`.
        let drawn_once = crate::structure::unambiguous_mcid_scopes(mcid_map.keys());
        let referenced_once = crate::structure::unambiguous_mcid_scopes(mcid_order.iter());
        let bucket_for = |key: &(crate::structure::McidScope, u32)| {
            if !referenced_once.contains_key(&key.1) {
                return mcid_map.contains_key(key).then(|| key.clone());
            }
            crate::structure::resolve_mcid_key(&mcid_map, &drawn_once, key)
        };
        // Per-key rendered glyph text for the §14.9.4 conformance gate.
        let mut glyph_text: HashMap<(crate::structure::McidScope, u32), String> = HashMap::new();
        for (scope, m) in &mcid_order {
            if let Some(sp) = bucket_for(&(scope.clone(), *m)).and_then(|k| mcid_map.get(&k)) {
                let joined: String = sp.iter().map(|s| s.text.as_str()).collect();
                glyph_text
                    .entry((scope.clone(), *m))
                    .or_default()
                    .push_str(&joined);
            }
        }
        let actions = Self::actualtext_actions_for_page(
            at_index.as_deref(),
            &mcid_order,
            |scope, m| bucket_for(&(scope.clone(), m)).is_some(),
            &mc_wins,
            &glyph_text,
        );

        log::debug!(
            "Cached structure content: {} items for page {}, {} MCIDs with spans, {} ActualText actions on this page",
            ordered_content.len(),
            page_index,
            mcid_map.len(),
            actions.len()
        );

        // Step 4: Assemble text in structure order
        let mut text = String::with_capacity(mcid_map.len() * 50);
        let mut prev_span: Option<TextSpan> = None;
        let mut prev_in_table = false;
        let mut consumed_mcids: HashSet<(crate::structure::McidScope, u32)> = HashSet::new();

        for content in ordered_content {
            if content.is_word_break {
                if !text.is_empty() && !text.ends_with(' ') && !text.ends_with('\n') {
                    text.push(' ');
                }
                continue;
            }

            let Some(mcid) = content.mcid else {
                continue;
            };
            // ISO 32000-1 §14.7: a marked-content sequence's MCID is unique
            // within its content stream and is referenced from the structure
            // hierarchy at most once. A malformed struct tree that re-references
            // the same MCID multiple times would otherwise emit that MCID's
            // glyphs once per reference. Emit each MCID once. (A destructive
            // /ActualText replacement — now declined by the §14.9.4 conformance
            // gate — can mask this by collapsing each consecutive run to a
            // single emit.)
            let mcid_scope_key = content.mcid_scope.clone().unwrap_or(default_scope.clone());
            let content_key = (mcid_scope_key.clone(), mcid);
            if !consumed_mcids.insert(content_key.clone()) {
                continue;
            }
            // The bucket this reference names, which is not always its own key.
            let bucket_key = bucket_for(&content_key);

            match actions.get(&(mcid_scope_key, mcid)) {
                Some(ActualTextAction::EmitAndSuppress(repl)) => {
                    if let Some(k) = bucket_key {
                        consumed_mcids.insert(k);
                    }
                    if !text.is_empty() && !text.ends_with(' ') && !text.ends_with('\n') {
                        text.push('\n');
                    }
                    text.push_str(repl);
                    continue;
                }
                Some(ActualTextAction::Suppress) => {
                    if let Some(k) = bucket_key {
                        consumed_mcids.insert(k);
                    }
                    continue;
                }
                None => {}
            }

            if let Some(spans) = bucket_key.as_ref().and_then(|k| mcid_map.get(k)) {
                if let Some(k) = bucket_key.clone() {
                    consumed_mcids.insert(k);
                }
                let rtl_run = Self::mcid_run_is_pure_rtl(spans);
                // Repair the cross-span Arabic glyph-interleave defect (zero-width
                // mark/consonant spans landing at word edges) before ordering.
                let merged_rtl = Self::merge_interleaved_rtl_lines(spans);
                let use_spans: &[crate::layout::TextSpan] = merged_rtl.as_deref().unwrap_or(spans);
                for span in Self::order_mcid_spans(use_spans) {
                    if let Some(prev) = &prev_span {
                        let y_diff = (prev.bbox.y - span.bbox.y).abs();
                        if y_diff > Self::same_line_threshold(prev, span) {
                            // Suppress the break when a Hangul eojeol wrapped
                            // mid-syllable (no inter-eojeol space at the wrap), so
                            // the word stays whole for word-segmentation scoring.
                            if !Self::hangul_midword_line_wrap(&text, prev, span) {
                                Self::push_line_breaks(
                                    &mut text,
                                    prev,
                                    span,
                                    y_diff,
                                    content.in_table && prev_in_table,
                                );
                            }
                        } else if Self::should_insert_space(prev, span)
                            || Self::stacked_cell_needs_space(prev, span)
                        {
                            text.push(' ');
                        }
                    }

                    Self::push_span_text_bidi(&mut text, span, rtl_run);
                    prev_span = Some(span.clone());
                    prev_in_table = content.in_table;
                }
            }
        }

        // Append spans with MCIDs not referenced by the structure tree
        let mut unconsumed: Vec<(&(crate::structure::McidScope, u32), &Vec<TextSpan>)> = mcid_map
            .iter()
            .filter(|(key, _)| !consumed_mcids.contains(*key))
            .collect();
        // Deterministic order: by id, then by scope, so two streams that both
        // number from 0 still append in a stable sequence.
        unconsumed.sort_by(|a, b| {
            a.0 .1
                .cmp(&b.0 .1)
                .then_with(|| format!("{:?}", a.0 .0).cmp(&format!("{:?}", b.0 .0)))
        });
        if !unconsumed.is_empty() {
            log::debug!(
                "Appending {} unreferenced MCIDs (e.g., from Form XObjects without StructParents)",
                unconsumed.len()
            );
            for (_mcid, spans) in &unconsumed {
                let rtl_run = Self::mcid_run_is_pure_rtl(spans);
                for span in *spans {
                    if let Some(prev) = &prev_span {
                        let y_diff = (prev.bbox.y - span.bbox.y).abs();
                        if y_diff > Self::same_line_threshold(prev, span) {
                            text.push('\n');
                        } else if Self::should_insert_space(prev, span) {
                            text.push(' ');
                        }
                    }
                    Self::push_span_text_bidi(&mut text, span, rtl_run);
                    prev_span = Some(span.clone());
                }
            }
        }

        // Append any spans without MCID (including widget/form field spans) sorted by position
        if !spans_without_mcid.is_empty() {
            log::debug!(
                "Found {} text spans without MCID (including form field widgets) - appending sorted by position",
                spans_without_mcid.len()
            );
            // Row-aware sort: Y-band descending (top→bottom), then X ascending.
            crate::utils::sort_by_row_band(&mut spans_without_mcid, |s| s.bbox.y, |s| s.bbox.x);
            for span in &spans_without_mcid {
                if let Some(prev) = &prev_span {
                    let y_diff = (prev.bbox.y - span.bbox.y).abs();
                    if y_diff > Self::same_line_threshold(prev, span) {
                        text.push('\n');
                    } else if Self::should_insert_space(prev, span) {
                        text.push(' ');
                    }
                }
                Self::push_span_text_bidi(&mut text, span, false);
                prev_span = Some(span.clone());
            }
        }

        // Annotation text is already included via annotation_content_spans() in
        // extract_spans() — do NOT call append_non_widget_annotation_text() here
        // (would cause double-emission of all annotation text).

        Ok(text)
    }

    /// Let the header pass hand off spans to the page reader. The caller must
    /// already have established that page order cannot change font selection.
    pub fn reuse_header_spans(&mut self) {
        self.reuse_header_spans = true;
    }

    /// Share only the running header and footer positions with a fresh
    /// copy whose sole update removes the catalog's structure tags.
    /// The scan uses raw spans and media boxes, before structure order
    /// and tag replacements. Each document keeps its own span and font
    /// caches. Fall back to a new scan on a rebuilt or changed page tree.
    pub fn reuse_running_headers_from(&mut self, source: &Self) {
        let signatures = source.running_artifact_signatures.lock_or_recover().clone();
        let Some(signatures) = signatures else { return };
        let root = |doc: &Self| doc.trailer.as_dict()?.get("Root")?.as_reference();
        let Some(catalog) = root(source) else { return };
        if self.is_encrypted()
            || source.is_encrypted()
            || root(self) != Some(catalog)
            || !self.source_bytes.starts_with(&source.source_bytes)
            || self.xref.len() != source.xref.len()
            || source
                .xref
                .all_object_numbers()
                .any(|id| id != catalog.id && self.xref.get(id) != source.xref.get(id))
        {
            return;
        }
        let Ok(Object::Dictionary(mut expected)) = source.load_object(catalog) else {
            return;
        };
        expected.remove("StructTreeRoot");
        expected.remove("MarkInfo");
        if self.load_object(catalog).ok() == Some(Object::Dictionary(expected)) {
            self.running_artifact_signatures
                .lock_or_recover()
                .get_or_insert(signatures);
            // Modified by DocTwill: the size of the text goes with them.
            *self.running_text_size.lock_or_recover() = *source.running_text_size.lock_or_recover();
        }
    }

    /// Extract text spans from a page (PDF spec compliant - RECOMMENDED).
    ///
    /// This is the recommended method for text extraction. It extracts complete
    /// text strings as the PDF provides them via Tj/TJ operators, following the
    /// PDF specification ISO 32000-1:2008.
    ///
    /// # Benefits over extract_chars
    /// - Avoids overlapping character issues
    /// - Preserves PDF's text positioning intent
    /// - More robust for complex layouts
    /// - Matches industry best practices (PyMuPDF, etc.)
    ///
    /// # Arguments
    ///
    /// * `page_index` - Zero-based page index
    ///
    /// # Returns
    ///
    /// Vector of TextSpan objects in reading order
    pub fn extract_spans(&self, page_index: usize) -> Result<Vec<crate::layout::TextSpan>> {
        let (mut spans, drawings) = self.page_spans(page_index)?;
        if !drawings.is_empty() {
            let side = spans.split_off(body_len(&spans));
            spans.extend(drawings.iter().flatten().cloned());
            Self::sort_spans_by_snapped_rows(&mut spans);
            let angled: Vec<_> = spans.extract_if(.., |s| s.is_slanted()).collect();
            spans.extend(side);
            spans.extend(angled);
        }
        Ok(spans)
    }

    /// Body, diagonal lines and placed drawings for the document loader.
    pub fn page_layout(
        &self,
        page_index: usize,
    ) -> Result<(Vec<TextSpan>, Vec<TextSpan>, Arc<Vec<Vec<TextSpan>>>)> {
        let (mut spans, drawings) = self.page_spans(page_index)?;
        let side = spans.split_off(body_len(&spans));
        Ok((spans, side, drawings))
    }

    fn page_spans(&self, page_index: usize) -> Result<(Vec<TextSpan>, Arc<Vec<Vec<TextSpan>>>)> {
        // Serve repeat per-page extractions from cache (the converters reach
        // here twice per page; see `page_spans_cache`).
        if let Some(cached) = self.page_spans_cache.lock_or_recover().get(&page_index) {
            return Ok(((*cached.0).clone(), Arc::clone(&cached.1)));
        }
        let pending = self
            .pending_spans
            .lock_or_recover()
            .pages
            .remove(&page_index);
        let page = match pending {
            Some(page) => page.into_raw(),
            None => self.extract_spans_raw(page_index, PendingSpans::LIMIT)?.0,
        };
        if let Some(chars) = page.glyphs {
            self.cache_chars(page_index, chars);
        }
        let spans = self.postprocess_spans(page_index, page.spans)?;
        let drawings = Arc::new(page.drawings);
        self.page_spans_cache
            .lock_or_recover()
            .insert(page_index, (Arc::new(spans.clone()), Arc::clone(&drawings)));
        Ok((spans, drawings))
    }

    /// Return the runs that can share page axes and those read separately.
    /// Split before a dominant quarter turn can clear the run angles or a
    /// word can lose its writing direction on the way into a table.
    pub fn layout_spans(&self, page_index: usize) -> Result<(Vec<TextSpan>, Vec<TextSpan>)> {
        let mut spans = self.extract_spans(page_index)?;
        let side = spans.split_off(body_len(&spans));
        Ok((spans, side))
    }

    fn append_slanted(
        &self,
        page: usize,
        mut side: Vec<TextSpan>,
        options: &crate::converters::ConversionOptions,
        text: &mut String,
    ) {
        if side.is_empty() {
            return;
        }
        if !options.include_artifacts {
            side.retain(|s| s.artifact_type.is_none());
        }
        let mut side = Self::apply_region_filters(side, options);
        self.apply_actualtext_to_spans(page, &mut side);
        for (_, line) in slanted_lines(side) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&line);
        }
    }

    /// Map a span rectangle (already translated so the page origin is at
    /// `(0, 0)`) through a clockwise page `/Rotate` of `rot` degrees, returning
    /// the axis-aligned bounding box in the displayed coordinate frame.
    ///
    /// `page_w` / `page_h` are the unrotated page dimensions; for 90° / 270° the
    /// displayed page is `page_h × page_w`. Per ISO 32000-1:2008 §7.7.3.3 the
    /// rotation is clockwise and §8.3.3 gives the point transform. `rot` must be
    /// a normalised multiple of 90 (`0/90/180/270`); any other value returns the
    /// rectangle unchanged. `rot == 0` is the identity and `rot == 180` is
    /// numerically identical to the legacy mirror, preserving byte-for-byte
    /// output for unrotated and 180° pages.
    pub(crate) fn rotate_span_bbox(
        bbox: crate::geometry::Rect,
        rot: i32,
        page_w: f32,
        page_h: f32,
    ) -> crate::geometry::Rect {
        // Map a point (y-up) by the clockwise display rotation.
        let map = |x: f32, y: f32| -> (f32, f32) {
            match rot {
                90 => (y, page_w - x),
                180 => (page_w - x, page_h - y),
                270 => (page_h - y, x),
                _ => (x, y),
            }
        };
        let (ax, ay) = map(bbox.x, bbox.y);
        let (bx, by) = map(bbox.x + bbox.width, bbox.y + bbox.height);
        crate::geometry::Rect::new(ax.min(bx), ay.min(by), (ax - bx).abs(), (ay - by).abs())
    }

    /// Map a single span's bbox into the displayed frame for a `/Rotate`d page
    /// (translate to origin → [`rotate_span_bbox`] → translate back).
    fn map_span_into_rotated_frame(
        s: &mut crate::layout::TextSpan,
        rot: i32,
        llx: f32,
        lly: f32,
        w: f32,
        h: f32,
    ) {
        let rel =
            crate::geometry::Rect::new(s.bbox.x - llx, s.bbox.y - lly, s.bbox.width, s.bbox.height);
        let m = Self::rotate_span_bbox(rel, rot, w, h);
        s.bbox.x = llx + m.x;
        s.bbox.y = lly + m.y;
        s.bbox.width = m.width;
        s.bbox.height = m.height;
        // `rotation_degrees` stays raw (downstream passes select on it), so
        // record the applied rotation for `TextSpan::page_bbox` — otherwise it
        // would re-rotate the already-mapped rect (#806).
        s.page_rotation_applied = rot;
    }

    /// Order rotated runs that were segregated out of the horizontal reading
    /// flow. Spans drawn with a rotated text matrix (`rotation_degrees != 0`)
    /// break the axis-aligned assumptions of the row-band / XY-cut sort, so they
    /// are pulled out, ordered here, and appended as their own blocks. Runs are
    /// grouped by rotation (first-seen group order preserved); within a group
    /// each span's origin is rotated back into an upright frame and the standard
    /// row-aware comparator (top→bottom, left→right) is applied there.
    pub(crate) fn order_rotated_blocks(
        spans: Vec<crate::layout::TextSpan>,
    ) -> Vec<crate::layout::TextSpan> {
        let mut groups: Vec<(f32, Vec<crate::layout::TextSpan>)> = Vec::new();
        for s in spans {
            let key = s.rotation_degrees;
            match groups.iter_mut().find(|(k, _)| (*k - key).abs() < 0.5) {
                Some(g) => g.1.push(s),
                None => groups.push((key, vec![s])),
            }
        }
        let mut out = Vec::new();
        for (deg, mut group) in groups {
            let (sin, cos) = (-deg).to_radians().sin_cos();
            // Upright frame: rotate each origin by -deg, then read top→bottom,
            // left→right exactly as horizontal text.
            group.sort_by(|a, b| {
                let ax = a.bbox.x * cos - a.bbox.y * sin;
                let ay = a.bbox.x * sin + a.bbox.y * cos;
                let bx = b.bbox.x * cos - b.bbox.y * sin;
                let by = b.bbox.x * sin + b.bbox.y * cos;
                crate::utils::row_aware_span_cmp(ay, ax, by, bx)
            });
            out.extend(group);
        }
        out
    }

    /// Re-attach an oversized lone leading capital (a drop-cap / table-title
    /// initial that the producer set in a larger font, so it became its own
    /// span) to the body run immediately to its right on the same line —
    /// otherwise reading-order strands it (`TABLE` → `T` … `ABLE`).
    ///
    /// Conservative gates so prose drop-caps / standalone capitals aren't glued
    /// to the wrong word: the candidate must be a single uppercase ASCII letter
    /// at ≥1.5× the body run's font size, its right edge within ~0.3 em of the
    /// body's left edge, vertically overlapping it, and the body must start with
    /// a letter. Runs in raw span order before reading-order sorting.
    fn merge_drop_cap_initials(spans: &mut Vec<crate::layout::TextSpan>) {
        let n = spans.len();
        if n < 2 {
            return;
        }
        // A genuine drop cap is oversized relative to the page's *normal* body
        // text, not merely relative to its right-hand neighbor. Inline math such
        // as "A_st" pairs a normal-size capital with a shrunken subscript; gating
        // on the neighbor alone would treat that capital as oversized and glue
        // "A" + "st" into "Ast". Anchor the size gate to the median size of
        // multi-character spans (real words) so a body-size capital cannot
        // qualify.
        let mut body_sizes: Vec<f32> = spans
            .iter()
            .filter(|s| s.font_size > 0.0 && s.text.chars().nth(1).is_some())
            .map(|s| s.font_size)
            .collect();
        if body_sizes.is_empty() {
            return;
        }
        body_sizes.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        let body_size = body_sizes[body_sizes.len() / 2];

        // Span indices sorted by left edge, and the widest font on the page, so
        // each initial only probes spans whose left edge falls in its narrow
        // candidate x-window (was a full O(n) rescan per initial). A continuation
        // satisfies `gap in [-fs*0.5, fs*0.12]`, i.e. its left edge is within
        // [init_right - max_fs*0.5, init_right + max_fs*0.12]; using the page max
        // font widens the window conservatively, and the exact per-candidate gap
        // test below reproduces the original filter — so this is byte-identical.
        let order: Vec<usize> = {
            let mut o: Vec<usize> = (0..n).collect();
            o.sort_by(|&a, &b| crate::utils::safe_float_cmp(spans[a].bbox.x, spans[b].bbox.x));
            o
        };
        let max_fs = spans.iter().map(|s| s.font_size).fold(0.0_f32, f32::max);

        // For each initial candidate, the closest qualifying body span to its right.
        let mut target: Vec<Option<usize>> = vec![None; n];
        for i in 0..n {
            let init = &spans[i];
            if init.text.chars().count() != 1 || init.font_size <= 0.0 {
                continue;
            }
            if !init
                .text
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase())
            {
                continue;
            }
            if init.font_size < body_size * 1.5 {
                continue; // initial must be clearly oversized vs normal body text
            }
            let init_right = init.bbox.x + init.bbox.width;
            // Candidates: spans whose left edge is in the conservative window.
            // Collect their indices and visit in ASCENDING ORIGINAL ORDER so the
            // strict-`<` min keeps the same first-wins tie-break as the old scan.
            let lo_x = init_right - max_fs * 0.5;
            let hi_x = init_right + max_fs * 0.12;
            let lo = order.partition_point(|&k| spans[k].bbox.x < lo_x);
            let hi = order.partition_point(|&k| spans[k].bbox.x <= hi_x);
            let mut cands: Vec<usize> = order[lo..hi].to_vec();
            cands.sort_unstable();
            let mut best: Option<usize> = None;
            let mut best_gap = f32::MAX;
            for &j in &cands {
                let body = &spans[j];
                if j == i || body.font_size <= 0.0 {
                    continue;
                }
                if !body.text.chars().next().is_some_and(|c| c.is_alphabetic()) {
                    continue;
                }
                // Continuation shares the initial's baseline (same text line). A
                // tall oversized initial also vertically overlaps the line *above*
                // it, so a raw bbox-overlap test would let it reach up and steal a
                // word from the previous line (alice_old: the 16.8pt "A" of "A very
                // heavy weight" overlapping "Or if" → "OrAif"). Baseline proximity
                // (≈ bbox bottom) keeps the merge on the initial's own line.
                if (init.bbox.y - body.bbox.y).abs() > body.font_size * 0.5 {
                    continue;
                }
                // Body immediately to the right, essentially touching. A genuine
                // oversized initial is the first glyph of one word ("T" of
                // "TABLE", "P" of "PENALTY"), so its continuation begins within a
                // hair of the initial's advance — never across a word space. A
                // word-space gap (~0.25 em) would wrongly glue a standalone "A"
                // or "I" onto the next word ("A Perspective" → "APerspective"),
                // so the upper bound stays well below it.
                let gap = body.bbox.x - init_right;
                if gap < -body.font_size * 0.5 || gap > body.font_size * 0.12 {
                    continue;
                }
                if gap.abs() < best_gap {
                    best_gap = gap.abs();
                    best = Some(j);
                }
            }
            target[i] = best;
        }

        let mut taken = vec![false; n];
        let mut remove = vec![false; n];
        for i in 0..n {
            let Some(j) = target[i] else { continue };
            if taken[j] || remove[j] || remove[i] {
                continue; // a body receives at most one initial
            }
            taken[j] = true;
            remove[i] = true;
            let init_text = spans[i].text.clone();
            let init_left = spans[i].bbox.x;
            let body = &mut spans[j];
            body.text = format!("{init_text}{}", body.text);
            let right = body.bbox.x + body.bbox.width;
            body.bbox.x = init_left.min(body.bbox.x);
            body.bbox.width = right - body.bbox.x;
        }
        let mut k = 0;
        spans.retain(|_| {
            let keep = !remove[k];
            k += 1;
            keep
        });
    }

    /// True for Computer-Modern (`CM*`) or symbol font names, after stripping a
    /// `ABCDEF+` subset tag. Used to scope the `¬`→`.` decimal recovery.
    fn is_cm_or_symbol_font(font_name: &str) -> bool {
        let base = font_name.split('+').next_back().unwrap_or(font_name);
        let lower = base.to_ascii_lowercase();
        lower.starts_with("cm") || lower.contains("symbol")
    }

    /// Replace a `¬` (U+00AC) that a math subset drew from its `logicalnot`
    /// slot as a decimal point. Two shapes are recovered:
    ///
    ///   - `digit ¬ digit`         → `digit.digit` (e.g. `1¬00` → `1.00`)
    ///   - `digit ¬ <space> digit` → `digit.digit` (e.g. `1¬ 00` → `1.00`)
    ///
    /// The second form covers subsets that emit a single space between the
    /// decimal glyph and the fractional digits; the lone separating space is
    /// dropped so the number reads as one token. The leading digit must abut
    /// `¬` directly in both shapes, so a genuinely spaced negation (`5 ¬ 3`,
    /// `A ¬ B`) is left untouched. Every other `¬` is preserved.
    fn fix_digit_logicalnot_decimal(text: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\u{00AC}' && i > 0 && chars[i - 1].is_ascii_digit() {
                // Unspaced: digit ¬ digit.
                if chars.get(i + 1).is_some_and(|n| n.is_ascii_digit()) {
                    out.push('.');
                    i += 1;
                    continue;
                }
                // Spaced: digit ¬ <single space> digit — drop the lone space.
                if chars.get(i + 1) == Some(&' ')
                    && chars.get(i + 2).is_some_and(|n| n.is_ascii_digit())
                {
                    out.push('.');
                    i += 2; // skip the ¬ and the single separating space
                    continue;
                }
            }
            out.push(c);
            i += 1;
        }
        out
    }

    /// Drop spans whose bbox lies ENTIRELY outside the page's visible region —
    /// the CropBox reduced to the MediaBox (`get_page_visible_box`).
    ///
    /// PDFs that reuse one big Form XObject across pages (ExpertPdf and similar
    /// tools - see issue B1 / nougat_005.pdf) rely on the content stream's `W n`
    /// clip rectangle to hide the off-page portion. The text extractor does not
    /// honour `W n` yet, so without this filter a page emits every page's worth of
    /// spans at distinct but out-of-bounds Y coordinates.
    ///
    /// The CropBox matters for the same reason. A book made from a print
    /// master keeps the compositor's slug line and the proof's marginal line
    /// numbers in the content stream and crops them off with the CropBox
    /// (Table 30, `docs/spec/pdf.md:5761`: contents "shall be clipped" to it
    /// when displayed). No reader sees them, the renderer here does not paint
    /// them, and left in the text they land between a wrap hyphen and its line
    /// break, where they stop the halves of the word from being rejoined.
    ///
    /// Spans that even PARTIALLY overlap the box are kept, so legitimate
    /// bleed / trim-mark content is never dropped.
    ///
    /// `get_page_visible_box` returns `(llx, lly, urx, ury)` - absolute corner
    /// coordinates per ISO 32000-1 s7.7.3.3, NOT `(x, y, width, height)`.
    fn drop_offpage_spans(&self, page_index: usize, spans: &mut Vec<crate::layout::TextSpan>) {
        spans.retain(self.on_page(page_index));
    }

    pub(crate) fn on_page(&self, page_index: usize) -> impl Fn(&crate::layout::TextSpan) -> bool {
        let area = self
            .get_page_visible_box(page_index)
            .ok()
            .map(|(llx, lly, urx, ury)| {
                const EDGE_TOLERANCE_PT: f32 = 2.0;
                // Normalise corners: some producers write the MediaBox with swapped
                // corners (e.g. `[0 792 612 0]`, ury < lly). Taking min/max makes the
                // bounds correct either way - without this a swapped box inverts the
                // test below and drops the whole page's legitimate text.
                let left = llx.min(urx) - EDGE_TOLERANCE_PT;
                let right = llx.max(urx) + EDGE_TOLERANCE_PT;
                let bottom = lly.min(ury) - EDGE_TOLERANCE_PT;
                let top = lly.max(ury) + EDGE_TOLERANCE_PT;
                (left, right, bottom, top)
            });
        move |span| {
            area.is_none_or(|(left, right, bottom, top)| {
                let b = if span.is_slanted() {
                    span.page_bbox()
                } else {
                    span.bbox
                };
                // W2 is a displacement on the writing axis (§9.7.4.3).
                // For an upright column the recorded advance runs along y,
                // usually downwards. Only its em box extends across x.
                if span.wmode == 1 && span.rotation_degrees == 0.0 {
                    let half_em = b.height.abs() * 0.5;
                    let end = b.y + b.width;
                    return b.x + half_em > left
                        && b.x - half_em < right
                        && b.y.max(end) > bottom
                        && b.y.min(end) < top;
                }
                let sx1 = b.x;
                let sx2 = b.x + b.width;
                let sy1 = b.y;
                let sy2 = b.y + b.height;
                sx2 > left && sx1 < right && sy2 > bottom && sy1 < top
            })
        }
    }

    /// Number of unmapped glyphs and their fonts after extracting the page.
    pub fn unmapped_glyphs(&self, page_index: usize) -> (usize, Vec<String>) {
        let mut count = 0;
        let mut fonts = Vec::new();
        if let Some(sources) = self.unmapped_fonts.lock_or_recover().get(&page_index) {
            for source in sources.values() {
                count += source.count;
                for name in &source.fonts {
                    if fonts.len() < 16 && !fonts.contains(name) {
                        fonts.push(name.clone());
                    }
                }
            }
        }
        (count, fonts)
    }

    /// A missing word warrants reading the page again. An isolated sign
    /// still gets a warning but does not displace a good native reading.
    pub fn has_unreadable_run(&self, page: usize) -> bool {
        self.unmapped_fonts
            .lock_or_recover()
            .get(&page)
            .is_some_and(|sources| sources.values().any(|s| s.adjacent))
    }

    pub(crate) fn default_off(&self) -> &HashSet<String> {
        self.default_off
            .get_or_init(|| crate::optional_content::compute_default_off_ocgs(self))
    }

    /// Fonts whose text required a substitute encoding on this page.
    pub fn substitute_fonts(&self, page: usize) -> Vec<String> {
        self.substitute_fonts
            .lock_or_recover()
            .get(&page)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn note_substitute(&self, page: usize, font: &str, encoding: &str) {
        let mut pages = self.substitute_fonts.lock_or_recover();
        let names = pages.entry(page).or_default();
        if names.len() < 16 {
            let name: String = font.chars().filter(|c| !c.is_control()).take(127).collect();
            let name = format!("{name} ({encoding})");
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }

    /// A missing glyph must not become a word or affect baseline grouping.
    /// Inspect raw, visible runs before merging them with their neighbours.
    pub(crate) fn omit_unmapped(
        &self,
        page_index: usize,
        appearance: Option<ObjectRef>,
        spans: &mut Vec<crate::layout::TextSpan>,
        fonts: &[Option<Arc<crate::fonts::FontInfo>>],
    ) {
        if !spans.iter().any(|s| s.text.contains('\u{fffd}')) {
            return;
        }
        // Only test visibility for the warning. Running the page crop early
        // would change how unrelated runs on this page are grouped.
        let visible = self.on_page(page_index);
        let mut missing = Vec::new();
        let mut count = 0;
        let mut adjacent = false;
        let mut end: Option<(f32, f32, f32)> = None;
        spans.retain_mut(|span| {
            let prior = end.take();
            if !span.text.contains('\u{fffd}') {
                return true;
            }
            // Appearance coordinates are local to the annotation's box.
            if appearance.is_none() && !visible(span) {
                return false;
            }
            count += span.text.matches('\u{fffd}').count();
            adjacent |= span.text.contains("\u{fffd}\u{fffd}");
            // Two show operators may meet at the same pen position.
            // Allow less than a word space, not a column or a new line.
            if span.wmode == 0 && span.rotation_degrees == 0. {
                let b = span.bbox;
                if span.text.starts_with('\u{fffd}') {
                    adjacent |= prior.is_some_and(|(x, y, size)| {
                        let tolerance = size.min(span.font_size.abs()) * 0.25;
                        (x - b.x).abs() < tolerance && (y - b.y).abs() < tolerance
                    });
                }
                if span.text.ends_with('\u{fffd}') {
                    end = Some((b.x + b.width, b.y, span.font_size.abs()));
                }
            }
            // Bound the size of a diagnostic even for files with a new font
            // per word or excessively long PDF names (Annex C, 127 bytes).
            if missing.len() < 16 {
                let name: String = fonts
                    .get(span.sequence)
                    .and_then(Option::as_ref)
                    .map(|f| f.base_font.as_str())
                    .filter(|b| !b.is_empty() && *b != "Unknown")
                    .unwrap_or(&span.font_name)
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(127)
                    .collect();
                if !missing.contains(&name) {
                    missing.push(name);
                }
            }
            // An unreadable run between words or numbers is a boundary.
            // Two operands must not silently become a single number. In
            // a run of signs, leave the original spacing alone.
            if span.text.chars().any(char::is_alphanumeric) {
                span.text = span.text.trim_matches('\u{fffd}').replace('\u{fffd}', " ");
            } else {
                span.text.retain(|c| c != '\u{fffd}');
            }
            !span.text.trim().is_empty()
        });
        if !missing.is_empty() {
            self.unmapped_fonts
                .lock_or_recover()
                .entry(page_index)
                .or_default()
                .insert(
                    appearance.map(|id| (id.id, id.r#gen)),
                    UnreadableText {
                        count,
                        fonts: missing,
                        adjacent,
                    },
                );
        }
    }

    fn postprocess_spans(
        &self,
        page_index: usize,
        raw_spans: Vec<crate::layout::TextSpan>,
    ) -> Result<Vec<crate::layout::TextSpan>> {
        let mut spans = raw_spans;

        self.drop_offpage_spans(page_index, &mut spans);
        let side = spans.split_off(body_len(&spans));

        // Recover decimal points mis-decoded as `¬` (U+00AC) in Computer-Modern
        // math subsets, where the `/Differences` names the decimal slot
        // `logicalnot`. Only a `¬` sitting *directly between two digits* (no
        // space) is rewritten — real logic/set `¬` is always spaced, so this
        // cannot corrupt it.
        for span in &mut spans {
            if Self::is_cm_or_symbol_font(&span.font_name) && span.text.contains('\u{00AC}') {
                span.text = Self::fix_digit_logicalnot_decimal(&span.text);
            }
        }

        // Re-attach oversized lone leading capitals to their word before the
        // reading-order sort can strand them (drop-cap / table-title initials).
        Self::merge_drop_cap_initials(&mut spans);

        // Apply page /Rotate to span geometry BEFORE reading-order sorting.
        //
        // A page with a /Rotate entry must be read in its DISPLAYED orientation
        // or the row-aware sort emits text in the wrong order (pdf.js issue14415
        // is a 180° English page that otherwise comes out word- and line-reversed).
        //
        // The transform is applied selectively, because a rotated page carries two
        // very different kinds of run, distinguished by each span's own
        // `rotation_degrees` (the content-stream text-matrix rotation):
        //
        // * **Horizontal content (`rotation_degrees == 0`) on a rotated page** —
        //   e.g. a landscape table stored rotated (`/Rotate 90`, MediaBox already
        //   landscape) or an upright page with `/Rotate 180` (`habibi-rotated.pdf`).
        //   This text is already horizontal and upright in raw user space, so it
        //   reads and groups correctly THERE. Rotating its bbox by ±90° collapses
        //   perpendicular columns into one band (#804), and mirroring it by 180°
        //   reverses word and line order backwards. These are LEFT RAW — matching
        //   `extract_chars`, which also returns raw coordinates.
        //
        // * **Rotated content (`rotation_degrees == ±90` or `180`) on a rotated page** —
        //   e.g. a chart axis, a sideways table, or a whole page authored rotated
        //   in a MediaBox with `/Rotate` (`90`/`180`/`270`) to present it upright.
        //   Here the page `/Rotate` must be applied so it COMBINES with the content
        //   rotation (which `order_rotated_blocks` undoes for ordering) into the
        //   correct upright displayed frame; leaving it raw reads the page sideways
        //   or upside-down. These ARE mapped.
        //
        // Captured so the same transform is applied to annotation spans appended
        // later (their /Rect is in unrotated page space too). `None` for rot == 0
        // or unknown media box — those pages keep raw geometry.
        let page_rotation: Option<(i32, f32, f32, f32, f32)> =
            match self.get_page_media_box(page_index) {
                Ok((llx, lly, urx, ury)) => {
                    let rot = self
                        .get_page_rotation(page_index)
                        .unwrap_or(0)
                        .rem_euclid(360);
                    matches!(rot, 90 | 180 | 270).then_some((rot, llx, lly, urx - llx, ury - lly))
                }
                Err(_) => None,
            };
        // A half turn maps rotated spans while glyph origins stay in raw
        // coordinates. Compare the accents before the two frames diverge.
        let half_turn = matches!(page_rotation, Some((180, ..)))
            && spans.iter().any(|s| s.rotation_degrees != 0.0);
        if half_turn
            && spans.iter().any(|s| {
                s.text
                    .chars()
                    .next()
                    .and_then(Self::combining_for)
                    .is_some()
            })
        {
            self.stamp_char_x_offsets(page_index, &mut spans, !side.is_empty(), true);
            spans.retain(|s| !s.text.is_empty());
        }
        if let Some((rot, llx, lly, w, h)) = page_rotation {
            for s in spans.iter_mut() {
                // Only map runs whose own content is rotated; horizontal
                // content (`rotation_degrees == 0`) stays in raw user space
                // (see rationale above).
                if s.rotation_degrees == 0.0 {
                    continue;
                }
                Self::map_span_into_rotated_frame(s, rot, llx, lly, w, h);
            }
        }

        // Tategaki (vertical writing) intercept. Pages whose majority of
        // spans were emitted under WMode 1 (font /Encoding ends in -V or
        // the CMap declares /WMode 1) need right-to-left, top-to-bottom
        // ordering. Row-aware / XY-cut sorts assume horizontal flow and
        // scramble vertical text; per-span wmode lets us route just those
        // pages through a tategaki comparator while leaving every existing
        // horizontal corpus untouched.
        let vertical_count = spans.iter().filter(|s| s.wmode == 1).count();
        if !spans.is_empty() && vertical_count * 2 >= spans.len() {
            // See `crate::utils::sort_vertical_tategaki` for the
            // column-clustering algorithm and the total-order rationale.
            spans = crate::utils::sort_vertical_tategaki(spans, |s| &s.bbox);
        } else if let Some(ordered) = Self::sidebar_body_reading_order(&spans) {
            // RW-1: narrow-sidebar + wide-body first pages (full-width title band
            // over a metadata sidebar + body). Handled before the XY-cut so the
            // title is not sliced along the body gutter (§14.8.3).
            spans = ordered;
        } else if Self::is_multi_column_page(&spans) {
            use crate::pipeline::reading_order::{
                ReadingOrderContext as ROContext, ReadingOrderStrategy, XYCutStrategy,
            };
            let strategy = XYCutStrategy::new();
            let context = ROContext::new().with_page(page_index as u32);
            // Clone needed: apply() takes ownership, and the Err branch
            // falls back to sorting the original vec in place.
            match strategy.apply(spans.clone(), &context) {
                Ok(ordered) => {
                    spans = ordered.into_iter().map(|o| o.span).collect();
                }
                Err(e) => {
                    log::debug!(
                        "XY-cut reading order failed on page {page_index} ({e}), \
                         falling back to row-aware sort"
                    );
                    Self::sort_spans_by_snapped_rows(&mut spans);
                    Self::reorder_rowspan_labels(&mut spans);
                }
            }
        } else {
            // Row-aware sort: Y-band descending (top→bottom), X ascending
            // within a row.
            //
            // The row key is `snap_baselines_to_rows`, not each span's own
            // baseline. Banding a baseline on its own puts a row that mixes
            // font sizes into two rows: the larger run's baseline sits below
            // the smaller run's by the difference in their descent, which on a
            // 5 pt label beside an 8 pt name is 3.3 pt — further than the row
            // spacing itself, so the name banded with the row below the one it
            // is printed on.
            Self::sort_spans_by_snapped_rows(&mut spans);
            // Lift multi-row-spanning labels to the top of their block.
            Self::reorder_rowspan_labels(&mut spans);
        }

        // Per-span rotation firewall. Runs drawn with a rotated text matrix
        // (the vertical `arXiv:…` margin stamp, figure/axis labels, rotated
        // table headers, transit-poster route names) break the axis-aligned
        // row-band / XY-cut assumptions, so interleaving them with the
        // horizontal flow scrambles reading order. The reordering above ran on
        // the FULL span set (so its column/XY-cut decisions are unchanged — the
        // horizontal body keeps its exact baseline order); now stably lift the
        // rotated runs out (preserving horizontal order) and re-append them as
        // their own blocks, each ordered in an upright frame. No-op (and
        // byte-identical) when the page has no rotated spans.
        if spans.iter().any(|s| s.rotation_degrees != 0.0) {
            let rotated: Vec<crate::layout::TextSpan> = spans
                .iter()
                .filter(|s| s.rotation_degrees != 0.0)
                .cloned()
                .collect();
            spans.retain(|s| s.rotation_degrees == 0.0);
            spans.extend(Self::order_rotated_blocks(rotated));
        }

        // Append text from non-Widget annotations (/Subtype /Text, FreeText,
        // Stamp, Highlight, etc.) that carry a /Contents entry. These are not
        // part of the page content stream so they are not picked up by the
        // regular extractor. On a /Rotate'd page their /Rect-derived bboxes are
        // in unrotated page space, so map the appended spans into the same
        // displayed frame as the content spans (no-op for unrotated pages).
        // Annotation text is horizontal (rotation_degrees == 0), so on a 90°/270°
        // page it stays raw, matching the horizontal content spans above.
        let pre_annotation_len = spans.len();
        spans.extend(self.annotation_content_spans(page_index));
        if let Some((rot, llx, lly, w, h)) = page_rotation {
            for s in spans[pre_annotation_len..].iter_mut() {
                if s.rotation_degrees == 0.0 && !half_turn {
                    continue;
                }
                Self::map_span_into_rotated_frame(s, rot, llx, lly, w, h);
            }
        }

        // Mark running headers/footers (untagged-PDF heuristic). Spans whose
        // normalized text recurs on >=50% of pages and sits near the top or
        // bottom of the page are flagged as artifacts so downstream filters
        // drop them.
        self.mark_running_artifact_spans(page_index, &mut spans)?;

        // Normalize Unicode typographic spaces (U+2000–U+200B, U+202F, U+205F)
        // to ASCII space. Some PDF producers encode word separators as hair-space
        // or thin-space variants in ToUnicode CMaps (e.g. justified text layouts);
        // normalising here gives consistent word boundaries to every downstream
        // consumer (extract_text, word-F1 scoring, etc.).
        for span in &mut spans {
            if span
                .text
                .chars()
                .any(|c| matches!(c, '\u{2000}'..='\u{200B}' | '\u{202F}' | '\u{205F}'))
            {
                span.text = crate::converters::text_post_processor::TextPostProcessor
                    ::normalize_unicode_spaces(&span.text)
                    .into_owned();
            }
        }

        // Apply char_widths boundary splits directly to span.text so that every
        // downstream consumer (to_markdown, to_html, extract_text) sees the same
        // word boundaries. extract_text applies the same logic through push_span_text;
        // after this normalization push_span_text sees a space at the boundary
        // becomes a no-op, so there is no double-application risk.
        for span in &mut spans {
            if let Some(split) = Self::char_widths_boundary_split(span) {
                let mut t = String::with_capacity(span.text.len() + 1);
                t.push_str(&span.text[..split]);
                t.push(' ');
                t.push_str(&span.text[split..]);
                span.text = t;
            }
        }

        // Detect superscript / subscript runs and substitute ASCII
        // digits with their Unicode super/sub-script equivalents
        // (only when the run is sandwiched between alphabetic body
        // spans on both sides — chemistry/math context like "S²X"
        // or "H₂O"). The same substitution would otherwise fire on
        // author-affiliation markers ("name¹,²") which the bench
        // ground truth keeps in ASCII; gating on token-internal
        // context keeps the desired cases without regressing the
        // affiliation-block pages.
        Self::apply_super_sub_script_substitutions(&mut spans);

        // Resolve spacing accents while the actual positions and design
        // advances of the page's glyphs are available.
        if !half_turn {
            self.stamp_char_x_offsets(page_index, &mut spans, !side.is_empty(), false);
        }
        spans.retain(|s| !s.text.is_empty());

        // Keep original origins until the diagonal lines have been read.
        // A page /Rotate changes neither their text order nor their slant.
        spans.extend(side);
        Ok(spans)
    }

    /// True when the characters already follow the page from right to left.
    /// Draw order alone cannot tell us this after the left-to-right span merge.
    fn has_rtl_origins(span: &TextSpan) -> bool {
        let xs = &span.char_x_offsets;
        xs.len() > 1 && xs.windows(2).all(|w| w[0] > w[1]) && xs.len() == span.text.chars().count()
    }

    /// The Tj and TJ readers reverse visual RTL strings individually. Joining
    /// them from the left can then leave logical letters in visual word order,
    /// even moving a space to the end of the line. Recover the order from the
    /// glyphs (ISO 32000-1 §§9.4.4, 14.8.2.3.3) before matching their origins.
    /// Require the same letters and spaces, one per measured glyph. A plain
    /// Hebrew run has no cursive joins, combining marks or embedded LTR runs
    /// to resolve. Leave ambiguous positions and unchanged strings alone.
    fn stamp_hebrew_origins(
        span: &mut TextSpan,
        text: &[char],
        line: &[&TextChar],
        start: usize,
    ) -> bool {
        use crate::text::rtl_detector::is_hebrew_letter;
        let n = text.len();
        if n < 2
            || span.wmode != 0
            || span.mirrored
            || span.char_widths.len() != n
            || !text.iter().all(|&c| {
                is_hebrew_letter(c as u32) || c == ' ' || Self::is_rtl_reorderable_neutral(c)
            })
            || !text.iter().any(|&c| is_hebrew_letter(c as u32))
        {
            return false;
        }
        // Blanks painted apart in another face leave a gap for each word, and
        // the gap comes as one wide blank. With a letter inside it is no glyph.
        let rest = &line[start..];
        let gap = |i: usize| {
            let end = rest[i].origin_x + rest[i].advance_width;
            rest[i].char == ' '
                && rest.get(i + 1).is_some_and(|next| {
                    next.char != ' ' && next.origin_x + next.advance_width * 0.5 < end
                })
        };
        let run: Vec<&TextChar> = (0..rest.len())
            .filter(|&i| !gap(i))
            .take(n)
            .map(|i| rest[i])
            .collect();
        if run.len() < n {
            return false;
        }
        // Directional marks, embeddings and isolates govern more than
        // one string. Do not resolve one fragment of such a line alone.
        let direction_control = |c: char| {
            matches!(
                c,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
        };
        let end = span.bbox.x + span.bbox.width;
        if !end.is_finite()
            // After a number of an array the two readers round differently.
            || (run[0].origin_x - span.bbox.x).abs() > span.font_size * 0.01
            || run
                .iter()
                .any(|c| c.origin_y != span.bbox.y || c.rotation_degrees != 0.0)
            || !run.windows(2).all(|w| w[0].origin_x < w[1].origin_x)
            || run[n - 1].origin_x >= end
            || run.iter().map(|c| c.char).eq(text.iter().copied())
            || line.iter().any(|c| direction_control(c.char))
        {
            return false;
        }
        let mut counts = HashMap::<char, usize>::new();
        for &c in text {
            *counts.entry(c).or_default() += 1;
        }
        for c in &run {
            let Some(count) = counts.get_mut(&c.char) else {
                return false;
            };
            if *count == 0 {
                return false;
            }
            *count -= 1;
        }
        span.text = run.iter().rev().map(|c| c.char).collect();
        span.char_x_offsets = run.iter().rev().map(|c| c.origin_x).collect();
        span.char_widths = run.iter().rev().map(|c| c.advance_width).collect();
        true
    }

    /// Copy the spec-aligned per-glyph baseline x-origins from the char-level
    /// extractor onto each span's [`char_x_offsets`](crate::layout::TextSpan::char_x_offsets).
    ///
    /// # Why
    ///
    /// [`TextSpan::to_chars`](crate::layout::TextSpan::to_chars) otherwise
    /// reconstructs each glyph's x by prefix-summing the span's nominal
    /// `char_widths` from `bbox.x`. Those nominal widths omit the ISO
    /// 32000-1:2008 §9.4.3 TJ-array adjustment (the number in a TJ array is
    /// "expressed in thousandths of a unit of text space … subtracted from the
    /// current … coordinate") and the full §9.4.4 text-space displacement
    /// (`t_x = ((w0 − Tj/1000) · Tfs + Tc + Tw) · Th`). Prefix-summing the
    /// nominal widths therefore drifts cumulatively along a line. The
    /// char-level extractor that [`extract_chars`](Self::extract_chars) uses
    /// implements §9.4.4 / §9.4.3 in full (it matches Poppler `pdftotext
    /// -bbox`), so its `origin_x` values are the authoritative positions this
    /// function stamps back onto the spans.
    ///
    /// # Alignment (robust, per span)
    ///
    /// A naive global greedy walk on char values mis-jumps on repeated
    /// letters / spaces. Instead, for each span we take only the accurate chars
    /// on the SAME baseline (`|origin_y − span.bbox.y| ≤ 0.5·font_size`), sort
    /// them by x, and match the span's glyph sequence as a CONTIGUOUS run,
    /// choosing the run whose first glyph's `origin_x` is nearest `span.bbox.x`.
    ///
    /// # Fallback (never guess)
    ///
    /// If a span cannot be fully, unambiguously aligned — no contiguous run of
    /// exactly the span's glyphs exists on its line (count mismatch from a
    /// post-processing text edit, ligature expansion, a synthetic space glyph
    /// not present in the char stream, …) — its `char_x_offsets` is left empty
    /// so `to_chars` uses the legacy prefix-sum path. A cleared span is a
    /// no-op, never a regression. `char_widths` is never touched (a downstream
    /// word-boundary heuristic keys off its length).
    ///
    /// 180° pages only compose accents: the spans are mirrored into the displayed
    /// frame while the accurate chars remain in unrotated page space, so a
    /// horizontal-x stamp would not correspond. On 90°/270° pages, horizontal
    /// content spans stay in raw user space and ARE stamped, but rotated-content
    /// spans (`rotation_degrees != 0`) have been mapped into the displayed frame
    /// (see `postprocess_spans`) and their glyphs run along a rotated axis, so a
    /// horizontal-x stamp would misalign — those individual spans are skipped.
    fn stamp_char_x_offsets(
        &self,
        page_index: usize,
        spans: &mut [TextSpan],
        slanted: bool,
        half_turn: bool,
    ) {
        // Even an empty page can need the character reader. A missing
        // font dictionary skips the span pass, leaving this pass to flag
        // incomplete operands on a malformed page.
        let accurate = match self.extract_chars(page_index) {
            Ok(chars) if !chars.is_empty() => chars,
            _ => return,
        };

        // Baseline index: char positions ordered by `origin_y`, so each span's
        // baseline slice is a binary-searched range rather than a linear scan
        // over every glyph on the page (that scan made this pass
        // O(spans x chars) — the dominant per-page cost on long documents).
        let mut by_y: Vec<u32> = (0..accurate.len() as u32).collect();
        if slanted {
            by_y.retain(|&i| !crate::layout::is_slanted(accurate[i as usize].rotation_degrees));
        }
        by_y.sort_by(|&a, &b| {
            crate::utils::safe_float_cmp(
                accurate[a as usize].origin_y,
                accurate[b as usize].origin_y,
            )
        });
        let ys: Vec<f32> = by_y
            .iter()
            .map(|&i| accurate[i as usize].origin_y)
            .collect();
        // Equal baselines are disjoint runs. Sort each once even if
        // thousands of vertical columns revisit it, one glyph at a time.
        let mut lines: HashMap<usize, Vec<&TextChar>> = HashMap::new();

        for i in 0..spans.len() {
            let (before, after) = spans.split_at_mut(i + 1);
            let span = &mut before[i];
            // Rotated-content spans are in the displayed frame (mapped on 90/270)
            // and their glyphs run vertically; a horizontal-x stamp from the raw
            // chars would not correspond, so leave them to the prefix-sum path.
            if half_turn
                && span
                    .text
                    .chars()
                    .next()
                    .and_then(Self::combining_for)
                    .is_none()
            {
                continue;
            }
            if span.rotation_degrees != 0.0 && !(half_turn && span.rotation_degrees.abs() == 180.0)
            {
                continue;
            }
            // Start clean: any offsets carried over via struct-update from a
            // source span must not be trusted for this (possibly edited) text.
            span.char_x_offsets.clear();

            if span.text.is_empty() {
                continue;
            }

            // Accurate chars sharing this span's baseline, left-to-right.
            let baseline_tol = 0.6 * span.font_size.max(1.0);
            // Chars sharing this span's baseline, left-to-right. The y-sorted
            // index brackets a candidate range; the exact `abs()` predicate then
            // selects from it, so the result matches a full linear scan even
            // where the bracket arithmetic rounds differently. The widened
            // bracket keeps that range a superset. Ordering by
            // (origin_x, source index) reproduces the previous stable
            // filter-then-sort: ties on origin_x keep their `accurate` order.
            let bracket = baseline_tol + baseline_tol.abs() * 1e-6 + f32::EPSILON;
            let lo = ys.partition_point(|&y| y < span.bbox.y - bracket);
            let hi = ys.partition_point(|&y| y <= span.bbox.y + bracket);
            if lo == hi {
                continue;
            }
            let mut separate = Vec::new();
            let line = if ys[lo] == ys[hi - 1] && (ys[lo] - span.bbox.y).abs() <= baseline_tol {
                lines.entry(lo).or_default()
            } else {
                &mut separate
            };
            if line.is_empty() {
                let mut idx: Vec<_> = (lo..hi)
                    .filter(|&p| (ys[p] - span.bbox.y).abs() <= baseline_tol)
                    .map(|p| by_y[p])
                    .collect();
                let x = |p: u32| accurate[p as usize].origin_x;
                idx.sort_unstable_by(|&a, &b| {
                    crate::utils::safe_float_cmp(x(a), x(b)).then(a.cmp(&b))
                });
                line.extend(idx.into_iter().map(|p| &accurate[p as usize]));
            }
            if line.is_empty() {
                continue;
            }

            if Self::compose_spacing_accent(span, after.first_mut(), line) || half_turn {
                continue;
            }
            let glyphs: Vec<char> = span.text.chars().collect();
            let n = glyphs.len();

            // Greedy per-glyph alignment. Anchor the scan cursor at the accurate
            // char nearest this span's left edge, then walk the span's glyphs,
            // matching each to the next equal accurate char within a small
            // forward window. Unlike an all-or-nothing contiguous match, a single
            // unmatched glyph (an inserted word-boundary space, a ligature split,
            // a combining mark) no longer discards the whole span — such glyphs
            // are interpolated below so `char_x_offsets` still fills every index.
            let left = span.bbox.x - 0.5;
            let at = line.partition_point(|c| c.origin_x < left);
            let start = if line.get(at).is_some_and(|c| c.origin_x >= left) {
                at
            } else {
                0
            };
            if !span.rtl_keep_order && Self::stamp_hebrew_origins(span, &glyphs, line, start) {
                continue;
            }
            let mut assigned: Vec<Option<f32>> = vec![None; n];
            let mut li = start;
            for (k, &g) in glyphs.iter().enumerate() {
                let mut j = li;
                let mut steps = 0;
                // A synthetic word-boundary space inserted by span merging has
                // no corresponding glyph at `li`. Never skip past non-space
                // glyphs to steal a later real space (e.g. matching the space
                // after "this" for a synthetic space before "this"), which
                // scrambles `char_x_offsets` backwards and marks the line unsure.
                let max_steps = if g == ' ' { 1 } else { 6 };
                while j < line.len() && steps < max_steps {
                    if line[j].char == g {
                        assigned[k] = Some(line[j].origin_x);
                        li = j + 1;
                        break;
                    }
                    j += 1;
                    steps += 1;
                }
            }

            // Need enough real anchors to trust the run; otherwise fall back.
            let anchors = assigned.iter().filter(|a| a.is_some()).count();
            if anchors * 5 < n * 3 {
                // < 60% matched
                continue;
            }

            // Fill the gaps: each unmatched glyph takes the nearest preceding
            // anchor plus the prefix sum of the (locally accurate) char_widths
            // between them; if there is no preceding anchor, walk back from the
            // nearest following one. Over the short spans between anchors the
            // cumulative drift these interpolations reintroduce is sub-point.
            let cw = &span.char_widths;
            let width_at = |i: usize| -> f32 {
                if cw.len() == n {
                    cw[i]
                } else {
                    span.bbox.width / n as f32
                }
            };
            let mut offs = vec![0.0f32; n];
            // forward pass from preceding anchors
            let mut last: Option<(usize, f32)> = None;
            for k in 0..n {
                if let Some(x) = assigned[k] {
                    offs[k] = x;
                    last = Some((k, x));
                } else if let Some((lk, lx)) = last {
                    let acc: f32 = (lk..k).map(width_at).sum();
                    offs[k] = lx + acc;
                }
            }
            // backfill any leading None from the first following anchor
            if assigned[0].is_none() {
                if let Some(fk) = assigned.iter().position(|a| a.is_some()) {
                    let fx = assigned[fk].unwrap();
                    for k in 0..fk {
                        let acc: f32 = (k..fk).map(width_at).sum();
                        offs[k] = fx - acc;
                    }
                }
            }
            span.char_x_offsets = offs;
        }
    }

    fn combining_for(spacing: char) -> Option<char> {
        Some(match spacing {
            '\u{00B4}' => '\u{0301}', // acute
            '\u{0060}' => '\u{0300}', // grave
            '\u{005E}' => '\u{0302}', // circumflex
            '\u{02C6}' => '\u{0302}', // modifier-letter circumflex
            '\u{007E}' => '\u{0303}', // tilde
            '\u{02DC}' => '\u{0303}', // small tilde
            '\u{00A8}' => '\u{0308}', // diaeresis
            '\u{00AF}' => '\u{0304}', // macron
            '\u{02C9}' => '\u{0304}', // modifier-letter macron
            '\u{00B8}' => '\u{0327}', // cedilla
            '\u{02DA}' => '\u{030A}', // ring above
            _ => return None,
        })
    }

    /// ISO 32000-1 §9.4.4 allows a positioning move between any two
    /// glyphs. Only combine a spacing accent whose centre falls inside the
    /// following letter's own advance on this line. A TJ adjustment can
    /// consume the accent's entire advance in the span, so use the original
    /// glyphs, never a distance inferred from the string or the font size.
    /// Return true if a separate accent span was consumed.
    fn compose_spacing_accent(
        span: &mut TextSpan,
        next: Option<&mut TextSpan>,
        line: &[&TextChar],
    ) -> bool {
        let mut text = span.text.chars();
        let Some(mark) = text.next() else {
            return false;
        };
        let Some(combining) = Self::combining_for(mark) else {
            return false;
        };
        if span.wmode != 0 {
            return false;
        }
        let (x, y, angle) = (span.bbox.x, span.bbox.y, span.rotation_degrees);
        let direction = if angle.abs() == 180.0 { -1.0 } else { 1.0 };
        let separate = text.as_str().is_empty();
        let Some(target) = (if separate { next } else { Some(&mut *span) }) else {
            return false;
        };
        let at = if separate { 0 } else { mark.len_utf8() };
        let Some(base) = target.text[at..].chars().next() else {
            return false;
        };
        if !base.is_alphabetic()
            || Self::combining_for(base).is_some()
            || target.wmode != 0
            || target.rotation_degrees != angle
        {
            return false;
        }
        // The text and glyph cursors accumulate advances separately.
        // Use the same half-point anchor slack as x-offset alignment.
        let Some(accent) = line
            .iter()
            .filter(|c| {
                c.char == mark
                    && (c.origin_x - x).abs() <= 0.5
                    && (c.origin_y - y).abs() <= 0.5
                    && c.rotation_degrees == angle
                    && c.advance_width > 0.0
            })
            .min_by(|a, b| (a.origin_x - x).abs().total_cmp(&(b.origin_x - x).abs()))
        else {
            return false;
        };
        let centre = accent.origin_x + direction * accent.advance_width / 2.0;
        let covers = line.iter().any(|c| {
            c.char == base
                && c.rotation_degrees == angle
                && (c.origin_y - target.bbox.y).abs() <= 0.5
                && (!separate || (c.origin_x - target.bbox.x).abs() <= 0.5)
                && (0.0..c.advance_width).contains(&(direction * (centre - c.origin_x)))
        });
        if !covers {
            return false;
        }
        let end = at + base.len_utf8();
        if let Some(letter) = unicode_normalization::char::compose(base, combining) {
            target
                .text
                .replace_range(..end, letter.encode_utf8(&mut [0; 4]));
        } else {
            target
                .text
                .replace_range(..end, &format!("{base}{combining}"));
        }
        if separate {
            span.text.clear();
        }
        separate
    }

    /// Substitute ASCII digits and a few punctuation characters in
    /// super/sub-script spans with their Unicode counterparts
    /// (U+2070..U+2079 / U+00B2/B3/B9 for superscripts,
    /// U+2080..U+2089 for subscripts). A span is treated as
    /// super- or sub-script when its font is meaningfully smaller
    /// than the previous span on the same line and its baseline is
    /// raised or lowered. Only spans whose text consists entirely
    /// of substitutable characters are rewritten — mixed-content
    /// or single-letter superscript callouts (e.g. footnote "a")
    /// fall through unchanged so the existing citation-handling
    /// path stays in control.
    fn apply_super_sub_script_substitutions(spans: &mut [crate::layout::TextSpan]) {
        fn super_for_char(c: char) -> Option<char> {
            Some(match c {
                '0' => '\u{2070}',
                '1' => '\u{00B9}',
                '2' => '\u{00B2}',
                '3' => '\u{00B3}',
                '4' => '\u{2074}',
                '5' => '\u{2075}',
                '6' => '\u{2076}',
                '7' => '\u{2077}',
                '8' => '\u{2078}',
                '9' => '\u{2079}',
                '+' => '\u{207A}',
                '-' => '\u{207B}',
                '=' => '\u{207C}',
                '(' => '\u{207D}',
                ')' => '\u{207E}',
                _ => return None,
            })
        }
        fn sub_for_char(c: char) -> Option<char> {
            Some(match c {
                '0' => '\u{2080}',
                '1' => '\u{2081}',
                '2' => '\u{2082}',
                '3' => '\u{2083}',
                '4' => '\u{2084}',
                '5' => '\u{2085}',
                '6' => '\u{2086}',
                '7' => '\u{2087}',
                '8' => '\u{2088}',
                '9' => '\u{2089}',
                '+' => '\u{208A}',
                '-' => '\u{208B}',
                '=' => '\u{208C}',
                '(' => '\u{208D}',
                ')' => '\u{208E}',
                _ => return None,
            })
        }
        // Two-pass: first compute the body-font baseline for each
        // line band (largest font_size on that line), then walk
        // spans and substitute any whose font is meaningfully
        // smaller AND whose baseline is raised or lowered relative
        // to the body baseline.
        let n = spans.len();
        if n < 2 {
            return;
        }
        const LINE_BAND_PT: f32 = 4.0;
        // band_anchor[i] = (body_font_size, body_y) of the line
        // band that span `i` belongs to. Sorting span indices by Y
        // once + sliding a two-pointer window over the sorted view
        // reduces the per-span band-anchor scan from O(n) to amortised
        // O(window_size), bringing the whole pass from O(n²) down to
        // O(n log n) on thesis-style pages with thousands of spans.
        let mut sorted_by_y: Vec<usize> = (0..n).collect();
        sorted_by_y
            .sort_by(|&a, &b| crate::utils::safe_float_cmp(spans[a].bbox.y, spans[b].bbox.y));
        let band_anchor = Self::compute_band_anchors(spans, &sorted_by_y, LINE_BAND_PT);
        // Spatial index: bucket spans by Y-band so `span_is_token_internal`
        // queries only nearby spans instead of all of them (its same-line
        // neighbour scan was O(n) per candidate → O(n²) on dense pages).
        let y_index = Self::build_y_band_index(spans, LINE_BAND_PT);
        for i in 0..n {
            let (anchor_fs, anchor_y) = band_anchor[i];
            let curr_fs = spans[i].font_size;
            // Skip the body span itself (it IS the anchor).
            if anchor_fs <= 0.0 || curr_fs >= anchor_fs * 0.85 {
                continue;
            }
            let y_delta = spans[i].bbox.y - anchor_y;
            let raised = y_delta > anchor_fs * 0.15;
            let lowered = y_delta < -anchor_fs * 0.15;
            if !raised && !lowered {
                continue;
            }
            let map: fn(char) -> Option<char> = if raised { super_for_char } else { sub_for_char };
            if spans[i].text.is_empty() || !spans[i].text.chars().all(|c| map(c).is_some()) {
                continue;
            }
            // Leave a signed numeric exponent (scientific unit notation such as
            // `s−1`, `m−2`) as ASCII. ToUnicode already decoded the intended
            // characters, and the plaintext convention every reference extractor
            // follows keeps these un-superscripted; rewriting `−1` to `₋₁` / `⁻¹`
            // is both wrong against that convention and — because the geometric
            // classifier fires inconsistently on borderline baselines — a source
            // of non-determinism across identical occurrences.
            if Self::run_is_signed_number(&spans[i].text) {
                continue;
            }
            // Limit the substitution to clearly token-internal
            // super/sub-scripts: the run must have a base-sized
            // neighbour on BOTH sides whose first/last char is
            // alphabetic and roughly adjacent in X. Author-
            // affiliation markers like "name¹,²" sit at the END
            // of a line with no following body letter; the bench
            // GT renders those as plain ASCII digits, so substi-
            // tuting them would regress. Restricting to sandwiched
            // runs keeps the chemistry / exponent cases that the
            // GT does want as Unicode (S², H₂O, k₁) and skips the
            // trailing footnote callouts.
            if !Self::span_is_token_internal(spans, i, &y_index, LINE_BAND_PT) {
                continue;
            }
            let substituted: String = spans[i].text.chars().map(|c| map(c).unwrap()).collect();
            spans[i].text = substituted;
        }
    }

    /// A run is a signed numeric exponent — e.g. `-1`, `−2`, `‑3` — when it
    /// opens with a minus/hyphen sign and contains at least one digit. Such runs
    /// are scientific unit exponents (`s−1`, `m−2`) that the plaintext extraction
    /// convention keeps as ASCII, so [`apply_super_sub_script_substitutions`]
    /// must not rewrite them into Unicode sub/superscript glyphs.
    ///
    /// [`apply_super_sub_script_substitutions`]: Self::apply_super_sub_script_substitutions
    fn run_is_signed_number(text: &str) -> bool {
        let is_minus = |c: char| matches!(c, '\u{002D}' | '\u{2212}' | '\u{2010}' | '\u{2011}');
        matches!(text.chars().next(), Some(c) if is_minus(c))
            && text.chars().any(|c| c.is_ascii_digit())
    }

    /// For every span, the `(max_font_size, anchor_y)` over the spans within
    /// `±band` of its Y, in O(n) via a sliding-window maximum (monotonic deque)
    /// over the Y-sorted order. Replaces a per-span window walk that was O(n²)
    /// when many spans share a Y band (wide table rows).
    ///
    /// Tie-break on equal max font size: the lowest-Y span (deque keeps the
    /// earliest sorted position). A substitution only fires when the span's own
    /// font is strictly smaller than the anchor, so the tie-break merely picks
    /// which equal-sized body span supplies `anchor_y`, all within `band`.
    fn compute_band_anchors(
        spans: &[crate::layout::TextSpan],
        sorted_by_y: &[usize],
        band: f32,
    ) -> Vec<(f32, f32)> {
        let n = sorted_by_y.len();
        let mut band_anchor = vec![(0.0f32, 0.0f32); n];
        let y = |p: usize| spans[sorted_by_y[p]].bbox.y;
        let fs = |p: usize| spans[sorted_by_y[p]].font_size;
        // Deque of sorted positions, font size non-increasing front→back;
        // positions are pushed in increasing order so the deque is also
        // position-increasing front→back (front = smallest position = max fs).
        let mut deque: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
        let mut lo = 0usize;
        let mut hi = 0usize;
        for pos in 0..n {
            let cy = y(pos);
            while hi < n && y(hi) <= cy + band {
                while let Some(&back) = deque.back() {
                    if fs(back) < fs(hi) {
                        deque.pop_back();
                    } else {
                        break;
                    }
                }
                deque.push_back(hi);
                hi += 1;
            }
            while lo < n && y(lo) < cy - band {
                if deque.front() == Some(&lo) {
                    deque.pop_front();
                }
                lo += 1;
            }
            let best = *deque.front().expect("window always contains pos");
            band_anchor[sorted_by_y[pos]] = (fs(best), y(best));
        }
        band_anchor
    }

    /// Return true when span `i` has a base-sized alphabetic
    /// neighbour both before and after it on the same line band,
    /// within ~1 em horizontally. That captures the "X²Y" /
    /// "H₂O" / "k₁ + …" pattern but excludes footnote markers
    /// that hang off the end of a word with no following body
    /// character.
    /// Bucket span indices by Y-band (`round(y / band)`) so same-line lookups
    /// scan only nearby bands instead of every span. Querying a band `k`'s
    /// `[k-2, k+2]` neighbours is a guaranteed superset of all spans within
    /// `band` points of any Y in band `k`, so an exact `|Δy|` filter on the
    /// result is byte-identical to a full scan.
    fn build_y_band_index(
        spans: &[crate::layout::TextSpan],
        band: f32,
    ) -> HashMap<i32, Vec<usize>> {
        let mut idx: HashMap<i32, Vec<usize>> = HashMap::new();
        for (j, s) in spans.iter().enumerate() {
            idx.entry((s.bbox.y / band).round() as i32)
                .or_default()
                .push(j);
        }
        idx
    }

    /// Indices in the Y-bands within ±2 of `y`'s band (superset of `|Δy| ≤ band`).
    fn y_band_candidates<'a>(
        y_index: &'a HashMap<i32, Vec<usize>>,
        y: f32,
        band: f32,
    ) -> impl Iterator<Item = usize> + 'a {
        let k = (y / band).round() as i32;
        (k - 2..=k + 2).flat_map(move |b| y_index.get(&b).into_iter().flatten().copied())
    }

    fn span_is_token_internal(
        spans: &[crate::layout::TextSpan],
        i: usize,
        y_index: &HashMap<i32, Vec<usize>>,
        band: f32,
    ) -> bool {
        let curr = &spans[i];
        let curr_y = curr.bbox.y;
        let curr_x = curr.bbox.x;
        let curr_right = curr.bbox.x + curr.bbox.width;
        let body_fs = Self::y_band_candidates(y_index, curr_y, band)
            .filter(|&j| (spans[j].bbox.y - curr_y).abs() <= 4.0)
            .map(|j| spans[j].font_size)
            .fold(0f32, f32::max)
            .max(1.0);
        let neighbour_fs_min = body_fs * 0.85;
        let max_em = body_fs;
        let mut has_left = false;
        let mut has_right = false;
        for j in Self::y_band_candidates(y_index, curr_y, band) {
            if j == i {
                continue;
            }
            let s = &spans[j];
            if (s.bbox.y - curr_y).abs() > 4.0 {
                continue;
            }
            if s.font_size < neighbour_fs_min {
                continue;
            }
            // Anchor must start or end with an alphabetic character
            // — a digit or punctuation neighbour does not signal a
            // token-internal context.
            let s_right = s.bbox.x + s.bbox.width;
            // Allow small overlap (super/sub glyphs nest slightly
            // under the body letter's bounding box).
            let dx_left = curr_x - s_right;
            if s_right < curr_right
                && dx_left <= max_em
                && dx_left >= -max_em * 0.5
                && s.text
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphabetic())
            {
                has_left = true;
            }
            let dx_right = s.bbox.x - curr_right;
            if s.bbox.x > curr_x
                && dx_right <= max_em
                && dx_right >= -max_em * 0.5
                && s.text.chars().next().is_some_and(|c| c.is_alphabetic())
            {
                has_right = true;
            }
        }
        has_left && has_right
    }

    /// Return all extraction warnings accumulated since this document was opened.
    ///
    /// Warnings are recorded when silent fallbacks occur during text extraction
    /// (e.g., missing ToUnicode CMap, font not found, malformed structure tree).
    /// They do NOT consume the warning list — use [`Self::take_warnings`] to drain it.
    ///
    /// This API makes previously invisible extraction degradations programmatically
    /// observable without requiring callers to hook into the `log` crate.
    #[deprecated(
        since = "0.3.78",
        note = "use structured_warnings(), which carries a category, page and spec \
                reference rather than a bare string"
    )]
    pub fn warnings(&self) -> Vec<String> {
        self.accumulated_warnings.lock_or_recover().clone()
    }

    /// Return the document's accumulated structured warnings as a
    /// snapshot. Each entry carries the warning's
    /// [`WarningCategory`](crate::extractors::warnings::WarningCategory),
    /// page (if applicable), human-readable message, and PDF spec
    /// section reference (when applicable).
    ///
    /// Unlike [`Self::warnings`] which returns plain strings, this
    /// accessor returns structured records callers can filter, route
    /// to observability dashboards, or assert on in tests without
    /// parsing message text. Pairs with the `pyo3_log` per-target
    /// default-level downgrade to give Python users a clean stderr
    /// experience plus an opt-in structured surface.
    ///
    /// Returns the warnings in insertion order. The vector is
    /// non-destructive: subsequent calls return the same entries
    /// plus any new ones pushed since the last call. Use
    /// [`Self::take_structured_warnings`] to drain.
    ///
    /// Merges the process-wide `GLOBAL_WARNING_SINK` (where
    /// free-function log sites like `SPEC VIOLATION`,
    /// operator-cap-exceeded, and Type0/Type3 font fallbacks push
    /// their structured records) into the per-document sink on each
    /// call. The drain attribution follows the "first caller wins"
    /// rule documented at the global sink — process-wide scope means
    /// the first document to call `structured_warnings` collects
    /// the global tail that accumulated since the last drain.
    ///
    /// Renamed from `flatten_warnings` in to avoid colliding
    /// with the pre-existing `DocumentEditor::flatten_warnings`
    /// (which returns the form-flattening side-effect log, a
    /// `&[String]` — different feature). Both the Rust and Python
    /// (`PyDocument`) surfaces now agree on `structured_warnings`.
    /// Borrow this thread's free-function warning sink for the duration of one
    /// operation on this document.
    ///
    /// Five diagnostic producers hold no `PdfDocument` — the stream parser, the
    /// operator-cap notice and the rasterizer's dropped-glyph report among them
    /// — so they write to a thread-local sink instead. That sink is keyed by
    /// thread, not by document, and the drain is first-caller-wins, so two
    /// documents read in sequence on one thread took each other's diagnostics.
    ///
    /// On entry the guard sets aside whatever was already pending (it belongs
    /// to somebody else); on drop it absorbs what this operation raised into
    /// this document's own sink and puts the other document's entries back
    /// exactly as they were. Nesting is safe: each level stashes and restores
    /// its own slice.
    fn sink_scope(&self) -> SinkScope<'_> {
        SinkScope {
            doc: self,
            stashed: crate::extractors::warnings::drain_global_warnings(),
        }
    }

    /// Every diagnostic this document has recorded, without draining them.
    ///
    /// Extraction reports what it could not do — an unreadable font, a page
    /// with no text layer, a dropped glyph — rather than writing it into the
    /// content. Reading is non-destructive, so calling this twice returns the
    /// same warnings; use the taking form to drain them.
    pub fn structured_warnings(&self) -> Vec<crate::extractors::warnings::Warning> {
        let global = crate::extractors::warnings::drain_global_warnings();
        if !global.is_empty() {
            self.warning_sink.extend(global);
        }
        self.warning_sink.snapshot()
    }

    /// Record a structured warning. Hook called from migrated
    /// `log::warn!` sites that also want to surface the warning as
    /// structured data.
    ///
    /// Exposed as `pub` so external diagnostic sources (custom
    /// extractors, FFI hooks) can also push warnings into the same
    /// sink that [`Self::structured_warnings`] surfaces.
    pub fn push_structured_warning(&self, warning: crate::extractors::warnings::Warning) {
        self.warning_sink.push(warning);
    }

    pub(crate) fn note_flattened_tags(&self) {
        self.flattened_tags.store(true, Ordering::Relaxed);
    }

    /// Whether an excessively deep structure tree required flattening.
    pub fn flattened_tags(&self) -> bool {
        self.flattened_tags.load(Ordering::Relaxed)
    }

    pub(crate) fn note_incomplete_operands(&self) {
        self.incomplete_operands.store(true, Ordering::Relaxed);
    }

    /// A text or form stream contained an unclosed array or dictionary.
    pub fn incomplete_operands(&self) -> bool {
        self.incomplete_operands.load(Ordering::Relaxed)
    }

    /// Heuristic: does this page have two or more vertical text columns?
    ///
    /// Used by `extract_spans` to decide whether to pay the XY-cut cost
    /// (correct but slower on large pages) or stick with the cheap row-
    /// aware sort. The check bins span X-centers into a small histogram
    /// and looks for two dense bands separated by a gutter whose spans
    /// vertically overlap with each other — that's the defining shape
    /// of a multi-column layout (newspaper / academic / dashboard) as
    /// opposed to sparse side-notes that flank a single column.
    ///
    /// False negatives (missed multi-column page) just mean we use the
    /// old reading order. False positives (single column routed through
    /// XY-cut) cost a bit of CPU but produce the same or better result.
    /// Both sides degrade gracefully.
    /// True when the page splits into side-by-side columns separated by a clean
    /// vertical gutter that no text span crosses.
    ///
    /// This is the small-page companion to the histogram detector in
    /// [`Self::is_multi_column_page`]: a two-column page with only a handful of
    /// wrapped lines per column (a short article, a synthetic fixture) carries
    /// too few spans for a projection histogram to classify, yet the gutter is
    /// perfectly unambiguous. We recover it directly:
    ///
    /// 1. Drop spans whose width exceeds 60 % of the content width — full-bleed
    ///    headings/footers legitimately straddle the gutter and must not veto it
    ///    (the recursive XY-Cut handles them with a horizontal cut first).
    /// 2. Sweep the remaining boxes left-to-right merging their X extents; a
    ///    forward jump of ≥ `MIN_GUTTER_PT` between the running right edge and
    ///    the next box's left edge is an empty channel that no span crosses.
    /// 3. Accept only when ≥ 2 spans sit on each side (genuine columns, not a
    ///    stray indent or page number) and the two sides' vertical ranges
    ///    overlap (columns sit beside each other, ruling out stacked blocks).
    fn has_clean_column_gutter(spans: &[crate::layout::TextSpan]) -> bool {
        /// Minimum empty-channel width. Real column gutters run ≥ 18pt; ordinary
        /// inter-word/inter-cell gaps are both narrower and crossed by spans on
        /// other lines, so they never survive the sweep.
        const MIN_GUTTER_PT: f32 = 18.0;

        // (x0, x1, y0, y1) for every non-empty, finite span.
        let mut boxes: Vec<(f32, f32, f32, f32)> = spans
            .iter()
            .filter(|s| {
                !s.text.trim().is_empty()
                    && s.bbox.x.is_finite()
                    && s.bbox.y.is_finite()
                    && s.bbox.width.is_finite()
                    && s.bbox.height.is_finite()
                    && s.bbox.width > 0.0
            })
            .map(|s| {
                (
                    s.bbox.x,
                    s.bbox.x + s.bbox.width,
                    s.bbox.y,
                    s.bbox.y + s.bbox.height,
                )
            })
            .collect();
        if boxes.len() < 4 {
            return false;
        }

        let content_min_x = boxes.iter().map(|b| b.0).fold(f32::INFINITY, f32::min);
        let content_max_x = boxes.iter().map(|b| b.1).fold(f32::NEG_INFINITY, f32::max);
        let content_w = content_max_x - content_min_x;
        if content_w < 100.0 {
            return false; // a single narrow column cannot hold a gutter
        }

        // Exclude full-width headings/footers from the gutter sweep.
        boxes.retain(|b| (b.1 - b.0) <= 0.6 * content_w);
        if boxes.len() < 4 {
            return false;
        }
        boxes.sort_by(|a, b| crate::utils::safe_float_cmp(a.0, b.0));

        // Grid-row guard. A two-column body has exactly one text run per column
        // on a line, so a row carries at most one wide internal gap (the
        // gutter). A table / form row instead has several cells, i.e. two or
        // more wide internal gaps. Group the (heading-excluded) boxes into rows
        // by baseline and, when the majority of multi-box rows carry ≥ 2
        // significant internal gaps, treat the page as a grid and bail — a
        // single wide middle gap on a 2×N cell grid would otherwise read as a
        // lone gutter. Mirrors the grid-row discriminator on the histogram path.
        const MIN_GAP_PT: f32 = 6.0;
        let mut rows: std::collections::BTreeMap<i32, Vec<(f32, f32)>> =
            std::collections::BTreeMap::new();
        for &(x0, x1, _y0, y1) in &boxes {
            rows.entry(y1.round() as i32).or_default().push((x0, x1));
        }
        let (mut multi_gap_rows, mut counted_rows) = (0usize, 0usize);
        for cells in rows.values() {
            if cells.len() < 2 {
                continue;
            }
            let mut s = cells.clone();
            s.sort_by(|a, b| crate::utils::safe_float_cmp(a.0, b.0));
            let gaps = s
                .windows(2)
                .filter(|w| w[1].0 - w[0].1 >= MIN_GAP_PT)
                .count();
            counted_rows += 1;
            if gaps >= 2 {
                multi_gap_rows += 1;
            }
        }
        if counted_rows > 0 && multi_gap_rows * 2 >= counted_rows {
            return false; // grid / form, not a two-column body
        }

        // Sweep-merge X extents and collect EVERY ≥ MIN_GUTTER_PT forward jump
        // (a vertical channel no span crosses). A genuine two-column body has
        // exactly ONE such corridor — the gutter; the lines inside each column
        // overlap horizontally, so a column's own extents merge into a single
        // contiguous run. A short-cell table (numeric grid, form) instead leaves
        // a corridor between every cell column, so two or more qualifying gaps
        // means a grid / multi-region layout, not two columns — reject it
        // (matching the grid-row discriminator on the histogram path).
        let mut cover_right = boxes[0].1;
        let mut gutter_splits: Vec<usize> = Vec::new();
        for i in 1..boxes.len() {
            if boxes[i].0 - cover_right >= MIN_GUTTER_PT {
                gutter_splits.push(i);
            }
            cover_right = cover_right.max(boxes[i].1);
        }
        if gutter_splits.len() != 1 {
            return false; // 0 = single column; ≥ 2 = grid / multi-region
        }

        let (left, right) = boxes.split_at(gutter_splits[0]);
        if left.len() < 2 || right.len() < 2 {
            return false;
        }
        // Vertical ranges of the two sides must overlap — otherwise the
        // "columns" are vertically stacked blocks (e.g. a body block above a
        // sidebar), which read fine row-aware.
        let l_y0 = left.iter().map(|b| b.2).fold(f32::INFINITY, f32::min);
        let l_y1 = left.iter().map(|b| b.3).fold(f32::NEG_INFINITY, f32::max);
        let r_y0 = right.iter().map(|b| b.2).fold(f32::INFINITY, f32::min);
        let r_y1 = right.iter().map(|b| b.3).fold(f32::NEG_INFINITY, f32::max);
        let overlap = l_y1.min(r_y1) - l_y0.max(r_y0);
        let min_height = (l_y1 - l_y0).min(r_y1 - r_y0);
        min_height > 0.0 && overlap > 0.5 * min_height
    }

    /// Gutter X for a page that is genuinely **two-column PROSE** (#734), or
    /// `None`. Content-balance discriminator (corpus-measured): rejects forms
    /// (`label:value`), TOCs (`title…page#`), tables and N-up — all of which
    /// share a clean gutter but must read row-wise. A real two-column body has
    /// full-length text on both sides of the gutter.
    /// Measure a single central vertical gutter (a column-separating whitespace
    /// corridor) as a PURE geometric read. Returns the gutter's mid-X when the
    /// page has EXACTLY ONE corridor ≥ `MIN_GUTTER_PT` wide near mid-page
    /// (`0.30..=0.70` of content width); `None` for single-column, multi-corridor
    /// (grid/table/form), off-centre, or too-narrow pages — so a caller that
    /// gates on `Some` is byte-identical on all of those.
    ///
    /// Shared by the marginalia pre-filter (Item 2) and the topological
    /// union-find gutter veto (Item 4). Deliberately NOT a refactor of
    /// `prose_two_column_gutter` / `has_clean_column_gutter`: those use different
    /// corridor thresholds (12 / 18) and additional structural guards, and
    /// unifying them is high blast radius for no benefit. This is a separate,
    /// conservative 18 pt central-corridor probe.
    #[allow(dead_code)] // wired by Items 2 (P3) and 4 (P4)
    fn measure_single_central_gutter(spans: &[crate::layout::TextSpan]) -> Option<f32> {
        const MIN_GUTTER_PT: f32 = 18.0;
        let body: Vec<&crate::layout::TextSpan> = spans
            .iter()
            .filter(|s| {
                !s.text.trim().is_empty()
                    && s.bbox.width > 0.0
                    && s.bbox.x.is_finite()
                    && s.bbox.width.is_finite()
            })
            .collect();
        if body.len() < 8 {
            return None;
        }
        let cmin = body.iter().map(|s| s.bbox.x).fold(f32::INFINITY, f32::min);
        let cmax = body
            .iter()
            .map(|s| s.bbox.x + s.bbox.width)
            .fold(f32::NEG_INFINITY, f32::max);
        let content_w = cmax - cmin;
        if content_w < 100.0 {
            return None;
        }
        // Exclude full-width spanning rows (headings/footers) so they don't mask
        // the corridor (same exclusion as the prose/clean-gutter sweeps).
        let mut boxes: Vec<(f32, f32)> = body
            .iter()
            .filter(|s| s.bbox.width <= 0.6 * content_w)
            .map(|s| (s.bbox.x, s.bbox.x + s.bbox.width))
            .collect();
        if boxes.len() < 8 {
            return None;
        }
        boxes.sort_by(|a, b| crate::utils::safe_float_cmp(a.0, b.0));
        let mut cover = boxes[0].1;
        let (mut corridors, mut gutter_x) = (0usize, 0.0f32);
        for &(l, r) in &boxes[1..] {
            if l - cover >= MIN_GUTTER_PT {
                corridors += 1;
                gutter_x = (cover + l) * 0.5;
            }
            cover = cover.max(r);
        }
        if corridors != 1 || !(0.30..=0.70).contains(&((gutter_x - cmin) / content_w)) {
            return None;
        }
        Some(gutter_x)
    }

    /// Valley-DEPTH central gutter probe. Like `measure_single_central_gutter`,
    /// returns the mid-X of a single central column-separating corridor, but uses
    /// a 2-D span-PROJECTION density (the emptiest vertical channel over the whole
    /// Y-extent) instead of a 1-D running-cover scan. This finds gutters that the
    /// cover scan misses because a full-width header/footer that is NOT quite wide
    /// enough to be band-excluded (it spans, say, 0.55 of the content width) jumps
    /// the running cover past the corridor; the projection only counts spans that
    /// actually straddle a given x, so a single bridging line is absorbed by the
    /// tolerance. It also catches the TIGHT (≈ 10–14 pt) real gutters of dense
    /// two-column journal bodies, below the conservative 18 pt cover threshold.
    ///
    /// A true gutter is a vertical band of near-zero straddle density; a phantom
    /// word/indent gap has moderate density (many lines carry text there). Returns
    /// the gutter mid-X only when EXACTLY ONE such near-empty central corridor of
    /// real width exists; `None` otherwise. Used (OR-ed with the cover scan) as
    /// the topological union-find gutter veto, so it can only PREVENT a
    /// cross-gutter union — never create one — keeping non-2-column pages
    /// byte-identical.
    fn density_central_gutter(spans: &[crate::layout::TextSpan]) -> Option<f32> {
        let finite = |s: &crate::layout::TextSpan| {
            !s.text.trim().is_empty()
                && s.bbox.width > 0.0
                && s.bbox.x.is_finite()
                && s.bbox.width.is_finite()
        };
        let body: Vec<&crate::layout::TextSpan> = spans.iter().filter(|s| finite(s)).collect();
        if body.len() < 12 {
            return None;
        }
        let cmin = body.iter().map(|s| s.bbox.x).fold(f32::INFINITY, f32::min);
        let cmax = body
            .iter()
            .map(|s| s.bbox.x + s.bbox.width)
            .fold(f32::NEG_INFINITY, f32::max);
        let content_w = cmax - cmin;
        // A normal PDF page is at most a few thousand points wide. A
        // degenerate CTM can inflate span x-coordinates by orders of
        // magnitude, which would otherwise drive the fine-resolution scan
        // below (bounded to a >=0.5pt step) into an effectively unbounded
        // loop. Same hazard, same bound as
        // `pipeline::reading_order::xycut::MAX_PROJECTION_SIZE`.
        const MAX_CONTENT_EXTENT: f32 = 100_000.0;
        if !content_w.is_finite() || !(100.0..=MAX_CONTENT_EXTENT).contains(&content_w) {
            return None;
        }
        // Column-content spans only (exclude true full-width bands). A real
        // gutter is invisible under titles/abstracts/footers, so they must not
        // count toward straddle density.
        let band_w = 0.6 * content_w;
        let cols: Vec<(f32, f32)> = body
            .iter()
            .filter(|s| s.bbox.width <= band_w)
            .map(|s| (s.bbox.x, s.bbox.x + s.bbox.width))
            .collect();
        if cols.len() < 12 {
            return None;
        }
        // Scan the central band; "empty" tolerates ~1 % stray straddlers (a rare
        // long token or a header just under the band-exclusion width).
        let lo = cmin + 0.30 * content_w;
        let hi = cmin + 0.70 * content_w;
        let step = (content_w / 400.0).clamp(0.5, 3.0);
        let empty_max = (0.01 * cols.len() as f32).ceil() as usize;
        let straddle_at = |x: f32| -> usize {
            cols.iter()
                .filter(|(l, r)| *l + 2.0 < x && *r - 2.0 > x)
                .count()
        };
        // Find ALL near-empty corridors and the widest one; require EXACTLY ONE
        // (a 3-column grid has two, and must stay row-aware).
        let (mut corridors, mut best_w, mut best_mid) = (0usize, 0.0f32, f32::NAN);
        let (mut run_start, mut in_run) = (lo, false);
        let mut x = lo;
        let close = |run_start: f32,
                     end: f32,
                     corridors: &mut usize,
                     best_w: &mut f32,
                     best_mid: &mut f32| {
            let w = end - run_start;
            if w >= 6.0 {
                *corridors += 1;
                if w > *best_w {
                    *best_w = w;
                    *best_mid = (run_start + end) * 0.5;
                }
            }
        };
        while x <= hi {
            if straddle_at(x) <= empty_max {
                if !in_run {
                    run_start = x;
                    in_run = true;
                }
            } else if in_run {
                close(run_start, x, &mut corridors, &mut best_w, &mut best_mid);
                in_run = false;
            }
            x += step;
        }
        if in_run {
            close(run_start, hi, &mut corridors, &mut best_w, &mut best_mid);
        }
        if corridors != 1 || !best_mid.is_finite() {
            return None;
        }
        // Balanced columns: each side carries a real share of the column spans
        // (rejects a single column beside a sparse margin rail).
        let (mut left, mut right) = (0usize, 0usize);
        for (l, r) in &cols {
            if (l + r) * 0.5 < best_mid {
                left += 1;
            } else {
                right += 1;
            }
        }
        let n = left + right;
        if n == 0 || (left * 4 < n) || (right * 4 < n) {
            return None;
        }
        Some(best_mid)
    }

    /// Characters-per-text-line density for a set of spans (≈ chars per line).
    /// Lines are counted by clustering span upper edges (`bbox.bottom()`, larger
    /// y) with a `med_h * 0.6` gap. A page-number rail or a form's value column
    /// is text-SPARSE (a few chars per line); genuine prose columns and metadata
    /// sidebars are text-DENSE. Shared by the topological side-by-side gate
    /// (Item 1) and the marginalia sparsity gate (Item 2) — same formula the
    /// `topological_block_order` `char_density` closure uses.
    #[allow(dead_code)] // wired by Items 1 (P4) and 2 (P3)
    fn block_char_density(spans: &[&crate::layout::TextSpan], med_h: f32) -> f32 {
        if spans.is_empty() {
            return 0.0;
        }
        let med_h = med_h.max(1.0);
        let mut ys: Vec<f32> = spans.iter().map(|s| s.bbox.bottom()).collect();
        ys.sort_by(|p, q| crate::utils::safe_float_cmp(*p, *q));
        let mut lines = 1usize;
        for w in ys.windows(2) {
            if (w[1] - w[0]).abs() > med_h * 0.6 {
                lines += 1;
            }
        }
        let chars: usize = spans.iter().map(|s| s.text.trim().chars().count()).sum();
        chars as f32 / lines as f32
    }

    /// Detect a marginalia column (Item 2 / M2): a narrow, sparse, body-aligned
    /// numeric rail at the extreme left or right of the page — manuscript line
    /// numbers (`118 119 120 …`), a folio rail. Returns the indices of the rail
    /// spans (into `spans`) so the caller can lift them OUT of the body before
    /// geometric column dispatch (a rail otherwise injects a spurious second
    /// corridor / sparse block that disqualifies prose/topo detection) and
    /// re-append them at the end of the reading order.
    ///
    /// Tight 7-gate conjunction so it is a strict no-op (`None`) on ordinary
    /// pages and never lifts a genuine narrow first column (which is text-DENSE
    /// and multi-word → fails the sparsity + numeric-shape gates). `None` keeps
    /// the caller byte-identical.
    fn lift_marginalia_column(spans: &[crate::layout::TextSpan]) -> Option<Vec<usize>> {
        use crate::utils::safe_float_cmp;
        // Gate 1: a substantial multi-span body page.
        let texties: Vec<usize> = (0..spans.len())
            .filter(|&i| {
                !spans[i].text.trim().is_empty()
                    && spans[i].bbox.x.is_finite()
                    && spans[i].bbox.width.is_finite()
                    && spans[i].bbox.width > 0.0
            })
            .collect();
        if texties.len() < 12 {
            return None;
        }
        let median = |mut v: Vec<f32>| -> Option<f32> {
            if v.is_empty() {
                return None;
            }
            v.sort_by(|a, b| safe_float_cmp(*a, *b));
            Some(v[v.len() / 2].max(1.0))
        };
        let med_fs = median(
            texties
                .iter()
                .filter(|&&i| spans[i].text.trim().chars().count() >= 2 && spans[i].font_size > 0.0)
                .map(|&i| spans[i].font_size)
                .collect(),
        )?;
        let med_h = median(
            texties
                .iter()
                .map(|&i| spans[i].bbox.height.abs())
                .filter(|h| h.is_finite() && *h > 0.0)
                .collect(),
        )?;
        let cmin = texties
            .iter()
            .map(|&i| spans[i].bbox.x)
            .fold(f32::INFINITY, f32::min);
        let cmax = texties
            .iter()
            .map(|&i| spans[i].bbox.x + spans[i].bbox.width)
            .fold(f32::NEG_INFINITY, f32::max);
        let content_w = cmax - cmin;
        if content_w < 100.0 {
            return None;
        }
        let xband = 3.0 * med_fs; // Gate 2: narrow strip width.

        // M2 targets LEFT-margin manuscript line-number rails (the documented
        // mechanism — "narrow left-margin numerals woven into the prose stream").
        // A right-margin narrow numeric column is predominantly a TOC/table-of-
        // contents PAGE-NUMBER reference that pairs 1:1 with its entry row;
        // lifting it would regroup the page numbers away from their entries (a
        // reorder that hurts TOC pages, observed on CFR Title 36). So only the
        // left rail is considered. The symmetric right-side geometry below is
        // retained so a future TOC-discriminating gate can re-enable it safely.
        for left_side in core::iter::once(true) {
            let in_band = |i: usize| -> bool {
                let l = spans[i].bbox.x;
                let r = spans[i].bbox.x + spans[i].bbox.width;
                if left_side {
                    r <= cmin + xband
                } else {
                    l >= cmax - xband
                }
            };
            let strip: Vec<usize> = texties.iter().copied().filter(|&i| in_band(i)).collect();
            if strip.len() < 3 {
                continue;
            }
            let strip_set: std::collections::HashSet<usize> = strip.iter().copied().collect();
            let body: Vec<usize> = texties
                .iter()
                .copied()
                .filter(|i| !strip_set.contains(i))
                .collect();
            if body.len() < 8 {
                continue; // need a real body to order around the rail
            }

            // Gate 3: SPARSE (few chars per line).
            let strip_refs: Vec<&crate::layout::TextSpan> =
                strip.iter().map(|&i| &spans[i]).collect();
            if Self::block_char_density(&strip_refs, med_h) >= 4.0 {
                continue;
            }

            // Gate 7: at least 3 rail lines (a recurring rail, not a stray number).
            let mut ys: Vec<f32> = strip.iter().map(|&i| spans[i].bbox.bottom()).collect();
            ys.sort_by(|p, q| safe_float_cmp(*p, *q));
            let lines = 1 + ys
                .windows(2)
                .filter(|w| (w[1] - w[0]).abs() > med_h * 0.6)
                .count();
            if lines < 3 {
                continue;
            }

            // Gate 6: NUMERIC-SHAPE — ≥70% pure digits or ≤3-char tokens. This is
            // the discriminator vs a real narrow prose column (multi-word lines).
            let numeric = strip
                .iter()
                .filter(|&&i| {
                    let t = spans[i].text.trim();
                    (!t.is_empty() && t.chars().all(|c| c.is_ascii_digit()))
                        || t.chars().count() <= 3
                })
                .count();
            if (numeric as f32) < 0.70 * strip.len() as f32 {
                continue;
            }

            // Gate 4: DETACHED — a clear ≥18 pt empty gutter between the rail's
            // inner edge and the body's outer edge (the rail is geometrically
            // separate, not just the first words of body lines).
            let (strip_inner, body_outer) = if left_side {
                (
                    strip
                        .iter()
                        .map(|&i| spans[i].bbox.x + spans[i].bbox.width)
                        .fold(f32::NEG_INFINITY, f32::max),
                    body.iter()
                        .map(|&i| spans[i].bbox.x)
                        .fold(f32::INFINITY, f32::min),
                )
            } else {
                (
                    strip
                        .iter()
                        .map(|&i| spans[i].bbox.x)
                        .fold(f32::INFINITY, f32::min),
                    body.iter()
                        .map(|&i| spans[i].bbox.x + spans[i].bbox.width)
                        .fold(f32::NEG_INFINITY, f32::max),
                )
            };
            let gutter = if left_side {
                body_outer - strip_inner
            } else {
                strip_inner - body_outer
            };
            if gutter < 18.0 {
                continue;
            }

            // Gate 5: BODY-ALIGNED — the rail runs ALONGSIDE the body (Y-overlap
            // > half the rail height), not above/below it.
            let (sy0, sy1) = strip
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &i| {
                    (
                        a.min(spans[i].bbox.y),
                        b.max(spans[i].bbox.y + spans[i].bbox.height),
                    )
                });
            let (by0, by1) = body
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &i| {
                    (
                        a.min(spans[i].bbox.y),
                        b.max(spans[i].bbox.y + spans[i].bbox.height),
                    )
                });
            let overlap = sy1.min(by1) - sy0.max(by0);
            if overlap <= 0.5 * (sy1 - sy0).max(1.0) {
                continue;
            }

            return Some(strip);
        }
        None
    }

    fn prose_two_column_gutter(spans: &[crate::layout::TextSpan]) -> Option<f32> {
        let body: Vec<&crate::layout::TextSpan> = spans
            .iter()
            .filter(|s| {
                !s.text.trim().is_empty()
                    && s.bbox.width > 0.0
                    && s.bbox.x.is_finite()
                    && s.bbox.width.is_finite()
            })
            .collect();
        if body.len() < 8 {
            return None;
        }
        let cmin = body.iter().map(|s| s.bbox.x).fold(f32::INFINITY, f32::min);
        let cmax = body
            .iter()
            .map(|s| s.bbox.x + s.bbox.width)
            .fold(f32::NEG_INFINITY, f32::max);
        let content_w = cmax - cmin;
        if content_w < 100.0 {
            return None;
        }
        // Exactly one clean corridor near mid-page (bridge-excluded). 0 = single
        // column; ≥2 = grid/form/table.
        let mut boxes: Vec<(f32, f32)> = body
            .iter()
            .filter(|s| s.bbox.width <= 0.6 * content_w)
            .map(|s| (s.bbox.x, s.bbox.x + s.bbox.width))
            .collect();
        if boxes.len() < 8 {
            return None;
        }
        boxes.sort_by(|a, b| crate::utils::safe_float_cmp(a.0, b.0));
        let mut cover = boxes[0].1;
        let (mut corridors, mut gutter_x) = (0usize, 0.0f32);
        for &(l, r) in &boxes[1..] {
            if l - cover >= 12.0 {
                corridors += 1;
                gutter_x = (cover + l) * 0.5;
            }
            cover = cover.max(r);
        }
        if corridors != 1 || !(0.30..=0.70).contains(&((gutter_x - cmin) / content_w)) {
            return None;
        }
        // Column count via left-edge clustering. The coverage sweep above counts
        // *one* corridor whenever a single wide span in a column reaches past the
        // next column's start, hiding the real inter-column gap — so a two-page
        // spread (4 columns) collapses to its spread midline and reads as a clean
        // 2-column page, whose halves then each merge two real columns into an
        // interleaved row-major mess. Cluster the (non-full-width) span left edges
        // and require EXACTLY two significant column starts; anything else
        // (single column, 3+ columns, N-up spread) is rejected.
        {
            let mut lefts: Vec<f32> = boxes.iter().map(|&(l, _)| l).collect();
            lefts.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
            let clust_gap = 0.08 * content_w;
            let mut counts: Vec<usize> = Vec::new();
            let mut run = 1usize;
            let mut prev = lefts[0];
            for &v in &lefts[1..] {
                if v - prev > clust_gap {
                    counts.push(run);
                    run = 0;
                }
                run += 1;
                prev = v;
            }
            counts.push(run);
            // A "significant" column start carries ≥15% of the column-eligible
            // spans (a hanging-indent continuation merges into its start cluster
            // because its offset is far below clust_gap).
            let min_sig = (0.15 * lefts.len() as f32).ceil() as usize;
            let sig = counts.iter().filter(|&&c| c >= min_sig).count();
            if sig != 2 {
                return None;
            }
        }
        // Per-column region classification. The genuine discriminator between a
        // two-column PROSE/REFERENCE body (read column-major) and a table / form /
        // TOC that merely has one central gap (read row-wise) is the STRUCTURE of
        // each column, not a cross-gutter row-balance ratio. A cross-gutter
        // row-alignment gate measures alignment that ragged reference lists and
        // dense results columns do not have, so those were wrongly rejected and
        // fell to a row-major interleave. Classifying each half on its own
        // structure admits them while still rejecting tables/forms (which classify
        // as Table/Form). See `examples/classify_probe.rs`.
        let body_side = |want_left: bool| -> Vec<usize> {
            spans
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    !s.text.trim().is_empty()
                        && s.bbox.width > 0.0
                        && s.bbox.x.is_finite()
                        && s.bbox.width.is_finite()
                        && ((s.bbox.x + s.bbox.width * 0.5 < gutter_x) == want_left)
                })
                .map(|(i, _)| i)
                .collect()
        };
        let left_class = crate::layout::classify_region(spans, &body_side(true));
        let right_class = crate::layout::classify_region(spans, &body_side(false));
        if left_class.is_reorderable_column() && right_class.is_reorderable_column() {
            return Some(gutter_x);
        }
        // Fallback: the v0.3.66 cross-gutter content-balance test. The per-column
        // classifier (above) admits ragged reference lists / dense results columns
        // the balance test rejected, but it also REJECTS some genuine balanced
        // two-column PROSE the balance test accepted — short, ragged verse/body
        // lines on a narrow-gutter page (a reference-Bible / two-column page with a
        // full-width title, issue #734). Without this they fall off the
        // column-major path and the first row interleaves across the gutter. Tried
        // only AFTER the classifier (academic pages keep the classifier path) and
        // behind the same corridor + two-column-start preamble, so single-column /
        // grid / N-up pages never reach it.
        if Self::two_column_rows_balanced(spans, gutter_x) {
            return Some(gutter_x);
        }
        None
    }

    /// v0.3.66 cross-gutter content-balance test: true when spanning rows carry
    /// substantial text on BOTH sides of `gutter_x` (prose), not a short
    /// right-hand value / page number (form / TOC). Fallback for
    /// `prose_two_column_gutter` after the per-column classifier declines.
    fn two_column_rows_balanced(spans: &[crate::layout::TextSpan], gutter_x: f32) -> bool {
        let mut ordered: Vec<&crate::layout::TextSpan> = spans
            .iter()
            .filter(|s| {
                !s.text.trim().is_empty()
                    && s.bbox.width > 0.0
                    && s.bbox.x.is_finite()
                    && s.bbox.width.is_finite()
            })
            .collect();
        ordered.sort_by(|a, b| crate::utils::safe_float_cmp(b.bbox.y, a.bbox.y));
        let (mut total, mut spanning, mut short_r) = (0usize, 0usize, 0usize);
        let (mut lefts, mut rights): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
        let mut i = 0;
        while i < ordered.len() {
            let y0 = ordered[i].bbox.y;
            let (mut lc, mut rc) = (0usize, 0usize);
            while i < ordered.len() && (ordered[i].bbox.y - y0).abs() <= 3.0 {
                let s = ordered[i];
                let n = s.text.trim().chars().count();
                if s.bbox.x + s.bbox.width * 0.5 < gutter_x {
                    lc += n;
                } else {
                    rc += n;
                }
                i += 1;
            }
            total += 1;
            if lc > 0 && rc > 0 {
                spanning += 1;
                lefts.push(lc);
                rights.push(rc);
                if rc < 15 {
                    short_r += 1;
                }
            }
        }
        if total < 6 || spanning == 0 || (spanning as f32) < 0.60 * total as f32 {
            return false;
        }
        if (short_r as f32) > 0.30 * spanning as f32 {
            return false;
        }
        let med = |v: &mut [usize]| -> f32 {
            v.sort_unstable();
            v[v.len() / 2] as f32
        };
        let (ml, mr) = (med(&mut lefts), med(&mut rights));
        mr >= 25.0 && (0.45..=2.2).contains(&(mr / ml.max(1.0)))
    }

    /// Robust classifier-gated two-column detector for bodies the clean corridor
    /// sweep (`prose_two_column_gutter`) and `is_multi_column_page`
    /// MISS — ragged reference lists and dense results columns. Their lines do
    /// not leave the single perfectly-clean empty corridor those detectors
    /// require (long entries occasionally bridge, ragged tails create extra
    /// gaps), so the page currently reads row-major (interleaved). This is the
    /// real-academic M1/M3 deficit.
    ///
    /// Strategy: find the emptiest vertical corridor in the central band, require
    /// it to be near-empty (a genuine gutter), require BALANCED + TALL columns on
    /// both sides (rejects single-column + margin note, and short side captions),
    /// and accept ONLY when both halves classify as reorderable (Prose/Reference)
    /// — so tables, forms, and single-column pages are rejected. Proven on the 5
    /// corpus discriminator PDFs (see `examples/classify_probe.rs`). Returns the
    /// gutter X on accept, else `None` (caller keeps prior behaviour).
    fn classifier_column_gutter(spans: &[crate::layout::TextSpan]) -> Option<f32> {
        let finite = |s: &crate::layout::TextSpan| {
            !s.text.trim().is_empty()
                && s.bbox.width > 0.0
                && s.bbox.x.is_finite()
                && s.bbox.width.is_finite()
                && s.bbox.y.is_finite()
        };
        let body: Vec<&crate::layout::TextSpan> = spans.iter().filter(|s| finite(s)).collect();
        if body.len() < 16 {
            return None;
        }
        let cmin = body.iter().map(|s| s.bbox.x).fold(f32::INFINITY, f32::min);
        let cmax = body
            .iter()
            .map(|s| s.bbox.x + s.bbox.width)
            .fold(f32::NEG_INFINITY, f32::max);
        let content_w = cmax - cmin;
        // Same degenerate-CTM hazard and bound as `density_central_gutter`
        // above / `pipeline::reading_order::xycut::MAX_PROJECTION_SIZE`: the
        // fine-resolution scan below steps at >=0.5pt, so an unbounded
        // `content_w` would make the loop below run effectively forever.
        const MAX_CONTENT_EXTENT: f32 = 100_000.0;
        if !content_w.is_finite() || !(100.0..=MAX_CONTENT_EXTENT).contains(&content_w) {
            return None;
        }
        let ymin = body.iter().map(|s| s.bbox.y).fold(f32::INFINITY, f32::min);
        let ymax = body
            .iter()
            .map(|s| s.bbox.y)
            .fold(f32::NEG_INFINITY, f32::max);
        let body_h = (ymax - ymin).max(1.0);

        // COLUMN-CONTENT spans = those NOT spanning most of the content width.
        // Full-width spans (titles, the abstract block, section headings, running
        // footers) are BANDS, excluded from gutter detection and classification:
        // counting them would (a) hide the corridor on a mixed page whose top is a
        // full-width title/abstract and bottom is two columns (every paper's
        // page 1), and (b) pollute the per-column class. The corridor, balance,
        // height, and class gates all operate on column-content spans;
        // `reorder_column_major_with_bands` re-emits the bands at their own Y.
        let band_w = 0.6 * content_w;
        let col_idx: Vec<usize> = (0..spans.len())
            .filter(|&i| finite(&spans[i]) && spans[i].bbox.width <= band_w)
            .collect();
        if col_idx.len() < 16 {
            return None;
        }

        // Scan the central band [0.30, 0.70] at fine resolution and find the
        // WIDEST near-empty vertical corridor — the real inter-column gutter —
        // then place the gutter at its midpoint. Picking the widest run (not just
        // any minimal-straddle point) is load-bearing for hanging-indent
        // reference columns: a ragged-ref page has TWO empty corridors — the true
        // gutter between the columns, and a narrow decoy between the right
        // column's hanging entry numbers and its indented text. The decoy is
        // narrower, so the widest-run rule lands the gutter correctly between the
        // columns (otherwise the entry numbers fall into the left column). A
        // single-column body has NO wide empty central corridor (its lines are
        // full-width → excluded above → too few column spans), so it returns None.
        let lo = cmin + 0.30 * content_w;
        let hi = cmin + 0.70 * content_w;
        let step = (content_w / 400.0).clamp(0.5, 3.0);
        // "Empty" tolerates a few stray straddlers (noise / a rare long token).
        let empty_max = (0.01 * col_idx.len() as f32).ceil() as usize;
        // A run straddles `x` when it opens left of it and closes right of
        // it. Counting that by rescanning every run at every step of the scan
        // costs the scan's width times the page's run count; the same answer
        // reads off two sorted lists. For an interval whose open precedes its
        // close, `open < x AND close > x` is exactly `#{open < x} - #{close <= x}`,
        // so drop the runs that close where they open (they straddle nothing)
        // and binary-search the two lists.
        let (mut opens, mut closes): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
        for &i in &col_idx {
            let (o, c) = (
                spans[i].bbox.x + 2.0,
                spans[i].bbox.x + spans[i].bbox.width - 2.0,
            );
            if o < c {
                opens.push(o);
                closes.push(c);
            }
        }
        opens.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        closes.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        let straddle_at = |x: f32| -> usize {
            let started = opens.partition_point(|&o| o < x);
            let ended = closes.partition_point(|&c| c <= x);
            started.saturating_sub(ended)
        };
        let (mut best_lo, mut best_hi) = (f32::NAN, f32::NAN);
        let (mut run_start, mut in_run, mut best_w) = (lo, false, 0.0f32);
        let mut x = lo;
        while x <= hi {
            if straddle_at(x) <= empty_max {
                if !in_run {
                    run_start = x;
                    in_run = true;
                }
            } else if in_run {
                let w = x - run_start;
                if w > best_w {
                    best_w = w;
                    best_lo = run_start;
                    best_hi = x;
                }
                in_run = false;
            }
            x += step;
        }
        if in_run {
            let w = hi - run_start;
            if w > best_w {
                best_w = w;
                best_lo = run_start;
                best_hi = hi;
            }
        }
        // Require a corridor of real width (a genuine gutter, not a glyph gap).
        if !best_lo.is_finite() || best_w < 6.0 {
            return None;
        }
        let gutter = (best_lo + best_hi) * 0.5;

        // Balanced, tall columns on both sides of the gutter (column-content only).
        let (mut left_idx, mut right_idx): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
        let (mut ly0, mut ly1) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut ry0, mut ry1) = (f32::INFINITY, f32::NEG_INFINITY);
        for &i in &col_idx {
            let s = &spans[i];
            if s.bbox.x + s.bbox.width * 0.5 < gutter {
                left_idx.push(i);
                ly0 = ly0.min(s.bbox.y);
                ly1 = ly1.max(s.bbox.y);
            } else {
                right_idx.push(i);
                ry0 = ry0.min(s.bbox.y);
                ry1 = ry1.max(s.bbox.y);
            }
        }
        let nb = left_idx.len() + right_idx.len();
        if nb == 0 {
            return None;
        }
        // Each side carries a real share of the column content (rejects
        // 1 col + margin note).
        if (left_idx.len() as f32) < 0.30 * nb as f32 || (right_idx.len() as f32) < 0.30 * nb as f32
        {
            return None;
        }
        // Both columns must be tall and of comparable height — they sit BESIDE
        // each other. This rejects a short side-caption/figure-label beside a tall
        // body column, while allowing a mixed page where the columns occupy only
        // the lower portion below a full-width title/abstract (so the floor is
        // 0.4·body_h, not 0.5). `body_h` spans the whole page (title included).
        let (lext, rext) = (ly1 - ly0, ry1 - ry0);
        if lext < 0.4 * body_h || rext < 0.4 * body_h || lext.min(rext) < 0.5 * lext.max(rext) {
            return None;
        }
        // Class gate (load-bearing). NEITHER half may be Table/Form — that is the
        // hard table/form rejection (tables classify Table via mean_chars<10,
        // label/value pages classify Form). AND at least one half must be clearly
        // Prose/Reference, to anchor that this really is a text body. A `Mixed`
        // half is admitted alongside a Prose/Reference half: a dense results
        // column often classifies Mixed (figures, equations, and inline-citation
        // fragments lower its wide-line ratio below the Prose threshold), but it
        // is NOT a table (those are Table, not Mixed), so column-major reading is
        // still correct. Two Mixed halves (no clear prose anchor) stay rejected.
        use crate::layout::RegionClass;
        let lc = crate::layout::classify_region(spans, &left_idx);
        let rc = crate::layout::classify_region(spans, &right_idx);
        let is_table_or_form = |c| matches!(c, RegionClass::Table | RegionClass::Form);
        if is_table_or_form(lc) || is_table_or_form(rc) {
            return None;
        }
        if !(lc.is_reorderable_column() || rc.is_reorderable_column()) {
            return None;
        }
        Some(gutter)
    }

    /// B1: merge a contiguous same-line run of spans that *crosses the page
    /// midline* into a single span, so the converter pipeline's column cut
    /// cannot shred a full-width line that the producer happened to draw as two
    /// adjacent show-strings. A generator may emit a full-width heading line
    /// above a two-column body as two fragments split mid-word at the gutter;
    /// each fragment's centre-x then falls in a different column, so the
    /// geometric reading order buckets them apart and the second half surfaces
    /// far away in the other column's stream. The plain-text path never hits
    /// this because it runs `merge_adjacent_spans` *before* column detection;
    /// this mirrors that for the md/html converter paths.
    ///
    /// Returns `Some(new spans)` only when at least one gutter-crossing run was
    /// merged, else `None` (the caller keeps the original spans, byte-identical).
    /// Tightly scoped: fires only on a multi-column page, and only merges a run
    /// whose member spans are contiguous (small inter-span gap, same font size)
    /// AND whose combined x-extent straddles the content midline — the unique
    /// signature of a full-width line drawn as multiple fragments. A normal
    /// per-column body run never crosses the midline (the gutter gap breaks the
    /// contiguity at the column edge), so those pages are untouched.
    fn coalesce_gutter_crossing_runs(
        spans: &[crate::layout::TextSpan],
    ) -> Option<Vec<crate::layout::TextSpan>> {
        use crate::utils::safe_float_cmp;
        if spans.len() < 2 || !Self::is_multi_column_page(spans) {
            return None;
        }
        let finite = |s: &crate::layout::TextSpan| {
            s.bbox.x.is_finite() && s.bbox.y.is_finite() && s.bbox.width.is_finite()
        };
        let cmin = spans
            .iter()
            .filter(|s| finite(s) && !s.text.trim().is_empty())
            .map(|s| s.bbox.x)
            .fold(f32::INFINITY, f32::min);
        let cmax = spans
            .iter()
            .filter(|s| finite(s) && !s.text.trim().is_empty())
            .map(|s| s.bbox.x + s.bbox.width)
            .fold(f32::NEG_INFINITY, f32::max);
        if !cmin.is_finite() || !cmax.is_finite() || cmax - cmin < 100.0 {
            return None;
        }
        let mid = (cmin + cmax) * 0.5;

        // Group original indices into visual lines by a font-relative Y band.
        let mut order: Vec<usize> = (0..spans.len()).filter(|&i| finite(&spans[i])).collect();
        order.sort_by(|&a, &b| {
            safe_float_cmp(spans[b].bbox.y, spans[a].bbox.y)
                .then_with(|| safe_float_cmp(spans[a].bbox.x, spans[b].bbox.x))
        });

        // index → action: a merged span replaces the run's first member; the
        // rest are dropped. Everything else is kept in its original position.
        let mut replacement: std::collections::HashMap<usize, crate::layout::TextSpan> =
            std::collections::HashMap::new();
        let mut dropped: std::collections::HashSet<usize> = std::collections::HashSet::new();

        let mut li = 0;
        while li < order.len() {
            let anchor_y = spans[order[li]].bbox.y;
            let mut lj = li + 1;
            while lj < order.len() {
                let fs = spans[order[li]]
                    .font_size
                    .max(spans[order[lj]].font_size)
                    .max(1.0);
                if (spans[order[lj]].bbox.y - anchor_y).abs() > 0.5 * fs {
                    break;
                }
                lj += 1;
            }
            // `order[li..lj]` is one visual line, already x-ascending.
            let line = &order[li..lj];
            let mut k = 0;
            while k < line.len() {
                // Extend a contiguous run: small inter-span gap + matching font size.
                let mut m = k + 1;
                while m < line.len() {
                    let prev = &spans[line[m - 1]];
                    let cur = &spans[line[m]];
                    let fs = prev.font_size.max(cur.font_size).max(1.0);
                    let gap = cur.bbox.x - (prev.bbox.x + prev.bbox.width);
                    // Keep a run UNIFORM in styling. `merge_same_line_run` takes
                    // the first span's style for the whole merged span, so a run
                    // that mixes weights/italics would silently erase an interior
                    // emphasis span (a lone bold word bracketed by body text loses
                    // its `**`). A genuine mid-word gutter split is always one
                    // word in one style, so requiring uniform weight+italic keeps
                    // that fix while never dropping emphasis.
                    if gap > 0.5 * fs
                        || (cur.font_size - prev.font_size).abs() > 0.1
                        || cur.font_weight != prev.font_weight
                        || cur.is_italic != prev.is_italic
                    {
                        break;
                    }
                    m += 1;
                }
                let run = &line[k..m];
                if run.len() >= 2 {
                    let run_min = spans[run[0]].bbox.x;
                    let last = &spans[run[run.len() - 1]];
                    let run_max = last.bbox.x + last.bbox.width;
                    // Only stitch a gutter-crossing run that actually carries a
                    // MID-WORD split straddling the midline: an adjacent pair
                    // joined by a hairline/negative gap whose two sides are both
                    // alphanumeric (the producer broke one word into two
                    // show-strings across the gutter). A legitimate full-width
                    // line drawn as several fragments breaks at WORD boundaries
                    // (space-width gaps) or non-letter glyph edges, so it never
                    // matches and stays byte-identical — this keeps the change
                    // scoped to the split-word case alone.
                    let has_midword_split_across_mid = run.windows(2).any(|w| {
                        let prev = &spans[w[0]];
                        let cur = &spans[w[1]];
                        let fs = prev.font_size.max(cur.font_size).max(1.0);
                        let gap = cur.bbox.x - (prev.bbox.x + prev.bbox.width);
                        let prev_tok = prev.text.split_whitespace().last().unwrap_or("");
                        let cur_tok = cur.text.split_whitespace().next().unwrap_or("");
                        // A genuine producer split breaks ONE word or number into two
                        // adjacent show-strings, leaving a tiny fragment on one side:
                        // a lone uppercase initial (a name abbreviation) or the two
                        // halves of a digit pair. On a tight multi-column page a font
                        // with over-estimated advance widths inflates each column
                        // line's bbox so a left-column line overruns the gutter and
                        // abuts the next column, making two DIFFERENT complete words
                        // look like a hairline split. Those join two complete tokens,
                        // so the split is real only when a boundary token is a lone
                        // uppercase letter or a two-digit number — never a 2-letter
                        // word, a complete word, or a bare figure/table digit. The gap
                        // can't separate the two cases (a genuine split overlaps as
                        // deeply as a column line), but a deep overlap (≥ half an em)
                        // is always a column abut.
                        let tok_is_fragment = |t: &str| {
                            let mut cs = t.chars();
                            match (cs.next(), cs.next(), cs.next()) {
                                // A lone uppercase letter — a name initial.
                                (Some(c), None, _) => c.is_alphabetic() && c.is_uppercase(),
                                // The two digits of a split number.
                                (Some(a), Some(b), None) => {
                                    a.is_ascii_digit() && b.is_ascii_digit()
                                }
                                _ => false,
                            }
                        };
                        gap >= -0.5 * fs
                            && gap <= 0.15 * fs
                            && prev.bbox.x < mid
                            && cur.bbox.x + cur.bbox.width > mid
                            && (tok_is_fragment(prev_tok) || tok_is_fragment(cur_tok))
                            && prev_tok
                                .chars()
                                .next_back()
                                .is_some_and(|c| c.is_alphanumeric())
                            && cur_tok.chars().next().is_some_and(|c| c.is_alphanumeric())
                    });
                    if run_min < mid && run_max > mid && has_midword_split_across_mid {
                        replacement.insert(run[0], Self::merge_same_line_run(spans, run));
                        for &idx in &run[1..] {
                            dropped.insert(idx);
                        }
                    }
                }
                k = m;
            }
            li = lj;
        }

        if replacement.is_empty() {
            return None;
        }
        // Rebuild in original order, substituting merged spans and dropping the
        // swallowed fragments; non-finite spans pass through untouched.
        let mut out = Vec::with_capacity(spans.len());
        for (i, s) in spans.iter().enumerate() {
            if dropped.contains(&i) {
                continue;
            }
            match replacement.remove(&i) {
                Some(merged) => out.push(merged),
                None => out.push(s.clone()),
            }
        }
        Some(out)
    }

    /// Merge a contiguous, x-ascending run of same-line spans (indices into
    /// `spans`) into one span: union the bounding box, take styling/MCID from the
    /// first member, and join the text with a single space wherever the
    /// inter-span gap is wide enough to be a word break. A negative / hairline
    /// gap is a mid-word fragment boundary and is concatenated directly, so the
    /// two halves of a word split across the gutter rejoin without a stray space.
    fn merge_same_line_run(
        spans: &[crate::layout::TextSpan],
        run: &[usize],
    ) -> crate::layout::TextSpan {
        let mut merged = spans[run[0]].clone();
        let mut x_max = merged.bbox.x + merged.bbox.width;
        for &idx in &run[1..] {
            let s = &spans[idx];
            let fs = merged.font_size.max(s.font_size).max(1.0);
            let gap = s.bbox.x - x_max;
            if gap > 0.25 * fs
                && !merged.text.ends_with(' ')
                && !s.text.starts_with(' ')
                && !merged.text.is_empty()
            {
                merged.text.push(' ');
            }
            merged.text.push_str(&s.text);
            x_max = x_max.max(s.bbox.x + s.bbox.width);
            merged.bbox.y = merged.bbox.y.min(s.bbox.y);
        }
        merged.bbox.width = (x_max - merged.bbox.x).max(0.0);
        merged.char_widths = Vec::new();
        merged
    }

    /// If `spans` is a genuine two-column-prose page (#734), reorder them
    /// column-major with full-width band separation; otherwise a no-op. Shared
    /// by `extract_text`, `to_markdown`, and `to_html` so every flow agrees on
    /// the reading order of a two-column body. Returns `true` if a reorder was
    /// applied (the caller can then suppress geometric block re-ordering that
    /// would otherwise re-derive row-major order from positions).
    fn reorder_two_column_prose(spans: &mut Vec<crate::layout::TextSpan>) -> bool {
        // Both gutter detectors, in the order the text path tries them.
        //
        // Asking only the first one is what broke the promise above. The
        // geometric detector demands a corridor wider than a fixed bar, which a
        // dense journal page does not give it, and the classifier exists
        // precisely to catch the pages it misses. Over a multi-column corpus the
        // text path took a column branch on 91 pages of 149 where the converters
        // could take one on 5, so on 86 of them the partition used for
        // `extract_text` was never even computed for markdown and HTML.
        //
        // What the converters did instead was worse than doing nothing: a
        // `false` here also tells the pipeline the caller has no opinion, and
        // the geometric strategy then re-derives a row-major order and joins
        // consecutive same-baseline spans into one line. That is what splices a
        // right column into the middle of a left column's sentence —
        // `is a less toxic properties against several RNA viruses`.
        match Self::prose_two_column_gutter(spans).or_else(|| Self::classifier_column_gutter(spans))
        {
            Some(gutter_x) => {
                Self::reorder_column_major_with_bands(spans, gutter_x);
                true
            }
            None => false,
        }
    }

    /// Reorder a confirmed two-column-prose page **column-major with band
    /// separation** (#734). Walks rows top→bottom; a row containing a span that
    /// *crosses* the gutter is a full-width band (title, section heading,
    /// footer) and is emitted at its vertical position, between the column runs
    /// around it. Column runs are flushed left-column-then-right-column. This is
    /// the §14.8.3 layout model: full-width BLSEs interleave with columns by
    /// block position, so a mid-body heading is NOT split across the gutter.
    fn reorder_column_major_with_bands(spans: &mut Vec<crate::layout::TextSpan>, gutter_x: f32) {
        use crate::layout::TextSpan;
        let ink_left = |s: &TextSpan| -> f32 {
            let all = s.text.chars().count();
            let trimmed = s.text.trim_start().chars().count();
            if all == 0 || trimmed == 0 {
                return s.bbox.x + s.bbox.width;
            }
            let lead = all - trimmed;
            if lead == 0 {
                return s.bbox.x;
            }
            if s.char_x_offsets.len() == all {
                crate::utils::within(s.char_x_offsets[lead], s.bbox.x, s.bbox.x + s.bbox.width)
            } else {
                s.bbox.x + s.bbox.width * (lead as f32 / all as f32)
            }
        };
        let ink_right = |s: &TextSpan| -> f32 {
            let all = s.text.chars().count();
            let trimmed = s.text.trim_end().chars().count();
            if all == 0 || trimmed == 0 {
                return s.bbox.x;
            }
            let raw_right = if trimmed == all {
                s.bbox.x + s.bbox.width
            } else if s.char_x_offsets.len() == all && s.char_widths.len() == all {
                let end = s.char_x_offsets[trimmed - 1] + s.char_widths[trimmed - 1];
                crate::utils::within(end, s.bbox.x, s.bbox.x + s.bbox.width)
            } else {
                s.bbox.x + s.bbox.width * (trimmed as f32 / all as f32)
            };
            let max_ink = s.bbox.x + trimmed as f32 * (s.font_size * 0.70).max(3.5);
            raw_right.min(max_ink)
        };
        // A genuine full-width BAND (title/heading/footer that spans both
        // columns) extends meaningfully on BOTH sides of the gutter. Require an
        // 8pt overhang each side so a column item whose bbox merely *clips* the
        // gutter by a few points — e.g. a hanging reference number ("42.") at the
        // right column's left edge, or a wrapped line reaching just past the
        // gutter — is NOT mistaken for a band and pulled out of its column.
        let mut src = std::mem::take(spans);
        // Top→bottom, then left→right within a row. Quantize Y to the row band
        // (`row_aware_span_cmp`) so sub-point baseline jitter between spans on
        // the SAME visual line (font-metric rounding, a superscript citation's
        // slightly different Y) cannot invert their X order: a 0.001pt Y
        // difference under a raw `safe_float_cmp` would sort a mid-line span
        // ahead of the line's left-edge span, scrambling the line
        // (PMC8129076 "phase and amplitude of clock-controlled genes83. Thus,
        // it is clear" — the "83" citation lifts ". Thus" onto a 0.001pt-higher
        // baseline). The downstream row grouping already uses a 3pt tolerance;
        // matching it here keeps the two consistent.
        src.sort_by(|a, b| {
            crate::utils::row_aware_span_cmp(a.bbox.y, a.bbox.x, b.bbox.y, b.bbox.x)
        });
        let mut out: Vec<TextSpan> = Vec::with_capacity(src.len());
        let mut col_buf: Vec<TextSpan> = Vec::new();
        let flush = |buf: &mut Vec<TextSpan>, out: &mut Vec<TextSpan>| {
            if buf.is_empty() {
                return;
            }
            // A full line-height, used to decide when a block sits clearly
            // *below* the opposite column rather than beside it.
            let mut heights: Vec<f32> = buf.iter().map(|s| s.bbox.height).collect();
            heights.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
            let line_h = heights
                .get(heights.len() / 2)
                .copied()
                .unwrap_or(10.0)
                .max(1.0);
            // Left column (centre < gutter) by y, then right column by y.
            let (mut left, mut right): (Vec<TextSpan>, Vec<TextSpan>) = std::mem::take(buf)
                .into_iter()
                .partition(|s| s.bbox.x + s.bbox.width * 0.5 < gutter_x);
            // Row-banded (Y quantized to ROW_BAND_TOLERANCE_PT) so sub-point
            // baseline jitter on a single visual line cannot invert the X order
            // within that line; see the pre-sort note above.
            let by_yx = |a: &TextSpan, b: &TextSpan| {
                crate::utils::row_aware_span_cmp(a.bbox.y, a.bbox.x, b.bbox.y, b.bbox.x)
            };
            // Trailing-block peel: a block lying a full line-height BELOW the
            // entire opposite column is a bottom-spanning block (e.g. a
            // bottom-left References section), not a parallel column member, so
            // it must read AFTER both columns at its own y — not within its
            // column partition (which would print it before the whole opposite
            // column). oxide bbox.y is top-up (higher y = higher on page), so
            // "below" = smaller y. Only fires when the opposite column has real
            // content (>=2 spans) and the block clears its bottom by a line, so
            // balanced 2-col bodies (columns ending at ~equal y) are untouched.
            let bottom_y =
                |v: &[TextSpan]| v.iter().map(|s| s.bbox.y).fold(f32::INFINITY, f32::min);
            let right_bottom = bottom_y(&right);
            let left_bottom = bottom_y(&left);
            let mut trailing: Vec<TextSpan> = Vec::new();
            if right.len() >= 2 {
                left.retain(|s| {
                    let below = s.bbox.y < right_bottom - line_h;
                    if below {
                        trailing.push(s.clone());
                    }
                    !below
                });
            }
            if left.len() >= 2 {
                right.retain(|s| {
                    let below = s.bbox.y < left_bottom - line_h;
                    if below {
                        trailing.push(s.clone());
                    }
                    !below
                });
            }
            left.sort_by(by_yx);
            right.sort_by(by_yx);
            trailing.sort_by(by_yx);
            out.append(&mut left);
            out.append(&mut right);
            out.append(&mut trailing);
        };
        let mut i = 0;
        while i < src.len() {
            let mut y0 = src[i].bbox.y;
            let mut h0 = src[i].bbox.height.abs().max(src[i].font_size).max(1.0);
            let mut y1 = y0 + h0;
            let mut row_fs = src[i].font_size.max(1.0);
            let mut row: Vec<TextSpan> = Vec::new();
            while i < src.len() {
                let s = &src[i];
                let dy = (s.bbox.y - y0).abs();
                let sh = s.bbox.height.abs().max(s.font_size).max(1.0);
                let sy0 = s.bbox.y;
                let sy1 = sy0 + sh;
                let overlap = y1.min(sy1) - y0.max(sy0);
                let small_script = s.font_size < row_fs * 0.85 || row_fs < s.font_size * 0.85;
                let same_row = dy <= 3.0
                    || (small_script
                        && dy <= 0.55 * row_fs.max(s.font_size)
                        && overlap >= 0.45 * h0.min(sh));
                if !same_row {
                    break;
                }
                if s.font_size > row_fs {
                    y0 = sy0;
                    h0 = sh;
                    y1 = sy1;
                    row_fs = s.font_size;
                }
                row.push(src[i].clone());
                i += 1;
            }
            row.sort_by(|a, b| crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x));
            let non_blank: Vec<&TextSpan> =
                row.iter().filter(|s| !s.text.trim().is_empty()).collect();
            let mut is_band = false;
            if let Some(&first) = non_blank.first() {
                let mut run_l = ink_left(first);
                let mut run_r = ink_right(first);
                let mut run_fs = first.font_size;
                for &s in &non_blank[1..] {
                    let sl = ink_left(s);
                    let sr = ink_right(s);
                    let max_word_gap = 0.50 * run_fs.min(s.font_size).clamp(6.0, 18.0);
                    if sl - run_r <= max_word_gap {
                        run_r = run_r.max(sr);
                        run_fs = run_fs.max(s.font_size);
                    } else {
                        if run_l < gutter_x - 8.0 && run_r > gutter_x + 8.0 {
                            is_band = true;
                            break;
                        }
                        run_l = sl;
                        run_r = sr;
                        run_fs = s.font_size;
                    }
                }
                if run_l < gutter_x - 8.0 && run_r > gutter_x + 8.0 {
                    is_band = true;
                }
            }
            if is_band {
                // Full-width band row: flush the columns above it, then emit the
                // band whole (left→right), keeping it out of the column stream.
                flush(&mut col_buf, &mut out);
                out.append(&mut row);
            } else {
                col_buf.append(&mut row);
            }
        }
        flush(&mut col_buf, &mut out);
        *spans = out;
    }

    /// Does the content outside the detected tables start at exactly TWO column
    /// positions — the shape of a two-column body?
    ///
    /// `multicol_signal_is_tabular` asks a related question and cannot answer
    /// this one: it reduces each Y band to the band's MINIMUM left edge, and a Y
    /// band crosses the whole page, so on a two-column page both columns fall in
    /// one band and the minimum is the left column's margin on every shared line.
    /// The right column is recorded only on the bands where the left column
    /// happens to be empty, so a balanced two-column body measures as one
    /// dominant left edge — the shape that predicate reads as single-column prose
    /// with a grid on it. Measured on a two-column journal page: 55 bands, 42
    /// sharing one left edge, 0.76 against a 0.70 bar.
    ///
    /// Walk each band left to right instead and open a new column start wherever
    /// the horizontal gap since the last ink on that band exceeds a column
    /// gutter. A horizontal show string occupies one unbroken interval on the X
    /// axis (ISO 32000-1:2008 §9.4.4, `docs/spec/pdf.md`:17398), so ink and gap
    /// on a band are exactly measurable this way. Then count the significant
    /// starts: a two-column body has exactly two, an unruled numeric grid has one
    /// per cell column, an N-up spread one per page. That is the rule
    /// `prose_two_column_gutter` already applies to the same question.
    fn two_column_starts_outside_tables(
        spans: &[crate::layout::TextSpan],
        tables: &[crate::structure::table_extractor::Table],
    ) -> bool {
        let in_table = |s: &crate::layout::TextSpan| -> bool {
            let cx = s.bbox.x + s.bbox.width * 0.5;
            let cy = s.bbox.y + s.bbox.height * 0.5;
            tables.iter().any(|t| {
                t.bbox.is_some_and(|b| {
                    cx >= b.x - 2.0
                        && cx <= b.x + b.width + 2.0
                        && cy >= b.y - 2.0
                        && cy <= b.y + b.height + 14.0
                })
            })
        };
        let outside: Vec<&crate::layout::TextSpan> = spans
            .iter()
            .filter(|s| {
                !s.text.trim().is_empty()
                    && s.bbox.width > 0.0
                    && s.bbox.x.is_finite()
                    && s.bbox.width.is_finite()
                    && s.bbox.y.is_finite()
                    && !in_table(s)
            })
            .collect();
        if outside.len() < 8 {
            return false;
        }
        const COLUMN_GAP_PT: f32 = 10.0;
        let mut by_band: std::collections::BTreeMap<i32, Vec<&crate::layout::TextSpan>> =
            std::collections::BTreeMap::new();
        for s in &outside {
            by_band
                .entry((s.bbox.y / 2.0).round() as i32)
                .or_default()
                .push(s);
        }
        let mut lefts: Vec<f32> = Vec::new();
        for band in by_band.values_mut() {
            band.sort_by(|a, b| crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x));
            let mut cover = f32::NEG_INFINITY;
            for s in band.iter() {
                if s.bbox.x - cover > COLUMN_GAP_PT {
                    lefts.push(s.bbox.x);
                }
                cover = cover.max(s.bbox.x + s.bbox.width);
            }
        }
        if lefts.len() < 6 {
            return false;
        }
        lefts.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        // Same 12pt (≈ one indent) clustering the sibling predicate uses, so a
        // hanging indent folds into its column's start rather than opening one.
        let mut clusters: Vec<usize> = Vec::new();
        let mut run = 1usize;
        let mut prev = lefts[0];
        for &v in &lefts[1..] {
            if v - prev > 12.0 {
                clusters.push(run);
                run = 0;
            }
            run += 1;
            prev = v;
        }
        clusters.push(run);
        let total = lefts.len();
        // A "significant" start carries at least a sixth of the starts measured,
        // which keeps a stray indent, a centred folio, or a caption from counting
        // as a column.
        clusters
            .iter()
            .filter(|&&c| c as f32 >= total as f32 / 6.0)
            .count()
            == 2
    }

    /// True when the page's multi-column geometric signal is explained by a
    /// detected TABLE rather than a genuine two-column text body.
    ///
    /// Used by the geometric reading-order dispatch: when the genuine
    /// two-column branches (topological / prose-gutter / classifier) all
    /// declined yet `is_multi_column_page` is still true, the page is either a
    /// single-column body with a data table (whose column-aligned cells trip the
    /// detector) or a two-column body the column branches missed. We only want
    /// to override the multi-column gate (and apply the row-aware band sort) in
    /// the FIRST case.
    ///
    /// Discriminator: cluster the per-line left edges of the spans OUTSIDE the
    /// detected table regions (the surrounding prose). A single-column body has
    /// ONE dominant left edge there; a genuine two-column body has two. We
    /// require a strong single dominant left-edge cluster (≥ 70% of non-table
    /// lines), so a two-column page — whose non-table prose still splits into two
    /// left-edge clusters — is rejected. Spans inside the table contribute their
    /// own column-aligned left edges and are deliberately excluded.
    ///
    /// CAUTION: that last claim does not hold for a BALANCED two-column body.
    /// The measurement below is the MINIMUM left edge per Y band, and a Y band
    /// crosses the whole page, so wherever both columns print on one line the
    /// band records only the left column's margin. The right column is seen only
    /// on the bands the left column leaves empty, and a two-column journal page
    /// measured 42 of 55 bands on one left edge. Callers that need to know
    /// whether the page has two column STARTS must ask
    /// `two_column_starts_outside_tables`, not this.
    fn multicol_signal_is_tabular(
        spans: &[crate::layout::TextSpan],
        tables: &[crate::structure::table_extractor::Table],
    ) -> bool {
        // Expand each table bbox slightly upward to absorb header rows the
        // spatial extractor often leaves just above the captured cell grid.
        let in_table = |s: &crate::layout::TextSpan| -> bool {
            let cx = s.bbox.x + s.bbox.width * 0.5;
            let cy = s.bbox.y + s.bbox.height * 0.5;
            tables.iter().any(|t| {
                t.bbox.is_some_and(|b| {
                    cx >= b.x - 2.0
                        && cx <= b.x + b.width + 2.0
                        && cy >= b.y - 2.0
                        && cy <= b.y + b.height + 14.0
                })
            })
        };
        let outside: Vec<&crate::layout::TextSpan> = spans
            .iter()
            .filter(|s| !s.text.trim().is_empty() && s.bbox.width > 0.0 && !in_table(s))
            .collect();
        if outside.len() < 8 {
            // The table is essentially the whole page; the row-aware band sort
            // linearises it correctly, so treat the signal as tabular.
            return true;
        }
        // Per-line (Y-band) minimum left edge.
        let mut by_band: std::collections::BTreeMap<i32, f32> = std::collections::BTreeMap::new();
        for s in &outside {
            let band = (s.bbox.y / 2.0).round() as i32;
            let e = by_band.entry(band).or_insert(f32::INFINITY);
            *e = e.min(s.bbox.x);
        }
        let mut lefts: Vec<f32> = by_band
            .values()
            .copied()
            .filter(|v| v.is_finite())
            .collect();
        if lefts.len() < 6 {
            return true;
        }
        lefts.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        // Cluster left edges with a 12pt gap (≈ one indent); the largest cluster
        // is the body's left margin.
        let mut clusters: Vec<usize> = Vec::new();
        let mut run = 1usize;
        let mut prev = lefts[0];
        for &v in &lefts[1..] {
            if v - prev > 12.0 {
                clusters.push(run);
                run = 0;
            }
            run += 1;
            prev = v;
        }
        clusters.push(run);
        let total = lefts.len();
        let top = *clusters.iter().max().unwrap_or(&0);
        // Strong single dominant left edge ⇒ single-column prose ⇒ the
        // multi-column signal came from the table.
        top as f32 >= 0.70 * total as f32
    }

    fn is_multi_column_page(spans: &[crate::layout::TextSpan]) -> bool {
        // Clean-gutter detector (handles short pages the histogram gates below
        // reject for lack of spans). A genuine empty vertical channel that no
        // span crosses, with multi-line content of overlapping vertical extent
        // on both sides, is the unambiguous geometric signature of side-by-side
        // columns — recoverable for untagged pages only from layout (XY-Cut,
        // ISO 32000-1 §9.4, since there is no logical-structure hint).
        if Self::has_clean_column_gutter(spans) {
            return true;
        }

        if spans.len() < 12 {
            return false; // too few to confidently split into columns
        }

        // Primary detector: line-start-X bimodality.
        //
        // The span-center histogram further down is noisy for word-level
        // spans (every X position has many word starts on multi-word
        // body-text lines). The reliable signal is the X position at
        // which each *line* begins — a two-column body has a strong
        // peak at the left-column-start X plus a strong peak at the
        // right-column-start X, with a clear empty gutter between
        // them. We cluster spans into lines by Y (1pt tolerance), pick
        // the leftmost X per line, and look for ≥ 2 peaks separated by
        // a gutter of ≥ 30pt with zero line-starts in it.
        if Self::has_bimodal_line_starts(spans) {
            return true;
        }

        let mut x_centers: Vec<f32> = spans
            .iter()
            .map(|s| s.bbox.x + s.bbox.width * 0.5)
            .collect();
        x_centers.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));

        // Degenerate CTM guard: drop centers more than MAX_EXTENT from the
        // median so a rogue span ~1e16 doesn't explode the histogram.
        const MAX_EXTENT_FROM_MEDIAN: f32 = 5_000.0;
        let median = x_centers[x_centers.len() / 2];
        x_centers.retain(|c| (*c - median).abs() <= MAX_EXTENT_FROM_MEDIAN);
        if x_centers.len() < 12 {
            return false;
        }

        let min = *x_centers.first().unwrap();
        let max = *x_centers.last().unwrap();
        let width = max - min;
        if width < 100.0 {
            return false; // spans cluster in a single vertical line — not columns
        }

        // Bin into 40 buckets; find peaks (≥ mean × 1.5) separated by at
        // least one empty bucket.
        const BUCKETS: usize = 40;
        let bucket_width = width / BUCKETS as f32;
        if bucket_width <= 0.0 {
            return false;
        }
        let mut hist = [0usize; BUCKETS];
        for c in &x_centers {
            let idx = (((c - min) / bucket_width) as usize).min(BUCKETS - 1);
            hist[idx] += 1;
        }

        let total: usize = hist.iter().sum();
        let mean = total as f32 / BUCKETS as f32;
        let threshold = (mean * 1.5).max(3.0);

        let mut peaks = 0usize;
        let mut in_peak = false;
        for &count in &hist {
            if count as f32 >= threshold {
                if !in_peak {
                    peaks += 1;
                    in_peak = true;
                }
            } else if count == 0 {
                in_peak = false;
            }
        }

        if peaks < 2 {
            return false;
        }

        // Confirmation: the peaks must have vertical overlap. If one "column"
        // is a footer and the other is the body, they don't interact — row-
        // aware is fine. Split spans into left-half vs right-half and check
        // their Y ranges overlap.
        let mid_x = (min + max) / 2.0;
        let mut left_y_min = f32::INFINITY;
        let mut left_y_max = f32::NEG_INFINITY;
        let mut right_y_min = f32::INFINITY;
        let mut right_y_max = f32::NEG_INFINITY;
        for s in spans {
            let cx = s.bbox.x + s.bbox.width * 0.5;
            if (cx - median).abs() > MAX_EXTENT_FROM_MEDIAN {
                continue;
            }
            let y_top = s.bbox.y + s.bbox.height;
            if cx < mid_x {
                left_y_min = left_y_min.min(s.bbox.y);
                left_y_max = left_y_max.max(y_top);
            } else {
                right_y_min = right_y_min.min(s.bbox.y);
                right_y_max = right_y_max.max(y_top);
            }
        }
        let left_span = (left_y_max - left_y_min).max(0.0);
        let right_span = (right_y_max - right_y_min).max(0.0);
        let overlap = left_y_max.min(right_y_max) - left_y_min.max(right_y_min);
        let min_span = left_span.min(right_span);
        if !(min_span > 0.0 && overlap > 0.5 * min_span) {
            return false;
        }

        // Require each half to contain enough spans to represent genuine body
        // text columns. Copyright pages, title pages, and other sparse layouts
        // can produce two X-center peaks with only 2–7 spans per "column" —
        // these are not true multi-column body text.
        let left_count = spans
            .iter()
            .filter(|s| {
                let cx = s.bbox.x + s.bbox.width * 0.5;
                (cx - median).abs() <= MAX_EXTENT_FROM_MEDIAN && cx < mid_x
            })
            .count();
        let right_count = spans.len() - left_count;
        if left_count.min(right_count) < 15 {
            return false;
        }

        // Font-aware column-shape gate.
        //
        // Real two-column body text has tight column-edge alignment:
        // most spans on each side share one dominant X position
        // (the column start), with a handful of indented or
        // section-header outliers. Scattered-fragment layouts spread
        // their spans evenly across many X positions on each side.
        //
        // Measure the fraction of side-spans that fall into the
        // largest X-cluster (cluster gap = `dominant_em`). Body text
        // typically scores ≥ 0.5; scattered layouts score < 0.4.
        // Reject pages where either side fails the threshold so
        // XY-cut doesn't mis-route scattered content as multi-column.
        let stats = crate::layout::PageFontStats::from_spans(spans);
        let cluster_gap = stats.dominant_em.max(4.0);
        let dominant_cluster_fraction = |take: &dyn Fn(f32) -> bool| -> f32 {
            let mut xs: Vec<f32> = spans
                .iter()
                .filter(|s| {
                    let cx = s.bbox.x + s.bbox.width * 0.5;
                    (cx - median).abs() <= MAX_EXTENT_FROM_MEDIAN && take(cx)
                })
                .map(|s| s.bbox.x)
                .collect();
            let total = xs.len();
            if total == 0 {
                return 0.0;
            }
            xs.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
            let mut best = 1usize;
            let mut current = 1usize;
            let mut last = xs[0];
            for &x in &xs[1..] {
                if x - last <= cluster_gap {
                    current += 1;
                    if current > best {
                        best = current;
                    }
                } else {
                    current = 1;
                }
                last = x;
            }
            best as f32 / total as f32
        };
        const MIN_DOMINANT_FRACTION: f32 = 0.5;
        let left_frac = dominant_cluster_fraction(&|cx| cx < mid_x);
        let right_frac = dominant_cluster_fraction(&|cx| cx >= mid_x);
        if left_frac >= MIN_DOMINANT_FRACTION && right_frac >= MIN_DOMINANT_FRACTION {
            return true;
        }

        // Additive accept path (no change to the gate above): shared-baseline
        // two-column bodies — academic references / bibliographies — read
        // left+right on the SAME Y line, so the row-aware sort interleaves
        // them. Their word-granular left edges scatter, so the dominant-
        // cluster gate above misses them. But they exhibit ONE persistent
        // vertical gutter corridor (the signal poppler/MuPDF use, independent
        // of line length). Detect it via within-line gap projection, prose-
        // guarded so numeric / short-cell tables — which also reach here —
        // stay on the row-aware path. See #607.
        Self::has_persistent_gutter_corridor(spans, median, MAX_EXTENT_FROM_MEDIAN)
    }

    /// Detect a single persistent vertical gutter corridor across the page —
    /// the geometric fingerprint of a two-column prose body whose columns
    /// share Y baselines (so `has_bimodal_line_starts` and the dominant-
    /// cluster gate both miss it). Mirrors `detect_narrow_gutter_prose`
    /// (`src/pipeline/reading_order/xycut.rs`) at the document-routing layer.
    ///
    /// Table-safe by construction (#536). Long-line bodies
    /// (`mean non-whitespace chars per line > 20`) keep the original
    /// concentration / coverage / centre accept path. Short-line bodies
    /// (verse / lexicon editions) are admitted only under stricter,
    /// length-independent guards a numeric / short-cell table cannot satisfy:
    /// higher concentration and coverage, left/right column char-mass balance,
    /// and a grid-row signal (a multi-cell table has ≥ 2 wide gaps on most
    /// rows; a two-column body has one gutter). Full-width display-math /
    /// heading rows are excluded from the gutter-coverage denominator so a
    /// minority of them does not veto an otherwise two-column page.
    fn has_persistent_gutter_corridor(
        spans: &[crate::layout::TextSpan],
        median: f32,
        max_extent: f32,
    ) -> bool {
        // Group spans into lines by rounded Y baseline; carry left/right
        // extents for gap projection and char count for the prose guard.
        let mut lines: std::collections::BTreeMap<i32, (Vec<(f32, f32)>, usize)> =
            std::collections::BTreeMap::new();
        let mut x_min = f32::MAX;
        let mut x_max = f32::MIN;
        for s in spans {
            let cx = s.bbox.x + s.bbox.width * 0.5;
            if (cx - median).abs() > max_extent {
                continue; // degenerate-CTM guard, same as the caller
            }
            let y_key = (s.bbox.y + s.bbox.height).round() as i32;
            let entry = lines.entry(y_key).or_default();
            entry.0.push((s.bbox.x, s.bbox.x + s.bbox.width));
            entry.1 += s.text.chars().filter(|c| !c.is_whitespace()).count();
            x_min = x_min.min(s.bbox.x);
            x_max = x_max.max(s.bbox.x + s.bbox.width);
        }
        let region_width = x_max - x_min;
        if lines.len() < 12 || region_width < 200.0 {
            return false;
        }

        let total_chars: usize = lines.values().map(|(_, c)| *c).sum();
        let mean_chars = total_chars as f32 / lines.len() as f32;

        // Largest within-line gap per line (≥ 6 pt suppresses word spacing);
        // record the gap midpoint X. Also flag full-width lines with no internal
        // gutter (display equations, full-width headings) so they neither support
        // nor veto the corridor — they are excluded from the coverage denominator
        // (Part 1b: display-math robustness, #536/arxiv_math).
        const MIN_GAP_PT: f32 = 6.0;
        let mut gap_positions: Vec<f32> = Vec::new();
        let mut full_width_lines = 0usize;
        let mut multi_gap_lines = 0usize;
        for (line_spans, _) in lines.values() {
            if line_spans.is_empty() {
                continue;
            }
            let mut sorted = line_spans.clone();
            sorted.sort_by(|a, b| crate::utils::safe_float_cmp(a.0, b.0));
            let line_left = sorted.first().map(|s| s.0).unwrap_or(0.0);
            let line_right = sorted.last().map(|s| s.1).unwrap_or(0.0);
            let mut largest_gap = 0.0_f32;
            let mut largest_mid = 0.0_f32;
            let mut significant_gaps = 0usize;
            for w in sorted.windows(2) {
                let gap = w[1].0 - w[0].1;
                if gap >= MIN_GAP_PT {
                    significant_gaps += 1;
                }
                if gap > largest_gap {
                    largest_gap = gap;
                    largest_mid = (w[0].1 + w[1].0) * 0.5;
                }
            }
            if (line_right - line_left) >= region_width * 0.9 && largest_gap < MIN_GAP_PT {
                full_width_lines += 1;
            }
            // A line with two or more wide internal gaps is a grid row (≥ 3
            // cells), not a two-column body line (one gutter). Used by the
            // short-line table discriminator below.
            if significant_gaps >= 2 {
                multi_gap_lines += 1;
            }
            if largest_gap >= MIN_GAP_PT {
                gap_positions.push(largest_mid);
            }
        }
        if gap_positions.len() < 12 {
            return false;
        }
        // Coverage denominator excludes full-width display rows.
        let eff_lines = lines.len().saturating_sub(full_width_lines).max(1);

        // Cluster gap midpoints (10 pt radius); find the dominant corridor.
        const CLUSTER_RADIUS_PT: f32 = 10.0;
        gap_positions.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        let mut best_size = 0usize;
        let mut best_center = 0.0_f32;
        let mut left = 0usize;
        let mut right = 0usize;
        let mut prefix: Vec<f32> = Vec::with_capacity(gap_positions.len() + 1);
        prefix.push(0.0);
        for &x in &gap_positions {
            prefix.push(prefix.last().unwrap() + x);
        }
        for &pivot in &gap_positions {
            while left < gap_positions.len() && gap_positions[left] < pivot - CLUSTER_RADIUS_PT {
                left += 1;
            }
            while right < gap_positions.len() && gap_positions[right] <= pivot + CLUSTER_RADIUS_PT {
                right += 1;
            }
            let count = right - left;
            if count > best_size {
                best_size = count;
                best_center = (prefix[right] - prefix[left]) / count as f32;
            }
        }

        // Gutter must sit near the page centre (0.30–0.70). A true two-column
        // body splits down the middle; a table's dominant gap (label column vs
        // data, or one of several cell boundaries) sits off-centre.
        let gutter_offset = best_center - x_min;
        let centre_ok =
            gutter_offset >= region_width * 0.30 && gutter_offset <= region_width * 0.70;
        if best_size < 16 || !centre_ok {
            return false;
        }

        if mean_chars > 20.0 {
            // Long-line two-column prose (the v0.3.57 accept path, unchanged
            // except the coverage denominator now excludes display rows):
            // concentration ≥ 62 %, coverage ≥ 50 % of (effective) lines.
            return best_size * 50 >= gap_positions.len() * 31 && best_size * 2 >= eff_lines;
        }

        // Short-line bodies (verse / lexicon / dictionary editions, #536): the
        // raw `mean_chars` floor used to reject these along with short-cell
        // tables. Admit them only under STRICTER, length-independent guards a
        // short-cell table cannot satisfy (Part 1a).
        let strict_concentration = best_size * 10 >= gap_positions.len() * 7; // ≥ 70 %
        let strict_coverage = best_size * 5 >= eff_lines * 3; // ≥ 60 % of lines
        if !(strict_concentration && strict_coverage) {
            return false;
        }
        // Column char-mass balance: each side of the gutter must carry ≥ 35 % of
        // the non-whitespace characters. A narrow label / verse-number column
        // paired with wide data is lopsided and rejected.
        let (mut left_chars, mut right_chars) = (0usize, 0usize);
        for s in spans {
            let cx = s.bbox.x + s.bbox.width * 0.5;
            if (cx - median).abs() > max_extent {
                continue;
            }
            let n = s.text.chars().filter(|c| !c.is_whitespace()).count();
            if cx < best_center {
                left_chars += n;
            } else {
                right_chars += n;
            }
        }
        let total = (left_chars + right_chars).max(1) as f32;
        if (left_chars as f32) < total * 0.35 || (right_chars as f32) < total * 0.35 {
            return false;
        }
        // Grid-row discriminator: a two-column body has ONE wide gap per line
        // (the gutter); a multi-cell numeric table has ≥ 2 wide gaps on most
        // rows (cell boundaries). Reject when the majority of lines are grid
        // rows — this is what keeps short-cell tables off the XY-cut path
        // without the raw `mean_chars` floor that also blocked short verse.
        multi_gap_lines * 2 <= eff_lines
    }

    /// RW-1: reading order for a **narrow-sidebar + wide-body** page (the MDPI /
    /// academic first-page layout: a full-width title band on top, a narrow left
    /// metadata column — Citation / Editor / Received / copyright — beside a wide
    /// body column). `is_multi_column_page` misreads this as two balanced columns
    /// and the XY-cut then slices the full-width title along the body gutter
    /// (§14.8.3: a block-level full-width element must NOT be column-assigned).
    ///
    /// Returns `Some(reordered_spans)` only when the layout is *confidently* this
    /// shape — emit order **band (title) + body, merged top→bottom, then the
    /// sidebar last** (the gold puts the title whole on top, then the body; the
    /// metadata sidebar is publisher furniture read last). Returns `None`
    /// otherwise so the normal XY-cut / row-aware path is unchanged. The gate is
    /// deliberately tight (gutter left-of-centre + a narrow left column + a wide
    /// right column + a full-width band near the top) so balanced two-column and
    /// single-column pages never reach it.
    fn sidebar_body_reading_order(
        spans: &[crate::layout::TextSpan],
    ) -> Option<Vec<crate::layout::TextSpan>> {
        use crate::utils::safe_float_cmp;
        if spans.len() < 30 {
            return None;
        }
        let x_min = spans.iter().map(|s| s.bbox.left()).fold(f32::MAX, f32::min);
        let x_max = spans
            .iter()
            .map(|s| s.bbox.right())
            .fold(f32::MIN, f32::max);
        let y_min = spans.iter().map(|s| s.bbox.top()).fold(f32::MAX, f32::min);
        let y_max = spans
            .iter()
            .map(|s| s.bbox.bottom())
            .fold(f32::MIN, f32::max);
        let width = (x_max - x_min).max(1.0);
        let height = (y_max - y_min).max(1.0);
        if !(width.is_finite() && height.is_finite()) {
            return None;
        }

        // Cluster spans into baseline lines (top→bottom).
        let mut order: Vec<usize> = (0..spans.len()).collect();
        order.sort_by(|&a, &b| {
            safe_float_cmp(spans[b].bbox.bottom(), spans[a].bbox.bottom())
                .then_with(|| safe_float_cmp(spans[a].bbox.left(), spans[b].bbox.left()))
        });
        struct Line {
            top_y: f32,
            min_left: f32,
            max_right: f32,
            members: Vec<usize>,
        }
        let mut lines: Vec<Line> = Vec::new();
        for &i in &order {
            let s = &spans[i];
            let h = (s.bbox.bottom() - s.bbox.top()).abs().max(1.0);
            match lines.last_mut() {
                Some(l) if (l.top_y - s.bbox.bottom()).abs() <= h * 0.6 => {
                    l.min_left = l.min_left.min(s.bbox.left());
                    l.max_right = l.max_right.max(s.bbox.right());
                    l.members.push(i);
                }
                _ => lines.push(Line {
                    top_y: s.bbox.bottom(),
                    min_left: s.bbox.left(),
                    max_right: s.bbox.right(),
                    members: vec![i],
                }),
            }
        }
        if lines.len() < 12 {
            return None;
        }

        // Find the body-column left edge: the most common line-start that sits
        // well right of the page left margin (excludes the sidebar/title cluster
        // anchored at x_min). The gutter is just left of it.
        let body_left = {
            const BIN: f32 = 5.0;
            let nbins = ((width / BIN).ceil() as usize).clamp(1, 4096);
            let mut hist = vec![0usize; nbins];
            for l in &lines {
                if l.min_left > x_min + width * 0.10 {
                    let b = (((l.min_left - x_min) / BIN) as usize).min(nbins - 1);
                    hist[b] += 1;
                }
            }
            let (peak, &cnt) = hist.iter().enumerate().max_by_key(|(_, &c)| c)?;
            if cnt < 5 {
                return None; // no consistent body-column start
            }
            x_min + peak as f32 * BIN
        };
        // Gutter must be left-of-centre (a narrow sidebar, not a centred 2-col).
        let gutter = body_left - width * 0.02;
        if !(gutter > x_min + width * 0.12 && gutter < x_min + width * 0.45) {
            return None;
        }

        // A full-width TITLE/heading row is typeset as many narrow word spans, so
        // no single span satisfies the per-span band test below; its leftmost words
        // (right edge ≤ gutter) would be miswept into the SIDEBAR and emitted last,
        // shattering the title (e.g. an MDPI first page where the title sits in a
        // large font across the full width, above the metadata sidebar + body).
        // Detect these per LINE: a baseline line whose member words FLOW
        // CONTINUOUSLY across the gutter (collective extent crosses it, ≥40% of the
        // page width, and no large internal gap straddling the gutter) is a true
        // full-width band — its words are evenly spaced, unlike a sidebar-label +
        // body-line that merely SHARE a baseline (e.g. "Accepted: 1 March 2021"
        // next to "1. Introduction"), which leaves a wide empty gutter corridor
        // between the two columns. Members of such band lines are forced into the
        // BAND group so the whole title row stays together at its vertical slot.
        // The straddling-gap gate keeps shared sidebar/body baselines split.
        let mut band_line_members: std::collections::HashSet<usize> =
            std::collections::HashSet::new();
        const MAX_STRADDLE_GAP_FRAC: f32 = 0.06; // ≈ gutter-corridor width
                                                 // The title/author band sits ABOVE the body column (the body starts at the
                                                 // affiliations/abstract). Restrict band promotion to lines above the
                                                 // topmost PURE-BODY line (a line whose words all begin at/right of the
                                                 // gutter, with no left-of-gutter member). Below that Y the page is the
                                                 // two-column sidebar+body region, where a wide crossing line is a
                                                 // sidebar-label + body-line sharing a baseline (e.g. "Switzerland." next to
                                                 // "cancer, atrial fibrillation…") whose tight gutter corridor would
                                                 // otherwise pass the straddle-gap gate and wrongly glue the sidebar inline.
                                                 // Larger bottom-y == higher on the page (PDF user space).
        let body_top_y = lines
            .iter()
            .filter(|l| l.min_left >= gutter)
            .map(|l| l.top_y)
            .fold(f32::NEG_INFINITY, f32::max);
        for line in &lines {
            if !(line.min_left < gutter
                && line.max_right > gutter
                && (line.max_right - line.min_left) > width * 0.40)
            {
                continue;
            }
            // Only the top-of-page title/author band, above the body column.
            if body_top_y.is_finite() && line.top_y < body_top_y {
                continue;
            }
            // Largest gap between consecutive members that straddles the gutter.
            let mut xs: Vec<(f32, f32)> = line
                .members
                .iter()
                .map(|&i| (spans[i].bbox.left(), spans[i].bbox.right()))
                .collect();
            xs.sort_by(|a, b| safe_float_cmp(a.0, b.0));
            let mut max_straddle_gap = 0.0f32;
            let mut prev_right = f32::NEG_INFINITY;
            for &(l, r) in &xs {
                if prev_right.is_finite() && prev_right < gutter && l > gutter {
                    max_straddle_gap = max_straddle_gap.max(l - prev_right);
                }
                prev_right = prev_right.max(r);
            }
            if max_straddle_gap < width * MAX_STRADDLE_GAP_FRAC {
                for &i in &line.members {
                    band_line_members.insert(i);
                }
            }
        }

        // Classify each SPAN by the gutter. A publisher-metadata sidebar and the
        // body usually SHARE baselines (the metadata column interleaves with body
        // lines by Y), so a per-line cluster would fuse them into one full-width
        // line and hide the sidebar — classify per span instead. BAND = a span
        // genuinely spanning the gutter (a wide full-width title/heading), or a
        // member of a continuous full-width band LINE (above). SIDEBAR = a span
        // entirely left of the gutter. BODY = everything at/right of it.
        let mut band: Vec<usize> = Vec::new();
        let mut sidebar: Vec<usize> = Vec::new();
        let mut body: Vec<usize> = Vec::new();
        for (i, s) in spans.iter().enumerate() {
            let l = s.bbox.left();
            let r = s.bbox.right();
            if band_line_members.contains(&i)
                || (l < gutter && r > gutter && (r - l) > width * 0.40)
            {
                band.push(i);
            } else if r <= gutter {
                sidebar.push(i);
            } else {
                body.push(i);
            }
        }
        // A real sidebar/body are each multi-line.
        let line_count = |v: &[usize]| -> usize {
            let mut ys: Vec<f32> = v.iter().map(|&i| spans[i].bbox.bottom()).collect();
            ys.sort_by(|a, b| safe_float_cmp(*a, *b));
            ys.dedup_by(|a, b| (*a - *b).abs() <= 2.0);
            ys.len()
        };
        if line_count(&sidebar) < 5 || line_count(&body) < 8 {
            return None;
        }
        // Sidebar genuinely narrower than the body column.
        let col_width = |v: &[usize]| -> f32 {
            let lo = v
                .iter()
                .map(|&i| spans[i].bbox.left())
                .fold(f32::MAX, f32::min);
            let hi = v
                .iter()
                .map(|&i| spans[i].bbox.right())
                .fold(f32::MIN, f32::max);
            (hi - lo).max(0.0)
        };
        let sw = col_width(&sidebar);
        let bw = col_width(&body);
        if sw >= width * 0.45 || sw >= bw * 0.70 {
            return None; // left column not a narrow sidebar relative to the body
        }
        // ANTI-FORM discriminator. A bare narrow left column is geometrically
        // indistinguishable from a label:value form (Name:/Address:/Date:) or a
        // verse/margin-note page, and these PDFs carry NO background tint to anchor
        // the sidebar. The reliable signal is semantic: a publisher-metadata
        // sidebar carries recognisable furniture labels that never head a form
        // field or a body column. Require >=2 DISTINCT labels so ordinary narrow
        // columns and forms never engage this reordering.
        let side_text: String = {
            let mut t = String::new();
            for &i in &sidebar {
                t.push_str(&spans[i].text.to_lowercase());
                t.push(' ');
            }
            t
        };
        const FURNITURE: [&str; 12] = [
            "citation",
            "received",
            "accepted",
            "published",
            "copyright",
            "licensee",
            "academic editor",
            "publisher",
            "doi.org",
            "issn",
            "creative commons",
            "open access",
        ];
        let furniture_hits = FURNITURE.iter().filter(|k| side_text.contains(**k)).count();
        if furniture_hits < 2 {
            return None;
        }

        // Emit: band + body merged top→bottom (title stays on top, body flows,
        // any mid-body full-width element keeps its vertical slot), then the
        // sidebar furniture last. Spans within a line read left→right.
        let mut main: Vec<usize> = band;
        main.extend(body);
        let key = |idx: &usize| {
            let s = &spans[*idx];
            (s.bbox.bottom(), s.bbox.left())
        };
        main.sort_by(|a, b| {
            let (ay, ax) = key(a);
            let (by, bx) = key(b);
            safe_float_cmp(by, ay).then_with(|| safe_float_cmp(ax, bx))
        });
        sidebar.sort_by(|a, b| {
            let (ay, ax) = key(a);
            let (by, bx) = key(b);
            safe_float_cmp(by, ay).then_with(|| safe_float_cmp(ax, bx))
        });
        let mut out: Vec<crate::layout::TextSpan> = Vec::with_capacity(spans.len());
        for i in main.into_iter().chain(sidebar) {
            out.push(spans[i].clone());
        }
        Some(out)
    }

    /// Order spans by a topological sort over text BLOCKS (a precede relation),
    /// for pages with genuine side-by-side regions (a two-column body, a
    /// two-column footer, a sidebar beside the body) that a flat row-aware (y,x)
    /// sort interleaves row-by-row (splicing one region's line into the other's).
    /// Returns `None` for any page WITHOUT two horizontally-disjoint,
    /// vertically-overlapping blocks (single-column and simple stacked layouts),
    /// so their output stays byte-identical.
    ///
    /// Coordinate convention (see `row_aware_span_cmp`): larger Y = higher on the
    /// page, read first; `bottom()` is a span's UPPER edge, `top()` its LOWER edge.
    fn topological_block_order(
        spans: &[crate::layout::TextSpan],
    ) -> Option<Vec<crate::layout::TextSpan>> {
        use crate::utils::safe_float_cmp;
        if spans.len() < 8 {
            return None;
        }
        let hi = |s: &crate::layout::TextSpan| s.bbox.bottom(); // upper edge (larger y)
        let lo = |s: &crate::layout::TextSpan| s.bbox.top(); // lower edge (smaller y)
        let med_h = {
            let mut hs: Vec<f32> = spans
                .iter()
                .map(|s| (hi(s) - lo(s)).abs())
                .filter(|h| h.is_finite() && *h > 0.0)
                .collect();
            if hs.is_empty() {
                return None;
            }
            hs.sort_by(|a, b| safe_float_cmp(*a, *b));
            hs[hs.len() / 2].max(1.0)
        };

        // Item 4 (M3): measure the page's single central column gutter (if any).
        // Used below to forbid a same-line union ACROSS the gutter regardless of
        // the measured gap: on dense two-column pages with tight leading, an
        // over-wide advance can make a cross-gutter gap < med_h, fusing the two
        // columns into one block so the side_by_side gate then declines and the
        // page falls to a row-major interleave. `None` (single-column /
        // multi-corridor / off-centre) ⇒ the predicate is byte-identical.
        let gutter_x = Self::measure_single_central_gutter(spans)
            .or_else(|| Self::density_central_gutter(spans));

        // --- Union-find: connect spans in the same text region. Two spans join
        // iff they are on the same line and horizontally adjacent (a normal word
        // gap, NOT a column gutter), OR vertically stacked with overlapping X and
        // a small inter-line gap. A column gutter (≥ ~1 em of whitespace) never
        // connects, so left/right columns become separate blocks even when their
        // lines share Y bands. ---
        let n = spans.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        // Index spans by reading order so each only tests a local window.
        let mut ord: Vec<usize> = (0..n).collect();
        ord.sort_by(|&a, &b| {
            safe_float_cmp(hi(&spans[b]), hi(&spans[a]))
                .then_with(|| safe_float_cmp(spans[a].bbox.left(), spans[b].bbox.left()))
        });
        let x_overlap = |a: &crate::layout::TextSpan, b: &crate::layout::TextSpan| -> f32 {
            (a.bbox.right().min(b.bbox.right()) - a.bbox.left().max(b.bbox.left())).max(0.0)
        };
        for (p, &i) in ord.iter().enumerate() {
            let si = &spans[i];
            // Look ahead over a bounded window of following spans in reading order.
            for &j in ord.iter().skip(p + 1).take(40) {
                let sj = &spans[j];
                let dy_centers = ((hi(si) + lo(si)) - (hi(sj) + lo(sj))).abs() * 0.5;
                let same_line = dy_centers < med_h * 0.5;
                let connect = if same_line {
                    // Horizontal neighbour: gap below ~1 em (word space), not a gutter.
                    let gap = (si.bbox.left().max(sj.bbox.left()))
                        - (si.bbox.right().min(sj.bbox.right()));
                    // Item 4 (M3): never join two spans that straddle the measured
                    // central gutter (one wholly left of it, the other wholly
                    // right), independent of `gap` — a tight-leading over-wide
                    // advance can otherwise make the cross-gutter gap < med_h and
                    // fuse the columns. Purely subtractive: it can only PREVENT a
                    // union, never create one, so `gutter_x == None` is byte-identical.
                    let crosses_gutter = gutter_x.is_some_and(|gx| {
                        (si.bbox.right() <= gx && sj.bbox.left() >= gx)
                            || (sj.bbox.right() <= gx && si.bbox.left() >= gx)
                    });
                    !crosses_gutter && gap < med_h * 1.0
                } else {
                    // Vertical neighbour: overlap in X and a small inter-line gap.
                    let vgap = (lo(si).min(lo(sj)) - hi(si).max(hi(sj))).abs();
                    // (distance between the nearer edges)
                    let near = (lo(si) - hi(sj)).abs().min((lo(sj) - hi(si)).abs());
                    x_overlap(si, sj) > med_h * 0.3 && near < med_h * 1.5 && vgap < med_h * 6.0
                };
                if connect {
                    let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                    if ri != rj {
                        parent[ri] = rj;
                    }
                }
            }
        }

        // --- Build blocks from the union-find components. A BTreeMap (not a
        // HashMap) keys the components by root index so `into_values()` is
        // DETERMINISTIC — HashMap iteration order is randomized per run, which
        // would make the block order (and thus the extracted text) flaky for
        // pages where two blocks tie on the seed sort key. ---
        use std::collections::BTreeMap;
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..n {
            let r = find(&mut parent, i);
            groups.entry(r).or_default().push(i);
        }
        struct Block {
            x0: f32,
            x1: f32,
            y_hi: f32,
            y_lo: f32,
            members: Vec<usize>,
        }
        let blocks: Vec<Block> = groups
            .into_values()
            .map(|members| {
                let mut b = Block {
                    x0: f32::MAX,
                    x1: f32::MIN,
                    y_hi: f32::MIN,
                    y_lo: f32::MAX,
                    members,
                };
                for &i in &b.members {
                    let s = &spans[i];
                    b.x0 = b.x0.min(s.bbox.left());
                    b.x1 = b.x1.max(s.bbox.right());
                    b.y_hi = b.y_hi.max(hi(s));
                    b.y_lo = b.y_lo.min(lo(s));
                }
                b
            })
            .collect();
        if blocks.len() < 2 {
            return None;
        }

        // A STRUCTURED/TABULAR page (a chess-move table, a data grid, a TOC with a
        // page-number rail) shatters into many tiny fragment blocks the union-find
        // cannot coalesce — isolated cells, page numbers, single-letter column
        // heads — interleaved with the column runs. Flowing multi-column prose and
        // a sidebar+body do not: they are a handful of big blocks. So when fragment
        // blocks (< 4 spans) outnumber the substantial ones, the page is tabular
        // and must stay row-aware, NOT be read column-major.
        let fragments = blocks.iter().filter(|b| b.members.len() < 4).count();
        if fragments > blocks.len() - fragments {
            return None;
        }

        // Item 4 follow-up (M3): if the page has a clean central column gutter but
        // the union-find STILL produced a block that fuses the two columns across
        // it, the topological emit would interleave them (the block's spans get
        // sorted row-aware within the block). This happens on dense two-column
        // bodies where a producer-malformed full-width fragment, or a chain of
        // vertical unions through a wide line, bridges the columns despite the
        // same-line cross-gutter veto. A correct two-column block decomposition
        // has NO block straddling the gutter with substantial content on BOTH
        // sides. When one exists, bail to None so the dispatch falls through to
        // the band-aware column-major reader (`classifier_column_gutter` /
        // `reorder_column_major_with_bands`), which separates the columns and
        // re-emits full-width bands at their own Y. Gated on a measured gutter, so
        // pages without one (the common case) are byte-identical.
        if let Some(gx) = gutter_x {
            let fused = blocks.iter().any(|b| {
                if b.x0 >= gx - med_h || b.x1 <= gx + med_h {
                    return false; // does not straddle the gutter
                }
                // Count this block's members clearly on each side of the gutter.
                let mut l = 0usize;
                let mut r = 0usize;
                for &i in &b.members {
                    let s = &spans[i];
                    if s.bbox.right() <= gx {
                        l += 1;
                    } else if s.bbox.left() >= gx {
                        r += 1;
                    }
                }
                // Substantial content on BOTH sides ⇒ fused columns, not a band.
                l >= 4 && r >= 4
            });
            if fused {
                return None;
            }
        }

        // --- GATE: require ≥2 blocks that are horizontally DISJOINT yet overlap
        // in Y (genuine side-by-side regions). Single-column / stacked layouts
        // have none, so they return None and stay byte-identical. ---
        let y_ov = |a: &Block, b: &Block| (a.y_hi.min(b.y_hi) - a.y_lo.max(b.y_lo)) > med_h * 0.5;
        let x_disjoint = |a: &Block, b: &Block| a.x1 <= b.x0 || b.x1 <= a.x0;
        // Character density per block (≈ chars per text line). A page-number
        // column in a TOC, or the value column of a label:value form/table, is
        // text-SPARSE (a few chars per line); genuine prose columns and a
        // publisher metadata sidebar are text-DENSE. Used to reject row-paired
        // tables/TOCs/forms (which must read row-wise, NOT column-major).
        let char_density = |b: &Block| -> f32 {
            let mut ys: Vec<f32> = b.members.iter().map(|&i| hi(&spans[i])).collect();
            ys.sort_by(|p, q| safe_float_cmp(*p, *q));
            let mut lines = 1usize;
            for w in ys.windows(2) {
                if (w[1] - w[0]).abs() > med_h * 0.6 {
                    lines += 1;
                }
            }
            let chars: usize = b
                .members
                .iter()
                .map(|&i| spans[i].text.trim().chars().count())
                .sum();
            chars as f32 / lines as f32
        };
        // Number of baseline rows a block spans (same Y-clustering as char_density).
        let block_lines = |b: &Block| -> usize {
            let mut ys: Vec<f32> = b.members.iter().map(|&i| hi(&spans[i])).collect();
            ys.sort_by(|p, q| safe_float_cmp(*p, *q));
            let mut lines = 1usize;
            for w in ys.windows(2) {
                if (w[1] - w[0]).abs() > med_h * 0.6 {
                    lines += 1;
                }
            }
            lines
        };

        // Both side-by-side blocks must be SUBSTANTIAL, text-DENSE, multi-line
        // regions that overlap over several lines — a genuine 2-column body/footer
        // or a sidebar+body. Incidental overlaps (a drop cap, a page number, a
        // margin note, a fragmented poem line) involve tiny blocks or a sliver of
        // Y-overlap; row-paired tables/TOCs/forms have a text-sparse value column.
        // Neither must engage the reorder, or single-column poetry, decorated
        // pages, and TOCs scramble.
        let side_by_side = blocks.iter().enumerate().any(|(i, a)| {
            blocks.iter().skip(i + 1).any(|b| {
                x_disjoint(a, b)
                    && a.members.len() >= 8
                    && b.members.len() >= 8
                    && (a.y_hi.min(b.y_hi) - a.y_lo.max(b.y_lo)) > med_h * 3.0
                    // Each side must be a genuine MULTI-LINE column (≥ 4 rows). A
                    // single-column page whose body happens to end in just a
                    // couple of lines can have a wide intra-line word gap (a
                    // sentence space after a period) split those lines into two
                    // x-disjoint blocks that otherwise pass this gate and emit as
                    // fake columns (alice_old "Looking-Glass House" p.226). A real
                    // two-column body / sidebar spans many rows.
                    && block_lines(a) >= 4
                    && block_lines(b) >= 4
                    && char_density(a) >= 12.0
                    && char_density(b) >= 12.0
                    // The two side-by-side blocks must be the page's DOMINANT
                    // content (≥ half the spans). A genuine 2-column body or
                    // sidebar+body lives in two big blocks; a table / chess
                    // diagram / dense diagram fragments into many small blocks
                    // that the union-find cannot coalesce, so the dominant pair
                    // never reaches half — leaving such pages on the row-aware path.
                    && (a.members.len() + b.members.len()) * 2 >= n
            })
        });
        if !side_by_side {
            return None;
        }

        // --- Topological order (two precede rules). A precedes B if they
        // overlap in X and A is above B (vertical stack), OR A is left of B and
        // they overlap in Y (side-by-side columns: left first). DFS with a visited
        // guard appends a block only after all its predecessors, and terminates on
        // any rule cycle. ---
        let nb = blocks.len();
        let before = |a: &Block, b: &Block| -> bool {
            let x_ov = (a.x1.min(b.x1) - a.x0.max(b.x0)) > med_h * 0.3;
            if x_ov && a.y_hi > b.y_hi && a.y_lo > b.y_lo {
                return true; // A stacked above B
            }
            if a.x1 <= b.x0 && y_ov(a, b) {
                return true; // A is the left column of a side-by-side pair
            }
            false
        };
        // Kahn's algorithm over the `before` relation. The previous
        // iterative DFS re-pushed every unvisited predecessor each time a
        // node was expanded (no on-stack marking), which is exponential in
        // stack growth on block graphs with heavy fan-in — a dense
        // equation page produced tens of gigabytes of stack and an OOM
        // kill. Kahn's is O(V^2) for the edge scan and O(V+E) after,
        // visits each block exactly once, and terminates unconditionally;
        // ready blocks are drained in reading order (top-left first) for
        // a stable result, matching the old seed order.
        let mut result_blocks: Vec<usize> = Vec::with_capacity(nb);
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); nb];
        let mut indegree: Vec<usize> = vec![0; nb];
        for a in 0..nb {
            for b in 0..nb {
                if a != b && before(&blocks[a], &blocks[b]) {
                    // a must come before b.
                    preds[a].push(b);
                    indegree[b] += 1;
                }
            }
        }
        let seed_order = |a: usize, b: usize| {
            safe_float_cmp(blocks[b].y_hi, blocks[a].y_hi)
                .then_with(|| safe_float_cmp(blocks[a].x0, blocks[b].x0))
        };
        // Kept sorted in REVERSE reading order so pop() takes the
        // top-left-most ready block.
        let mut ready: Vec<usize> = (0..nb).filter(|&i| indegree[i] == 0).collect();
        ready.sort_by(|&a, &b| seed_order(b, a));
        let mut emitted = vec![false; nb];
        while let Some(bi) = ready.pop() {
            // `ready` is kept sorted with the NEXT block last (reverse
            // reading order), so pop() takes the top-left-most.
            if emitted[bi] {
                continue;
            }
            emitted[bi] = true;
            result_blocks.push(bi);
            let mut newly_ready = false;
            for &succ in &preds[bi] {
                indegree[succ] -= 1;
                if indegree[succ] == 0 {
                    ready.push(succ);
                    newly_ready = true;
                }
            }
            if newly_ready {
                ready.sort_by(|&a, &b| seed_order(b, a));
            }
        }
        // The `before` relation is acyclic by construction (edges strictly
        // decrease y within a band or strictly increase x across columns),
        // but guard against float pathologies leaving blocks unemitted:
        // append any remainder in reading order rather than dropping text.
        if result_blocks.len() < nb {
            let mut rest: Vec<usize> = (0..nb).filter(|&i| !emitted[i]).collect();
            rest.sort_by(|&a, &b| seed_order(a, b));
            result_blocks.extend(rest);
        }

        // --- Emit: each block's spans in reading order (snapped baseline
        // rows top→bottom, X left→right within each row). Sorting by raw top
        // edge (`y + height`) moves smaller inline runs (e.g. 7 pt monospace
        // identifiers inside 8 pt prose/index lines) after larger runs on the
        // exact same baseline (`function, defer 146` → `function, 146defer`). ---
        let mut out: Vec<crate::layout::TextSpan> = Vec::with_capacity(n);
        for &bi in &result_blocks {
            let members = &blocks[bi].members;
            let row_baseline = crate::utils::snap_baselines_to_rows(spans, members);
            let mut order: Vec<usize> = (0..members.len()).collect();
            order.sort_by(|&a, &b| {
                crate::utils::row_band_then_x_axis(
                    spans[members[a]].rotation_degrees,
                    row_baseline[a],
                    spans[members[a]].bbox.left(),
                    spans[members[b]].rotation_degrees,
                    row_baseline[b],
                    spans[members[b]].bbox.left(),
                )
                .then_with(|| safe_float_cmp(spans[members[b]].bbox.y, spans[members[a]].bbox.y))
            });
            for k in order {
                out.push(spans[members[k]].clone());
            }
        }
        if out.len() == n {
            Some(out)
        } else {
            None
        }
    }

    /// True if the spans cluster into lines whose leftmost X positions
    /// form ≥ 2 distinct peaks separated by a clear gutter.
    ///
    /// Body-level word spans fill the X axis continuously, so the
    /// span-center histogram cannot tell two-column body text apart
    /// from a single-column page with varied line lengths. The line-
    /// start histogram does: in two-column body text most lines start
    /// at one of two X positions (left-column-start or right-column-
    /// start), and the wide gutter between the columns produces a
    /// long zero-count stretch.
    fn has_bimodal_line_starts(spans: &[crate::layout::TextSpan]) -> bool {
        const Y_BAND: f32 = 2.0;
        const BIN_PT: f32 = 5.0;
        const MIN_PEAK_COUNT: usize = 4;
        const MIN_GUTTER_PT: f32 = 30.0;

        if spans.len() < 24 {
            return false;
        }

        // Cluster spans into lines by Y (descending so top-of-page first).
        let mut lines: Vec<(f32, f32)> = Vec::new(); // (y, line_x_min)
        let mut sorted = spans.to_vec();
        sorted.sort_by(|a, b| {
            crate::utils::safe_float_cmp(b.bbox.y, a.bbox.y)
                .then_with(|| crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x))
        });

        let mut current_y: Option<f32> = None;
        let mut current_xmin: f32 = f32::INFINITY;
        for s in &sorted {
            match current_y {
                Some(y) if (y - s.bbox.y).abs() <= Y_BAND => {
                    current_xmin = current_xmin.min(s.bbox.x);
                }
                _ => {
                    if let Some(y) = current_y {
                        if current_xmin.is_finite() {
                            lines.push((y, current_xmin));
                        }
                    }
                    current_y = Some(s.bbox.y);
                    current_xmin = s.bbox.x;
                }
            }
        }
        if let Some(y) = current_y {
            if current_xmin.is_finite() {
                lines.push((y, current_xmin));
            }
        }
        if lines.len() < 16 {
            return false;
        }

        // Bin line-start X positions.
        let xmin = lines.iter().map(|(_, x)| *x).fold(f32::INFINITY, f32::min);
        let xmax = lines
            .iter()
            .map(|(_, x)| *x)
            .fold(f32::NEG_INFINITY, f32::max);
        if !(xmin.is_finite() && xmax.is_finite()) || xmax - xmin < MIN_GUTTER_PT {
            return false;
        }
        let bin_count = (((xmax - xmin) / BIN_PT).ceil() as usize).max(1);
        if bin_count > 4096 {
            return false; // degenerate CTM
        }
        let mut hist = vec![0usize; bin_count];
        for (_, x) in &lines {
            let idx = (((x - xmin) / BIN_PT) as usize).min(bin_count - 1);
            hist[idx] += 1;
        }

        // Scan for ≥ 2 peaks (count ≥ MIN_PEAK_COUNT) with a long
        // zero-count run between them.
        let mut peaks: Vec<usize> = Vec::new(); // bin indices (peak center)
        let mut in_peak = false;
        let mut peak_start = 0usize;
        for (i, &c) in hist.iter().enumerate() {
            if c >= MIN_PEAK_COUNT {
                if !in_peak {
                    peak_start = i;
                    in_peak = true;
                }
            } else if c == 0 && in_peak {
                peaks.push((peak_start + i.saturating_sub(1)) / 2);
                in_peak = false;
            }
        }
        if in_peak {
            peaks.push((peak_start + hist.len() - 1) / 2);
        }
        if peaks.len() < 2 {
            return false;
        }

        // Check gutter: at least one pair of consecutive peaks must
        // have ≥ MIN_GUTTER_PT zero-count between them.
        let gutter_bins = (MIN_GUTTER_PT / BIN_PT) as usize;
        for w in peaks.windows(2) {
            let a = w[0];
            let b = w[1];
            if b <= a {
                continue;
            }
            let zeros = hist[a + 1..b].iter().filter(|&&c| c == 0).count();
            if zeros >= gutter_bins {
                return true;
            }
        }
        false
    }

    /// Numeric value 0–9 of a folio (page-number) digit, or `None` if `c` is
    /// not one. Scoped to the decimal-digit blocks that actually appear as
    /// page folios: ASCII, Arabic-Indic, Extended Arabic-Indic (Persian/Urdu),
    /// Devanagari, and full-width. Deliberately narrower than
    /// `char::is_numeric()` (which also matches `½`, `①`, superscripts) and
    /// wider than `char::is_ascii_digit()`. CJK ideographic numerals
    /// (`一二三…`) are intentionally excluded — they are not Unicode `Nd`, and
    /// collapsing them would over-normalize real headings (`第一章` → `第#章`).
    ///
    /// `char::to_digit(10)` cannot stand in here: it is ASCII-only and returns
    /// `None` for `'٥'` / `'५'` / `'５'`, so each block is mapped to its zero
    /// code point directly.
    fn folio_digit_value(c: char) -> Option<u32> {
        let cp = c as u32;
        let base = match cp {
            0x0030..=0x0039 => 0x0030, // ASCII 0-9
            0x0660..=0x0669 => 0x0660, // Arabic-Indic
            0x06F0..=0x06F9 => 0x06F0, // Extended Arabic-Indic (Persian/Urdu)
            0x0966..=0x096F => 0x0966, // Devanagari
            0xFF10..=0xFF19 => 0xFF10, // Full-width
            _ => return None,
        };
        Some(cp - base)
    }

    /// Unicode-aware decimal-digit predicate for page folios. See
    /// [`Self::folio_digit_value`] for the supported blocks and rationale.
    fn is_folio_digit(c: char) -> bool {
        Self::folio_digit_value(c).is_some()
    }

    /// Normalize a span's text for cross-page signature matching.
    /// Collapses whitespace and replaces digit runs with `#` so that page
    /// numbers ("Page 1 of 10", "Page 2 of 10") collapse to one signature.
    /// Non-Latin folio digits (Arabic-Indic, Persian, Devanagari, full-width)
    /// collapse too, so folios paginated in those scripts share one signature.
    fn normalize_artifact_signature(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut in_digit_run = false;
        let mut last_was_space = true;
        for c in text.chars() {
            if Self::is_folio_digit(c) {
                if !in_digit_run {
                    out.push('#');
                    in_digit_run = true;
                }
                last_was_space = false;
            } else if c.is_whitespace() {
                if !last_was_space {
                    out.push(' ');
                    last_was_space = true;
                }
                in_digit_run = false;
            } else {
                out.push(c);
                last_was_space = false;
                in_digit_run = false;
            }
        }
        out.trim().to_string()
    }

    /// Item 6B (M5): does a running-band literal look like a CONSTANT-text
    /// pagination / citation string — a DOI, a journal volume/issue/article
    /// reference, or a journal URL host — accompanied by a digit? Such strings
    /// recur identically on every page (so the varying-literal gate never catches
    /// them) yet are furniture that leaks into the body. The gate is deliberately
    /// narrow: it requires a recognised citation/URL token AND a digit, so a
    /// repeated facility name, document title, or ordinary sentence is NEVER
    /// matched (miss-rather-than-drop — a false positive deletes real content).
    fn looks_like_stable_pagination(literal: &str) -> bool {
        let l = literal.to_ascii_lowercase();
        // The digit gate is script-aware (a non-Latin folio digit still
        // qualifies); the citation/URL keyword tokens below remain English-
        // only by design — keyword universality is tracked separately.
        if !l.chars().any(Self::is_folio_digit) {
            return false;
        }
        if l.contains("doi.org") || l.contains("doi:") || l.contains("/doi/") {
            return true;
        }
        // Journal volume/issue/article reference. NB: "no." is deliberately
        // EXCLUDED — it also matches government-form control numbers like
        // "OMB No. 1545-0115", which are form content, not running furniture.
        if ["volume", "vol.", "article", "issue"]
            .iter()
            .any(|kw| l.contains(kw))
        {
            return true;
        }
        // Journal URL host in a running footer, e.g. "www.frontiersin.org 1".
        l.contains("www.") && (l.contains(".org") || l.contains(".com") || l.contains(".net"))
    }

    /// A page is treated as vertical-writing (CJK tategaki, 縦書き) when a
    /// majority of its non-empty text spans were rendered in WMode 1. The
    /// writing mode comes from the PDF's own `/WMode` (captured on each span
    /// via `GraphicsState::text_wmode`), so this is authoritative — a
    /// horizontal page (WMode 0) is never misclassified, and its
    /// running-header/footer detection is unchanged.
    fn page_is_vertical(spans: &[crate::layout::TextSpan]) -> bool {
        let mut vertical = 0usize;
        let mut total = 0usize;
        for s in spans {
            if s.text.trim().is_empty() {
                continue;
            }
            total += 1;
            if s.wmode == 1 {
                vertical += 1;
            }
        }
        total > 0 && vertical * 2 > total
    }

    /// Is `bbox` inside the candidate running-header/footer band for a page of
    /// the given dimensions? Horizontal pages use the top/bottom 12% strips.
    /// Vertical-writing (tategaki) pages *additionally* use the left/right 12%
    /// strips — the outer edge where CJK vertical folios and running heads
    /// conventionally sit, rather than across the top/bottom edge. The side
    /// strips are additive (the top/bottom test still applies), so this only
    /// ever widens detection, never narrows it.
    pub(crate) fn in_chrome_band(
        bbox: &crate::geometry::Rect,
        page_width: f32,
        page_height: f32,
        vertical: bool,
    ) -> bool {
        let vband = page_height * RUNNING_ARTIFACT_BAND_FRACTION;
        if bbox.y < vband || bbox.y + bbox.height > page_height - vband {
            return true;
        }
        if vertical {
            let hband = page_width * RUNNING_ARTIFACT_BAND_FRACTION;
            if bbox.x < hband || bbox.x + bbox.width > page_width - hband {
                return true;
            }
        }
        false
    }

    /// Ensure running-artifact signatures are computed (once) and return a
    /// clone for matching. The computation scans every page's raw spans,
    /// collects normalized text that appears in the top/bottom 12% band (and,
    /// on vertical-writing pages, the left/right 12% band), and keeps entries
    /// that recur on >=50% of pages.
    /// Article threads for this document, parsed once and shared.
    /// [`crate::structure::parse_article_threads`] walks the entire page tree,
    /// and reading-order resolution asks for them on every page.
    pub(crate) fn cached_article_threads(
        &self,
    ) -> std::sync::Arc<Vec<crate::structure::ArticleThread>> {
        if let Some(cached) = self.article_threads_cache.lock_or_recover().as_ref() {
            return std::sync::Arc::clone(cached);
        }
        let threads = std::sync::Arc::new(crate::structure::parse_article_threads(self));
        *self.article_threads_cache.lock_or_recover() = Some(std::sync::Arc::clone(&threads));
        threads
    }

    /// Greedily cluster a signature's `(page, bbox)` occurrences by
    /// position: a new occurrence joins an existing cluster if doing so
    /// keeps that cluster's OWN bbox spread within `ARTIFACT_POS_TOL_X`/`Y`;
    /// otherwise it starts a new cluster.
    ///
    /// Genuine chrome occupies the same area on every page, so it clusters
    /// tightly; unrelated per-page content that happens to share a signature
    /// sits somewhere else each time and lands in its own small/singleton
    /// cluster instead. Order-sensitive in principle (single-linkage-style
    /// greedy assignment, not globally optimal clustering), but the
    /// occurrence patterns this distinguishes — tight repetition vs.
    /// scattered one-offs — are far enough apart in practice not to need
    /// an optimal clustering algorithm here.
    fn cluster_by_position(positions: &[(usize, crate::geometry::Rect)]) -> Vec<Vec<usize>> {
        let mut clusters: Vec<(f32, f32, f32, f32, Vec<usize>)> = Vec::new();
        for (idx, &(_page, bbox)) in positions.iter().enumerate() {
            let mut joined = false;
            for (min_x, max_x, min_y, max_y, indices) in clusters.iter_mut() {
                let new_min_x = min_x.min(bbox.x);
                let new_max_x = max_x.max(bbox.x);
                let new_min_y = min_y.min(bbox.y);
                let new_max_y = max_y.max(bbox.y);
                if (new_max_x - new_min_x) <= ARTIFACT_POS_TOL_X
                    && (new_max_y - new_min_y) <= ARTIFACT_POS_TOL_Y
                {
                    *min_x = new_min_x;
                    *max_x = new_max_x;
                    *min_y = new_min_y;
                    *max_y = new_max_y;
                    indices.push(idx);
                    joined = true;
                    break;
                }
            }
            if !joined {
                clusters.push((bbox.x, bbox.x, bbox.y, bbox.y, vec![idx]));
            }
        }
        clusters.into_iter().map(|(.., indices)| indices).collect()
    }

    /// For each signature, narrow its flat `occurrences`/`literal_variants`/
    /// `signature_positions` entries down to just its single largest
    /// geometrically-consistent cluster (`cluster_by_position`) — so the
    /// (unmodified) admission filter in `ensure_running_artifact_signatures`
    /// judges recurrence/variants using only spans that are actually
    /// position-consistent with each other, not a flat aggregate that may
    /// blend multiple unrelated same-shaped signatures together (e.g. form
    /// line-item labels "1a"/"2a" that happen to normalize to the same
    /// digit-collapsed signature and be positioned in same location on
    /// different pages). A signature with no cluster
    /// covering at least one body-content page is dropped entirely.
    ///
    /// Collapses to the SINGLE LARGEST cluster per signature — a signature
    /// with two independently-qualifying clusters (e.g. recto/verso running
    /// heads in two different page-corner slots) currently keeps only the
    /// larger one. (Simplification for now)
    fn ensure_position_consistency(
        occurrences: &mut std::collections::HashMap<String, (usize, usize)>,
        literal_variants: &mut std::collections::HashMap<String, std::collections::HashSet<String>>,
        signature_positions: &mut std::collections::HashMap<
            String,
            Vec<(usize, crate::geometry::Rect, String)>,
        >,
        body_content_pages: &std::collections::HashSet<usize>,
    ) {
        occurrences.retain(|sig, (count, first_page)| {
            let Some(occs) = signature_positions.get(sig).cloned() else {
                return false;
            };
            let positions: Vec<(usize, crate::geometry::Rect)> =
                occs.iter().map(|&(pi, bbox, _)| (pi, bbox)).collect();
            let Some(winning) = Self::cluster_by_position(&positions)
                .into_iter()
                .max_by_key(|cluster| cluster.len())
            else {
                return false;
            };
            let cluster_pages: std::collections::HashSet<usize> =
                winning.iter().map(|&i| occs[i].0).collect();
            let counted = cluster_pages.intersection(body_content_pages).count();
            if counted == 0 {
                return false;
            }
            *count = counted;
            *first_page = winning
                .iter()
                .map(|&i| occs[i].0)
                .min()
                .unwrap_or(*first_page);
            let winning_literals: std::collections::HashSet<String> =
                winning.iter().map(|&i| occs[i].2.clone()).collect();
            let winning_positions: Vec<(usize, crate::geometry::Rect, String)> =
                winning.into_iter().map(|i| occs[i].clone()).collect();
            literal_variants.insert(sig.clone(), winning_literals);
            signature_positions.insert(sig.clone(), winning_positions);
            true
        });
    }

    fn ensure_running_artifact_signatures(
        &self,
        current_page: usize,
    ) -> Result<std::sync::Arc<std::collections::HashMap<String, RunningArtifactSignature>>> {
        {
            let guard = self.running_artifact_signatures.lock_or_recover();
            if let Some(ref map) = *guard {
                // Shared by reference: this runs once per page and the map is
                // document-wide, so cloning it here scaled with page count.
                return Ok(std::sync::Arc::clone(map));
            }
        }
        let page_count = self.page_count()?;
        if page_count < 2 {
            let empty = std::sync::Arc::new(std::collections::HashMap::new());
            *self.running_artifact_signatures.lock_or_recover() =
                Some(std::sync::Arc::clone(&empty));
            *self.running_band.lock_or_recover() = Some(std::sync::Arc::new(Vec::new()));
            return Ok(empty);
        }
        let mut band: Vec<Vec<(crate::geometry::Rect, String)>> = vec![Vec::new(); page_count];

        // (count of distinct body-content pages seeing the signature, first
        // page it appeared on).
        let mut occurrences: std::collections::HashMap<String, (usize, usize)> =
            std::collections::HashMap::new();
        // Track distinct literal texts per signature. A signature whose digits
        // are stable across every page (i.e. the literal text never changes) is
        // NOT a page-number-containing header — it is substantive content that
        // happens to repeat. Only suppress signatures where the literal text
        // varies (at least two distinct forms) meaning digits change per page.
        let mut literal_variants: std::collections::HashMap<
            String,
            std::collections::HashSet<String>,
        > = std::collections::HashMap::new();
        let mut body_content_pages: std::collections::HashSet<usize> =
            std::collections::HashSet::new();
        // Every (page, bbox, literal) each signature was seen at. A
        // candidate digit-collapsed signature (e.g. "#a") doesn't tell you
        // WHICH digit it was, so distinct per-page content (form line-item
        // labels "1a"/"2a", chapter numerals) can share a signature with an
        // unrelated genuine running header. `ensure_position_consistency`
        // below uses this to narrow `occurrences`/`literal_variants` down
        // to a single geometrically-consistent cluster before the
        // admission filter runs.
        let mut signature_positions: std::collections::HashMap<
            String,
            Vec<(usize, crate::geometry::Rect, String)>,
        > = std::collections::HashMap::new();
        let mut pending = PendingSpans {
            remaining: PendingSpans::LIMIT,
            ..Default::default()
        };
        // Modified by DocTwill: letters per size, to half a point, over every
        // page, for the size of the text of the document.
        let mut sizes: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
        for pi in 0..page_count {
            let room = if pi == current_page {
                0
            } else {
                pending.glyph_room()
            };
            let (RawPage { spans, glyphs, .. }, reusable) = match self.extract_spans_raw(pi, room) {
                Ok(s) => s,
                Err(_) => continue,
            };
            let (page_width, page_height) = match self.get_page_media_box(pi) {
                Ok((_, _, w, h)) if h > 0.0 => (w, h),
                _ => continue,
            };
            // The header pass uses raw runs, before postprocess_spans.
            let body = &spans[..body_len(&spans)];
            let vertical = Self::page_is_vertical(body);
            // Require that the page has CONTENT outside the chrome band(s)
            // before counting band spans as candidate artifacts. Otherwise, a
            // page consisting only of a title near the top would have its own
            // title classified as a "running header" across all pages. (For
            // horizontal pages this is identical to the prior top/bottom test.)
            let has_body_content = body.iter().any(|s| {
                !s.text.trim().is_empty()
                    && !Self::in_chrome_band(&s.bbox, page_width, page_height, vertical)
            });
            if has_body_content {
                body_content_pages.insert(pi);
            }
            for s in body
                .iter()
                .filter(|s| s.font_size.is_finite() && s.font_size > 0.0)
            {
                let letters = s.text.chars().filter(|c| !c.is_whitespace()).count();
                *sizes.entry((s.font_size * 2.0).round() as i32).or_default() += letters;
            }
            let mut seen_this_page: std::collections::HashMap<String, String> =
                std::collections::HashMap::new();
            for s in body {
                let trimmed = s.text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if !Self::in_chrome_band(&s.bbox, page_width, page_height, vertical) {
                    continue;
                }
                let b = &s.bbox;
                let finite = [b.x, b.y, b.width, b.height].iter().all(|v| v.is_finite());
                if !vertical && s.rotation_degrees == 0.0 && finite && band[pi].len() < BAND_RUNS {
                    band[pi].push((s.bbox, trimmed.to_string()));
                }
                let sig = Self::normalize_artifact_signature(trimmed);
                if sig.is_empty() || sig.chars().count() < 2 {
                    continue;
                }
                signature_positions.entry(sig.clone()).or_default().push((
                    pi,
                    s.bbox,
                    trimmed.to_string(),
                ));
                seen_this_page
                    .entry(sig)
                    .or_insert_with(|| trimmed.to_string());
            }
            for (sig, literal) in &seen_this_page {
                literal_variants
                    .entry(sig.clone())
                    .or_default()
                    .insert(literal.clone());
            }
            if self.reuse_header_spans && reusable && pi != current_page {
                pending.keep(pi, spans, glyphs);
            }
            if !has_body_content {
                continue;
            }
            for sig in seen_this_page.into_keys() {
                let entry = occurrences.entry(sig).or_insert((0, pi));
                entry.0 += 1;
                if pi < entry.1 {
                    entry.1 = pi;
                }
            }
        }

        Self::ensure_position_consistency(
            &mut occurrences,
            &mut literal_variants,
            &mut signature_positions,
            &body_content_pages,
        );

        let threshold = (page_count as f32 * 0.5).ceil() as usize;
        let signatures: std::collections::HashMap<String, RunningArtifactSignature> = occurrences
            .into_iter()
            .filter(|(sig, (count, _))| {
                let variants = literal_variants.get(sig).map(|s| s.len()).unwrap_or(0);
                // Varying-literal path (page numbers / dates): the digits change per
                // page. Recurs on >=50% of body pages.
                if *count >= threshold.max(2) && variants >= 2 {
                    return true;
                }
                // Item 6B (M5): CONSTANT-literal pagination/citation (DOI, volume/
                // article, journal URL + digit). The literal never changes, so the
                // varying-literal gate above misses it. Require a STRICTER >=60%
                // recurrence AND the narrow citation/URL shape gate, so substantive
                // repeated content (facility names, titles) is never suppressed.
                let strict = (page_count as f32 * 0.6).ceil() as usize;
                if *count >= strict.max(2)
                    && variants < 2
                    && literal_variants
                        .get(sig)
                        .and_then(|s| s.iter().next())
                        .is_some_and(|lit| Self::looks_like_stable_pagination(lit))
                {
                    return true;
                }
                false
            })
            .map(|(sig, (_, first_seen_page))| {
                let occurrences = signature_positions
                    .remove(&sig)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(pi, bbox, _)| (pi, bbox))
                    .collect();
                (
                    sig,
                    RunningArtifactSignature {
                        first_seen_page,
                        occurrences,
                    },
                )
            })
            .collect();
        *self.pending_spans.lock_or_recover() = pending;
        let signatures = std::sync::Arc::new(signatures);
        *self.running_artifact_signatures.lock_or_recover() =
            Some(std::sync::Arc::clone(&signatures));
        *self.running_band.lock_or_recover() = Some(std::sync::Arc::new(band));
        let most = sizes.into_iter().max_by_key(|&(size, n)| (n, size));
        *self.running_text_size.lock_or_recover() = most.map(|(size, _)| size as f32 / 2.0);
        Ok(signatures)
    }

    /// Modified by DocTwill: the horizontal runs in the top and bottom bands
    /// of each page, with their boxes, as the running header pass read them
    /// before any later step. `None` until that pass has run, which it does
    /// when the first page of a document with two or more pages is read; an
    /// empty list for a document of one page.
    pub fn band_runs(&self) -> Option<BandRuns> {
        self.running_band.lock_or_recover().clone()
    }

    /// Modified by DocTwill: the size of most letters of the document, to half
    /// a point, as the running header pass found it. `None` until that pass
    /// has run, and for a document of one page.
    pub fn text_size(&self) -> Option<f32> {
        *self.running_text_size.lock_or_recover()
    }

    /// Mark spans near the top/bottom of the page whose normalized text
    /// matches a cached running-artifact signature by setting
    /// `artifact_type` to Pagination.
    /// #553: a bare page number (e.g. " 1 ", "12") varies per page, so it
    /// never matches a repeated-text signature and leaks into the body. Treat
    /// a short pure-digit token (1..=9999) as a page-number candidate — only
    /// applied inside the top/bottom margin band by the caller, so ordinary
    /// numerals in body text are never affected.
    fn is_bare_page_number_text(trimmed: &str) -> bool {
        // Bound by character count, not byte length: non-Latin folio digits are
        // 2–3 UTF-8 bytes each, so a byte cap would reject "۱۲۳" outright.
        if trimmed.is_empty() || trimmed.chars().count() > 4 {
            return false;
        }
        // Fold the (script-aware) digits to a value directly; `parse::<u32>`
        // and `char::to_digit` are ASCII-only and reject non-Latin folios.
        let mut value: u32 = 0;
        for c in trimmed.chars() {
            match Self::folio_digit_value(c) {
                Some(d) => value = value * 10 + d,
                None => return false,
            }
        }
        (1..=9999).contains(&value)
    }

    fn mark_running_artifact_spans(
        &self,
        page_index: usize,
        spans: &mut [crate::layout::TextSpan],
    ) -> Result<()> {
        let (_, _, page_width, page_height) = match self.get_page_media_box(page_index) {
            Ok(mb) => mb,
            Err(_) => return Ok(()),
        };
        if page_height <= 0.0 {
            return Ok(());
        }
        let vertical = Self::page_is_vertical(spans);
        // Snapshot baselines of every non-blank span, so the bare-page-number
        // rule can require a candidate to stand ALONE on its line (#553): a
        // digit adjacent to other text — e.g. the "8" in "8th" — is content,
        // not a page number.
        let occupied_baselines: Vec<f32> = spans
            .iter()
            .filter(|s| !s.text.trim().is_empty())
            .map(|s| s.bbox.y)
            .collect();
        // Signature set may be empty (no repeated headers/footers); the
        // bare-page-number rule below still runs.
        let signatures = self.ensure_running_artifact_signatures(page_index)?;
        // Modified by DocTwill: a line larger than the text of the document is
        // a heading, also where the same words with another number stand in
        // the same place on other pages ("Chapter 2"): a running header is no
        // larger than the text. The text of the document, not of the page: a
        // page of references or notes in small print keeps its running lines.
        let body = *self.running_text_size.lock_or_recover();
        for s in spans.iter_mut() {
            if s.artifact_type.is_some() {
                continue;
            }
            if !Self::in_chrome_band(&s.bbox, page_width, page_height, vertical) {
                continue;
            }
            let trimmed = s.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            // #553: standalone page-number chrome in the margin band — only
            // when the digit is ISOLATED on its line (no other text span
            // within ~one line height), so digits embedded in words/runs are
            // never dropped.
            if Self::is_bare_page_number_text(trimmed) {
                let line_tol = s.font_size.max(6.0);
                let on_line = occupied_baselines
                    .iter()
                    .filter(|&&oy| (oy - s.bbox.y).abs() < line_tol)
                    .count();
                if on_line <= 1 {
                    // Modified by DocTwill: marked as a guess, not as a tag.
                    s.artifact_type = Some(crate::extractors::text::ArtifactType::Pagination(
                        crate::extractors::text::PaginationSubtype::Guessed,
                    ));
                }
                continue;
            }
            if signatures.is_empty() || body.is_some_and(|body| s.font_size > 1.05 * body) {
                continue;
            }
            let sig = Self::normalize_artifact_signature(trimmed);
            let Some(entry) = signatures.get(&sig) else {
                continue;
            };
            // Text equality on a short/degenerate signature (e.g. "#a", any
            // digit-collapsed shape) doesn't distinguish a genuine running
            // page number from unrelated per-page content that happens to
            // normalize the same way — a form line-item label ("1a" vs
            // "2a"), a chapter numeral. `entry.occurrences` is already
            // narrowed to a single geometrically-consistent cluster (see
            // `ensure_position_consistency`), so requiring the candidate's
            // own position to be near a RECORDED occurrence, ON A DIFFERENT
            // PAGE, confirms it belongs to that same cluster — not just
            // that it shares the signature's text shape. Excluding this
            // page's own contribution matters: a span always registers its
            // own position under its own signature, which would otherwise
            // trivially match itself.
            let position_consistent = entry.occurrences.iter().any(|(pi, p)| {
                *pi != page_index
                    && (p.x - s.bbox.x).abs() <= ARTIFACT_POS_TOL_X
                    && (p.y - s.bbox.y).abs() <= ARTIFACT_POS_TOL_Y
            });
            if position_consistent {
                // Keep the first appearance — it's usually the document
                // cover-page title that got classified as chrome only
                // because later pages repeat it as a running header (B3).
                if page_index == entry.first_seen_page {
                    continue;
                }
                // Modified by DocTwill: marked as a guess, not as a tag.
                s.artifact_type = Some(crate::extractors::text::ArtifactType::Pagination(
                    crate::extractors::text::PaginationSubtype::Guessed,
                ));
            }
        }
        Ok(())
    }

    /// Raw spans and whether a subsequent pass can reuse them.
    fn extract_spans_raw(&self, page_index: usize, glyph_bytes: usize) -> Result<(RawPage, bool)> {
        if self.is_encrypted_unreadable() {
            log::warn!("PDF is encrypted and could not be decrypted; returning no spans");
            return Ok((RawPage::default(), false));
        }
        use crate::extractors::TextExtractor;

        let page = self.page(page_index)?;
        let page_dict = page.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "Page is not a dictionary".to_string(),
        })?;

        if self.page_cannot_have_text(page_dict) {
            return Ok((RawPage::default(), false));
        }

        let content_data = match self.cached_page_content(page_index) {
            Ok(data) => data,
            Err(e) => {
                log::warn!(
                    "Failed to decode content stream for page {}: {}, returning empty",
                    page_index,
                    e
                );
                return Ok((RawPage::default(), false));
            }
        };

        if !Self::may_contain_text(&content_data) {
            return Ok((RawPage::default(), false));
        }

        let mut extractor = TextExtractor::new();
        // Stamp the page index so spans carry McidScope::Page(page_index)
        // by default; Form XObject Do invocations push their own scope
        // on top of the stack inside the extractor.
        extractor.set_page_index(page_index as u32);
        let mut reusable = true;
        if let Some(resources) = page_dict.get("Resources") {
            extractor.set_resources(resources.clone());
            extractor.set_document(self);
            if let Err(e) = self.load_fonts(resources, &mut extractor) {
                reusable = false;
                log::warn!(
                    "Failed to load fonts for page {}: {}, continuing with defaults",
                    page_index,
                    e
                );
            }
        }

        // The marked-content replacement path uses a separate character
        // cursor. Skip speculative work before the first such operator.
        // A false match can only force the normal character reading.
        if reusable
            && self.reuse_header_spans
            && glyph_bytes > 0
            && memchr::memmem::find(&content_data, b"/ActualText").is_none()
        {
            extractor.collect_glyphs(glyph_bytes);
        }
        let (spans, drawings) = extractor.read_spans(&content_data, true)?;
        // A partially captured form cannot supply the character layer.
        let reusable = reusable && extractor.can_reuse_spans();
        let glyphs = if reusable {
            extractor.take_glyphs()
        } else {
            None
        };
        // Drain MCIDs whose in-stream /ActualText was applied during
        // extraction and stash on the document so the struct-tree-
        // scope applier honours MC-scope-wins precedence (§14.9.4).
        let mc_set = extractor.take_mc_actualtext_mcids();
        let mut guard = self.mc_actualtext_mcids.lock_or_recover();
        if mc_set.is_empty() {
            guard.remove(&page_index);
        } else {
            guard.insert(page_index, mc_set);
        }
        // The pending header cache only budgets ordinary page spans.
        let reusable = reusable && drawings.is_empty();
        Ok((
            RawPage {
                spans,
                glyphs,
                drawings,
            },
            reusable,
        ))
    }

    /// List ink / separation names declared on a page **including** those
    /// declared inside Form XObjects reached through the page's content-stream
    /// `Do` operators.
    ///
    /// Walks the page's content stream looking for `Do` operators that invoke
    /// Form XObjects (§8.10), recurses into each form's `/Resources/ColorSpace`
    /// dictionary, and accumulates `/Separation` and `/DeviceN` ink names from
    /// every visited resource tree.
    ///
    /// **Cycle handling:** indirect XObject references are deduplicated by
    /// `ObjectRef`; recursion depth is bounded at `MAX_RECURSION_DEPTH` (100).
    /// A cycle below the depth bound is silently terminated; a tree deeper
    /// than the bound returns [`Error::RecursionLimitExceeded`].
    ///
    /// **Out of scope:** tiling / shading patterns (§8.7) and annotation
    /// appearance streams (§12.5.5) — both can declare their own colour
    /// spaces but the separation renderer does not paint into them, so
    /// surfacing their inks here would create plates that stay empty.
    pub fn get_page_inks_deep(&self, page_index: usize) -> Result<Vec<String>> {
        let resources = self.page_resources_for_inks(page_index)?;
        let content_data = self.cached_page_content(page_index)?;
        let operators = crate::content::parser::parse_content_stream(&content_data)?;

        let mut ink_names: Vec<String> = Vec::new();
        let mut visited: std::collections::HashSet<crate::object::ObjectRef> =
            std::collections::HashSet::new();

        self.collect_inks_from_resources(&resources, &mut ink_names)?;
        self.walk_form_xobject_tree_for_inks(
            &operators,
            &resources,
            &mut ink_names,
            &mut visited,
            0,
        )?;

        ink_names.sort();
        ink_names.dedup();
        Ok(ink_names)
    }

    /// Resolve the page's `/Resources` entry, following an indirect
    /// reference if present. Mirrors the same pattern used by
    /// [`Self::get_page_inks`]. Internal helper that does not depend on
    /// the `rendering`-feature-gated [`Self::get_page_resources`].
    fn page_resources_for_inks(&self, page_index: usize) -> Result<Object> {
        let page = self.page(page_index)?;
        let page_dict = page.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "Page is not a dictionary".to_string(),
        })?;
        let resources = match page_dict.get("Resources") {
            Some(r) => match r.as_reference() {
                Some(rr) => self.load_object(rr)?,
                None => r.clone(),
            },
            None => Object::Dictionary(std::collections::HashMap::new()),
        };
        Ok(resources)
    }

    /// Dereference `obj` if it is an indirect reference; otherwise clone.
    /// Internal helper that mirrors the rendering-gated
    /// [`Self::resolve_object`] without taking the gate.
    fn deref_object_for_inks(&self, obj: &Object) -> Result<Object> {
        match obj.as_reference() {
            Some(r) => self.load_object(r),
            None => Ok(obj.clone()),
        }
    }

    /// Append inks declared in `resources./ColorSpace` (resolving indirect
    /// references) to `out`. Internal helper for both
    /// [`Self::get_page_inks_deep`] and the recursive form walker.
    fn collect_inks_from_resources(&self, resources: &Object, out: &mut Vec<String>) -> Result<()> {
        let res_dict = match resources.as_dict() {
            Some(d) => d,
            None => return Ok(()),
        };
        let cs_obj = match res_dict.get("ColorSpace") {
            Some(obj) => self.deref_object_for_inks(obj)?,
            None => return Ok(()),
        };
        let cs_dict_raw = match cs_obj.as_dict() {
            Some(d) => d,
            None => return Ok(()),
        };

        let mut resolved: std::collections::HashMap<String, Object> =
            std::collections::HashMap::with_capacity(cs_dict_raw.len());
        for (name, cs_def) in cs_dict_raw.iter() {
            let v = match cs_def.as_reference() {
                Some(r) => match self.load_object(r) {
                    Ok(o) => o,
                    Err(_) => continue,
                },
                None => cs_def.clone(),
            };
            resolved.insert(name.clone(), v);
        }
        extract_inks_from_color_space_dict(&resolved, Some(self), out);
        Ok(())
    }

    /// Recursive walker: for every `Operator::Do { name }` in `operators` that
    /// resolves to a Form XObject, scan that form's `/Resources/ColorSpace`
    /// and recurse into the form's own content stream.
    ///
    /// `visited` is keyed on the XObject's `ObjectRef` (indirect references
    /// only). Inline-stream forms cannot self-reference (no name to invoke);
    /// the depth limit is the backstop for any other malformed shape.
    fn walk_form_xobject_tree_for_inks(
        &self,
        operators: &[crate::content::operators::Operator],
        parent_resources: &Object,
        out: &mut Vec<String>,
        visited: &mut std::collections::HashSet<crate::object::ObjectRef>,
        depth: u32,
    ) -> Result<()> {
        if depth >= MAX_RECURSION_DEPTH {
            return Err(Error::RecursionLimitExceeded(MAX_RECURSION_DEPTH));
        }
        let xobjects = match parent_resources.as_dict() {
            Some(rd) => match rd.get("XObject") {
                Some(o) => self.deref_object_for_inks(o)?,
                None => return Ok(()),
            },
            None => return Ok(()),
        };
        let xobj_dict = match xobjects.as_dict() {
            Some(d) => d,
            None => return Ok(()),
        };

        for op in operators {
            let name = match op {
                crate::content::operators::Operator::Do { name } => name,
                _ => continue,
            };
            let xobj_entry = match xobj_dict.get(name) {
                Some(o) => o,
                None => continue,
            };
            let xobj_ref = xobj_entry.as_reference();
            if let Some(r) = xobj_ref {
                // Cycle through indirect refs: silent skip below depth bound.
                if !visited.insert(r) {
                    continue;
                }
            }
            let xobj = match self.deref_object_for_inks(xobj_entry) {
                Ok(o) => o,
                Err(_) => continue,
            };
            let (form_dict, form_stream) = match xobj {
                Object::Stream { ref dict, .. } => {
                    if dict.get("Subtype").and_then(Object::as_name) != Some("Form") {
                        continue;
                    }
                    let data = match xobj_ref {
                        Some(r) => self.decode_stream_with_encryption(&xobj, r)?,
                        None => xobj.decode_stream_data()?,
                    };
                    (dict.clone(), data)
                }
                _ => continue,
            };

            // §8.10.1: form may override resources or inherit the parent's.
            let form_resources = match form_dict.get("Resources") {
                Some(res) => self.deref_object_for_inks(res)?,
                None => parent_resources.clone(),
            };
            self.collect_inks_from_resources(&form_resources, out)?;

            // Recurse into the form's own content stream looking for nested
            // `Do`. Malformed streams are tolerated — we want graceful
            // degradation in a discovery API, not a hard error.
            let form_ops = match crate::content::parser::parse_content_stream(&form_stream) {
                Ok(ops) => ops,
                Err(_) => continue,
            };
            self.walk_form_xobject_tree_for_inks(
                &form_ops,
                &form_resources,
                out,
                visited,
                depth + 1,
            )?;
        }
        Ok(())
    }

    /// The glyphs in reading order. Share the cached page with consumers that
    /// only inspect positions, so a second look costs no per-glyph allocation.
    pub fn extract_chars(&self, page_index: usize) -> Result<Arc<Vec<crate::layout::TextChar>>> {
        if let Some(cached) = self.page_chars_cache.lock_or_recover().get(&page_index) {
            return Ok(std::sync::Arc::clone(cached));
        }
        let chars = self.extract_chars_impl(page_index)?;
        Ok(self.cache_chars(page_index, chars))
    }

    fn cache_chars(&self, page_index: usize, mut chars: Vec<TextChar>) -> Arc<Vec<TextChar>> {
        chars.sort_by(|a, b| {
            let y_cmp = crate::utils::safe_float_cmp(b.bbox.y, a.bbox.y);
            if y_cmp != std::cmp::Ordering::Equal {
                return y_cmp;
            }
            crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x)
        });

        let shared = Arc::new(chars);
        self.page_chars_cache
            .lock_or_recover()
            .insert(page_index, Arc::clone(&shared));
        shared
    }

    fn extract_chars_impl(&self, page_index: usize) -> Result<Vec<TextChar>> {
        use crate::extractors::TextExtractor;

        let page = self.page(page_index)?;
        let page_dict = page.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "Page is not a dictionary".to_string(),
        })?;

        let content_data = match self.cached_page_content(page_index) {
            Ok(data) => data,
            Err(e) => {
                log::warn!(
                    "Failed to decode content stream for page {}: {}, returning empty",
                    page_index,
                    e
                );
                return Ok(Vec::new());
            }
        };

        if !Self::may_contain_text(&content_data) {
            return Ok(Vec::new());
        }

        let mut extractor = TextExtractor::new();
        // Stamp the page index the span path already stamps. The form /BBox
        // clip below resolves the enclosing page through
        // `mcid_scope_stack.first()`, which defaults to `Page(0)`; without this
        // the clip would measure every page's forms against page 0's MediaBox,
        // so the ">=60% of the page is a content wrapper, do not clip" escape
        // would make the wrong call on any document whose pages differ in size.
        // Harmless before this change only because the clip never ran here.
        extractor.set_page_index(page_index as u32);
        if let Some(resources) = page_dict.get("Resources") {
            extractor.set_resources(resources.clone());
            extractor.set_document(self);
            if let Err(e) = self.load_fonts(resources, &mut extractor) {
                log::warn!(
                    "Failed to load fonts for page {}: {}, continuing with defaults",
                    page_index,
                    e
                );
            }
        }

        extractor.extract_owned(&content_data)
    }

    /// The words of a page, whether each one goes on the word before it, and
    /// whether it is turned.
    fn extract_words_inner(
        &self,
        page_index: usize,
    ) -> Result<(Vec<crate::layout::Word>, Vec<bool>, Vec<bool>)> {
        use crate::layout::{clustering, Word};
        // Keep the ordered body in place. Moving each span into another
        // buffer would copy the page just to discard its order metadata.
        let spans = crate::pipeline::page_order::body_order(self, page_index)?;
        if spans.is_empty() {
            return Ok(Default::default());
        }

        // Materialize each span's chars ONCE (to_chars allocates + decodes); the
        // word-clustering loop below reuses chars_per_span instead of calling
        // to_chars a second time per span. Byte-identical, halves to_chars work.
        let mut all_chars: Vec<_> = Vec::new();
        let mut span_char_ranges: Vec<std::ops::Range<usize>> = Vec::with_capacity(spans.len());
        for ordered in &spans {
            let start = all_chars.len();
            all_chars.extend(ordered.span.to_chars());
            span_char_ranges.push(start..all_chars.len());
        }
        if all_chars.is_empty() {
            return Ok(Default::default());
        }
        let word_gap = clustering::word_gap(&all_chars);

        // Walk spans in canonical reading order, clustering chars within each span
        // into words. Since spans come pre-ordered, a flat iteration suffices —
        // no block-by-block partition is needed.
        //
        // Track word indices where the source span had split_boundary_before = true.
        // The post-processing merge must not cross these boundaries (table cells, columns).
        let mut split_boundary_word_indices: std::collections::HashSet<usize> =
            std::collections::HashSet::new();
        // Track word indices produced from spans drawn with a rotated text matrix
        // (rotation_degrees != 0 — figure/axis labels, rotated table headers,
        // vertical margin stamps). Such a run's glyphs advance along a rotated
        // axis, but the span bbox flattens them onto the x-axis (width = Σ glyph
        // advances, height = font). Its flattened bbox therefore overlaps
        // unrelated perpendicular columns, and the reading-order-adjacent word
        // merge below would fuse those columns into one giant token (issue #804:
        // a whole rotated column returned as a 1000+ char "word"). Never merge
        // into or out of a rotated run.
        let mut rotated_word_indices: std::collections::HashSet<usize> =
            std::collections::HashSet::new();
        let mut turned_word_indices: std::collections::HashSet<usize> =
            std::collections::HashSet::new();
        let mut words = Vec::new();
        // continues_prev[i]: the span-level merger joined word i to word i-1
        // with no word boundary — their glyphs are consecutive in one span
        // with not even a whitespace char between them, and only the
        // geometric clustering below re-split them. Kept parallel to
        // `words` through the merge loop; consumed by the table path, which
        // must not re-decide a join the merger already made from per-glyph
        // advance evidence.
        let mut continues_prev: Vec<bool> = Vec::new();
        for (span_idx, ordered) in spans.iter().enumerate() {
            let span = &ordered.span;
            let span_chars = &all_chars[span_char_ranges[span_idx].clone()];
            if span_chars.is_empty() {
                continue;
            }

            // Group characters within THIS SPAN. Since PDF spans are often words or line fragments,
            // this is much safer than global character clustering.
            // Record split boundary: the first word created from this span is a hard
            // boundary when split_boundary_before = true (e.g. table cell boundary).
            let first_word_idx = words.len();
            let is_split_boundary = span.split_boundary_before;
            let is_rotated_run = span.rotation_degrees != 0.0;

            // Source-index interval of each word emitted for this span,
            // aligned to `words[first_word_idx..]`. Two words continue each
            // other exactly when the second's lowest source index directly
            // follows the first's highest — a dropped whitespace char (or a
            // glyph of another word) in between would occupy that index.
            let mut word_src_ranges: Vec<(usize, usize)> = Vec::new();
            if clustering::ordered_line(span_chars) {
                for range in clustering::word_ranges(span_chars, word_gap) {
                    word_src_ranges.push((range.start, range.end - 1));
                    words.push(Word::from_span(span, &span_chars[range]));
                    continues_prev.push(false);
                }
            } else {
                let clusters = clustering::cluster_chars_into_words(span_chars, word_gap);
                for cluster_indices in clusters {
                    let mut current_word_chars = Vec::new();
                    let mut src_lo = usize::MAX;
                    let mut src_hi = 0usize;
                    for &ci in &cluster_indices {
                        let c = &span_chars[ci];
                        if c.char.is_whitespace() || c.char == '\n' || c.char == '\r' {
                            if !current_word_chars.is_empty() {
                                words.push(Word::from_span(span, &current_word_chars));
                                current_word_chars.clear();
                                continues_prev.push(false);
                                word_src_ranges.push((src_lo, src_hi));
                                src_lo = usize::MAX;
                                src_hi = 0;
                            }
                        } else {
                            current_word_chars.push(c.clone());
                            src_lo = src_lo.min(ci);
                            src_hi = src_hi.max(ci);
                        }
                    }
                    if !current_word_chars.is_empty() {
                        words.push(Word::from_span(span, &current_word_chars));
                        continues_prev.push(false);
                        word_src_ranges.push((src_lo, src_hi));
                    }
                }
            }
            // Only horizontal runs use source-order adjacency for word continuation.
            if !is_rotated_run && span.wmode == 0 {
                for k in 1..word_src_ranges.len() {
                    let (_, prev_hi) = word_src_ranges[k - 1];
                    let (cur_lo, _) = word_src_ranges[k];
                    if cur_lo == prev_hi + 1 {
                        continues_prev[first_word_idx + k] = true;
                    }
                }
            }

            // Only mark the boundary if at least one word was created for this span.
            if is_split_boundary && words.len() > first_word_idx {
                split_boundary_word_indices.insert(first_word_idx);
            }
            // Flag every word from a rotated run so the merge below skips it.
            if is_rotated_run {
                rotated_word_indices.extend(first_word_idx..words.len());
            }
            if span.is_turned() {
                turned_word_indices.extend(first_word_idx..words.len());
            }
        }

        // Post-processing: merge adjacent words whose spans abut or overlap on
        // the same line. PDFs (especially tagged CJK documents) sometimes encode
        // typographically-adjacent glyphs as separate marked-content runs, e.g.
        // "Q" and "（peu/d）" with a gap of -0.18 points. Without merging these
        // remain separate tokens and never match the ground-truth "Q（peu/d）".
        //
        // Merge condition: same line (y_diff ≤ 0.5 × max line height) AND
        // horizontal gap ≤ 0.15 × font_size (same threshold as should_insert_space).
        // Skip merge when the current word index is a split boundary.
        //
        // `gap` has no lower bound above, so a word that BACKTRACKS far behind
        // the previous word's origin also satisfies `gap ≤ 0.15 × font_size`
        // (a large negative number is always ≤ a small positive one). Displayed
        // math draws a fraction's denominator AFTER the relation sign that
        // follows the numerator (`dx/dt = …` → the `=` is emitted, then `dt`
        // starts ~2em further left at a small baseline offset) — this is the
        // exact geometry `assemble_text_from_spans`'s backtrack branch breaks
        // the line on, just reached here through word bboxes instead of span
        // bboxes. Left unguarded, this loop fuses the pair into `"=dt"`, and
        // because the merge is incremental (`prev` grows to the union bbox),
        // a chain of such backtracks collapses into one word spanning an
        // entire equation — the far worse case reported against `main`.
        // Mirror the emitter's guard: a word that starts at-or-left of the
        // previous word's ORIGIN (not just its end), with a real baseline
        // offset and an overlap far beyond ordinary kerning, is a backtrack,
        // not a same-line neighbour — never merge across it. Gated off for
        // RTL text, whose leftward flow is ordinary reading order.
        let mut merged: Vec<Word> = Vec::with_capacity(words.len());
        // RTL-ness of each entry in `merged`, carried alongside it. `looks_rtl`
        // scans a whole string, and `prev` below GROWS by `push_str` on every
        // merge — re-deriving it per iteration made a chain of k merges cost
        // O(k^2) characters, the same blow-up the backtrack guard above exists
        // to prevent. It is an `any()` over the chars, so
        // `looks_rtl(a + b) == looks_rtl(a) || looks_rtl(b)`: maintain it
        // incrementally instead.
        let mut merged_rtl: Vec<bool> = Vec::with_capacity(words.len());
        let mut merged_continues: Vec<bool> = Vec::with_capacity(words.len());
        let mut merged_turned: Vec<bool> = Vec::with_capacity(words.len());
        let mut prev_rotated = false;
        for (idx, (word, word_continues)) in words.into_iter().zip(continues_prev).enumerate() {
            let cur_rotated = rotated_word_indices.contains(&idx);
            let word_rtl = crate::text::bidi::looks_rtl(&word.text);
            if !cur_rotated && !prev_rotated && !split_boundary_word_indices.contains(&idx) {
                if let Some(prev) = merged.last_mut() {
                    let gap = word.bbox.x - (prev.bbox.x + prev.bbox.width);
                    let y_diff = (word.bbox.y - prev.bbox.y).abs();
                    let delta_x = word.bbox.x - prev.bbox.x;
                    let line_h = prev.bbox.height.max(word.bbox.height);
                    let font_size = prev.avg_font_size.max(word.avg_font_size).max(1.0);
                    let not_rtl = !merged_rtl.last().copied().unwrap_or(false) && !word_rtl;
                    let is_math_backtrack =
                        y_diff > 1.0 && delta_x <= 0.5 && gap < -font_size && not_rtl;
                    // A LINE WRAP can land at nearly the same y as the line
                    // above it (some producers emit sub-1pt baseline drift
                    // between consecutive lines, so `y_diff > 1.0` above
                    // doesn't always hold), but it always resets x back
                    // toward the page's left margin — an order of magnitude
                    // further than any real same-line construct (ordinary
                    // kerning is near 0; the math backtrack above is ~1-2em).
                    // A multi-em backtrack this large can only be two
                    // different lines, never a genuine adjacency — reject it
                    // regardless of y_diff, or a wrapped line's tail gets
                    // fused onto its own next line's head (e.g. "of whom" +
                    // "tered with books" → "whomteredwithbooks").
                    let is_line_wrap_reset = delta_x < -5.0 * font_size && not_rtl;
                    if y_diff <= line_h * 0.5
                        && gap <= font_size * 0.15
                        && !is_math_backtrack
                        && !is_line_wrap_reset
                    {
                        // Incremental merge — O(k) per merge, O(total_chars) overall.
                        // Avoids the O(n²) clone+from_chars pattern that caused
                        // catastrophic slowdown on TOC dot-leader pages.
                        prev.absorb(word);
                        if let Some(flag) = merged_rtl.last_mut() {
                            *flag |= word_rtl;
                        }
                        continue;
                    }
                }
            }
            merged.push(word);
            merged_rtl.push(word_rtl);
            merged_continues.push(word_continues);
            merged_turned.push(turned_word_indices.contains(&idx));
            prev_rotated = cur_rotated;
        }

        Ok((merged, merged_continues, merged_turned))
    }

    /// Get the raw content stream data for a page.
    ///
    /// This returns the decoded content stream bytes for the specified page.
    /// The content stream contains PDF operators that define the page's appearance.
    pub fn get_page_content_data(&self, page_index: usize) -> Result<Vec<u8>> {
        Ok((*self.cached_page_content(page_index)?).clone())
    }

    /// Shared, cached content-stream bytes for a page — the same data
    /// [`Self::get_page_content_data`] returns, minus the copy. Extraction
    /// only ever reads the bytes, and a single `extract_words` page touches
    /// this twice (once for spans, once for chars), so handing back the `Arc`
    /// avoids copying the decompressed stream on every call.
    pub fn cached_page_content(&self, page_index: usize) -> Result<std::sync::Arc<Vec<u8>>> {
        {
            let mut cache = self.page_content_cache.lock_or_recover();
            if let Some(data) = cache.get(page_index) {
                return Ok(data);
            }
        }

        // Ensure encryption is initialized if needed
        self.ensure_encryption_initialized()?;

        // Get page object
        let page = self.page(page_index)?;
        let page_dict = page.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "Page is not a dictionary".to_string(),
        })?;

        // Get content stream(s) — Contents is optional per ISO 32000-1:2008 Table 30
        let contents_ref = match page_dict.get("Contents") {
            Some(Object::Null) | None => {
                log::debug!("Page {} has no /Contents (blank page)", page_index);
                return Ok(std::sync::Arc::new(Vec::new()));
            }
            Some(c) => c,
        };

        // Contents can be either a single stream, an array of streams, or a direct stream object
        let content_data = if let Some(contents_ref_val) = contents_ref.as_reference() {
            // Contents is a reference - it could point to either a Stream or an Array
            let contents = self.load_object(contents_ref_val)?;

            // Check if the loaded object is an Array (indirect array)
            if let Some(contents_array) = contents.as_array() {
                // The reference pointed to an array of streams
                let mut combined = Vec::new();

                for content_item in contents_array.iter() {
                    if matches!(content_item, Object::Null) {
                        continue;
                    }
                    match (|| -> Result<Vec<u8>> {
                        if let Some(ref_val) = content_item.as_reference() {
                            let content_obj = self.load_object(ref_val)?;
                            self.decode_stream_with_encryption(&content_obj, ref_val)
                        } else {
                            content_item.decode_stream_data()
                        }
                    })() {
                        Ok(decoded) => {
                            combined.extend_from_slice(&decoded);
                            combined.push(b'\n');
                        }
                        Err(e) => {
                            log::warn!(
                                "Failed to decode content stream element on page {}: {}, skipping",
                                page_index,
                                e
                            );
                        }
                    }
                }

                combined
            } else {
                // The reference pointed to a single stream
                // Decode with encryption support, using the object reference
                self.decode_stream_with_encryption(&contents, contents_ref_val)?
            }
        } else if let Some(contents_array) = contents_ref.as_array() {
            // Array of streams - can be references or direct objects
            let mut combined = Vec::new();

            for content_item in contents_array.iter() {
                if matches!(content_item, Object::Null) {
                    continue;
                }
                match (|| -> Result<Vec<u8>> {
                    if let Some(ref_val) = content_item.as_reference() {
                        let content_obj = self.load_object(ref_val)?;
                        self.decode_stream_with_encryption(&content_obj, ref_val)
                    } else {
                        content_item.decode_stream_data()
                    }
                })() {
                    Ok(decoded) => {
                        combined.extend_from_slice(&decoded);
                        combined.push(b'\n');
                    }
                    Err(e) => {
                        log::warn!(
                            "Failed to decode content stream element on page {}: {}, skipping",
                            page_index,
                            e
                        );
                    }
                }
            }

            combined
        } else {
            // Direct stream object (rare but possible)
            // For direct objects, use regular decoding (no encryption key)
            contents_ref.decode_stream_data()?
        };

        log::debug!(
            "Retrieved {} bytes of content data for page {}: {:?}",
            content_data.len(),
            page_index,
            String::from_utf8_lossy(&content_data)
        );

        let content_data = std::sync::Arc::new(content_data);
        self.page_content_cache
            .lock_or_recover()
            .insert(page_index, std::sync::Arc::clone(&content_data));

        Ok(content_data)
    }

    /// Test whether this page paints any vector path. Resolve page
    /// resources like extract_paths so failures still mean unknown.
    pub fn has_painted_path(&self, page_index: usize) -> Result<bool> {
        let page = self.page(page_index)?;
        let dict = page.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "Page is not a dictionary".into(),
        })?;
        let Ok(data) = self.cached_page_content(page_index) else {
            return Ok(false);
        };
        if let Some(id) = dict.get("Resources").and_then(Object::as_reference) {
            self.load_object(id)?;
        }
        match crate::content::parser::paints_path(&data) {
            Some(painted) => Ok(painted),
            None => Ok(!self.extract_paths(page_index)?.is_empty()),
        }
    }

    /// Extract path (vector graphics) content from a page.
    ///
    /// This extracts all vector graphics operations from the page's content stream,
    /// including lines, curves, rectangles, and shapes.
    ///
    /// # Arguments
    ///
    /// * `page_index` - Zero-based page index
    ///
    /// # Returns
    ///
    /// A vector of `PathContent` objects representing all paths on the page.
    pub fn extract_paths(&self, page_index: usize) -> Result<Vec<crate::elements::PathContent>> {
        use crate::content::{parse_content_stream_paths_only, Operator};
        use crate::elements::{LineCap, LineJoin};
        use crate::extractors::paths::{FillRule, PathExtractor, PathGraphicsStateStack};
        use crate::layout::Color;

        // Get page object and content stream
        let page = self.page(page_index)?;
        let page_dict = page.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "Page is not a dictionary".to_string(),
        })?;

        // Get content stream data — skip page on decode failure (Annex I)
        let content_data = match self.cached_page_content(page_index) {
            Ok(data) => data,
            Err(e) => {
                log::warn!(
                    "Failed to decode content stream for page {}: {}, returning empty paths",
                    page_index,
                    e
                );
                return Ok(Vec::new());
            }
        };

        let operators = match parse_content_stream_paths_only(&content_data) {
            Ok(ops) => ops,
            Err(e) => {
                log::warn!(
                    "Failed to parse content stream for page {}: {}, returning empty paths",
                    page_index,
                    e
                );
                return Ok(Vec::new());
            }
        };

        let mut extractor = PathExtractor::new();
        let mut state_stack = PathGraphicsStateStack::new();

        // Resolve and set page resources for XObject processing
        if let Some(resources) = page_dict.get("Resources") {
            let resolved_resources = if let Some(ref_obj) = resources.as_reference() {
                self.load_object(ref_obj)?
            } else {
                resources.clone()
            };
            extractor.set_resources(resolved_resources);
        }

        // Process each operator
        for op in operators {
            match op {
                // Graphics state operators
                Operator::SaveState => {
                    state_stack.save();
                }
                Operator::RestoreState => {
                    state_stack.restore();
                    extractor.update_from_path_state(state_stack.current());
                }
                Operator::Cm { a, b, c, d, e, f } => {
                    let state = state_stack.current_mut();
                    let new_matrix = crate::content::Matrix { a, b, c, d, e, f };
                    // PDF spec ISO 32000-1:2008 §8.3.4: cm concatenates as M_cm × CTM
                    state.ctm = new_matrix.multiply(&state.ctm);
                    extractor.set_ctm(state.ctm);
                }

                // Color operators (stroke)
                Operator::SetStrokeRgb { r, g, b } => {
                    state_stack.current_mut().stroke_color_rgb = (r, g, b);
                    extractor.set_stroke_color(Color::new(r, g, b));
                }
                Operator::SetStrokeGray { gray } => {
                    state_stack.current_mut().stroke_color_rgb = (gray, gray, gray);
                    extractor.set_stroke_color(Color::new(gray, gray, gray));
                }
                Operator::SetStrokeCmyk { c, m, y, k } => {
                    let (r, g, b) = crate::color::cmyk_to_rgb(c, m, y, k);
                    state_stack.current_mut().stroke_color_rgb = (r, g, b);
                    extractor.set_stroke_color(Color::new(r, g, b));
                }

                // Color operators (fill)
                Operator::SetFillRgb { r, g, b } => {
                    state_stack.current_mut().fill_color_rgb = (r, g, b);
                    extractor.set_fill_color(Color::new(r, g, b));
                }
                Operator::SetFillGray { gray } => {
                    state_stack.current_mut().fill_color_rgb = (gray, gray, gray);
                    extractor.set_fill_color(Color::new(gray, gray, gray));
                }
                Operator::SetFillCmyk { c, m, y, k } => {
                    let (r, g, b) = crate::color::cmyk_to_rgb(c, m, y, k);
                    state_stack.current_mut().fill_color_rgb = (r, g, b);
                    extractor.set_fill_color(Color::new(r, g, b));
                }

                // Line style operators
                Operator::SetLineWidth { width } => {
                    state_stack.current_mut().line_width = width;
                    extractor.set_line_width(width);
                }
                Operator::SetLineCap { cap_style } => {
                    state_stack.current_mut().line_cap = cap_style;
                    let cap = match cap_style {
                        1 => LineCap::Round,
                        2 => LineCap::Square,
                        _ => LineCap::Butt,
                    };
                    extractor.set_line_cap(cap);
                }
                Operator::SetLineJoin { join_style } => {
                    state_stack.current_mut().line_join = join_style;
                    let join = match join_style {
                        1 => LineJoin::Round,
                        2 => LineJoin::Bevel,
                        _ => LineJoin::Miter,
                    };
                    extractor.set_line_join(join);
                }

                // Path construction operators
                Operator::MoveTo { x, y } => {
                    extractor.move_to(x, y);
                }
                Operator::LineTo { x, y } => {
                    extractor.line_to(x, y);
                }
                Operator::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => {
                    extractor.curve_to(x1, y1, x2, y2, x3, y3);
                }
                Operator::CurveToV { x2, y2, x3, y3 } => {
                    extractor.curve_to_v(x2, y2, x3, y3);
                }
                Operator::CurveToY { x1, y1, x3, y3 } => {
                    extractor.curve_to_y(x1, y1, x3, y3);
                }
                Operator::Rectangle {
                    x,
                    y,
                    width,
                    height,
                } => {
                    extractor.rectangle(x, y, width, height);
                }
                Operator::ClosePath => {
                    extractor.close_path();
                }

                // Path painting operators
                Operator::Stroke => {
                    extractor.stroke();
                }
                Operator::Fill => {
                    extractor.fill(FillRule::NonZero);
                }
                Operator::FillEvenOdd => {
                    extractor.fill(FillRule::EvenOdd);
                }
                Operator::CloseFillStroke => {
                    extractor.close_fill_and_stroke(FillRule::NonZero);
                }
                Operator::FillStroke => {
                    extractor.fill_and_stroke(FillRule::NonZero);
                }
                Operator::FillStrokeEvenOdd => {
                    extractor.fill_and_stroke(FillRule::EvenOdd);
                }
                Operator::CloseFillStrokeEvenOdd => {
                    extractor.close_fill_and_stroke(FillRule::EvenOdd);
                }
                Operator::EndPath => {
                    extractor.end_path();
                }

                // Clipping operators
                Operator::ClipNonZero => {
                    extractor.clip_non_zero();
                }
                Operator::ClipEvenOdd => {
                    extractor.clip_even_odd();
                }

                // XObject processing
                Operator::Do { name } => {
                    if let Err(e) =
                        self.process_form_xobject_paths(&name, &mut extractor, &mut state_stack)
                    {
                        log::warn!(
                            "Failed to process XObject '{}' in path extraction: {}",
                            name,
                            e
                        );
                    }
                }

                // Marked content operators — maintain the active Optional
                // Content Group (PDF "layer") so each finalized path gets
                // tagged with the OCG it was emitted under. Per ISO 32000-1
                // §14.6, every `BDC`/`BMC` must be balanced by an `EMC`,
                // so we always push (with `None` for non-`/OC` tags) and
                // always pop — keeps the stack depth in sync with the
                // marked-content nesting.
                Operator::BeginMarkedContent { .. } => {
                    extractor.push_oc_layer(None);
                }
                Operator::BeginMarkedContentDict { tag, properties } => {
                    let layer = if tag == "OC" {
                        self.resolve_oc_layer_name(extractor.current_resources(), &properties)
                    } else {
                        None
                    };
                    extractor.push_oc_layer(layer);
                }
                Operator::EndMarkedContent => {
                    extractor.pop_oc_layer();
                }

                // Skip other operators (text, images, etc.)
                _ => {}
            }
        }

        Ok(extractor.finish())
    }

    /// Resolve a `BDC /OC <properties>` property operand to the human-readable
    /// layer name of the Optional Content it refers to (PDF spec
    /// ISO 32000-1:2008 §8.11, §14.6).
    ///
    /// `properties` is the operand parsed by `Operator::BeginMarkedContentDict`
    /// — per spec it is either:
    ///
    /// 1. An inline dictionary: an OCG (or OCMD) — read its name directly.
    /// 2. A name (e.g. `/MC0`) that references `<resources> /Properties
    ///    <name>` → an OCG or OCMD dictionary → read its name.
    ///
    /// `resources` is the resource dictionary currently in scope: the page
    /// `/Resources` at page level, or the active Form XObject's own
    /// `/Resources` when extracting inside an XObject (§14.6.2, §8.10.1).
    ///
    /// Returns `None` for malformed PDFs, missing `/Resources /Properties`
    /// entries, or optional-content objects without a resolvable name.
    /// Callers treat `None` as "path belongs to no named layer" — extraction
    /// continues normally.
    fn resolve_oc_layer_name(
        &self,
        resources: Option<&crate::object::Object>,
        properties: &crate::object::Object,
    ) -> Option<String> {
        const OC_NAME_MAX_DEPTH: u8 = 8;

        // Case 1: inline dictionary — the property list itself is the OCG (or
        // OCMD) dictionary.
        if let Some(dict) = properties.as_dict() {
            return self.read_oc_name(dict, OC_NAME_MAX_DEPTH);
        }

        // Case 2: name reference (e.g. `/MC0`) — resolve through the current
        // resource dict's `/Properties` subdictionary.
        let prop_name = properties.as_name()?;
        let resources_obj = self.deref_object(resources?)?;
        let properties_dict = resources_obj.as_dict()?.get("Properties")?;
        let properties_obj = self.deref_object(properties_dict)?;
        let target = properties_obj.as_dict()?.get(prop_name)?;
        let target_obj = self.deref_object(target)?;
        self.read_oc_name(target_obj.as_dict()?, OC_NAME_MAX_DEPTH)
    }

    /// Read the human-readable layer name from an Optional Content dictionary.
    ///
    /// - An **OCG** (§8.11.2.1) carries its label in `/Name` — a PDF *text
    ///   string*, decoded via [`Self::decode_pdf_text_string`] so
    ///   PDFDocEncoding (Annex D) and UTF-16 (BE/LE, with BOM) layer names
    ///   round-trip identically to the rest of the library.
    /// - An **OCMD** (§8.11.3.2, Table 99) has no `/Name` of its own; its
    ///   member OCGs live in `/OCGs`, which is *either* a single OCG *or* an
    ///   array of them (array entries may be `null`). We follow the first
    ///   entry that resolves to a dictionary and read its name.
    ///
    /// `depth` bounds the `/OCGs` chain so a malformed PDF whose membership
    /// dictionary points back to another OCMD cannot recurse forever.
    /// Returns `None` for missing / non-dictionary / nameless inputs — the
    /// path is simply left unlabelled.
    fn read_oc_name(
        &self,
        dict: &std::collections::HashMap<String, crate::object::Object>,
        depth: u8,
    ) -> Option<String> {
        use crate::object::Object;

        if depth == 0 {
            return None;
        }

        // OCMD: no /Name of its own — follow /OCGs to the first member OCG.
        if matches!(dict.get("Type").and_then(|t| t.as_name()), Some("OCMD")) {
            let ocgs = self.deref_object(dict.get("OCGs")?)?;
            let first_ocg = match ocgs.as_array() {
                // /OCGs as an array: first entry that derefs to a dictionary.
                Some(entries) => entries
                    .iter()
                    .find_map(|e| self.deref_object(e).filter(|o| o.as_dict().is_some())),
                // /OCGs as a single OCG (already a dictionary).
                None => Some(ocgs.clone()),
            };
            return self.read_oc_name(first_ocg?.as_dict()?, depth - 1);
        }

        // OCG (or inline property dict): /Name is a PDF text string.
        match dict.get("Name")? {
            Object::String(bytes) => Some(Self::decode_pdf_text_string(bytes)),
            // Tolerate a /Name written as a PDF name object (non-conformant,
            // but seen in real exports).
            Object::Name(s) => Some(s.clone()),
            _ => None,
        }
    }

    /// Dereference one level of indirection, loading the target object;
    /// pass direct objects through unchanged. `None` if a reference fails to
    /// load — callers treat that as "unresolvable, leave unlabelled".
    fn deref_object(&self, obj: &crate::object::Object) -> Option<crate::object::Object> {
        match obj.as_reference() {
            Some(r) => self.load_object(r).ok(),
            None => Some(obj.clone()),
        }
    }

    /// Word-level span source for the spatial table detector.
    ///
    /// Words give the detector cell granularity (a spaced string splits into
    /// separate columns), but the geometric word clustering re-decides every
    /// join from raw bbox gaps — and a sub-em kerned split defeats any gap
    /// threshold, so a word the span-level merger had correctly assembled
    /// from per-glyph advance evidence can come back in fragments and
    /// surface as spaces inside a table cell. Re-glue the fragments the
    /// merger marked as boundary-free before handing spans to the detector.
    fn extract_table_word_spans(&self, page_index: usize) -> Result<Vec<crate::layout::TextSpan>> {
        let (words, continues_prev, turned) = self.extract_words_inner(page_index)?;
        let mut fused: Vec<crate::layout::Word> = Vec::with_capacity(words.len());
        for ((word, continues), turned) in words.into_iter().zip(continues_prev).zip(turned) {
            // Its box lies across the page as if it stood upright, so a stamp
            // in the margin would look like a row of cells.
            if turned {
                continue;
            }
            // Half-em BAND, tested on the absolute gap. Source adjacency says
            // the producer drew these glyphs consecutively; it does not say
            // they are typographically adjacent, so geometry still has a veto,
            // and it needs both bounds:
            //   above  — the merger also concatenates runs across a column
            //            jump when neither side carries a space glyph, and
            //            honouring that here would dissolve the grid;
            //   below  — a large NEGATIVE gap is the signature of a backtrack
            //            (displayed-math denominators) or a line-wrap reset,
            //            the two cases the word merge loop guards with
            //            `gap < -font_size` and `delta_x < -5 * font_size`.
            //            A one-sided upper bound admits every one of them.
            // A sub-em kerned seam — the case this whole path exists for — is
            // ~0.2 em, comfortably inside the band from either side.
            match fused.last_mut() {
                Some(prev)
                    if continues
                        && (word.bbox.x - (prev.bbox.x + prev.bbox.width)).abs()
                            < prev.avg_font_size.max(word.avg_font_size).max(1.0) * 0.5 =>
                {
                    prev.absorb(word)
                }
                _ => fused.push(word),
            }
        }
        Ok(fused
            .into_iter()
            .map(|w| crate::layout::TextSpan {
                provenance: None,
                artifact_type: None,
                text: w.text,
                bbox: w.bbox,
                font_name: w.dominant_font,
                font_size: w.avg_font_size,
                font_weight: if w.is_bold {
                    crate::layout::FontWeight::Bold
                } else {
                    crate::layout::FontWeight::Normal
                },
                is_italic: w.is_italic,
                is_monospace: false,
                color: crate::layout::Color::black(),
                mcid: w.mcid,
                mcid_scope: None,
                sequence: 0,
                split_boundary_before: false,
                offset_semantic: false,
                char_spacing: 0.0,
                word_spacing: 0.0,
                horizontal_scaling: 1.0,
                primary_detected: false,
                char_widths: vec![],
                char_x_offsets: Vec::new(),
                heading_level: None,
                rotation_degrees: 0.0,
                wmode: 0,
                text_rise: 0.0,
                rtl_draw_logical: false,
                rtl_keep_order: false,
                mirrored: false,
                page_rotation_applied: 0,
                is_invisible: false,
            })
            .collect())
    }

    /// Process paths from a Form XObject.
    ///
    /// This method recursively extracts paths from Form XObjects encountered via the `Do` operator.
    /// It handles:
    /// - XObject resolution from resources
    /// - Type checking (Form vs Image)
    /// - Stream decoding and operator parsing
    /// - Coordinate transformations via /Matrix
    /// - Graphics state isolation
    ///
    /// # Arguments
    ///
    /// * `name` - The XObject name from the `Do` operator
    /// * `extractor` - The path extractor to accumulate paths
    /// * `state_stack` - The graphics state stack for transformations
    fn process_form_xobject_paths(
        &self,
        name: &str,
        extractor: &mut crate::extractors::paths::PathExtractor,
        state_stack: &mut crate::extractors::paths::PathGraphicsStateStack,
    ) -> Result<()> {
        use crate::content::{parse_content_stream_paths_only, Matrix, Operator};
        use crate::elements::{LineCap, LineJoin};
        use crate::extractors::paths::FillRule;
        use crate::layout::Color;

        let xobject_ref =
            match extractor.resolve_xobject_ref(name, |ref_obj| self.load_object(ref_obj)) {
                Some(r) => r,
                None => return Ok(()),
            };

        // Cycle detection
        if !extractor.can_process_xobject(xobject_ref) {
            return Ok(());
        }
        extractor.push_xobject(xobject_ref);

        // Load XObject
        let xobject = match self.load_object(xobject_ref) {
            Ok(obj) => obj,
            Err(e) => {
                extractor.pop_xobject_failed();
                return Err(e);
            }
        };
        let xobject_dict = match xobject.as_dict() {
            Some(dict) => dict,
            None => {
                extractor.pop_xobject_failed();
                return Err(Error::ParseError {
                    offset: 0,
                    reason: "XObject is not a dictionary".to_string(),
                });
            }
        };

        // Check type - only process Form XObjects, skip Images
        match xobject_dict.get("Subtype") {
            Some(subtype_obj) => {
                if let Some(subtype_name) = subtype_obj.as_name() {
                    if subtype_name != "Form" {
                        extractor.pop_xobject();
                        return Ok(()); // Not a Form XObject, skip
                    }
                } else {
                    extractor.pop_xobject();
                    return Ok(());
                }
            }
            None => {
                extractor.pop_xobject();
                return Ok(());
            }
        }

        // Decode stream — reuse document-level cache shared with text extraction.
        let cached_stream = {
            self.xobject_stream_cache
                .lock_or_recover()
                .get(&xobject_ref)
                .cloned()
        };
        let stream_data = if let Some(cached) = cached_stream {
            cached.as_ref().clone()
        } else {
            match self.decode_stream_with_encryption(&xobject, xobject_ref) {
                Ok(data) => {
                    const MAX_STREAM_CACHE_BYTES: usize = 50 * 1024 * 1024;
                    let current = self.xobject_stream_cache_bytes.load(Ordering::Relaxed);
                    if current + data.len() <= MAX_STREAM_CACHE_BYTES {
                        self.xobject_stream_cache_bytes
                            .store(current + data.len(), Ordering::Relaxed);
                        self.xobject_stream_cache
                            .lock_or_recover()
                            .insert(xobject_ref, std::sync::Arc::new(data.clone()));
                    }
                    data
                }
                Err(e) => {
                    extractor.pop_xobject_failed();
                    return Err(e);
                }
            }
        };

        let operators = match parse_content_stream_paths_only(&stream_data) {
            Ok(ops) => ops,
            Err(e) => {
                extractor.pop_xobject_failed();
                return Err(e);
            }
        };

        // Get transformation matrix (default to identity)
        let matrix = if let Some(matrix_obj) = xobject_dict.get("Matrix") {
            if let Some(array) = matrix_obj.as_array() {
                if array.len() >= 6 {
                    let mut matrix = Matrix::identity();
                    let mut values = [0.0f32; 6];
                    let mut valid = true;

                    for (i, val) in array.iter().take(6).enumerate() {
                        let num = if let Some(f) = val.as_real() {
                            f as f32
                        } else if let Some(i_val) = val.as_integer() {
                            i_val as f32
                        } else {
                            valid = false;
                            break;
                        };
                        values[i] = num;
                    }

                    if valid {
                        matrix.a = values[0];
                        matrix.b = values[1];
                        matrix.c = values[2];
                        matrix.d = values[3];
                        matrix.e = values[4];
                        matrix.f = values[5];
                        matrix
                    } else {
                        Matrix::identity()
                    }
                } else {
                    Matrix::identity()
                }
            } else {
                Matrix::identity()
            }
        } else {
            Matrix::identity()
        };

        // Save graphics state
        state_stack.save();

        // Finalize any pending path before processing XObject to isolate state
        if extractor.has_current_path() {
            extractor.end_path();
        }

        // Apply XObject transformation to CTM
        // PDF spec ISO 32000-1:2008 §8.10.1: Form XObject Matrix concatenates as M × CTM
        let state = state_stack.current_mut();
        state.ctm = matrix.multiply(&state.ctm);
        extractor.set_ctm(state.ctm);

        // Switch resource scope to this Form XObject's own /Resources, if any.
        // Form XObjects with their own Resources define a fresh XObject name
        // scope (ISO 32000-1 §8.10.1). Looking up nested `Do` names against the
        // parent scope can pick up unrelated sibling forms with colliding
        // names, which turns sibling Form XObjects into a cross-recursive tree
        // (O(N!) traversals and unbounded path accumulation).
        let saved_scope = if let Some(xobj_resources) = xobject_dict.get("Resources") {
            let resolved = if let Some(res_ref) = xobj_resources.as_reference() {
                self.load_object(res_ref)
                    .unwrap_or_else(|_| xobj_resources.clone())
            } else {
                xobj_resources.clone()
            };
            Some(extractor.swap_resources(Some(resolved)))
        } else {
            None
        };

        // Remember the marked-content nesting depth on entry so we can drop
        // anything this XObject leaves unbalanced (see truncate below).
        let oc_base_depth = extractor.oc_layer_depth();

        // Process operators from the XObject
        for op in operators {
            match op {
                // Graphics state operators
                Operator::SaveState => {
                    state_stack.save();
                }
                Operator::RestoreState => {
                    state_stack.restore();
                    extractor.update_from_path_state(state_stack.current());
                }
                Operator::Cm { a, b, c, d, e, f } => {
                    let state = state_stack.current_mut();
                    let new_matrix = Matrix { a, b, c, d, e, f };
                    // PDF spec ISO 32000-1:2008 §8.3.4: cm concatenates as M_cm × CTM
                    state.ctm = new_matrix.multiply(&state.ctm);
                    extractor.set_ctm(state.ctm);
                }

                // Color and line style operators — must update both state_stack
                // and extractor so q/Q save/restore works correctly.
                Operator::SetStrokeRgb { r, g, b } => {
                    state_stack.current_mut().stroke_color_rgb = (r, g, b);
                    extractor.set_stroke_color(Color::new(r, g, b));
                }
                Operator::SetStrokeGray { gray } => {
                    state_stack.current_mut().stroke_color_rgb = (gray, gray, gray);
                    extractor.set_stroke_color(Color::new(gray, gray, gray));
                }
                Operator::SetStrokeCmyk { c, m, y, k } => {
                    let (r, g, b) = crate::color::cmyk_to_rgb(c, m, y, k);
                    state_stack.current_mut().stroke_color_rgb = (r, g, b);
                    extractor.set_stroke_color(Color::new(r, g, b));
                }
                Operator::SetFillRgb { r, g, b } => {
                    state_stack.current_mut().fill_color_rgb = (r, g, b);
                    extractor.set_fill_color(Color::new(r, g, b));
                }
                Operator::SetFillGray { gray } => {
                    state_stack.current_mut().fill_color_rgb = (gray, gray, gray);
                    extractor.set_fill_color(Color::new(gray, gray, gray));
                }
                Operator::SetFillCmyk { c, m, y, k } => {
                    let (r, g, b) = crate::color::cmyk_to_rgb(c, m, y, k);
                    state_stack.current_mut().fill_color_rgb = (r, g, b);
                    extractor.set_fill_color(Color::new(r, g, b));
                }
                Operator::SetLineWidth { width } => {
                    state_stack.current_mut().line_width = width;
                    extractor.set_line_width(width);
                }
                Operator::SetLineCap { cap_style } => {
                    state_stack.current_mut().line_cap = cap_style;
                    let cap = match cap_style {
                        1 => LineCap::Round,
                        2 => LineCap::Square,
                        _ => LineCap::Butt,
                    };
                    extractor.set_line_cap(cap);
                }
                Operator::SetLineJoin { join_style } => {
                    state_stack.current_mut().line_join = join_style;
                    let join = match join_style {
                        1 => LineJoin::Round,
                        2 => LineJoin::Bevel,
                        _ => LineJoin::Miter,
                    };
                    extractor.set_line_join(join);
                }

                // Path construction operators
                Operator::MoveTo { x, y } => extractor.move_to(x, y),
                Operator::LineTo { x, y } => extractor.line_to(x, y),
                Operator::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => {
                    extractor.curve_to(x1, y1, x2, y2, x3, y3);
                }
                Operator::CurveToV { x2, y2, x3, y3 } => {
                    extractor.curve_to_v(x2, y2, x3, y3);
                }
                Operator::CurveToY { x1, y1, x3, y3 } => {
                    extractor.curve_to_y(x1, y1, x3, y3);
                }
                Operator::Rectangle {
                    x,
                    y,
                    width,
                    height,
                } => {
                    extractor.rectangle(x, y, width, height);
                }
                Operator::ClosePath => extractor.close_path(),

                // Path painting operators
                Operator::Stroke => extractor.stroke(),
                Operator::Fill => extractor.fill(FillRule::NonZero),
                Operator::FillEvenOdd => extractor.fill(FillRule::EvenOdd),
                Operator::CloseFillStroke => extractor.close_fill_and_stroke(FillRule::NonZero),
                Operator::FillStroke => extractor.fill_and_stroke(FillRule::NonZero),
                Operator::FillStrokeEvenOdd => extractor.fill_and_stroke(FillRule::EvenOdd),
                Operator::CloseFillStrokeEvenOdd => {
                    extractor.close_fill_and_stroke(FillRule::EvenOdd);
                }
                Operator::EndPath => extractor.end_path(),

                // Clipping operators
                Operator::ClipNonZero => extractor.clip_non_zero(),
                Operator::ClipEvenOdd => extractor.clip_even_odd(),

                // Nested XObjects (recurse)
                Operator::Do { name: nested_name } => {
                    if let Err(e) =
                        self.process_form_xobject_paths(&nested_name, extractor, state_stack)
                    {
                        log::warn!("Failed to process nested XObject '{}': {}", nested_name, e);
                    }
                }

                // Marked content — same Optional Content Group ("layer")
                // tracking as the page-level loop, but `/OC` property
                // references resolve against *this* XObject's resource scope
                // (swapped in above), per §14.6.2 + §8.10.1. CAD exports that
                // reuse Form XObjects for repeated symbols (gridline labels,
                // callouts) carry their `/OC` markers and local `/Properties`
                // here rather than on the page.
                Operator::BeginMarkedContent { .. } => {
                    extractor.push_oc_layer(None);
                }
                Operator::BeginMarkedContentDict { tag, properties } => {
                    let layer = if tag == "OC" {
                        self.resolve_oc_layer_name(extractor.current_resources(), &properties)
                    } else {
                        None
                    };
                    extractor.push_oc_layer(layer);
                }
                Operator::EndMarkedContent => {
                    extractor.pop_oc_layer();
                }

                // Skip other operators
                _ => {}
            }
        }

        // Finalize any pending path to prevent state leakage
        if extractor.has_current_path() {
            extractor.end_path();
        }

        // Drop any marked-content entries this XObject left open so an
        // unbalanced `BDC` cannot leak its layer onto the caller's paths.
        extractor.truncate_oc_layers(oc_base_depth);

        // Restore the caller's resource scope before popping the cycle guard.
        if let Some(saved) = saved_scope {
            extractor.restore_resources(saved);
        }

        // Restore graphics state
        state_stack.restore();
        extractor.update_from_path_state(state_stack.current());

        // Pop from XObject processing stack
        extractor.pop_xobject();

        Ok(())
    }

    /// Get information about a page, including its dimensions.
    ///
    /// This is useful for rendering and layout calculations.
    pub fn get_page_info(&self, page_index: usize) -> Result<PageInfo> {
        let page = self.page(page_index)?;
        let page_dict = page.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "Page is not a dictionary".to_string(),
        })?;

        // Helper to extract f32 from Integer or Real
        fn obj_to_f32(obj: &Object) -> Option<f32> {
            match obj {
                Object::Integer(i) => Some(*i as f32),
                Object::Real(r) => Some(*r as f32),
                _ => None,
            }
        }

        // Get MediaBox (required, may be inherited).
        // PDF spec §7.3.10: any value may be a direct or indirect reference —
        // including each individual array element (pdf.js issue7872 stores
        // `/MediaBox [4 0 R 5 0 R 6 0 R 7 0 R]`). Resolve every element,
        // otherwise an unresolved Reference reads as None and silently
        // falls back to the Letter-size default instead of the true bounds.
        let media_box = page_dict
            .get("MediaBox")
            .map(|o| self.resolve_obj_ref(o))
            .as_ref()
            .and_then(|o| o.as_array().map(|a| a.to_owned()))
            .map(|arr| {
                let r: Vec<Object> = arr.iter().map(|o| self.resolve_obj_ref(o)).collect();
                let x0 = r.first().and_then(obj_to_f32).unwrap_or(0.0);
                let y0 = r.get(1).and_then(obj_to_f32).unwrap_or(0.0);
                let x1 = r.get(2).and_then(obj_to_f32).unwrap_or(612.0);
                let y1 = r.get(3).and_then(obj_to_f32).unwrap_or(792.0);
                crate::geometry::Rect::from_points(x0, y0, x1, y1)
            })
            .unwrap_or(crate::geometry::Rect::from_points(
                0.0, 0.0, 612.0, 792.0, // Letter size default
            ));

        // Get CropBox (optional, falls back to MediaBox).
        // PDF spec §7.3.10: any value may be a direct or indirect reference.
        let crop_box = page_dict
            .get("CropBox")
            .map(|o| self.resolve_obj_ref(o))
            .as_ref()
            .and_then(|o| o.as_array().map(|a| a.to_owned()))
            .map(|arr| {
                let r: Vec<Object> = arr.iter().map(|o| self.resolve_obj_ref(o)).collect();
                let x0 = r.first().and_then(obj_to_f32).unwrap_or(0.0);
                let y0 = r.get(1).and_then(obj_to_f32).unwrap_or(0.0);
                let x1 = r.get(2).and_then(obj_to_f32).unwrap_or(612.0);
                let y1 = r.get(3).and_then(obj_to_f32).unwrap_or(792.0);
                crate::geometry::Rect::from_points(x0, y0, x1, y1)
            });

        // Get rotation (optional, default 0).
        // PDF spec Section 7.3.10: Rotate may also be an indirect reference.
        // Some producers emit it as a real number (e.g. /Rotate 90.0), which
        // the lexer parses as Object::Real - accept both, mirroring
        // get_page_rotation's Integer/Real handling (~line 4171 above).
        let rotation = page_dict
            .get("Rotate")
            .map(|o| self.resolve_obj_ref(o))
            .as_ref()
            .and_then(|o| match o {
                Object::Integer(i) => Some(*i as i32),
                Object::Real(r) => Some(*r as i32),
                _ => None,
            })
            .unwrap_or(0);

        Ok(PageInfo {
            media_box,
            crop_box,
            rotation,
        })
    }

    /// Get the resources dictionary for a page.
    ///
    /// Resources contain fonts, images, patterns, and other objects
    /// used when rendering the page.
    pub fn get_page_resources(&self, page_index: usize) -> Result<Object> {
        let page = self.page(page_index)?;
        let page_dict = page.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "Page is not a dictionary".to_string(),
        })?;

        // Get Resources (required, may be inherited)
        let resources = page_dict
            .get("Resources")
            .cloned()
            .unwrap_or(Object::Dictionary(std::collections::HashMap::new()));

        // If it's a reference, resolve it
        if let Some(ref_val) = resources.as_reference() {
            self.load_object(ref_val)
        } else {
            Ok(resources)
        }
    }

    /// Resolve an object reference.
    ///
    /// This is useful when working with indirect object references
    /// in content streams or resource dictionaries.
    pub fn resolve_object(&self, obj: &Object) -> Result<Object> {
        if let Some(ref_val) = obj.as_reference() {
            self.load_object(ref_val)
        } else {
            Ok(obj.clone())
        }
    }

    pub(crate) fn program_cmap(
        &self,
        id: ObjectRef,
    ) -> Arc<std::sync::OnceLock<Option<crate::fonts::TrueTypeCMap>>> {
        let mut cache = self.program_cmaps.lock_or_recover();
        if let Some(existing) = cache.get(&id) {
            return Arc::clone(existing);
        }
        let map = Arc::new(std::sync::OnceLock::new());
        cache.insert(id, Arc::clone(&map));
        map
    }

    /// Look up a font from the per-document `font_cache`, parsing and inserting
    /// on a cache miss. Used by the page renderer so that `FontInfo::from_dict`
    /// (which decodes widths, CID maps, ToUnicode CMaps, and extracts embedded
    /// font bytes) is called at most once per PDF object reference, even when
    /// multiple pages share the same font resources.
    pub fn get_or_load_font_for_rendering(
        &self,
        font_obj: &Object,
    ) -> Result<Arc<crate::fonts::FontInfo>> {
        if let Some(font_ref) = font_obj.as_reference() {
            let cached = self.font_cache.lock_or_recover().get(&font_ref).cloned();
            if let Some(arc) = cached {
                return Ok(arc);
            }
        }
        let resolved = self.deref_object_for_inks(font_obj)?;
        let info = crate::fonts::FontInfo::from_dict(&resolved, self)?;
        let arc = Arc::new(info);
        if let Some(font_ref) = font_obj.as_reference() {
            self.font_cache
                .lock_or_recover()
                .insert(font_ref, Arc::clone(&arc));
        }
        Ok(arc)
    }

    /// Compute a cheap content-based font identity hash from a loaded font object.
    /// Uses only inline fields (no reference resolution / load_object calls) to keep
    /// the cost at ~200ns. Relies on BaseFont + Subtype + Encoding (when inline) to
    /// uniquely identify fonts within a document. For reference-only fields (ToUnicode,
    /// FontDescriptor, DescendantFonts), hashes their presence to avoid false positives
    /// between fonts with vs without these features.
    /// `font_identity_hash_cheap` of `font_ref`'s object, memoized (an object's
    /// content is fixed within a document).
    fn cached_font_identity_hash(&self, font_ref: ObjectRef) -> Option<u64> {
        if let Some(&h) = self.font_id_hash_cache.lock_or_recover().get(&font_ref) {
            return Some(h);
        }
        let font = self.load_object(font_ref).ok()?;
        let h = self.font_identity_hash_with_descendants(&font, font_ref);
        self.font_id_hash_cache
            .lock_or_recover()
            .insert(font_ref, h);
        Some(h)
    }

    /// Document-aware extension of `font_identity_hash_cheap` that folds the
    /// *content* of a font's document-specific streams — its `/ToUnicode` CMap
    /// and embedded font program(s) — plus the descendant CIDFont's width
    /// metrics (`/DW`, `/DW2`, `/W`, `/W2`) and stream-form `/CIDToGIDMap` into
    /// the identity hash.
    ///
    /// Why content, not just references: `font_identity_hash_cheap` folds only
    /// the *reference* (object id/gen) of `/ToUnicode`, and the global cache is
    /// skipped only for *canonical* subset fonts (`AAAAAA+`, six uppercase
    /// letters + `+`; see `is_subset_basefont`). A non-canonical subset tag
    /// such as `/CIDFont+F1` is therefore still shared cross-document, and
    /// PDFs emitted from a common template reuse the same `/ToUnicode` object
    /// number — so two genuinely different fonts that merely share a
    /// `/BaseFont` name produce an identical cheap hash. Keyed only by that
    /// hash, the cross-document global cache (Layer 6) served a later document
    /// the *earlier* font's parsed `FontInfo`, and its glyph→Unicode mapping
    /// came out as a constant-offset cipher or control/PUA junk (e.g.
    /// `SUMMARY` → `6800$5<`). Folding the `/ToUnicode` stream bytes — and the
    /// embedded `/FontFile{,2,3}` bytes — gives such fonts distinct keys so
    /// they can never collide regardless of subset-tag form or object reuse,
    /// while genuinely identical fonts still dedup. This completes the
    /// cross-document hardening from #595/#597/#598 (which folded the
    /// `/ToUnicode` *reference* and the `/Widths`, and excluded canonical
    /// `AAAAAA+` subsets), applied to the field that actually decodes text.
    ///
    /// Cost: a few extra `load_object` calls (the `/ToUnicode` stream, each
    /// descendant CIDFont, the `/FontDescriptor`s and their font programs) on
    /// the first encounter of a font per document; subsequent calls hit
    /// `font_id_hash_cache`, and the loads themselves are served from the
    /// object cache that `FontInfo::from_dict` populates anyway. Stream bytes
    /// are folded *raw* (still encoded) — see `fold_stream_bytes`.
    fn font_identity_hash_with_descendants(&self, font_obj: &Object, font_ref: ObjectRef) -> u64 {
        use std::hash::{Hash, Hasher};
        // Seed with the cheap inline hash so existing identity coverage is
        // preserved bit-for-bit when there are no streams/descendants to fold.
        let base = Self::font_identity_hash_cheap(font_obj);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        base.hash(&mut hasher);

        if let Some(d) = font_obj.as_dict() {
            // Modified by DocTwill: two fonts may share only if they agree in all
            // that `FontInfo::from_dict` reads. The glyphs of a Type 3 font are
            // drawings of its own, under a matrix of its own (§9.6.5).
            if d.get("Subtype").and_then(Object::as_name) == Some("Type3") {
                font_ref.hash(&mut hasher);
            }
            if let Some(name @ Object::Name(_)) = d.get("ToUnicode") {
                Self::hash_pdf_object_deterministic(name, &mut hasher);
            }

            // /ToUnicode stream BYTES — the decisive discriminator. The cheap
            // hash folds only this stream's reference; folding its content is
            // what stops same-named, differently-mapped fonts from colliding
            // across documents when the cheap key matches (#595).
            if let Some(to_unicode) = d.get("ToUnicode") {
                17u8.hash(&mut hasher);
                self.fold_stream_bytes(to_unicode, &mut hasher);
            }

            // /Encoding CONTENT for a referenced or inline encoding dictionary.
            // The cheap hash can only fold a constant marker for a
            // referenced/dict /Encoding (it does not resolve), so two simple
            // fonts that share a /BaseFont name but re-encode through DIFFERENT
            // /Differences arrays collide on the cheap key. That is common in
            // subsetted PDFs: several /BaseFont "Times-Roman" instances each
            // carry a per-instance, frequency-ordered /Encoding (code 1 -> first
            // glyph used, ...). With no /ToUnicode and no embedded program (a
            // non-embedded base font) NOTHING else distinguishes them, so the
            // per-document cache served the first font's parsed FontInfo for the
            // second, decoding its body text through the wrong /Differences - a
            // substitution-cipher scramble ("the" -> "bis"). Fold the resolved
            // base encoding name and the /Differences [code -> glyph name] pairs
            // so such fonts get distinct keys, while genuinely identical
            // encodings still dedup.
            if let Some(enc) = d.get("Encoding") {
                if let Some(enc_obj) = self.resolve_indirect_for_hash(enc) {
                    // Modified by DocTwill: a CMap of the font's own (§9.7.5.3).
                    if matches!(enc_obj, Object::Stream { .. }) {
                        Self::hash_pdf_object_deterministic(&enc_obj, &mut hasher);
                        self.fold_stream_bytes(enc, &mut hasher);
                    }
                    if let Some(enc_dict) = enc_obj.as_dict() {
                        20u8.hash(&mut hasher);
                        if let Some(base) = enc_dict.get("BaseEncoding") {
                            Self::hash_pdf_object_deterministic(base, &mut hasher);
                        }
                        if let Some(diffs) = enc_dict.get("Differences") {
                            if let Some(diffs_obj) = self.resolve_indirect_for_hash(diffs) {
                                if let Some(arr) = diffs_obj.as_array() {
                                    // For numbered Type 3 glyphs the actual procedures
                                    // and indirect widths determine which slots we
                                    // can read, even under identical /Differences.
                                    if d.get("Subtype").and_then(Object::as_name) == Some("Type3")
                                        && crate::fonts::font_dict::may_have_tex_slots(arr)
                                    {
                                        font_ref.hash(&mut hasher);
                                    }
                                    for item in arr {
                                        match item {
                                            Object::Integer(i) => i.hash(&mut hasher),
                                            Object::Name(n) => n.hash(&mut hasher),
                                            Object::Reference(r) => {
                                                r.id.hash(&mut hasher);
                                                r.gen.hash(&mut hasher);
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Modified by DocTwill: widths in an object of their own. Word writes
            // a font once for each section, with the same name and the same first
            // and last letter, and 0 for each letter that the section does not use.
            if let Some(widths @ Object::Reference(_)) = d.get("Widths") {
                22u8.hash(&mut hasher);
                if let Some(widths) = self.resolve_indirect_for_hash(widths) {
                    Self::hash_pdf_object_deterministic(&widths, &mut hasher);
                }
            }

            // Simple fonts (Type1/TrueType) carry their embedded program on the
            // top-level /FontDescriptor. Two subset fonts that share a
            // /BaseFont name but embed different glyph programs must not alias.
            if let Some(fd) = d.get("FontDescriptor") {
                if let Some(fd_obj) = self.resolve_indirect_for_hash(fd) {
                    self.fold_font_program(&fd_obj, 18, &mut hasher);
                    // Modified by DocTwill: the other entries that count.
                    let entries = fd_obj.as_dict();
                    for key in [
                        "FontName",
                        "FontWeight",
                        "Flags",
                        "StemV",
                        "Ascent",
                        "Descent",
                    ] {
                        let entry = entries.and_then(|entries| entries.get(key));
                        Self::hash_pdf_object_deterministic(
                            entry.unwrap_or(&Object::Null),
                            &mut hasher,
                        );
                    }
                }
            }

            // Modified by DocTwill: the array can be an object of its own.
            let descendants = d
                .get("DescendantFonts")
                .and_then(|fonts| self.resolve_indirect_for_hash(fonts));
            if let Some(Object::Array(arr)) = &descendants {
                // Domain separator for the descendant section.
                11u8.hash(&mut hasher);
                for item in arr {
                    Self::hash_pdf_object_deterministic(item, &mut hasher);
                    let resolved = match item {
                        Object::Reference(r) => self.load_object(*r).ok(),
                        Object::Dictionary(_) => Some(item.clone()),
                        _ => None,
                    };
                    let desc = match resolved {
                        Some(d) => d,
                        None => continue,
                    };
                    let dd = match desc.as_dict() {
                        Some(dd) => dd,
                        None => continue,
                    };

                    // /DW — default horizontal width on the CIDFont. Always
                    // int in well-formed PDFs; we accept Real defensively.
                    if let Some(dw) = dd.get("DW") {
                        12u8.hash(&mut hasher);
                        Self::hash_pdf_object_deterministic(dw, &mut hasher);
                    }
                    // /DW2 — default vertical metrics [v_y w1y]. Two-element
                    // numeric array per ISO 32000-1 §9.7.4.3.
                    if let Some(dw2) = dd.get("DW2") {
                        13u8.hash(&mut hasher);
                        Self::hash_pdf_object_deterministic(dw2, &mut hasher);
                    }
                    // /W — per-CID horizontal widths, may use form-a
                    // (c [w1 w2 …]) or form-b (c_first c_last w).
                    if let Some(w) = dd.get("W") {
                        14u8.hash(&mut hasher);
                        Self::hash_pdf_object_deterministic(w, &mut hasher);
                    }
                    // /W2 — per-CID vertical metrics, analogous to /W.
                    if let Some(w2) = dd.get("W2") {
                        15u8.hash(&mut hasher);
                        Self::hash_pdf_object_deterministic(w2, &mut hasher);
                    }
                    // /CIDSystemInfo — folded so otherwise-identical dicts
                    // targeting different registries don't collide.
                    if let Some(csi) = dd.get("CIDSystemInfo") {
                        16u8.hash(&mut hasher);
                        Self::hash_pdf_object_deterministic(csi, &mut hasher);
                    }
                    // Descendant /Subtype: CIDFontType0 (CFF) and CIDFontType2
                    // (TrueType) are not interchangeable even with identical
                    // name + metrics; the top-level Subtype is `Type0` for both.
                    if let Some(st) = dd.get("Subtype") {
                        19u8.hash(&mut hasher);
                        Self::hash_pdf_object_deterministic(st, &mut hasher);
                    }
                    // Embedded CIDFont program lives on the descendant's
                    // /FontDescriptor (/FontFile2 for TrueType, /FontFile3 for
                    // CFF). Folded under a distinct section so it cannot alias
                    // a simple font's top-level program.
                    if let Some(fd) = dd.get("FontDescriptor") {
                        if let Some(fd_obj) = self.resolve_indirect_for_hash(fd) {
                            self.fold_font_program(&fd_obj, 20, &mut hasher);
                        }
                    }
                    // Descendant /CIDToGIDMap: the *stream* form remaps
                    // CID→glyph (§9.7.4.3), so two otherwise-identical embedded
                    // CIDFontType2 fonts with different maps select different
                    // glyphs and must not alias. The `/Identity` name — and an
                    // absent entry, which defaults to Identity — fold nothing,
                    // so the common path's key is unchanged (and an explicit
                    // `/Identity` still dedups with an absent one).
                    if let Some(c2g) = dd.get("CIDToGIDMap") {
                        if !matches!(c2g, Object::Name(_)) {
                            21u8.hash(&mut hasher);
                            self.fold_stream_bytes(c2g, &mut hasher);
                        }
                    }
                }
            }
        }

        hasher.finish()
    }

    /// Resolve a single level of indirection for hashing: returns the
    /// referenced object, the object itself when already inline, or `None`
    /// when a reference cannot be loaded (cycle/missing). Used only to reach a
    /// `/FontDescriptor` dict — it never re-enters the font dict, so it cannot
    /// loop.
    fn resolve_indirect_for_hash(&self, obj: &Object) -> Option<Object> {
        match obj {
            Object::Reference(r) => self.load_object(*r).ok(),
            other => Some(other.clone()),
        }
    }

    /// Fold the *raw* bytes of a (possibly indirectly-referenced) stream into
    /// the hash. Folds nothing when the object is absent, unreadable, or not a
    /// stream.
    ///
    /// Raw — still-encoded — bytes are deliberate. They are a sufficient
    /// discriminator: different decoded content yields different encoded bytes
    /// under any deterministic filter, so this never produces a *false* dedup
    /// (two different fonts sharing a key). It avoids inflating large font
    /// programs on the cache-key path. The only cost is a *missed* dedup when
    /// the same logical content is stored under two different filters
    /// (e.g. raw vs. FlateDecode) — harmless, and not a pattern a single
    /// producer emits within a corpus.
    fn fold_stream_bytes<H: std::hash::Hasher>(&self, obj: &Object, hasher: &mut H) {
        use std::hash::Hash;
        let owned;
        let stream: &Object = match obj {
            Object::Stream { .. } => obj,
            Object::Reference(r) => match self.load_object(*r) {
                Ok(o) => {
                    owned = o;
                    &owned
                }
                Err(_) => return,
            },
            _ => return,
        };
        if let Object::Stream { data, .. } = stream {
            (data.len() as u64).hash(hasher);
            data.as_ref().hash(hasher);
        }
    }

    /// Fold any embedded font program (`/FontFile`, `/FontFile2`,
    /// `/FontFile3`) reachable from a `/FontDescriptor` dict into the hash,
    /// namespaced by `section` so a simple font's program and a descendant
    /// CIDFont's program cannot alias each other.
    fn fold_font_program<H: std::hash::Hasher>(
        &self,
        descriptor: &Object,
        section: u8,
        hasher: &mut H,
    ) {
        use std::hash::Hash;
        let dict = match descriptor.as_dict() {
            Some(d) => d,
            None => return,
        };
        for (variant, key) in ["FontFile", "FontFile2", "FontFile3"].iter().enumerate() {
            if let Some(ff) = dict.get(*key) {
                section.hash(hasher);
                (variant as u8).hash(hasher);
                self.fold_stream_bytes(ff, hasher);
            }
        }
    }

    /// Hash a PDF `Object` deterministically. Used by the descendant-aware
    /// font identity hash to fold raw width-array content into the key.
    ///
    /// Cycles are not possible for /W, /W2, /DW2 or /CIDSystemInfo content
    /// in any conformant PDF: these are pure data subtrees (numbers,
    /// arrays of numbers, occasional name/integer dicts), never indirect
    /// references back to a font dict. We still avoid recursing into
    /// streams (whose data we deliberately exclude from the cheap hash)
    /// and into unresolved references (we hash the ref's id/gen, not the
    /// pointed-to bytes — the per-font cache key already covers the
    /// referenced descendant CIDFont).
    fn hash_pdf_object_deterministic<H: std::hash::Hasher>(obj: &Object, hasher: &mut H) {
        use std::hash::Hash;
        match obj {
            Object::Null => 0u8.hash(hasher),
            Object::Boolean(b) => {
                1u8.hash(hasher);
                b.hash(hasher);
            }
            Object::Integer(i) => {
                2u8.hash(hasher);
                i.hash(hasher);
            }
            // Bit-pattern hash so two equal values hash identically without
            // tripping over f64's missing `Hash` impl. NaN is not produced
            // by PDF parsers from numeric tokens.
            Object::Real(r) => {
                3u8.hash(hasher);
                r.to_bits().hash(hasher);
            }
            Object::String(s) => {
                4u8.hash(hasher);
                s.hash(hasher);
            }
            Object::Name(n) => {
                5u8.hash(hasher);
                n.hash(hasher);
            }
            Object::Array(arr) => {
                6u8.hash(hasher);
                (arr.len() as u64).hash(hasher);
                for item in arr {
                    Self::hash_pdf_object_deterministic(item, hasher);
                }
            }
            Object::Dictionary(d) => {
                7u8.hash(hasher);
                // Sort keys for deterministic ordering — HashMap iteration
                // is randomized per process.
                let mut keys: Vec<&str> = d.keys().map(|k| k.as_str()).collect();
                keys.sort_unstable();
                (keys.len() as u64).hash(hasher);
                for k in keys {
                    k.hash(hasher);
                    if let Some(v) = d.get(k) {
                        Self::hash_pdf_object_deterministic(v, hasher);
                    }
                }
            }
            Object::Reference(r) => {
                8u8.hash(hasher);
                r.id.hash(hasher);
                r.gen.hash(hasher);
            }
            // Streams: dict shape only; we do not pull stream data into
            // the font identity hash (kept consistent with the cheap path).
            Object::Stream { dict, .. } => {
                9u8.hash(hasher);
                let mut keys: Vec<&str> = dict.keys().map(|k| k.as_str()).collect();
                keys.sort_unstable();
                (keys.len() as u64).hash(hasher);
                for k in keys {
                    k.hash(hasher);
                    if let Some(v) = dict.get(k) {
                        Self::hash_pdf_object_deterministic(v, hasher);
                    }
                }
            }
        }
    }

    fn font_identity_hash_cheap(font_obj: &Object) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();

        if let Some(d) = font_obj.as_dict() {
            // BaseFont: primary identity — unique per font within a document
            if let Some(Object::Name(n)) = d.get("BaseFont") {
                1u8.hash(&mut hasher);
                n.hash(&mut hasher);
            }
            // Subtype: Type1, TrueType, Type0, CIDFontType0, CIDFontType2
            if let Some(Object::Name(n)) = d.get("Subtype") {
                2u8.hash(&mut hasher);
                n.hash(&mut hasher);
            }
            // Encoding: hash inline name or presence of reference
            if let Some(enc) = d.get("Encoding") {
                3u8.hash(&mut hasher);
                match enc {
                    Object::Name(n) => n.hash(&mut hasher),
                    Object::Reference(_) => b"enc_ref".hash(&mut hasher),
                    Object::Dictionary(_) => b"enc_dict".hash(&mut hasher),
                    _ => {}
                }
            }
            // ToUnicode: hash content via reference or inline presence
            if let Some(to_unicode) = d.get("ToUnicode") {
                4u8.hash(&mut hasher);
                if let Some(r) = to_unicode.as_reference() {
                    r.id.hash(&mut hasher);
                    r.gen.hash(&mut hasher);
                }
            }
            // FontDescriptor: hash presence
            if d.get("FontDescriptor").is_some() {
                5u8.hash(&mut hasher);
            }
            // DescendantFonts: hash references for Type0 fonts
            if let Some(Object::Array(arr)) = d.get("DescendantFonts") {
                6u8.hash(&mut hasher);
                for item in arr {
                    if let Some(r) = item.as_reference() {
                        r.id.hash(&mut hasher);
                        r.gen.hash(&mut hasher);
                    }
                }
            }
            // #598: width metrics. Two non-subset fonts can share
            // BaseFont + Subtype + Encoding yet ship different glyph widths —
            // Standard-14 fonts may carry producer-specific /Widths overrides
            // (§9.6.2.2), and differently-optimized embeds of the same named
            // font diverge similarly. Without folding widths into the key,
            // such fonts collide on the cross-document cache and the second
            // document gets the first's advances. We hash the simple-font
            // char range + width table and the Type0 default width. Only
            // values present inline on this dict are reachable (this is a pure
            // function over the font object); a referenced /Widths and the
            // descendant CIDFont /W array are folded in by
            // `font_identity_hash_with_descendants`.
            if let Some(Object::Integer(first_char)) = d.get("FirstChar") {
                7u8.hash(&mut hasher);
                first_char.hash(&mut hasher);
            }
            if let Some(Object::Integer(last_char)) = d.get("LastChar") {
                8u8.hash(&mut hasher);
                last_char.hash(&mut hasher);
            }
            if let Some(Object::Array(widths)) = d.get("Widths") {
                9u8.hash(&mut hasher);
                (widths.len() as u64).hash(&mut hasher);
                for w in widths {
                    match w {
                        Object::Integer(i) => i.hash(&mut hasher),
                        // Bit-pattern hash so equal widths hash equally
                        // (these are glyph advances, never NaN in practice).
                        Object::Real(r) => r.to_bits().hash(&mut hasher),
                        _ => 0u8.hash(&mut hasher),
                    }
                }
            }
            // Type0 default width, when present inline on the font dict.
            if let Some(Object::Integer(dw)) = d.get("DW") {
                10u8.hash(&mut hasher);
                dw.hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    /// Whether a font dictionary describes a font that is *document-local* and
    /// therefore must never be served from / inserted into the cross-document
    /// global font cache (Layer 6), even if its cheap identity hash collides
    /// with a font in another document.
    ///
    /// Type 3 fonts (PDF 32000-1 §9.6.5) define their glyphs as streams of PDF
    /// graphics operators in a `/CharProcs` dictionary whose procedures
    /// reference the *owning document's* resources (XObjects, ColorSpaces,
    /// ExtGState, …). Two Type 3 fonts from different documents that happen to
    /// share `/Name` + `/Encoding` shape are NOT interchangeable: serving one
    /// document's parsed `FontInfo` for the other yields wrong glyphs. Such
    /// fonts carry no subset prefix, so the cheap hash cannot distinguish them
    /// — this predicate gates them out of the global cache instead (#597).
    fn font_is_document_local(font_obj: &Object) -> bool {
        let dict = match font_obj.as_dict() {
            Some(d) => d,
            None => return false,
        };

        // Type 3 fonts reference this document's resources via their CharProcs,
        // so a cached FontInfo cannot cross PdfDocument boundaries.
        if dict.get("Subtype").and_then(|s| s.as_name()) == Some("Type3") {
            return true;
        }

        // Subset fonts carry a document-specific glyph subset and ToUnicode
        // CMap, so they are unsafe to share across documents even when the
        // BaseFont name collides. A subset BaseFont is tagged with exactly six
        // uppercase letters and a '+' per ISO 32000-1:2008 §9.6.4
        // (e.g. `AAAAAA+ArialUnicodeMS`).
        match dict.get("BaseFont").and_then(|b| b.as_name()) {
            Some(base_font) => Self::is_subset_basefont(base_font),
            // A non-Type3 font is required by the spec to carry /BaseFont; if it
            // is absent we cannot prove the font is shareable, so fail safe and
            // treat it as document-local rather than risk poisoning the cache.
            None => true,
        }
    }

    /// Detect a PDF subset-font tag on a `/BaseFont` name: exactly six uppercase
    /// ASCII letters followed by `+`, per ISO 32000-1:2008 §9.6.4 (e.g.
    /// `AAAAAA+ArialUnicodeMS`). `is_ascii_uppercase` is precisely A–Z, so
    /// multibyte (CJK) names never satisfy the test and are treated as full
    /// fonts — correct, since subset tags are by definition ASCII A–Z.
    fn is_subset_basefont(base_font: &str) -> bool {
        let bytes = base_font.as_bytes();
        bytes.len() > 7 && bytes[6] == b'+' && bytes[..6].iter().all(|b| b.is_ascii_uppercase())
    }

    /// Load fonts from a Resources dictionary into the extractor.
    pub(crate) fn load_fonts(
        &self,
        resources: &Object,
        extractor: &mut crate::extractors::TextExtractor<'_>,
    ) -> Result<()> {
        use crate::fonts::FontInfo;

        // Resources can be a reference or a dictionary
        let resources_obj = if let Some(res_ref) = resources.as_reference() {
            &self.load_object(res_ref)?
        } else {
            resources
        };

        let resources_dict = match resources_obj.as_dict() {
            Some(d) => d,
            None => {
                log::warn!(
                    "Resources is not a dictionary (type: {}), treating as empty",
                    resources_obj.type_name()
                );
                return Ok(());
            }
        };

        // Get Font dictionary if present
        if let Some(font_obj) = resources_dict.get("Font") {
            // Font can be a reference or direct dictionary - need to dereference
            let font_dict_ref = font_obj.as_reference();
            let font_dict_obj = if let Some(font_ref) = font_dict_ref {
                &self.load_object(font_ref)?
            } else {
                font_obj
            };

            // Layer 2: Check font set cache for the /Font dictionary.
            // Pages sharing the same /Font dict skip the entire per-font loop.
            if let Some(font_dict_ref) = font_dict_ref {
                let cached_set_opt = self
                    .font_set_cache
                    .lock_or_recover()
                    .get(&font_dict_ref)
                    .cloned();
                if let Some(cached_set) = cached_set_opt {
                    for (name, font_arc) in &cached_set {
                        extractor.add_font_shared(name.clone(), Arc::clone(font_arc));
                    }
                    return Ok(());
                }
            }

            if let Some(font_dict) = font_dict_obj.as_dict() {
                // Compute font fingerprint from (name → ObjectRef) pairs.
                // Hash the MAPPING between font names and their object refs,
                // not just the sets separately. This prevents false cache hits
                // when two font dicts have the same set of refs and names but
                // different name-to-ref assignments.
                let fingerprint = {
                    use std::hash::{Hash, Hasher};
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    let mut name_ref_pairs: Vec<(&str, Option<ObjectRef>)> = font_dict
                        .iter()
                        .map(|(name, fo)| (name.as_str(), fo.as_reference()))
                        .collect();
                    name_ref_pairs.sort_by(|a, b| a.0.cmp(b.0));
                    for (name, obj_ref) in &name_ref_pairs {
                        name.hash(&mut hasher);
                        if let Some(r) = obj_ref {
                            r.id.hash(&mut hasher);
                            r.gen.hash(&mut hasher);
                        }
                    }
                    hasher.finish()
                };

                // A direct font has no ObjectRef. Two distinct inline fonts
                // under the same name would otherwise match both set caches.
                let all_indirect = font_dict.values().all(|f| f.as_reference().is_some());
                let cached_fingerprint_opt = if all_indirect {
                    self.font_fingerprint_cache
                        .lock_or_recover()
                        .get(&fingerprint)
                        .cloned()
                } else {
                    None
                };
                if let Some(cached_set) = cached_fingerprint_opt {
                    for (name, font_arc) in &cached_set {
                        extractor.add_font_shared(name.clone(), Arc::clone(font_arc));
                    }
                    return Ok(());
                }

                // Layer 4: equivalent sets with different object references.
                // Verify every font's identity before using this cache.
                let name_hash = {
                    use std::hash::{Hash, Hasher};
                    let mut font_names: Vec<&str> = font_dict.keys().map(|k| k.as_str()).collect();
                    font_names.sort();
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    font_names.hash(&mut hasher);
                    hasher.finish()
                };

                let cached_name_set = if all_indirect {
                    self.font_name_set_cache
                        .lock_or_recover()
                        .get(&name_hash)
                        .cloned()
                } else {
                    None
                };
                // Sort font entries by name for deterministic processing order.
                // HashMap iteration order is randomized per-process, which causes
                // non-deterministic text extraction when font CMap sharing depends
                // on the order fonts are loaded.
                let mut sorted_font_entries: Vec<(&String, &Object)> = font_dict.iter().collect();
                sorted_font_entries.sort_by_key(|(name, _)| name.as_str());

                if let Some((cached_set, check_hash)) = cached_name_set {
                    // Verify the cached font set by computing a combined identity hash
                    // over ALL reference fonts in the current Resources dict (sorted by
                    // name). This prevents false cache hits when pages reuse the same
                    // font key names but embed different per-page subsets — a single-font
                    // spot-check is insufficient because it only guards one entry
                    // lets differing sibling fonts (F2, F3 …) slip through unchecked.
                    // Fixes the regression described in issue #408.
                    let current_combined = {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        for (name, font_obj) in &sorted_font_entries {
                            if let Some(font_ref) = font_obj.as_reference() {
                                if let Some(fh) = self.cached_font_identity_hash(font_ref) {
                                    name.as_str().hash(&mut h);
                                    fh.hash(&mut h);
                                }
                            }
                        }
                        h.finish()
                    };
                    if current_combined == check_hash {
                        for (name, font_arc) in cached_set.iter() {
                            extractor.add_font_shared(name.clone(), Arc::clone(font_arc));
                        }
                        return Ok(());
                    }
                    // Hash mismatch: fonts differ — fall through to full load.
                }

                let mut all_from_cache = true;

                for (name, font_obj) in &sorted_font_entries {
                    // If font is a reference, check per-font cache first
                    if let Some(font_ref) = font_obj.as_reference() {
                        let cached_font =
                            || self.font_cache.lock_or_recover().get(&font_ref).cloned();
                        if let Some(cached) = cached_font() {
                            extractor.add_font_shared((*name).clone(), cached);
                            continue;
                        }
                        all_from_cache = false;
                        let _turn = self.font_turns.take(font_ref);
                        if let Some(cached) = cached_font() {
                            extractor.add_font_shared((*name).clone(), cached);
                            continue;
                        }
                        let font = self.load_object(font_ref)?;

                        // Compute identity hash. For Type0 fonts this also
                        // resolves the descendant CIDFont and folds its
                        // /DW, /DW2, /W, /W2 into the key — otherwise two
                        // Type0 fonts whose top-level dicts have identical
                        // inline shape but whose CIDFonts ship different
                        // horizontal or vertical metrics would collide on
                        // the Layer 5/6 caches.
                        let id_hash = self.font_identity_hash_with_descendants(&font, font_ref);

                        // Type 3 fonts and subset fonts must not cross
                        // PdfDocument boundaries via the global cache — their
                        // glyph procs / glyph-subset + ToUnicode mappings are
                        // document-specific. The per-document Layer 4/5 caches
                        // below stay safe to use.
                        let is_document_local = Self::font_is_document_local(&font);

                        // Layer 5: Per-font identity cache — skip from_dict when a
                        // structurally identical font was already parsed elsewhere.
                        let cached_identity_opt = self
                            .font_identity_cache
                            .lock_or_recover()
                            .get(&id_hash)
                            .cloned();
                        if let Some(cached) = cached_identity_opt {
                            self.font_cache
                                .lock_or_recover()
                                .insert(font_ref, Arc::clone(&cached));
                            extractor.add_font_shared((*name).clone(), cached);
                            continue;
                        }

                        // Layer 6: Global cross-document font cache — reuse fonts
                        // parsed by previous PdfDocument instances in this process.
                        // Skipped entirely for document-local fonts (#597).
                        if !is_document_local {
                            if let Some(cached) =
                                crate::fonts::global_cache::global_font_cache_get(id_hash)
                            {
                                self.font_identity_cache
                                    .lock_or_recover()
                                    .insert(id_hash, Arc::clone(&cached));
                                self.font_cache
                                    .lock_or_recover()
                                    .insert(font_ref, Arc::clone(&cached));
                                extractor.add_font_shared((*name).clone(), cached);
                                continue;
                            }
                        }

                        match FontInfo::from_dict(&font, self) {
                            Ok(font_info) => {
                                let arc = Arc::new(font_info);
                                // Populate the document-level caches always; the
                                // global cross-document cache only for fonts that
                                // are safe to share across documents (#597).
                                if !is_document_local {
                                    crate::fonts::global_cache::global_font_cache_insert(
                                        id_hash,
                                        Arc::clone(&arc),
                                    );
                                }
                                self.font_identity_cache
                                    .lock_or_recover()
                                    .insert(id_hash, Arc::clone(&arc));
                                self.font_cache
                                    .lock_or_recover()
                                    .insert(font_ref, Arc::clone(&arc));
                                extractor.add_font_shared((*name).clone(), arc);
                            }
                            Err(e) => {
                                log::error!(
                                    "Failed to load font '{}': {}. Text using this font will use fallback encoding.",
                                    name,
                                    e
                                );
                                continue;
                            }
                        }
                    } else {
                        // Direct font object — parse without caching (no stable key)
                        all_from_cache = false;
                        let font = *font_obj;
                        match FontInfo::from_dict(font, self) {
                            Ok(font_info) => {
                                extractor.add_font((*name).clone(), font_info);
                            }
                            Err(e) => {
                                log::error!(
                                    "Failed to load font '{}': {}. Text using this font will use fallback encoding.",
                                    name,
                                    e
                                );
                                continue;
                            }
                        }
                    }
                }

                // Cache exactly this dictionary's bindings, including names
                // which shadow a caller's font.
                let mut font_set = extractor.get_font_set();
                font_set.retain(|(name, _)| font_dict.contains_key(name));
                if let Some(fdr) = font_dict_ref {
                    self.font_set_cache
                        .lock_or_recover()
                        .insert(fdr, font_set.clone());
                }
                if !all_indirect {
                    return Ok(());
                }
                self.font_fingerprint_cache
                    .lock_or_recover()
                    .insert(fingerprint, font_set.clone());

                if !all_from_cache {
                    let combined_check_hash = {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        for (name, font_obj) in &sorted_font_entries {
                            if let Some(font_ref) = font_obj.as_reference() {
                                if let Some(fh) = self.cached_font_identity_hash(font_ref) {
                                    name.as_str().hash(&mut h);
                                    fh.hash(&mut h);
                                }
                            }
                        }
                        h.finish()
                    };
                    self.font_name_set_cache
                        .lock_or_recover()
                        .insert(name_hash, (Arc::new(font_set), combined_check_hash));
                }

                return Ok(());
            }
        }

        Ok(())
    }

    /// Add the header of a tagged table to a later part whose page prints it
    /// again. See `Table::repeat_header`.
    fn repeat_table_header(
        &self,
        page_index: usize,
        tagged: &crate::structure::table_extractor::Tagged,
        table: &mut crate::structure::Table,
        spans: &[TextSpan],
    ) {
        use crate::structure::table_extractor::MAX_HEADER;
        let head = |table: &crate::structure::Table| -> Vec<_> {
            table.rows.iter().take(MAX_HEADER).cloned().collect()
        };
        let page = page_index as u32;
        if page == tagged.first_page && page < tagged.last_page {
            self.table_heads
                .lock_or_recover()
                .insert(tagged.id, head(table));
        } else if page > tagged.first_page
            && (spans.iter()).any(|s| s.mcid.is_none() || s.artifact_type.is_some())
        {
            let known = self.table_heads.lock_or_recover().get(&tagged.id).cloned();
            let first = known.unwrap_or_else(|| {
                // The page before was not read, as with a range of pages.
                let found = self.extract_spans(tagged.first_page as usize).ok();
                let found = found.and_then(|spans| {
                    crate::structure::extract_table_from_spans_on_page(
                        tagged.elem,
                        &spans,
                        Some(tagged.first_page),
                    )
                    .ok()
                });
                let first = found.as_ref().map(head).unwrap_or_default();
                self.table_heads
                    .lock_or_recover()
                    .insert(tagged.id, first.clone());
                first
            });
            table.repeat_header(&first, spans);
        }
    }

    /// Extract tables from a page using structure tree and spatial detection.
    ///
    /// Tries two strategies in order:
    /// 1. **Structure tree** (tagged PDFs): Finds Table elements in the structure
    ///    tree and extracts cell content via MCID matching.
    /// 2. **Spatial detection** (untagged PDFs): Uses X/Y coordinate clustering
    ///    to detect grid-aligned text as tables.
    ///
    /// Returns early with structure tree tables if found (high confidence).
    fn extract_page_tables(
        &self,
        page_index: usize,
        spans: &[TextSpan],
        options: &crate::converters::ConversionOptions,
        text_fallback: bool,
        rules: Option<Vec<crate::elements::PathContent>>,
    ) -> Vec<crate::structure::Table> {
        // Strategy 1: Structure tree (tagged PDFs)
        let struct_tree_opt = {
            let cached = self.structure_tree_cache.lock_or_recover().clone();
            match cached {
                Some(tree) => tree,
                None => {
                    let is_marked = self.mark_info().map(|m| m.marked).unwrap_or(false);
                    let has_struct_tree_root = !is_marked
                        && self
                            .catalog()
                            .ok()
                            .and_then(|cat| cat.as_dict().map(|d| d.contains_key("StructTreeRoot")))
                            .unwrap_or(false);
                    let tree = if is_marked || has_struct_tree_root {
                        self.structure_tree().ok().flatten().map(Arc::new)
                    } else {
                        None
                    };
                    *self.structure_tree_cache.lock_or_recover() = Some(tree.clone());
                    tree
                }
            }
        };
        if let Some(ref struct_tree) = struct_tree_opt {
            let index = self
                .table_elements_cache
                .get_or_init(|| crate::structure::table_extractor::TableIndex::new(struct_tree));
            let table_elems = index.on_page(struct_tree, page_index as u32);
            if !table_elems.is_empty() {
                let mut tables = Vec::new();
                for tagged in table_elems {
                    match crate::structure::extract_table_from_spans_on_page(
                        tagged.elem,
                        spans,
                        Some(page_index as u32),
                    ) {
                        // A table of one column is a frame around text.
                        Ok(mut table) if !table.is_empty() && table.col_count > 1 => {
                            // Compute bbox from spans matching the table's MCIDs
                            if table.bbox.is_none() {
                                let all_mcids: HashSet<u32> = table
                                    .rows
                                    .iter()
                                    .flat_map(|r| {
                                        r.cells.iter().flat_map(|c| c.mcids.iter().copied())
                                    })
                                    .collect();
                                if !all_mcids.is_empty() {
                                    let mut min_x = f32::INFINITY;
                                    let mut min_y = f32::INFINITY;
                                    let mut max_x = f32::NEG_INFINITY;
                                    let mut max_y = f32::NEG_INFINITY;
                                    for span in spans {
                                        if let Some(mcid) = span.mcid {
                                            if all_mcids.contains(&mcid) {
                                                min_x = min_x.min(span.bbox.x);
                                                min_y = min_y.min(span.bbox.y);
                                                max_x = max_x.max(span.bbox.x + span.bbox.width);
                                                max_y = max_y.max(span.bbox.y + span.bbox.height);
                                            }
                                        }
                                    }
                                    if min_x < max_x && min_y < max_y {
                                        table.bbox = Some(crate::geometry::Rect::new(
                                            min_x,
                                            min_y,
                                            max_x - min_x,
                                            max_y - min_y,
                                        ));
                                    }
                                }
                            }
                            self.repeat_table_header(page_index, &tagged, &mut table, spans);
                            tables.push(table);
                        }
                        _ => {}
                    }
                }
                if !tables.is_empty() {
                    log::debug!(
                        "Found {} table(s) via structure tree for page {}",
                        tables.len(),
                        page_index
                    );
                    let shapes: Vec<_> = tables.iter().filter_map(|t| t.shape()).collect();
                    if !shapes.is_empty() {
                        self.table_shapes
                            .lock_or_recover()
                            .insert(page_index, shapes);
                    }
                    return tables;
                }
            }
        }

        // Spatial tables require text. A tagged empty grid, if one
        // exists, was handled above. A region filter can hide text
        // still used by the unfiltered word reader, so keep that path.
        if spans.is_empty()
            && options.include_region.is_none()
            && options.exclude_regions.is_empty()
        {
            return Vec::new();
        }

        // Strategy 2: Hybrid spatial detection (v0.3.14)
        let mut config = options.table_detection_config.clone().unwrap_or_default();
        // Honour the caller's text_fallback choice regardless of the default
        // on `TableDetectionConfig` — `extract_text` / `to_plain_text` pass
        // `text_fallback=false` to opt out of text-only spatial fallback even
        // though the type-level default is `true`.
        config.text_fallback = text_fallback;

        // Extract vector paths (lines/rects) for visual detection, if the
        // caller does not have them.
        //
        // Filter to table-relevant paths. Chart/plot pages often carry
        // hundreds of curves and fills that `extract_edges` ignores anyway —
        // passing them through the full detection pipeline wastes O(n²) time.
        //
        // Use the same predicate the public `extract_tables` uses. The looser
        // `is_horizontal_line || is_vertical_line || is_rectangle` test here
        // accepted any small filled box as ruling, so a figure's artwork could
        // seed a table on a page that has none: the arrowhead slabs of a TikZ
        // axis — 4.5 x 2.5 pt, filled *and* stroked — fabricated a 2x4 table
        // over a sub-figure caption row, and the caption was then emitted twice,
        // once by the table and once by the flow.
        //
        // `is_table_primitive` encodes the elongation and thinness a ruling
        // has and a slab does not, so it rejects the artwork while keeping
        // every real rule. The two paths agreed on nothing before this: the
        // same page yields a table through this filter and none through
        // `extract_tables`.
        let table_paths = rules.unwrap_or_else(|| {
            let mut paths = self.extract_paths(page_index).unwrap_or_default();
            paths.retain(|p| p.is_table_primitive());
            paths
        });

        // A page with thousands of line/rect paths is a drawing or chart, not a
        // ruled table; skip the O(E²) collinear-join + intersection sweep. Real
        // ruled tables have at most a few hundred edges. (Tagged tables already
        // returned above via the structure tree.)
        const MAX_TABLE_EDGES: usize = 1500;
        if table_paths.len() > MAX_TABLE_EDGES {
            log::debug!(
                "Page {} has {} line/rect paths (> {}) — skipping spatial table sweep",
                page_index,
                table_paths.len(),
                MAX_TABLE_EDGES
            );
            return Vec::new();
        }

        if table_paths.is_empty() {
            use crate::structure::spatial_table_detector::TableStrategy;
            let is_text_only = matches!(
                (config.horizontal_strategy, config.vertical_strategy),
                (TableStrategy::Text, TableStrategy::Text)
            );
            if !is_text_only && !config.text_fallback {
                return Vec::new();
            }
            if !is_text_only && config.text_fallback {
                log::debug!(
                    "No ruling lines on page {} — using text-only spatial fallback (issue #486)",
                    page_index
                );
            }
        }
        let paths = table_paths;

        let word_spans = self
            .extract_table_word_spans(page_index)
            .unwrap_or_default();

        // Fall back to raw spans if word extraction failed
        let level: Vec<TextSpan>;
        let input_spans = if !word_spans.is_empty() {
            &word_spans
        } else {
            level = spans.iter().filter(|s| !s.is_turned()).cloned().collect();
            &level
        };

        // Decline spatial detection on a predominantly-RTL page that has no
        // grid to bound it. Arabic and Hebrew align horizontally in patterns
        // the column clustering reads as columns, and with too little ruling
        // there is nothing to contradict it.
        //
        // This has to be decided BEFORE detection runs. The guard further down
        // only ever reached the *retry*: by the time it was consulted this call
        // had already produced a table, and `return tables` handed it straight
        // back. An Urdu verse page with 25 words — eleven of them zero-width
        // diacritics at aligned x positions — became a 6x4 table that way, and
        // its runs were then emitted twice, once as the table and once as a
        // paragraph.
        //
        // Bounding one cell takes two rules on each axis, so fewer than four
        // primitives cannot describe a grid however they are arranged. A
        // genuinely ruled RTL table clears that easily and is unaffected.
        const MIN_PRIMITIVES_FOR_A_GRID: usize = 4;
        if config.text_fallback && paths.len() < MIN_PRIMITIVES_FOR_A_GRID {
            let rtl = spans
                .iter()
                .filter(|s| crate::text::bidi::looks_rtl(&s.text))
                .count() as f32
                / spans.len().max(1) as f32;
            if rtl > 0.30 {
                log::debug!(
                    "Declining spatial table detection on page {} — {:.0}% RTL spans and                      only {} table primitives",
                    page_index,
                    rtl * 100.0,
                    paths.len()
                );
                return Vec::new();
            }
        }

        let raw_tables = crate::structure::spatial_table_detector::detect_tables_with_lines(
            input_spans,
            &paths,
            &config,
        );

        // Issue 484/486/487: when a logical multi-row table is drawn with a
        // horizontal ruling line between every pair of rows, the line-based
        // detector emits one Table per row strip. Each fragment is a 1- or
        // 2-row table that fails is_real_grid below and gets dropped, after
        // which the cells fall through to paragraph flow with column-based
        // reading order — producing orphan `<p>40000≤Q</p>` /
        // `<p>＜55000</p>` pairs. Consolidate vertically-adjacent fragments
        // that share an identical column structure BEFORE applying
        // is_real_grid so the merged multi-row table survives the filter.
        let raw_tables =
            crate::structure::spatial_table_detector::consolidate_adjacent_table_fragments(
                raw_tables,
            );

        // Step 4: spatial detection without struct-tree backing
        // is prone to false positives on form-style layouts (label-colon-
        // value pairs that align horizontally, form fillable boxes drawn
        // with thin lines). Drop tables that don't look like real grids.
        let raw_count = raw_tables.len();
        let mut tables: Vec<crate::structure::Table> = raw_tables
            .into_iter()
            .filter(|t| t.is_real_grid())
            // Prose-shape filter — applies to line-based detection too: a
            // PDF with decorative horizontal rules (newsletter mastheads,
            // press-release banners) can hand `is_real_grid` a "wide data
            // table" that is actually wrapped paragraphs partitioned by
            // word x-alignment. Reject those before they reach the
            // converter. See `looks_like_prose_table` for the heuristic.
            .filter(|t| !looks_like_prose_table(t))
            .collect();

        if raw_count != tables.len() {
            log::debug!(
                "Spatial table detection: filtered {} non-real-grid candidates on page {} ({} kept)",
                raw_count - tables.len(),
                page_index,
                tables.len(),
            );
        } else if !tables.is_empty() {
            log::debug!(
                "Found {} table(s) via hybrid spatial detection for page {}",
                tables.len(),
                page_index
            );
        }

        // Text-only spatial fallback for converter paths (to_markdown / to_html — issue #486).
        //
        // Wide data tables (e.g. sailing-score grids with 16-18 columns) exceed the default
        // `max_table_columns: 15` limit and are rejected by the main pipeline. When the
        // caller explicitly opted in to text-only detection (text_fallback=true), retry with
        // a relaxed config that raises the column ceiling and adjusts tolerances so that
        // genuinely wide data tables are captured.
        //
        // Safety guards:
        // - Only fires when the main pipeline returned no tables (avoids double-counting).
        // - Only fires when the caller is a converter (text_fallback=true).
        // - Skipped for tagged PDFs: the structure tree already provides the authoritative
        //   layout; spatial heuristics produce false-positive tables from structure elements
        //   (e.g. headings detected as single-row tables — issue #486 regression).
        // - Skipped for predominantly-RTL pages: Arabic/Hebrew text alignment patterns
        //   mimic table columns in spatial heuristics — issue #486 regression.
        // - When ruling lines exist, spans are filtered to the line-bounded region to
        //   prevent page headers/footers from being erroneously included in the table.
        // - Results must pass is_real_grid() just like main-pipeline tables.

        // Guard 1 — Tagged PDFs: presence of a structure tree means the document has an
        // explicit semantic layout. Spatial text-only detection would misfire on
        // structure elements (headings, paragraphs) that happen to share a Y band.
        if config.text_fallback && struct_tree_opt.is_some() {
            log::debug!(
                "Text-only spatial fallback skipped for page {} — document has a structure tree (tagged PDF)",
                page_index
            );
            return tables;
        }

        // Guard 2 — RTL pages: Arabic and Hebrew text naturally aligns horizontally in
        // patterns that the column-clustering algorithm mistakes for table columns.
        // Skip spatial detection when more than 30 % of the input spans are RTL.
        if config.text_fallback {
            let rtl_count = input_spans
                .iter()
                .filter(|s| crate::text::bidi::looks_rtl(&s.text))
                .count();
            let rtl_fraction = rtl_count as f32 / input_spans.len().max(1) as f32;
            if rtl_fraction > 0.30 {
                log::debug!(
                    "Text-only spatial fallback skipped for page {} — {:.0}% RTL spans (threshold 30%)",
                    page_index,
                    rtl_fraction * 100.0
                );
                return tables;
            }
        }

        if config.text_fallback && tables.is_empty() {
            use crate::structure::spatial_table_detector::detect_tables_from_spans_column_aware;
            // Build a relaxed config derived from the caller's config.
            // We only raise the limits known to block wide data tables (e.g. sailing
            // score grids with 16-18 columns that exceed the default max_table_columns=15).
            let relaxed_config = crate::structure::spatial_table_detector::TableDetectionConfig {
                // Allow up to 25 columns — covers 17-column sailing score tables.
                max_table_columns: config.max_table_columns.max(25),
                // Tighter column grouping than the default 15 pt so that nearby
                // score columns are not merged into each other.
                column_tolerance: config.column_tolerance.min(10.0),
                // Looser merge threshold so that columns with slight X scatter
                // (e.g. centred numeric cells) are aggregated correctly.
                column_merge_threshold: config.column_merge_threshold.max(30.0),
                // Inherit all other settings from caller's config.
                ..config.clone()
            };

            // When ruling lines are present on the page, restrict text detection to
            // spans that fall within the VERTICAL-LINE Y bounds. Vertical lines
            // define the table's column structure and their Y extent precisely
            // delineates the table rows, excluding page headers and footers which
            // sit above/below the table frame.
            //
            // Note: we use V-line Y bounds specifically (not total path bbox) because
            // H-lines in these PDFs often span the full page height (outer frame),
            // while V-lines are confined to the interior table region.
            let candidate_spans: Vec<crate::layout::TextSpan>;
            let fallback_spans: &[crate::layout::TextSpan] = {
                let v_lines: Vec<_> = paths.iter().filter(|p| p.is_vertical_line(2.0)).collect();
                if !v_lines.is_empty() {
                    // Rendered extents: a stroke-width-encoded column rule's
                    // drawn bar spans the table height while its geometric
                    // bbox is a ~0pt speck at the midline —
                    // banding on the speck would filter out the table's own
                    // spans.
                    let vline_y_min = v_lines
                        .iter()
                        .map(|p| p.rendered_bbox().y)
                        .fold(f32::INFINITY, f32::min);
                    let vline_y_max = v_lines
                        .iter()
                        .map(|p| {
                            let r = p.rendered_bbox();
                            r.y + r.height
                        })
                        .fold(f32::NEG_INFINITY, f32::max);
                    // Small margin to include spans whose centres just touch the frame.
                    const V_MARGIN: f32 = 5.0;
                    candidate_spans = input_spans
                        .iter()
                        .filter(|s| {
                            let cy = s.bbox.y + s.bbox.height * 0.5;
                            cy >= vline_y_min - V_MARGIN && cy <= vline_y_max + V_MARGIN
                        })
                        .cloned()
                        .collect();
                    log::debug!(
                        "Text fallback (page {}): V-lines Y=[{:.1},{:.1}] — filtered {} spans to {}",
                        page_index,
                        vline_y_min,
                        vline_y_max,
                        input_spans.len(),
                        candidate_spans.len()
                    );
                    &candidate_spans
                } else {
                    input_spans
                }
            };

            let text_candidates =
                detect_tables_from_spans_column_aware(fallback_spans, &relaxed_config);
            let pre_filter = text_candidates.len();
            let text_tables: Vec<_> = text_candidates
                .into_iter()
                // Text-only detection infers columns from word x-alignment
                // alone; a title + a wrapped body line (two rows) is the
                // signature of ordinary prose, not a table. Require ≥3
                // rows of evidence before promoting to a table.
                .filter(|t| t.rows.len() >= 3 && t.is_real_grid())
                // Prose split across many "columns" is the dominant
                // false-positive shape for text-only detection on
                // line-less pages: a paragraph wraps to N lines, words
                // cluster into N×K cells, and `is_real_grid` accepts the
                // shape. Real data-table cells almost never end with a
                // comma or semicolon (those punctuation marks belong to
                // running sentences), so a high comma-tail ratio is the
                // most discriminating prose signal we have.
                .filter(|t| !looks_like_prose_table(t))
                .collect();
            if !text_tables.is_empty() {
                log::debug!(
                    "Text-only relaxed fallback found {} table(s) on page {} ({} filtered by is_real_grid) — issue #486",
                    text_tables.len(),
                    page_index,
                    pre_filter - text_tables.len(),
                );
                tables = text_tables;
            }
        }

        // A text-only grid may simply be a list of equally spaced records.
        // Keep the original lines if they provide no distinct field gaps.
        if text_fallback
            && paths.is_empty()
            && tables.len() == 1
            && MarkdownOutputConverter::ordinary_lines(&tables[0], spans)
        {
            return Vec::new();
        }
        tables
    }

    /// The merged cells of the tagged tables in the Markdown of a page. A pipe
    /// table cannot show them: it has an empty cell for each covered place.
    pub fn take_table_shapes(&self, page_index: usize) -> Vec<crate::structure::TableShape> {
        self.table_shapes
            .lock_or_recover()
            .remove(&page_index)
            .unwrap_or_default()
    }

    /// Convert a page to Markdown format.
    ///
    /// Extracts text from the specified page and converts it to Markdown with
    /// optional heading detection and image references.
    ///
    /// # Arguments
    ///
    /// * `page_index` - Zero-based page index
    /// * `options` - Conversion options controlling the output
    ///
    /// # Returns
    ///
    /// A string containing the Markdown representation of the page.
    ///
    /// # Errors
    ///
    /// Returns an error if the page cannot be accessed or conversion fails.
    #[allow(clippy::wrong_self_convention)] // Needs mutable access for caching
    pub fn to_markdown(
        &self,
        page_index: usize,
        options: &crate::converters::ConversionOptions,
    ) -> Result<String> {
        // Diagnostics raised by the producers that hold no document land
        // in a thread-local sink; scope them to this call so a document
        // read earlier on this thread cannot claim them.
        let _sink = self.sink_scope();
        let (spans, side) = self.layout_spans(page_index)?;
        let mut text = self.to_markdown_inner(page_index, options, spans, None)?;
        self.append_slanted(page_index, side, options, &mut text);
        Ok(text)
    }

    /// Markdown for the loader, which places diagonal lines separately. If it
    /// has looked at the drawing of the page already, `rules` are the paths of
    /// it that can be part of a table (see `is_table_primitive`).
    pub fn body_markdown(
        &self,
        page_index: usize,
        options: &crate::converters::ConversionOptions,
        rules: Option<Vec<crate::elements::PathContent>>,
    ) -> Result<String> {
        let _sink = self.sink_scope();
        self.to_markdown_inner(page_index, options, self.page_layout(page_index)?.0, rules)
    }

    fn to_markdown_inner(
        &self,
        page_index: usize,
        options: &crate::converters::ConversionOptions,
        base_spans: Vec<TextSpan>,
        rules: Option<Vec<crate::elements::PathContent>>,
    ) -> Result<String> {
        if self.is_encrypted_unreadable() {
            log::warn!("PDF is encrypted and could not be decrypted; returning empty markdown");
            return Ok(String::new());
        }
        // A stand-alone rule can get merged into a table during layout.
        // Signal an ambiguous page so the caller can use the text layer.
        if base_spans.iter().any(|span| span.text.trim() == "|") {
            return Err(Error::LayoutAnalysis("Isolated table delimiter".into()));
        }
        // Apply caller-specified region filters up front so excluded content is
        // gone from EVERY downstream path — tables, headings, reading order
        // (#609: markdown previously ignored `exclude_regions`/`include_region`,
        // which were only honoured by the plain-text path).
        let base_spans = Self::apply_region_filters(base_spans, options);

        // Vertical CJK (tategaki, ISO 32000-1 §9.7.4.3): the column-major text is
        // a single flowing paragraph. The horizontal converter pipeline would
        // mis-read its columns (and the spatial table fallback mis-fires on
        // them), so mirror the plain-text path and emit the column-major text.
        if let Some(vertical) = Self::try_assemble_vertical_cjk(&base_spans) {
            return Ok(vertical);
        }

        // Same frame `extract_text` assembles in, applied at the same point:
        // after the vertical-CJK check (which reads the rotation this clears)
        // and before table detection (which consumes the geometry this maps).
        let (base_spans, reading_frame) = self.spans_in_reading_frame(page_index, base_spans);

        // Two-column prose (#734) is content-balance-gated to reject real
        // tables, so when it fires suppress the text-only spatial table
        // fallback: a short-cell two-column body must read column-major as
        // prose, not be re-gridded row-wise into a table.
        let two_col_prose = Self::prose_two_column_gutter(&base_spans).is_some();
        let tables = if options.extract_tables && !two_col_prose {
            // text_fallback=true: to_markdown explicitly targets structured output,
            // so we enable the text-only spatial fallback for line-less tables
            // (e.g. sailing-score grids with no ruling lines — issue #486).
            Self::tables_in_frame(
                self.extract_page_tables(page_index, &base_spans, options, true, rules),
                reading_frame,
            )
        } else {
            Vec::new()
        };

        let mut spans = base_spans;
        // The header that a page prints again stands in its table now.
        spans.retain(|span| !tables.iter().any(|table| table.repeats(span)));
        if options.include_form_fields {
            Self::append_dedup_widget_spans(
                &mut spans,
                self.widget_spans_in_frame(page_index, reading_frame),
            );
        }

        // B1: stitch a full-width line that the producer drew as adjacent
        // fragments straddling the gutter back into one span, so the column
        // reorder below (and the geometric fallback) cannot bucket its halves
        // into different columns and split it mid-word. Mirrors the plain-text
        // path's pre-column `merge_adjacent_spans`; no-op (byte-identical) on any
        // page without such a gutter-crossing run.
        if let Some(coalesced) = Self::coalesce_gutter_crossing_runs(&spans) {
            spans = coalesced;
        }

        // Two-column-prose column-major reorder (#734): same gate + emit as the
        // plain-text path, so a two-column body reads column-by-column rather
        // than interleaving rows. When it fires (untagged pages only), the
        // pipeline preserves this order instead of re-deriving a row-major one;
        // a trustworthy struct tree's mcid order still wins.
        let prose_reordered = Self::reorder_two_column_prose(&mut spans);

        // Publisher-metadata sidebar segregation (RW-1 D3): same gate + emit as
        // the plain-text path; preserve the order so the pipeline does not
        // re-interleave the metadata column into the body (untagged pages).
        let sidebar_reordered = if !prose_reordered {
            if let Some(ordered) = Self::sidebar_body_reading_order(&spans) {
                spans = ordered;
                true
            } else {
                false
            }
        } else {
            false
        };

        let pipeline_config = TextPipelineConfig::from_conversion_options(options);

        let (mcid_order, mcid_to_role, mcid_to_block_id, mcid_preformatted) = {
            // Use structure-tree reading order only when trustworthy (§14.8.2.3.1):
            // honours /MarkInfo /Suspects so markdown stays consistent with
            // extract_text / to_plain_text. (The /Table-element table path in
            // extract_page_tables intentionally keeps its own gate.)
            let cached_tree = self.struct_tree_trustworthy();

            if let Some(ref struct_tree) = cached_tree {
                // Build per-page traversal cache once, then O(1) lookup per page
                if self.structure_content_cache.lock_or_recover().is_none() {
                    let all_content =
                        crate::structure::traverse_structure_tree_all_pages(struct_tree);
                    *self.structure_content_cache.lock_or_recover() = Some(all_content);
                }

                // Extract MCID order AND per-MCID structural role for this page.
                let cached_page_owned = self
                    .structure_content_cache
                    .lock_or_recover()
                    .as_ref()
                    .and_then(|cache| cache.get(&(page_index as u32)))
                    .cloned();
                let cached_page = cached_page_owned.as_deref();

                // The scope travels with the id — §14.7.4.2 scopes an /MCID
                // to its content stream, so a form's 0 and the page's 0 are
                // different marked content.
                let page_scope = crate::structure::McidScope::Page(page_index as u32);
                let order: Vec<(crate::structure::McidScope, u32)> = cached_page
                    .map(|content| {
                        content
                            .iter()
                            .filter_map(|c| {
                                let m = c.mcid?;
                                let scope =
                                    c.mcid_scope.clone().unwrap_or_else(|| page_scope.clone());
                                Some((scope, m))
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                let mut role_map: std::collections::HashMap<u32, crate::pipeline::StructRole> =
                    std::collections::HashMap::new();
                let mut block_map: std::collections::HashMap<u32, u32> =
                    std::collections::HashMap::new();
                let mut preformatted_set: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();
                if let Some(content) = cached_page {
                    for item in content {
                        if let Some(mcid) = item.mcid {
                            if item.preformatted {
                                preformatted_set.insert(mcid);
                            }
                            // Heading takes precedence over list role on the
                            // same MCR (a heading-marked-content doesn't
                            // also play a list role in any sane PDF).
                            let role = if let Some(level) = item.heading_level {
                                Some(crate::pipeline::StructRole::Heading(level))
                            } else {
                                item.list_role.map(|lr| match lr {
                                    crate::structure::ListRole::LI => {
                                        crate::pipeline::StructRole::ListItem
                                    }
                                    crate::structure::ListRole::Lbl => {
                                        crate::pipeline::StructRole::ListItemLabel
                                    }
                                    crate::structure::ListRole::LBody => {
                                        crate::pipeline::StructRole::ListItemBody
                                    }
                                })
                            };
                            if let Some(r) = role {
                                // Heading wins over list role on the same MCID.
                                // The comment further up in this function asserts the
                                // precedence ("Heading takes precedence over list role
                                // on the same MCR"); plain `or_insert` would silently
                                // keep whichever role was seen first when the same
                                // MCID appears in two `OrderedContent` entries
                                // (e.g. one referenced from an /H1 sibling and one
                                // from an enclosing /LI in a tagged-tree quirk).
                                use std::collections::hash_map::Entry;
                                match role_map.entry(mcid) {
                                    Entry::Vacant(e) => {
                                        e.insert(r);
                                    }
                                    Entry::Occupied(mut e) => {
                                        let existing = *e.get();
                                        let new_is_heading =
                                            matches!(r, crate::pipeline::StructRole::Heading(_));
                                        let existing_is_heading = matches!(
                                            existing,
                                            crate::pipeline::StructRole::Heading(_)
                                        );
                                        if new_is_heading && !existing_is_heading {
                                            e.insert(r);
                                        }
                                    }
                                }
                            }
                            // First block_id wins per MCID — multiple OrderedContent
                            // entries can share an MCID when the same content is
                            // referenced from sibling structure elements; the first
                            // emit reflects the document order.
                            block_map.entry(mcid).or_insert(item.block_id);
                        }
                    }
                }

                let role_map_opt = if role_map.is_empty() {
                    None
                } else {
                    Some(role_map)
                };
                let block_map_opt = if block_map.is_empty() {
                    None
                } else {
                    Some(block_map)
                };
                let preformatted_opt = if preformatted_set.is_empty() {
                    None
                } else {
                    Some(preformatted_set)
                };

                if !order.is_empty() {
                    log::debug!(
                        "Extracted {} MCIDs ({} typed, {} blocked) from structure tree for page {}",
                        order.len(),
                        role_map_opt.as_ref().map(|m| m.len()).unwrap_or(0),
                        block_map_opt.as_ref().map(|m| m.len()).unwrap_or(0),
                        page_index
                    );
                    (Some(order), role_map_opt, block_map_opt, preformatted_opt)
                } else {
                    log::debug!(
                        "No MCIDs found for page {}, reading order strategy will use geometric fallback",
                        page_index
                    );
                    (None, role_map_opt, block_map_opt, preformatted_opt)
                }
            } else {
                log::debug!(
                    "No structure tree found, reading order strategy will use geometric fallback"
                );
                (None, None, None, None)
            }
        };

        // Step 5: Create pipeline with config
        let pipeline = TextPipeline::with_config(pipeline_config.clone());

        // Step 6: Build reading order context (pass mcid_order if available)
        let mut context = ReadingOrderContext::new()
            .with_page(page_index as u32)
            .with_preserve_input_order(prose_reordered || sidebar_reordered);
        if let Some(order) = mcid_order {
            context = context
                .with_mcid_order(order)
                .with_goes_across(self.cached_goes_across_for_page(page_index as u32));
        }

        // Step 7: Process through pipeline (applies reading order strategy)
        // Repair the cross-span Arabic glyph-interleave defect on the RAW spans,
        // BEFORE the pipeline merges/orders them. The zero-width mark/consonant
        // spans that land inside a word's x-range are only still standalone here;
        // once `pipeline.process` merges adjacent spans the gate can no longer
        // see them (the reason the post-order `OrderedTextSpan` patch never
        // fired). Collapsing each gated pure-RTL line to one visual-order span
        // now lets md/html reconstruct Arabic/Hebrew at glyph fidelity, matching
        // the plain-text path. Returns None — byte-identical — for any page
        // without the interleave, so LTR output is untouched.
        let spans = match Self::merge_interleaved_rtl_lines(&spans) {
            Some(merged) => merged,
            None => spans,
        };
        let mut ordered_spans = pipeline.process(spans, context)?;

        // Annotate ordered spans with the per-MCID structural role
        // paragraph block-id so the markdown converter can emit headings
        // and bullets directly from the source PDF's `/StructTreeRoot`
        // and respect tagged paragraph boundaries even when the
        // geometric inter-paragraph gap is too small for the heuristic
        // (issue #377 D1 + D5 unlock).
        if mcid_to_role.is_some() || mcid_to_block_id.is_some() || mcid_preformatted.is_some() {
            for s in ordered_spans.iter_mut() {
                if let Some(mcid) = s.span.mcid {
                    if let Some(role) = mcid_to_role.as_ref().and_then(|m| m.get(&mcid)) {
                        s.struct_role = Some(*role);
                    }
                    if let Some(bid) = mcid_to_block_id.as_ref().and_then(|m| m.get(&mcid)) {
                        s.block_id = Some(*bid);
                    }
                    if mcid_preformatted
                        .as_ref()
                        .is_some_and(|m| m.contains(&mcid))
                    {
                        s.preformatted = true;
                    }
                }
            }
        }

        // Apply struct-tree-scope /ActualText (ISO 32000-1 §14.9.4):
        // replace covered MCIDs' text with the emission's replacement,
        // suppress non-anchor spans of multi-MCID subtrees. Untagged
        // documents are no-ops.
        self.apply_actualtext_to_ordered_spans(page_index, &mut ordered_spans);

        // Repair single-line LTR tagged blocks whose MCIDs were listed out of
        // visual X order by an auto-tagger (e.g. Acrobat XFA small-caps spans).
        Self::repair_scrambled_tagged_ltr_lines(&mut ordered_spans);

        // Tag spans inside /Link annotations with their URI.
        self.apply_link_annotations_to_ordered_spans(page_index, &mut ordered_spans, reading_frame);

        // Correct right-to-left reading order (Arabic/Hebrew) before the
        // converter emits spans verbatim — the converter pipeline does not
        // reach the plain-text path's RTL passes.
        Self::apply_rtl_logical_order_to_ordered_spans(&mut ordered_spans);

        // Step 8: Use pipeline converter with tables
        let converter = MarkdownOutputConverter::new();
        let markdown = converter.convert_with_tables(&ordered_spans, &tables, &pipeline_config)?;

        Ok(Self::join_soft_hyphen_wraps(&markdown))
    }

    /// Repair scrambled same-baseline LTR spans inside a single tagged block.
    ///
    /// Auto-taggers (such as Adobe Acrobat adding XFA fields over an InDesign
    /// PDF) occasionally list the MCIDs of one single horizontal line out of
    /// visual order inside one `<Span>`/`<P>` (`block_id`), e.g.
    /// `/K [10 8 6 4 3 5 7 9 11]`, ripping individual small-caps letters out
    /// above the rest of the line. When a contiguous same-`block_id`,
    /// same-baseline horizontal LTR slice has a strict backwards X jump and its
    /// X-sorted non-whitespace spans form one contiguous line (no column
    /// gutter), restore visual left-to-right order.
    fn repair_scrambled_tagged_ltr_lines(ordered_spans: &mut [crate::pipeline::OrderedTextSpan]) {
        use crate::pipeline::ReadingOrderSource;
        let is_eligible = |s: &crate::pipeline::OrderedTextSpan| -> bool {
            let r = &s.span;
            s.block_id.is_some()
                && s.order_info.source == ReadingOrderSource::StructureTree
                && r.wmode == 0
                && r.rotation_degrees.abs() < 1.0
                && !r.mirrored
                && !r.rtl_draw_logical
                && !r.rtl_keep_order
                && r.bbox.x.is_finite()
                && r.bbox.y.is_finite()
                && r.bbox.width.is_finite()
                && r.font_size.is_finite()
                && r.font_size > 0.0
                && !crate::text::bidi::looks_rtl(&r.text)
        };

        let mut i = 0;
        let mut any_reordered = false;
        while i < ordered_spans.len() {
            let Some(bid) = ordered_spans[i].block_id else {
                i += 1;
                continue;
            };
            let y_ref = ordered_spans[i].span.bbox.y;
            let mut max_fs = ordered_spans[i].span.font_size.max(0.0);
            let mut j = i + 1;
            while j < ordered_spans.len() && ordered_spans[j].block_id == Some(bid) {
                let s = &ordered_spans[j];
                let next_max_fs = max_fs.max(s.span.font_size);
                if !s.span.bbox.y.is_finite()
                    || !y_ref.is_finite()
                    || (s.span.bbox.y - y_ref).abs() > 0.35 * next_max_fs.max(1.0)
                {
                    break;
                }
                max_fs = next_max_fs;
                j += 1;
            }

            let slice = &mut ordered_spans[i..j];
            let first_role = slice[0].struct_role;
            if slice.len() >= 2
                && slice
                    .iter()
                    .all(|s| is_eligible(s) && s.struct_role == first_role)
            {
                let ink_indices: Vec<usize> = slice
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| !s.span.text.trim().is_empty())
                    .map(|(k, _)| k)
                    .collect();
                if ink_indices.len() >= 2
                    && ink_indices
                        .windows(2)
                        .any(|w| slice[w[0]].span.bbox.x > slice[w[1]].span.bbox.x + 1.0)
                {
                    let mut sorted_ink = ink_indices;
                    sorted_ink.sort_by(|&a, &b| {
                        crate::utils::safe_float_cmp(slice[a].span.bbox.x, slice[b].span.bbox.x)
                            .then_with(|| a.cmp(&b))
                    });
                    let contiguous = sorted_ink.windows(2).all(|w| {
                        let left = &slice[w[0]].span;
                        let right = &slice[w[1]].span;
                        right.bbox.x - (left.bbox.x + left.bbox.width) <= 2.5 * max_fs
                    });
                    if contiguous {
                        slice.sort_by(|a, b| {
                            crate::utils::safe_float_cmp(a.span.bbox.x, b.span.bbox.x)
                                .then_with(|| a.reading_order.cmp(&b.reading_order))
                        });
                        any_reordered = true;
                    }
                }
            }
            i = j;
        }
        if any_reordered {
            for (idx, s) in ordered_spans.iter_mut().enumerate() {
                s.reading_order = idx;
            }
        }
    }

    /// Build the resource-name → colour-space-object map from a resolved
    /// `/Resources` dictionary's `/ColorSpace` subdictionary (§8.6.3 / §7.8.3),
    /// resolving one indirect-ref hop per entry so the stored value is a colour
    /// space name or array. Empty when there is no `/ColorSpace` subdictionary;
    /// the standard device names parse directly and need no entry. Consumed by
    /// the image-handle builders so `decode()` / the handle's `color_space` can
    /// resolve names like `/CS0` (§8.6.6, §8.9.7).
    fn build_color_space_map(
        &self,
        resources: Option<&Object>,
    ) -> std::collections::HashMap<String, Object> {
        let mut map = std::collections::HashMap::new();
        let Some(res) = resources else {
            return map;
        };
        let res = if let Some(r) = res.as_reference() {
            match self.load_object(r) {
                Ok(o) => o,
                Err(_) => return map,
            }
        } else {
            res.clone()
        };
        let Some(res_dict) = res.as_dict() else {
            return map;
        };
        let Some(cs_entry) = res_dict.get("ColorSpace") else {
            return map;
        };
        let cs_obj = if let Some(r) = cs_entry.as_reference() {
            match self.load_object(r) {
                Ok(o) => o,
                Err(_) => return map,
            }
        } else {
            cs_entry.clone()
        };
        let Some(cs_dict) = cs_obj.as_dict() else {
            return map;
        };
        for (name, value) in cs_dict.iter() {
            let resolved = if let Some(r) = value.as_reference() {
                self.load_object(r).unwrap_or_else(|_| value.clone())
            } else {
                value.clone()
            };
            map.insert(name.clone(), resolved);
        }
        map
    }

    /// The colour-space map of one resource scope, built for its first picture
    /// and shared by the others: a page can place tens of thousands of them.
    fn scope_color_spaces<'c>(
        &self,
        scope: &'c std::cell::OnceCell<crate::extractors::images::ColorSpaceMap>,
        resources: Option<&Object>,
    ) -> &'c crate::extractors::images::ColorSpaceMap {
        scope.get_or_init(|| std::sync::Arc::new(self.build_color_space_map(resources)))
    }

    /// Enumerate images on a page without decompressing any stream (Phase 1).
    ///
    /// Walks the page content stream once and reads image metadata (dimensions,
    /// colour space, filter chain, compressed size) directly from each Image
    /// XObject dictionary. No pixel data is decoded. Returns a handle per image
    /// in content-stream paint order.
    ///
    /// Call [`crate::PdfImageHandle::decode`] on individual handles to materialise only
    /// the images you need, or [`crate::PdfImageHandle::raw_compressed_bytes`] to forward
    /// compressed data (e.g. JPEG bytes) without recompression.
    ///
    /// Form XObjects (subtype `/Form`) are recursed into, matching the behaviour
    /// of [`PdfDocument::extract_images`]. Cycle detection (depth limit 100) and
    /// the document's Form stream cache are used. Images inside nested or shared
    /// Forms receive the correct final CTM-composed `bbox` / `rotation_degrees`.
    pub fn page_image_handles(
        &self,
        page_index: usize,
    ) -> Result<Vec<crate::extractors::images::PdfImageHandle<'_>>> {
        use crate::content::parse_content_stream_images_only;
        use crate::content::Operator;
        use crate::extractors::images::image_handle_from_inline;

        self.require_authenticated()?;

        let page = self.page(page_index)?;
        let page_dict = page.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "Page is not a dictionary".to_string(),
        })?;

        let content_data = self.cached_page_content(page_index)?;

        let resources = match page_dict.get("Resources") {
            Some(res) => {
                if let Some(ref_obj) = res.as_reference() {
                    Some(self.load_object(ref_obj)?)
                } else {
                    Some(res.clone())
                }
            }
            None => None,
        };

        let operators = match parse_content_stream_images_only(&content_data) {
            Ok(ops) => ops,
            Err(_) => return Ok(Vec::new()),
        };

        // Resource-name colour-space map for this page scope (§8.6.6 / §8.9.7).
        let scope = std::cell::OnceCell::new();
        let cs_map = self.scope_color_spaces(&scope, resources.as_ref());

        // Pre-resolve the XObject dictionary once
        let xobject_dict = if let Some(ref res) = resources {
            if let Some(res_dict) = res.as_dict() {
                if let Some(xobj_entry) = res_dict.get("XObject") {
                    let resolved = if let Some(ref_obj) = xobj_entry.as_reference() {
                        self.load_object(ref_obj)?
                    } else {
                        xobj_entry.clone()
                    };
                    resolved.as_dict().cloned()
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let mut handles = Vec::new();
        let mut ctm_stack = vec![crate::content::Matrix::identity()];
        let mut paint_order: usize = 0;
        let mut xobject_stack: Vec<crate::object::ObjectRef> = Vec::new();

        for op in operators {
            match op {
                Operator::SaveState => {
                    if let Some(current) = ctm_stack.last() {
                        ctm_stack.push(*current);
                    }
                }
                Operator::RestoreState => {
                    if ctm_stack.len() > 1 {
                        ctm_stack.pop();
                    }
                }
                Operator::Cm { a, b, c, d, e, f } => {
                    if let Some(current) = ctm_stack.last_mut() {
                        let m = crate::content::Matrix { a, b, c, d, e, f };
                        *current = m.multiply(current);
                    }
                }
                Operator::Do { name } => {
                    if let Some(ref xobj_dict_map) = xobject_dict {
                        let ctm = ctm_stack
                            .last()
                            .copied()
                            .unwrap_or_else(crate::content::Matrix::identity);
                        if let Ok(mut more) = self.collect_handles_from_do(
                            &name,
                            xobj_dict_map,
                            resources.as_ref(),
                            &scope,
                            ctm,
                            &mut paint_order,
                            &mut xobject_stack,
                        ) {
                            handles.append(&mut more);
                        }
                    }
                }
                Operator::InlineImage { dict, data } => {
                    let ctm = ctm_stack
                        .last()
                        .copied()
                        .unwrap_or_else(crate::content::Matrix::identity);
                    if let Some(handle) =
                        image_handle_from_inline(self, &dict, data, ctm, paint_order, cs_map)
                    {
                        handles.push(handle);
                        paint_order += 1;
                    }
                }
                _ => {}
            }
        }

        Ok(handles)
    }

    /// Collect zero or more image handles for a `Do` operator.
    ///
    /// If the target is an Image XObject, returns a vec containing one handle
    /// (paint_order is advanced). If it is a Form XObject, recurses and returns
    /// all image handles found inside (including nested Forms), with correct
    /// paint_order and CTM composition for every handle.
    fn collect_handles_from_do<'s>(
        &'s self,
        name: &str,
        xobject_dict: &std::collections::HashMap<String, Object>,
        resources: Option<&Object>,
        scope: &std::cell::OnceCell<crate::extractors::images::ColorSpaceMap>,
        ctm: crate::content::Matrix,
        paint_order: &mut usize,
        xobject_stack: &mut Vec<crate::object::ObjectRef>,
    ) -> Result<Vec<crate::extractors::images::PdfImageHandle<'s>>> {
        use crate::extractors::images::image_handle_from_xobject;

        let xobject_ref_obj = match xobject_dict.get(name) {
            Some(o) => o,
            None => return Ok(Vec::new()),
        };

        let xobject_ref_opt = xobject_ref_obj.as_reference();
        let xobject = if let Some(ref_obj) = xobject_ref_opt {
            self.load_object(ref_obj)?
        } else {
            xobject_ref_obj.clone()
        };
        let xobj_dict = match xobject.as_dict() {
            Some(d) => d,
            None => return Ok(Vec::new()),
        };

        let subtype = xobj_dict
            .get("Subtype")
            .and_then(|s| s.as_name())
            .unwrap_or("");

        match subtype {
            "Image" => {
                if let Some(ref_obj) = xobject_ref_opt {
                    let cs_map = self.scope_color_spaces(scope, resources);
                    if let Some(h) = image_handle_from_xobject(
                        self,
                        ref_obj,
                        xobj_dict,
                        ctm,
                        *paint_order,
                        cs_map,
                    ) {
                        *paint_order += 1;
                        Ok(vec![h])
                    } else {
                        Ok(Vec::new())
                    }
                } else {
                    Ok(Vec::new())
                }
            }
            "Form" => {
                if let (Some(ref_obj), Some(parent_res)) = (xobject_ref_opt, resources) {
                    self.collect_image_handles_from_form_xobject(
                        ref_obj,
                        &xobject,
                        parent_res,
                        ctm,
                        paint_order,
                        xobject_stack,
                    )
                } else {
                    Ok(Vec::new())
                }
            }
            _ => Ok(Vec::new()),
        }
    }

    /// Recursively collect image handles from a Form XObject.
    ///
    /// This is the handles-side equivalent of `extract_images_from_form_xobject`.
    /// It uses the same cycle detection (ObjectRef stack + depth 100), the same
    /// Form Resources fallback rules, the same Form /Matrix handling, and reuses
    /// the document's xobject_stream_cache (50 MiB bound) for decompressed Form
    /// content.
    ///
    /// Unlike the materialised path, we do not cache "raw" handles — we compose
    /// the full CTM (`form_matrix * parent_ctm`) at entry and let every inner
    /// handle (and nested Form) naturally receive the final geometry. This is
    /// simpler for the two-phase API and produces correct `bbox`/`rotation_degrees`
    /// / `ctm` fields on the returned handles.
    fn collect_image_handles_from_form_xobject<'s>(
        &'s self,
        xobject_ref: crate::object::ObjectRef,
        xobject: &Object,
        parent_resources: &Object,
        parent_ctm: crate::content::Matrix,
        paint_order: &mut usize,
        xobject_stack: &mut Vec<crate::object::ObjectRef>,
    ) -> Result<Vec<crate::extractors::images::PdfImageHandle<'s>>> {
        use crate::content::parse_content_stream_images_only;
        use crate::content::Operator;
        use crate::extractors::images::image_handle_from_inline;

        // Cycle detection — identical policy to the materialised extraction path.
        if xobject_stack.contains(&xobject_ref) || xobject_stack.len() >= 100 {
            return Ok(Vec::new());
        }

        xobject_stack.push(xobject_ref);

        let xobj_dict = match xobject.as_dict() {
            Some(d) => d,
            None => {
                xobject_stack.pop();
                return Ok(Vec::new());
            }
        };

        // Form's own Resources (fallback to the parent's resources if absent).
        let form_resources = if let Some(form_res) = xobj_dict.get("Resources") {
            if let Some(ref_obj) = form_res.as_reference() {
                self.load_object(ref_obj)?
            } else {
                form_res.clone()
            }
        } else {
            parent_resources.clone()
        };

        // Pre-resolve the XObject dictionary for *this* Form's Resources.
        let form_xobject_dict = if let Some(res_dict) = form_resources.as_dict() {
            if let Some(xobj_entry) = res_dict.get("XObject") {
                let resolved = if let Some(ref_obj) = xobj_entry.as_reference() {
                    self.load_object(ref_obj)?
                } else {
                    xobj_entry.clone()
                };
                resolved.as_dict().cloned()
            } else {
                None
            }
        } else {
            None
        };

        // Form's own transformation matrix (default identity).
        let form_matrix = if let Some(matrix_obj) = xobj_dict.get("Matrix") {
            self.parse_matrix_from_object(matrix_obj)
                .unwrap_or_else(crate::content::Matrix::identity)
        } else {
            crate::content::Matrix::identity()
        };

        // Decode the Form stream (respecting the 50 MiB document-level cache).
        let cached_stream = self
            .xobject_stream_cache
            .lock_or_recover()
            .get(&xobject_ref)
            .cloned();
        let stream_data = if let Some(cached) = cached_stream {
            cached.as_ref().clone()
        } else {
            match self.decode_stream_with_encryption(xobject, xobject_ref) {
                Ok(data) => {
                    const MAX_STREAM_CACHE_BYTES: usize = 50 * 1024 * 1024;
                    let current_bytes = self.xobject_stream_cache_bytes.load(Ordering::Relaxed);
                    if current_bytes + data.len() <= MAX_STREAM_CACHE_BYTES {
                        self.xobject_stream_cache_bytes
                            .store(current_bytes + data.len(), Ordering::Relaxed);
                        self.xobject_stream_cache
                            .lock_or_recover()
                            .insert(xobject_ref, std::sync::Arc::new(data.clone()));
                    }
                    data
                }
                Err(e) => {
                    log::warn!("Failed to decode Form XObject stream: {}, skipping", e);
                    xobject_stack.pop();
                    return Ok(Vec::new());
                }
            }
        };

        // Parse with the fast images-only parser (same as the materialised path).
        let operators = match parse_content_stream_images_only(&stream_data) {
            Ok(ops) => ops,
            Err(_) => {
                xobject_stack.pop();
                return Ok(Vec::new());
            }
        };

        // ISO 32000-1 §8.10.2: the form matrix acts first on points in
        // form space, exactly like a cm at the start of the form stream.
        let start_ctm = form_matrix.multiply(&parent_ctm);
        let mut ctm_stack = vec![start_ctm];
        let mut handles = Vec::new();
        let scope = std::cell::OnceCell::new();

        for op in operators {
            match op {
                Operator::SaveState => {
                    if let Some(current) = ctm_stack.last() {
                        ctm_stack.push(*current);
                    }
                }
                Operator::RestoreState => {
                    if ctm_stack.len() > 1 {
                        ctm_stack.pop();
                    }
                }
                Operator::Cm { a, b, c, d, e, f } => {
                    if let Some(current) = ctm_stack.last_mut() {
                        let m = crate::content::Matrix { a, b, c, d, e, f };
                        *current = m.multiply(current);
                    }
                }

                Operator::Do { name } => {
                    if let Some(ref xobj_d) = form_xobject_dict {
                        let current_ctm = ctm_stack
                            .last()
                            .copied()
                            .unwrap_or_else(crate::content::Matrix::identity);
                        if let Ok(mut more) = self.collect_handles_from_do(
                            &name,
                            xobj_d,
                            Some(&form_resources),
                            &scope,
                            current_ctm,
                            paint_order,
                            xobject_stack,
                        ) {
                            handles.append(&mut more);
                        }
                    }
                }

                Operator::InlineImage { dict, data } => {
                    let current_ctm = ctm_stack
                        .last()
                        .copied()
                        .unwrap_or_else(crate::content::Matrix::identity);
                    let cs_map = self.scope_color_spaces(&scope, Some(&form_resources));
                    if let Some(h) = image_handle_from_inline(
                        self,
                        &dict,
                        data,
                        current_ctm,
                        *paint_order,
                        cs_map,
                    ) {
                        handles.push(h);
                        *paint_order += 1;
                    }
                }

                _ => {}
            }
        }

        xobject_stack.pop();
        Ok(handles)
    }

    /// Parse a Matrix object from PDF.
    fn parse_matrix_from_object(&self, obj: &Object) -> Option<crate::content::Matrix> {
        if let Some(array) = obj.as_array() {
            if array.len() >= 6 {
                let mut values = [0.0f32; 6];
                for (i, val) in array.iter().take(6).enumerate() {
                    let num = if let Some(f) = val.as_real() {
                        f as f32
                    } else {
                        let i_val = val.as_integer()?;
                        i_val as f32
                    };
                    values[i] = num;
                }

                return Some(crate::content::Matrix {
                    a: values[0],
                    b: values[1],
                    c: values[2],
                    d: values[3],
                    e: values[4],
                    f: values[5],
                });
            }
        }
        None
    }

    // ========================================================================
    // Debug/profiling helpers — thin pub wrappers over internal methods.
    // Used by examples/debug_katalog.rs to break extract_spans into phases.
    // ========================================================================

    /// Public wrapper for `get_page` (normally private).
    /// Exposed for profiling examples that need to time page tree lookup separately.
    pub fn get_page_for_debug(&self, page_index: usize) -> Result<Object> {
        self.get_page(page_index)
    }

    /// Public wrapper for `may_contain_text` (normally pub(crate)).
    /// Returns true if the content stream might contain text operators (BT or Do).
    pub fn may_contain_text_public(data: &[u8]) -> bool {
        Self::may_contain_text(data)
    }

    /// Public wrapper for `load_fonts` (normally pub(crate)).
    /// Loads font dictionaries from a resources object into a TextExtractor.
    pub fn load_fonts_public(
        &self,
        resources: &Object,
        extractor: &mut crate::extractors::TextExtractor<'_>,
    ) -> Result<()> {
        self.load_fonts(resources, extractor)
    }
}

/// The name that the `/Subtype` key of the object's own dictionary gives, from
/// the first bytes of an uncompressed object (`N G obj << ... `). The keys of
/// dictionaries inside it do not count, nor strings and comments: Acrobat's
/// Fill & Sign forms hold a dictionary with a `/Subtype` of its own before
/// their `/Subtype /Form`. None where the bytes do not show it.
fn own_subtype(data: &[u8]) -> Option<&[u8]> {
    fn regular(b: u8) -> bool {
        !b.is_ascii_whitespace()
            && !matches!(
                b,
                b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
            )
    }
    let mut depth = 0usize;
    let mut i = 0;
    while i < data.len() {
        match data[i] {
            b'%' => {
                while i < data.len() && !matches!(data[i], b'\n' | b'\r') {
                    i += 1;
                }
            }
            b'(' => {
                let mut level = 0usize;
                while i < data.len() {
                    match data[i] {
                        b'\\' => i += 1,
                        b'(' => level += 1,
                        b')' => {
                            level -= 1;
                            if level == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
            }
            b'<' if data.get(i + 1) == Some(&b'<') => {
                depth += 1;
                i += 1;
            }
            b'<' => {
                while i < data.len() && data[i] != b'>' {
                    i += 1;
                }
            }
            b'>' if data.get(i + 1) == Some(&b'>') => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return None;
                }
                i += 1;
            }
            b'/' if depth == 1
                && data[i..].starts_with(b"/Subtype")
                && !data.get(i + 8).copied().is_some_and(regular) =>
            {
                let mut j = i + 8;
                while j < data.len() && data[j].is_ascii_whitespace() {
                    j += 1;
                }
                if data.get(j) != Some(&b'/') {
                    return None;
                }
                let start = j + 1;
                let end = start + data[start..].iter().take_while(|&&b| regular(b)).count();
                return (end < data.len()).then(|| &data[start..end]);
            }
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod own_subtype_tests {
    use super::own_subtype;

    #[test]
    fn only_the_objects_own_subtype_counts() {
        let of =
            |s: &str| own_subtype(s.as_bytes()).map(|n| String::from_utf8_lossy(n).into_owned());
        let form = |s: &str| of(s).as_deref() == Some("Form");
        assert!(form("7 0 obj\n<</ADBE_FillSign<</Subtype/page>>/BBox[0 0 1 1]/Subtype/Form/Type/XObject>>stream"));
        assert!(form(
            "7 0 obj <</Info(/Subtype/Image \\) (x))/Subtype /Form>>"
        ));
        assert!(form(
            "7 0 obj <</A[<</Subtype/Image>>]/H<2F53>%/Subtype/Image\n/Subtype/Form >>"
        ));
        assert_eq!(
            of("7 0 obj <</PieceInfo<</Subtype/Form>>/Subtype/Image/Width 1>>").as_deref(),
            Some("Image")
        );
        // Not shown, or cut short: the caller loads the object.
        assert_eq!(of("7 0 obj <</A<</Subtype/Form>>>>"), None);
        assert_eq!(of("7 0 obj <</Subtype 5>>"), None);
        assert_eq!(of("7 0 obj <</Subtype/Fo"), None);
        assert_eq!(of("7 0 obj >> <</Subtype/Form>>"), None);
        assert_eq!(
            of("7 0 obj <</Subtypes/Image/Subtype/Form>>").as_deref(),
            Some("Form")
        );
    }
}

/// Extract the /Root reference from a trailer dictionary.
fn get_root_ref_from_trailer(trailer: &Object) -> Option<ObjectRef> {
    trailer.as_dict()?.get("Root")?.as_reference()
}

/// First in-use *uncompressed* object in the xref, used as a /Root-independent
/// probe for the garbage-prefix offset-shift decision. Compressed
/// entries can't be seek-validated, so they're skipped.
fn first_in_use_uncompressed(xref: &crate::xref::CrossRefTable) -> Option<ObjectRef> {
    xref.all_object_numbers()
        .filter_map(|n| xref.get(n).map(|e| (n, e)))
        .find(|(_, e)| e.in_use && e.entry_type == crate::xref::XRefEntryType::Uncompressed)
        .map(|(n, e)| ObjectRef::new(n, e.generation))
}

/// Heuristic: does this candidate table actually look like wrapped prose
/// clustered into x-columns rather than a real grid?
///
/// Cell contents in real data tables are atomic units (numbers, codes,
/// names, short labels): they almost always start with an uppercase
/// letter, a digit, or a symbol (currency, +/-, punctuation marker)
/// rarely end with a mid-sentence comma or semicolon. Prose-as-table
/// cells, by contrast, are fragments of running sentences — they
/// frequently start with a lowercase stopword ("and", "the", "to") because
/// the column boundary fell mid-clause, and frequently end with `,` or
/// `;` for the same reason.
///
/// We reject the candidate when either signal exceeds its threshold:
///   • > 12 % of cells end in `,` or `;` (mid-sentence tails), or
///   • > 25 % of cells start with a lowercase ASCII letter
///     (continuation fragments).
///
/// Thresholds chosen to clear the false positives flagged in the 88-PDF
/// regression (`searchable.pdf`, the WFMYY press-release, several arxiv
/// preprints) without disturbing legitimate data tables — sailing scores,
/// IRS forms, and the CJK traffic-volume grid all stay well below both
/// bars.
fn looks_like_prose_table(table: &crate::structure::Table) -> bool {
    let mut total = 0usize;
    let mut sentence_tails = 0usize;
    let mut lower_starts = 0usize;
    let mut leader_dots = 0usize;
    for row in &table.rows {
        for cell in &row.cells {
            let trimmed = cell.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            total += 1;
            if let Some(last) = trimmed.chars().last() {
                if matches!(last, ',' | ';') {
                    sentence_tails += 1;
                }
            }
            if let Some(first) = trimmed.chars().next() {
                if first.is_ascii_lowercase() {
                    lower_starts += 1;
                }
            }
            // Table-of-contents leader runs (". . . . . . ." between an
            // entry's title and its page number) cluster into their own
            // x-columns and create phantom 10–12-column "tables" out of
            // an ordinary three-column TOC. A cell whose content is
            // exclusively dots and spaces is the leader, not data.
            if trimmed.chars().all(|c| c == '.' || c == ' ') {
                leader_dots += 1;
            }
        }
    }
    if total < 10 {
        return false;
    }
    let tail_ratio = sentence_tails as f32 / total as f32;
    let lower_ratio = lower_starts as f32 / total as f32;
    let leader_ratio = leader_dots as f32 / total as f32;
    tail_ratio > 0.12 || lower_ratio > 0.25 || leader_ratio > 0.10
}

/// Check whether the object at the xref offset for `obj_ref` looks like a valid header.
fn validate_object_at_offset<R: Read + Seek>(
    reader: &mut R,
    xref: &crate::xref::CrossRefTable,
    obj_ref: ObjectRef,
) -> bool {
    let entry = match xref.get(obj_ref.id) {
        Some(e) => e,
        None => return false,
    };
    // Compressed objects live inside object streams — their "offset" is the
    // stream object number, not a byte position. We cannot validate them by
    // seeking, but their presence in a correctly parsed xref stream is
    // sufficient proof that the xref is valid.
    if entry.entry_type == crate::xref::XRefEntryType::Compressed {
        return true;
    }
    if reader.seek(SeekFrom::Start(entry.offset)).is_err() {
        return false;
    }
    let mut buf = [0u8; 32];
    let n = reader.read(&mut buf).unwrap_or(0);
    if n == 0 {
        return false;
    }
    let s = String::from_utf8_lossy(&buf[..n]);
    // A valid object header starts with "N G obj"
    let mut parts = s.split_whitespace();
    // first token should be a number (obj id)
    let first_is_num = parts.next().is_some_and(|t| t.parse::<u32>().is_ok());
    let second_is_num = parts.next().is_some_and(|t| t.parse::<u16>().is_ok());
    let third_is_obj = parts
        .next()
        .is_some_and(|t| t == "obj" || t.starts_with("obj"));
    first_is_num && second_is_num && third_is_obj
}

/// Validate that the /Root catalog object is loadable from the xref.
fn validate_root_loadable<R: Read + Seek>(
    reader: &mut R,
    xref: &crate::xref::CrossRefTable,
    trailer: &Object,
) -> bool {
    let root_ref = match get_root_ref_from_trailer(trailer) {
        Some(r) => r,
        None => return false, // No /Root at all — can't validate
    };
    validate_object_at_offset(reader, xref, root_ref)
}

/// Parse only the two whitespace-delimited fields and the keyword. Like
/// the recovery scanner, accept any PDF line ending and adjacent delimiters.
fn object_header(bytes: &[u8]) -> Option<(&str, &str, &[u8])> {
    fn field(bytes: &[u8]) -> Option<(&str, &[u8])> {
        let input = bytes.trim_ascii_start();
        let end = input.iter().take(64).position(u8::is_ascii_whitespace)?;
        Some((std::str::from_utf8(&input[..end]).ok()?, &input[end..]))
    }
    let (id, rest) = field(bytes)?;
    let (generation, rest) = field(rest)?;
    let data = rest.trim_ascii_start().strip_prefix(b"obj")?;
    Some((id, generation, data))
}

/// Parse PDF header (%PDF-x.y) from a reader.
///
/// # Arguments
///
/// * `reader` - A readable and seekable source (e.g., File, Cursor)
/// * `lenient` - If false, fail if header not at byte 0; if true, search first 8192 bytes
///
/// # Returns
///
/// Returns `Ok((major, minor, offset))` with the PDF version and byte offset where header was found.
/// In strict mode, offset will be 0 if successful. In lenient mode, offset may be > 0 for PDFs
/// with leading binary data (compliant with ISO 32000-1:2008, page 41).
pub fn parse_header<R: Read + Seek>(reader: &mut R, lenient: bool) -> Result<(u8, u8, u64)> {
    // Try to get current position
    let start_pos = reader.stream_position().unwrap_or(0);

    // Read first 8 bytes for fast path (header at byte 0)
    let mut header = [0u8; 8];
    let strict_read_ok = match reader.read_exact(&mut header) {
        Ok(_) => {
            // Check if header is at position 0
            if &header[0..5] == b"%PDF-" {
                return parse_version_from_header(&header, lenient)
                    .map(|(major, minor)| (major, minor, 0));
            }
            true
        }
        Err(e) => {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                // File too short for PDF header
                if !lenient {
                    return Err(Error::InvalidHeader(
                        "File too short for PDF header (expected at least 8 bytes)".to_string(),
                    ));
                }
                false
            } else {
                return Err(Error::InvalidHeader(format!("Failed to read file: {}", e)));
            }
        }
    };

    // If strict mode and first 8 bytes read, fail immediately
    if !lenient && strict_read_ok {
        return Err(Error::InvalidHeader(format!(
            "Expected '%PDF-' at byte 0, found '{}'",
            String::from_utf8_lossy(&header[0..5])
        )));
    }

    // Lenient mode: search first 8192 bytes
    reader.seek(SeekFrom::Start(start_pos))?;

    // Read up to 8192 bytes
    let mut buffer = vec![0u8; 8192];
    let bytes_read = match reader.read(&mut buffer) {
        Ok(0) => {
            return Err(Error::InvalidHeader(
                "File is empty (0 bytes read)".to_string(),
            ))
        }
        Ok(n) => n,
        Err(e) => {
            return Err(Error::InvalidHeader(format!(
                "I/O error while searching for PDF header: {}",
                e
            )))
        }
    };

    buffer.truncate(bytes_read);

    // Search for "%PDF-" marker
    match find_substring(&buffer, b"%PDF-") {
        Some(offset) => {
            // Verify we have enough bytes for the version
            if offset + 8 > buffer.len() {
                return Err(Error::InvalidHeader(
                    "PDF header found but insufficient bytes for version".to_string(),
                ));
            }

            let header_bytes = &buffer[offset..offset + 8];
            let mut header_arr = [0u8; 8];
            header_arr.copy_from_slice(header_bytes);

            let (major, minor) = parse_version_from_header(&header_arr, true)?;

            // Standardize reader position to just after the header
            // (consistent with strict mode behavior at line 4378)
            let header_start = start_pos + offset as u64;
            let after_header = header_start + 8;
            reader.seek(SeekFrom::Start(after_header))?;

            Ok((major, minor, header_start))
        }
        None => {
            if lenient {
                // Some PDFs lack a %PDF- header entirely (e.g., start with a binary
                // comment like %\xe2\xe3\xcf\xd3). Default to version 1.4.
                log::warn!("No %PDF- header found; assuming version 1.4 in lenient mode");
                reader.seek(SeekFrom::Start(0))?;
                Ok((1, 4, 0))
            } else {
                Err(Error::InvalidHeader(
                    "No PDF header found in first 8192 bytes of file".to_string(),
                ))
            }
        }
    }
}

/// Parse version information from a header buffer.
/// Assumes buffer starts with "%PDF-" and has at least 8 bytes.
///
/// When `lenient` is true, malformed version strings (e.g., `%PDF-1.\n`, `%PDF-a.4`)
/// default to version (1, 4) instead of returning an error.
fn parse_version_from_header(header: &[u8; 8], lenient: bool) -> Result<(u8, u8)> {
    // Check magic bytes "%PDF-"
    if &header[0..5] != b"%PDF-" {
        return Err(Error::InvalidHeader(format!(
            "Expected '%PDF-', found '{}'",
            String::from_utf8_lossy(&header[0..5])
        )));
    }

    // Parse version (e.g., "1.7")
    // Format: %PDF-M.m where M is major version (1 digit), m is minor version (1 digit)
    if header[6] != b'.' {
        if lenient {
            log::warn!(
                "Malformed PDF version format (expected '.', found '{}'), defaulting to 1.4",
                header[6] as char
            );
            return Ok((1, 4));
        }
        return Err(Error::InvalidHeader(format!(
            "Invalid version format: expected '.', found '{}'",
            header[6] as char
        )));
    }

    let major = header[5];
    let minor = header[7];

    // Validate digits
    if !major.is_ascii_digit() || !minor.is_ascii_digit() {
        if lenient {
            log::warn!(
                "Malformed PDF version '{}.{}' (non-digit characters), defaulting to 1.4",
                major as char,
                minor as char
            );
            return Ok((1, 4));
        }
        return Err(Error::InvalidHeader(format!(
            "Invalid version: {}.{} (not digits)",
            major as char, minor as char
        )));
    }

    let major = major - b'0';
    let minor = minor - b'0';

    // Validate version range (PDF 1.0 - 2.0)
    if major > 2 || (major == 0 && minor == 0) {
        if lenient {
            log::warn!(
                "Unsupported PDF version {}.{}, defaulting to 1.4",
                major,
                minor
            );
            return Ok((1, 4));
        }
        return Err(Error::UnsupportedVersion(format!("{}.{}", major, minor)));
    }

    Ok((major, minor))
}

/// Parse the trailer dictionary from a reader.
///
/// The trailer comes immediately after the xref table and before "startxref".
/// It starts with the keyword "trailer" followed by a dictionary.
///
/// # Example Format
///
/// # Arguments
///
/// * `reader` - A readable source positioned after the xref table
///
/// # Returns
///
/// Returns the trailer dictionary as an `Object`.
///
/// # Errors
///
/// Returns an error if:
/// - The "trailer" keyword is not found
/// - The dictionary following "trailer" cannot be parsed
/// - The reader encounters an I/O error
pub fn parse_trailer<R: Read>(reader: &mut R) -> Result<Object> {
    // The reader should already be positioned after the xref table
    // We need to read until we find "trailer", then parse the dictionary

    let mut buffer = Vec::new();
    reader.read_to_end(&mut buffer)?;

    // Find "trailer" keyword
    let content = String::from_utf8_lossy(&buffer);
    let trailer_pos = content.find("trailer").ok_or_else(|| {
        Error::InvalidPdf("Trailer keyword not found after xref table".to_string())
    })?;

    // Skip past "trailer" keyword (7 bytes)
    let dict_start = trailer_pos + 7;
    if dict_start >= buffer.len() {
        return Err(Error::UnexpectedEof);
    }

    // Parse the dictionary that follows
    let (_, trailer_dict) = parse_object(&buffer[dict_start..]).map_err(|e| Error::ParseError {
        offset: dict_start,
        reason: format!("Failed to parse trailer dictionary: {:?}", e),
    })?;

    // Verify it's a dictionary
    if trailer_dict.as_dict().is_none() {
        return Err(Error::InvalidPdf("Trailer is not a dictionary".to_string()));
    }

    Ok(trailer_dict)
}

/// Find the first occurrence of a substring in a byte slice.
///
/// Returns the index of the first occurrence, or None if not found.
fn find_substring(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }

    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
pub(crate) mod tree_tests {
    use super::*;

    pub(crate) fn from_objects(objects: &[String]) -> PdfDocument {
        use std::fmt::Write;
        let mut data = "%PDF-1.7\n".to_owned();
        let mut offsets = String::new();
        for (i, object) in objects.iter().enumerate() {
            writeln!(offsets, "{:010} 00000 n ", data.len()).unwrap();
            writeln!(data, "{} 0 obj\n{object}\nendobj", i + 1).unwrap();
        }
        let start = data.len();
        let size = 1 + objects.len();
        write!(data, "xref\n0 {size}\n0000000000 65535 f \n{offsets}trailer\n<</Size {size} /Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n").unwrap();
        PdfDocument::from_bytes(data.into_bytes()).unwrap()
    }

    #[test]
    fn only_the_same_font_program_shares_the_parsed_cmap() {
        let doc = from_objects(&[
            "<</Type/Catalog/Pages 2 0 R>>".into(),
            "<</Type/Pages/Count 0/Kids[]>>".into(),
            "<</Type/Font/Subtype/TrueType/BaseFont/ABCDEF+Ink/FontDescriptor 6 0 R>>".into(),
            "<</Type/Font/Subtype/TrueType/BaseFont/XYZABC+Ink/FontDescriptor 6 0 R>>".into(),
            "<</Type/Font/Subtype/TrueType/BaseFont/ABCDEF+Ink/FontDescriptor 7 0 R>>".into(),
            "<</Type/FontDescriptor/FontName/Ink/Flags 4/FontFile2 8 0 R>>".into(),
            "<</Type/FontDescriptor/FontName/Ink/Flags 4/FontFile2 9 0 R>>".into(),
            "<</Length 1>>\nstream\nx\nendstream".into(),
            "<</Length 1>>\nstream\ny\nendstream".into(),
            "<</Type/Font/Subtype/Type0/BaseFont/Other/Encoding/Identity-H/DescendantFonts[<</Type/Font/Subtype/CIDFontType2/BaseFont/Other/FontDescriptor 6 0 R/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>".into(),
        ]);
        let font = |id| {
            let object = doc.load_object(ObjectRef::new(id, 0)).unwrap();
            crate::fonts::FontInfo::from_dict(&object, &doc)
                .unwrap()
                .truetype_cmap
        };
        let first = font(3);
        assert!(Arc::ptr_eq(&first, &font(4)));
        assert!(Arc::ptr_eq(&first, &font(10)));
        assert!(!Arc::ptr_eq(&first, &font(5)));
    }

    #[test]
    fn a_missing_run_has_width_but_no_place_in_the_text_order() {
        for sign in ["<0041> Tj", "[<0041>] TJ"] {
            let content = format!(
                "BT 20 240 Td /A 10 Tf (Start) Tj /B 10 Tf {sign} /A 10 Tf 0 -40 Td (End) Tj ET"
            );
            let doc = from_objects(&[
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]/Contents 4 0 R/Resources<</Font<</A 5 0 R/B 6 0 R>>>>>>".into(),
                format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
                "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".into(),
                "<</Type/Font/Subtype/Type0/BaseFont/Ink/Encoding/Identity-H/DescendantFonts[<</Type/Font/Subtype/CIDFontType2/BaseFont/Ink/DW 600/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>".into(),
            ]);
            let spans = doc.extract_spans(0).unwrap();
            assert_eq!(spans.len(), 2);
            assert_eq!(spans[1].sequence, spans[0].sequence + 1);
            assert_eq!(doc.unmapped_glyphs(0).0, 1);
            let chars = doc.extract_chars(0).unwrap();
            let blank = chars.iter().find(|ch| ch.char == '\u{fffd}').unwrap();
            assert!((blank.advance_width - 6.0).abs() < 0.001);
        }
    }

    #[test]
    fn spacing_accents_need_a_letter_under_them() {
        let pdf = |data: &str| {
            from_objects(&[
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>".into(),
                format!("<</Length {}>>\nstream\n{data}\nendstream", data.len()),
                "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding/FirstChar 32/LastChar 255/Widths[".to_owned() + &"500 ".repeat(224) + "]>>",
            ])
        };
        for (mark, letter, expected) in [
            ("AF", "61", 'ā'),
            ("B4", "65", 'é'),
            ("60", "65", 'è'),
            ("B8", "63", 'ç'),
            ("A8", "75", 'ü'),
            ("5E", "6F", 'ô'),
            ("7E", "6E", 'ñ'),
        ] {
            let plain = format!("BT /F 12 Tf 40 700 Td <{mark}{letter}> Tj ET");
            let over = format!("BT /F 12 Tf 40 700 Td [<{mark}> 500 <{letter}>] TJ ET");
            let apart = pdf(&plain).extract_spans(0).unwrap();
            let joined = pdf(&over).extract_spans(0).unwrap();
            let chars =
                |spans: &[TextSpan]| spans.iter().map(|s| s.text.as_str()).collect::<String>();
            let original = [mark, letter].map(|hex| u8::from_str_radix(hex, 16).unwrap() as char);
            assert_eq!(chars(&apart), String::from_iter(original), "{mark}");
            assert_eq!(chars(&joined), expected.to_string(), "{mark}");
        }
    }

    #[test]
    fn spacing_accents_in_separate_runs_follow_glyph_size() {
        use crate::geometry::Rect;
        for em in [2., 4., 8., 24., 48.] {
            let glyph = |char, x| TextChar {
                char,
                origin_x: x,
                origin_y: 10.,
                advance_width: em / 2.,
                font_size: em,
                ..Default::default()
            };
            let span = |text: &str, x| TextSpan {
                text: text.to_owned(),
                bbox: Rect::new(x, 10., em / 2., em),
                font_size: em,
                ..Default::default()
            };
            for (base, distance, expected) in [
                ("a", 0., "ā"),
                ("a", em / 2., "ˉa"),
                ("a", em, "ˉa"),
                ("ˉ", em / 2., "ˉˉ"),
                ("章", em / 2., "ˉ章"),
            ] {
                let mut first = span("ˉ", 20.);
                let mut next = span(base, 20. + distance);
                let drawn = [
                    glyph('ˉ', 20.),
                    glyph(base.chars().next().unwrap(), 20. + distance),
                ];
                PdfDocument::compose_spacing_accent(
                    &mut first,
                    Some(&mut next),
                    &[&drawn[0], &drawn[1]],
                );
                assert_eq!(
                    first.text + &next.text,
                    expected,
                    "size {em}, gap {distance}"
                );
            }
        }
    }

    #[test]
    fn object_keywords_after_non_ascii_bytes() {
        assert!(object_header(b"24 \xff obj").is_none());
        assert!(object_header("毛endobj".as_bytes()).is_none());
        assert!(object_header("éobj".as_bytes()).is_none());
        assert_eq!(object_header(b"37 1 obj<<"), Some(("37", "1", &b"<<"[..])));
        assert_eq!(
            object_header(b"7\r0\robj\r(x)"),
            Some(("7", "0", &b"\r(x)"[..]))
        );
    }

    #[test]
    fn an_early_xref_entry_does_not_cut_off_the_previous_stream() {
        let mut pdf = from_objects(&[
            "<</Type/Catalog/Pages 2 0 R>>".into(),
            "<</Type/Pages/Count 0/Kids[]>>".into(),
            "<</Length 32>>\nstream\nabcdefghijklmnopqrstuvwxyz012345\nendstream".into(),
            "(after)".into(),
        ]);
        let offset = pdf.xref.get(4).unwrap().offset;
        let entry = format!("{offset:010} 00000 n");
        let pos = memchr::memmem::find(&pdf.source_bytes, entry.as_bytes()).unwrap();
        pdf.source_bytes[pos..pos + 10].copy_from_slice(format!("{:010}", offset - 30).as_bytes());
        let pdf = PdfDocument::from_bytes(pdf.source_bytes).unwrap();
        assert_eq!(
            pdf.load_object(ObjectRef::new(3, 0))
                .unwrap()
                .decode_stream_data()
                .unwrap(),
            b"abcdefghijklmnopqrstuvwxyz012345"
        );
        assert_eq!(
            pdf.load_object(ObjectRef::new(4, 0)).unwrap().as_string(),
            Some(&b"after"[..])
        );
    }

    #[test]
    fn filters_behind_references_decode_like_direct_ones() {
        let stream =
            |entries: &str| format!("<<{entries}/Length 11>>\nstream\n68656C6C6F>\nendstream");
        let pdf = from_objects(&[
            "<</Type/Catalog/Pages 2 0 R>>".into(),
            "<</Type/Pages/Count 0/Kids[]>>".into(),
            "/ASCIIHexDecode".into(),
            "[3 0 R]".into(),
            "4 0 R".into(),
            stream("/Filter 3 0 R"),
            stream("/Filter[3 0 R]"),
            stream("/Filter 4 0 R"),
            stream("/Filter 5 0 R/DecodeParms 5 0 R"),
            // A loop or a missing object is no filter, and no endless search.
            stream("/Filter 10 0 R"),
            stream("/Filter 99 0 R"),
            "12 0 R".into(),
            stream("/Filter 12 0 R"),
        ]);
        for id in 6..=9 {
            assert_eq!(
                pdf.load_object(ObjectRef::new(id, 0))
                    .unwrap()
                    .decode_stream_data()
                    .unwrap(),
                b"hello",
                "object {id}"
            );
        }
        for id in [10, 11, 13] {
            assert_eq!(
                pdf.load_object(ObjectRef::new(id, 0))
                    .unwrap()
                    .decode_stream_data()
                    .unwrap(),
                b"68656C6C6F>",
                "object {id}"
            );
        }
    }

    #[test]
    fn a_form_whose_dictionary_holds_another_subtype_first_is_read() {
        // Acrobat Fill & Sign: forms in forms, each holding a dictionary with a
        // /Subtype of its own before its /Subtype /Form.
        let form = |head: &str, body: &str| {
            format!(
                "<<{head}/Length {}>>\nstream\n{body}\nendstream",
                body.len()
            )
        };
        let pdf = from_objects(&[
            "<</Type/Catalog/Pages 2 0 R>>".into(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 4 0 R\
             /Resources<</XObject<</Fm0 5 0 R>>>>>>"
                .into(),
            form("", "/ADBE_FillSign BMC q /Fm0 Do Q EMC"),
            form(
                "/ADBE_FillSign<</Subtype/page/Type/FillSignData>>/BBox[224 460 280 520]\
                 /Resources<</XObject<</Fm0 6 0 R>>>>/Subtype/Form/Type/XObject",
                "q /Fm0 Do Q",
            ),
            form(
                "/ADBE_FillSign<</Subtype/fields/Type/FillSignData>>/BBox[224 460 280 520]\
                 /Resources<</XObject<</Fm0 7 0 R>>>>/Subtype/Form/Type/XObject",
                "q q /Fm0 Do Q Q",
            ),
            form(
                "/ADBE_FillSign<</Subtype/text/Type/FillSignData>>/BBox[0 -3 60 11]\
                 /Matrix[1 0 0 1 227 480]/Resources<</Font<</F 8 0 R>>>>/Subtype/Form/Type/XObject",
                "BT /F 10 Tf 1 0 0 1 0 0 Tm (4 May 2021)Tj ET",
            ),
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".into(),
        ]);
        let text: String = pdf
            .extract_spans(0)
            .unwrap()
            .iter()
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(text.trim(), "4 May 2021");
    }

    #[test]
    fn missing_endstream_does_not_swallow_the_next_object() {
        let pdf = from_objects(&[
            "<</Type/Catalog/Pages 2 0 R>>".into(),
            "<</Type/Pages/Count 0/Kids[]>>".into(),
            "<</Length 50>>\nstream\ntruncated".into(),
            "<</Length 4>>\nstream\nnext\nendstream".into(),
        ]);
        assert!(matches!(
            pdf.load_object(ObjectRef::new(3, 0)).unwrap(),
            Object::Null
        ));
        assert_eq!(
            pdf.load_object(ObjectRef::new(4, 0))
                .unwrap()
                .decode_stream_data()
                .unwrap(),
            b"next"
        );
    }

    #[test]
    fn object_boundaries_do_not_depend_on_line_feeds_or_form_lookups() {
        let pdf = from_objects(&[
            "<</Type/Catalog/Pages 2 0 R>>".into(),
            "<</Type/Pages/Count 0/Kids[]>>".into(),
            "<</Subtype/Form/Length 12>>\nstream\nA endobj B C\nendstream".into(),
            "<</Subtype/Image>>".into(),
            "(one endobj two)".into(),
        ]);
        let mut raw = pdf.source_bytes;
        for byte in &mut raw {
            if *byte == b'\n' {
                *byte = b'\r';
            }
        }
        let pdf = PdfDocument::from_bytes(raw).unwrap();
        let obj = ObjectRef::new(3, 0);
        let data = pdf
            .bytes_at(pdf.xref.get(3).unwrap().offset, usize::MAX)
            .unwrap();
        let (_, _, body) = object_header(data).unwrap();
        assert!(!pdf.is_form_xobject(ObjectRef::new(4, 0)));
        assert_eq!(
            parse_object(body).unwrap().1.decode_stream_data().unwrap(),
            b"A endobj B C"
        );
        assert_eq!(
            pdf.load_object(obj).unwrap().decode_stream_data().unwrap(),
            b"A endobj B C"
        );
        assert_eq!(
            pdf.load_object(ObjectRef::new(5, 0)).unwrap().as_string(),
            Some(&b"one endobj two"[..])
        );
        assert!(pdf.bytes_at(u64::MAX, 8).is_none());
    }

    #[test]
    fn word_extraction_depends_on_glyphs_not_page_extent() {
        let overflow = "9".repeat(80) + ".0";
        for (size, entries, transform) in [
            ("1000000000 800", "", ""),
            ("1000000000000000000 800", "", ""),
            ("-1000000000 800", "", ""),
            ("1000000000 800", "/Rotate 90", ""),
            ("600 800", "/CropBox[0 0 1000000000000000000 800]", ""),
            ("600 800", "/UserUnit 1000000000", ""),
            ("NaN 800", "", ""),
            ("600 800", "/CropBox[0 0 NaN 800]", ""),
            ("1000000000000000000 800", "", "1000000000 0 0 1 0 0 cm"),
            ("1000000000000000000 800", "", "1 0 0 1 999999995 0 cm"),
            (format!("{overflow} 800").as_str(), "", ""),
        ] {
            let stream = format!("{transform} BT /F 12 Tf 0 10 Td (a) Tj ET");
            let pdf = from_objects(&[
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
                format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 {size}]{entries}/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>"),
                format!("<</Length {}>>\nstream\n{stream}\nendstream", stream.len()),
                "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".into(),
            ]);
            let (words, ..) = pdf.extract_words_inner(0).unwrap();
            assert!(
                words.iter().any(|word| word.text == "a"),
                "{size} {entries} {transform}"
            );
        }
    }

    #[test]
    fn annotations_use_the_page_index_including_indirect_arrays() {
        let doc = from_objects(&[
            "<</Type/Catalog/Pages 2 0 R>>".into(),
            "<</Type/Pages/Count 3/MediaBox[0 0 420 600]/Kids[4 0 R 3 0 R]>>".into(),
            "<</Type/Page/Parent 2 0 R/Annots 7 0 R>>".into(),
            "<</Type/Pages/Count 2/Parent 2 0 R/Kids[6 0 R 5 0 R]>>".into(),
            "<</Type/Page/Parent 4 0 R>>".into(),
            "<</Type/Page/Parent 4 0 R/Annots[9 0 R]>>".into(),
            "[8 0 R]".into(),
            "<</Type/Annot/Subtype/Text/Contents(last)>>".into(),
            "<</Type/Annot/Subtype/Text/Contents(first)>>".into(),
        ]);
        // Visit the pages out of order before and after the full tree walk.
        for populated in [false, true] {
            if populated {
                doc.populate_page_cache().unwrap();
            }
            let note = |i| doc.get_annotations(i).unwrap().remove(0).contents.unwrap();
            assert_eq!(note(2), "last");
            assert!(doc.get_annotations(1).unwrap().is_empty());
            assert_eq!(note(0), "first");
        }
    }

    #[test]
    fn a_page_without_fonts_still_reports_incomplete_operands() {
        for (stream, incomplete) in [("BT [[ (x) ET", true), ("BT [(x)] TJ ET", false)] {
            let pdf = from_objects(&[
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Contents 4 0 R/Resources<<>>>>"
                    .into(),
                format!("<</Length {}>>\nstream\n{stream}\nendstream", stream.len()),
            ]);
            let (body, side) = pdf.layout_spans(0).unwrap();
            assert!(body.is_empty() && side.is_empty());
            assert_eq!(pdf.incomplete_operands(), incomplete, "{stream}");
        }
    }

    #[test]
    fn painted_path_probe_and_full_extraction_agree() {
        for (stream, expected) in [
            ("0 0 m 1 1 l n S", false),
            ("30 20 50 70 re W n", false),
            ("0 0 m 1 1 l W S", true),
            ("BT (10 30 m 40 50 l S) Tj ET", false),
            ("% S\n 10 20 m 20 40 l f*", true),
            ("q 20 30 10 10 re Q b", true),
            ("S f B", false),
            ("0 0 m 1 2 3 4 5 6 c s", true),
            ("q /Shape Do Q", true),
            ("q /Missing Do Q", false),
        ] {
            let pdf = from_objects(&[
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Contents 4 0 R/Resources<</XObject<</Shape 5 0 R>>>>>>".into(),
                format!("<</Length {}>>\nstream\n{stream}\nendstream",stream.len()),
                "<</Type/XObject/Subtype/Form/BBox[0 0 20 20]/Length 13>>\nstream\n1 2 m 3 4 l S\nendstream".into(),
            ]);
            let full = !pdf.extract_paths(0).unwrap().is_empty();
            assert_eq!(full, expected, "{stream}");
            assert_eq!(pdf.has_painted_path(0).unwrap(), full, "{stream}");
        }
    }

    #[test]
    fn cyclic_and_repeated_kids_do_not_hide_the_other_pages() {
        let doc = from_objects(&[
            "<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R>>".into(),
            "<</Type/Pages/Kids[2 0 R 4 0 R 4 0 R 3 0 R]>>".into(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 70 80]>>".into(),
            "<</Type/Pages/Parent 2 0 R/Kids[2 0 R 5 0 R]>>".into(),
            "<</Type/Page/Parent 4 0 R/MediaBox[0 0 80 90]>>".into(),
            "<</Type/StructTreeRoot/K[<</S/P/Pg 3 0 R/K 1>>]>>".into(),
        ]);
        assert_eq!(doc.get_page_count_by_scanning().unwrap(), 2);
        assert_eq!(
            doc.page_leaves(ObjectRef::new(2, 0)),
            [ObjectRef::new(5, 0), ObjectRef::new(3, 0)]
        );
        let tree = doc.structure_tree().unwrap().unwrap();
        assert_eq!(tree.root_elements[0].page, Some(1));
    }

    #[test]
    fn deep_tags_and_cyclic_destinations_have_finite_walks() {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(|| {
                let mut objects = vec![
                    "<</Type/Catalog/Pages 2 0 R/StructTreeRoot 3 0 R/Outlines 4 0 R/Names<</Dests 7 0 R>>>>".into(),
                    "<</Type/Pages/Count 0/Kids[]>>".into(),
                    "<</Type/StructTreeRoot/K 9 0 R>>".into(),
                    "<</First 5 0 R>>".into(),
                    "<</Title(Entry)/First 5 0 R/Next 5 0 R>>".into(),
                    "6 0 R".into(),
                    "<</Kids[7 0 R 7 0 R 8 0 R]>>".into(),
                    "<</Names[(root)<</D(root)>>]>>".into(),
                ];
                objects.extend((10..=2048).map(|i|format!("<</S/Part/K {i} 0 R>>")));
                objects.push("<</S/P/K 0>>".into());
                let doc = from_objects(&objects);
                let tree = doc.structure_tree().unwrap().unwrap();
                let items = crate::structure::traverse_structure_tree(&tree, 0).unwrap();
                assert_eq!(items[0].mcid, Some(0));
                assert!(doc.flattened_tags());
                let items = doc.get_outline().unwrap().unwrap();
                assert_eq!(items.len(),1);
                assert!(items[0].children.is_empty());
                assert!(doc.resolve_named_destination("root").unwrap().is_none());
                assert!(matches!(doc.destination_target(ObjectRef::new(6,0)),Err(Error::CircularReference(_))));
            })
            .unwrap().join().unwrap();
    }

    #[test]
    fn content_below_nested_divisions_keeps_its_order_and_role() {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(|| {
                for depth in [3, 300] {
                    let mut objects = vec![
                        "<</Type/Catalog/Pages 2 0 R/StructTreeRoot 3 0 R>>".into(),
                        "<</Type/Pages/Count 1/Kids[4 0 R]>>".into(),
                        "<</Type/StructTreeRoot/K[5 0 R 6 0 R]>>".into(),
                        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 450 680]>>".into(),
                        "<</S/H2/Pg 4 0 R/K 7>>".into(),
                    ];
                    objects.extend((7..7 + depth).map(|i| format!("<</S/Div/K [{i} 0 R]>>")));
                    objects.push("<</S/P/Pg 4 0 R/K[4 5]>>".into());
                    let doc = from_objects(&objects);
                    let tree = doc.structure_tree().unwrap().unwrap();
                    let items = crate::structure::traverse_structure_tree(&tree, 0).unwrap();
                    assert_eq!(
                        items.iter().filter_map(|v| v.mcid).collect::<Vec<_>>(),
                        [7, 4, 5]
                    );
                    assert_eq!(items[0].heading_level, Some(2));
                    assert_eq!(items[1].parsed_type, crate::structure::StructType::P);
                    assert_eq!(doc.flattened_tags(), depth == 300);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn page_depth_does_not_consume_the_thread_stack() {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(|| {
                let mut nodes = vec!["<</Type/Catalog/Pages 2 0 R>>".to_string()];
                nodes.extend((3..=2048).map(|kid| format!("<</Type/Pages/Kids[{kid} 0 R]>>")));
                nodes.push("<</Type/Page/MediaBox[0 0 320 480]>>".into());
                let doc = from_objects(&nodes);
                assert_eq!(doc.get_page_count_by_scanning().unwrap(), 1);
                assert!(doc.get_page_ref(0).is_err());
                assert!(doc.all_page_refs().is_err());
                doc.populate_page_cache().unwrap();
                assert!(doc
                    .get_page_from_tree(ObjectRef::new(2, 0), 0, &mut 0, &mut HashMap::new())
                    .is_err());
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

#[cfg(test)]
mod rtl_origin_tests {
    use super::*;

    fn measured(text: &str) -> Vec<TextChar> {
        text.chars()
            .enumerate()
            .map(|(i, char)| TextChar {
                char,
                origin_x: i as f32 * 6.,
                advance_width: 6.,
                ..Default::default()
            })
            .collect()
    }

    fn stamp(text: &str, glyphs: &[TextChar]) -> Option<TextSpan> {
        let mut span = TextSpan {
            text: text.into(),
            char_widths: vec![6.; text.chars().count()],
            ..Default::default()
        };
        span.bbox.width = span.char_widths.iter().sum();
        let line = glyphs.iter().collect::<Vec<_>>();
        PdfDocument::stamp_hebrew_origins(&mut span, &text.chars().collect::<Vec<_>>(), &line, 0)
            .then_some(span)
    }

    #[test]
    fn the_origin_and_advance_follow_the_letter_across_a_word_space() {
        let mut glyphs = measured("גד בא");
        glyphs[4].advance_width = 5.;
        let span = stamp("דג אב", &glyphs).unwrap();
        assert_eq!(span.text, "אב דג");
        assert_eq!(span.char_x_offsets, [24., 18., 12., 6., 0.]);
        assert_eq!(span.char_widths, [5., 6., 6., 6., 6.]);
        assert!(PdfDocument::has_rtl_origins(&span));
    }

    #[test]
    fn reject_ambiguous_glyphs_and_mixed_runs() {
        for (span, line) in [
            ("אבג", "גבא\u{200e}"),
            ("אבג", "אבג"),
            ("אבג", "גבב"),
            ("אבג", "גב"),
            ("א\u{05b0}ב", "ב\u{05b0}א"),
            ("אב12", "12בא"),
            ("אבC", "Cבא"),
            ("سلام", "مالس"),
        ] {
            assert!(stamp(span, &measured(line)).is_none());
        }
        let mut glyphs = measured("גבא");
        glyphs[1].origin_x = 0.;
        assert!(stamp("אבג", &glyphs).is_none());
        glyphs[1].origin_x = 6.;
        glyphs[1].origin_y = 1.;
        assert!(stamp("אבג", &glyphs).is_none());
    }
}

#[cfg(test)]
mod header_pass_tests {
    use super::*;

    fn sample() -> PdfDocument {
        with_form("BT /F 9 Tf 40 290 Td (inside) Tj ET")
    }

    fn with_form(form: &str) -> PdfDocument {
        invocation(form, "/X Do ")
    }

    fn invocation(form: &str, call: &str) -> PdfDocument {
        use std::fmt::Write;
        let resources = "/Font << /F 3 0 R >>";
        let stream = |dict: &str, data: &str| {
            format!(
                "<<{dict} /Length {}>>\nstream\n{data}\nendstream",
                data.len()
            )
        };
        let mut objects = vec![
            "<</Type/Catalog /Pages 2 0 R>>".to_owned(),
            "<</Type/Pages /Count 3 /Kids [5 0 R 7 0 R 9 0 R]>>".to_owned(),
            "<</Type/Font /Subtype/Type1 /BaseFont/Helvetica>>".to_owned(),
            stream(
                &format!(
                    "/Type/XObject /Subtype/Form /BBox [0 0 420 610] /Resources <<{resources}>>"
                ),
                form,
            ),
        ];
        for (index, prefix) in ["", call, ""].into_iter().enumerate() {
            let contents = 6 + index * 2;
            objects.push(format!(
                "<</Type/Page /Parent 2 0 R /MediaBox [0 0 420 610] /Resources <<{resources} /XObject <</X 4 0 R>>>> /Contents {contents} 0 R>>"
            ));
            objects.push(stream(
                "",
                &format!("{prefix}BT /F 12 Tf 65 385 Td (row {index}) Tj ET"),
            ));
        }
        let mut file = "%PDF-1.7\n".to_owned();
        let mut offsets = String::new();
        let size = 1 + objects.len();
        for (i, object) in objects.iter().enumerate() {
            writeln!(offsets, "{:010} 00000 n ", file.len()).unwrap();
            writeln!(file, "{} 0 obj\n{object}\nendobj", i + 1).unwrap();
        }
        let start = file.len();
        write!(file, "xref\n0 {size}\n0000000000 65535 f \n{offsets}trailer\n<</Size {size} /Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n").unwrap();
        PdfDocument::from_bytes(file.into_bytes()).unwrap()
    }

    fn read(
        pdf: &PdfDocument,
        page: usize,
    ) -> Vec<(String, usize, crate::geometry::Rect, Vec<f32>)> {
        pdf.extract_spans(page)
            .unwrap()
            .into_iter()
            .map(|span| (span.text, span.sequence, span.bbox, span.char_x_offsets))
            .collect()
    }

    #[test]
    fn form_replay_keeps_the_callers_replacement_and_artifact() {
        use super::tree_tests::from_objects;
        let stream = |dict: &str, body: &str| {
            format!(
                "<<{dict}/Length {}>>\nstream\n{body}\nendstream",
                body.len()
            )
        };
        let page = |id| {
            format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 400]/Resources<</Font<</F 7 0 R>>/XObject<</X 8 0 R>>>>/Contents {id} 0 R>>")
        };
        let body = |call: &str| stream("", &format!("{call} BT /F 10 Tf 20 220 Td (Tail) Tj ET"));
        let form = "BT /F 10 Tf 20 20 Td (Inside) Tj ET";
        for (first,second,contents) in [
            ("/X Do", "/Span <</ActualText (caption)>> BDC /X Do EMC",form),
            ("/X Do", "/Span <</MCID 8>> BDC /X Do EMC",form),
            ("/X Do", "/Artifact <</Type/Pagination/Subtype/Header>> BDC /X Do EMC",form),
            ("/X Do", "/X Do", "BT /F 10 Tf 20 20 Td (Inside) Tj 0 100 Td /Span <</ActualText (hidden)>> BDC (Out) Tj EMC ET"),
        ]{
            let objects=[
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".into(),
                page(5),page(6),body(first),body(second),
                "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".into(),
                stream("/Type/XObject/Subtype/Form/BBox[0 0 180 60]/Resources<</Font<</F 7 0 R>>>>",contents)
            ];
            for i in 0..2{
                let mut warm=from_objects(&objects);
                warm.reuse_header_spans();
                warm.extract_spans(1-i).unwrap();
                let fresh=from_objects(&objects);
                assert_eq!(read(&warm,i),read(&fresh,i),"{second}, page {i}");
                assert_eq!(warm.extract_chars(i).unwrap(),fresh.extract_chars(i).unwrap());
                let marked=|d:&PdfDocument|d.extract_spans(i).unwrap().into_iter().map(|s|(s.mcid,s.artifact_type)).collect::<Vec<_>>();
                assert_eq!(marked(&warm),marked(&fresh),"{second}, page {i}");
            }
        }
    }

    #[test]
    fn a_logical_rtl_replacement_has_the_same_glyphs_after_a_header_scan() {
        let stream = |s: &str| format!("<</Length {}>>\nstream\n{s}\nendstream", s.len());
        for (show, expected_text) in [
            ("<00010002> Tj <0004> Tj", "AשלוםB"),
            ("[<0001> 20 <0002>] TJ <0004> Tj", "AשלוםB"),
            ("[<0004>] TJ <00010002> Tj", "ABשלום"),
            ("[<0004>] TJ [<00010002>] TJ", "ABשלום"),
        ] {
            let page = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]/Resources<</Font<</F 6 0 R>>>>/Contents 5 0 R>>";
            let objects = [
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".into(),
                page.into(), page.into(),
                stream(&format!("BT /F 12 Tf 20 200 Td <0003> Tj {show} ET")),
                "<</Type/Font/Subtype/Type0/BaseFont/Ink/Encoding/Identity-H/ToUnicode 7 0 R/DescendantFonts[<</Type/Font/Subtype/CIDFontType2/BaseFont/Ink/DW 600/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>".into(),
                stream("begincmap\n1 begincodespacerange\n<0000><FFFF>\nendcodespacerange\n4 beginbfchar\n<0001><>\n<0002><05E905DC05D505DD>\n<0003><0041>\n<0004><0042>\nendbfchar\nendcmap"),
            ];
            let open = || super::tree_tests::from_objects(&objects);
            let fresh = open();
            let mut warmed = open();
            warmed.reuse_header_spans();
            warmed.extract_spans(0).unwrap();
            let actual = read(&warmed, 1);
            let expected = read(&fresh, 1);
            let glyphs = fresh.extract_chars(1).unwrap();
            assert_eq!(
                glyphs.iter().map(|g| g.char).collect::<String>(),
                expected_text
            );
            assert_eq!(warmed.extract_chars(1).unwrap(), glyphs, "{show}");
            assert_eq!(actual, expected, "{show}");
            assert_eq!(
                actual.iter().map(|s| s.0.as_str()).collect::<String>(),
                expected_text,
                "{show}"
            );
        }
    }

    #[test]
    fn only_catalog_tag_removal_can_share_a_header_scan() {
        let mut source = sample();
        let mut copy = sample();
        let mut changed = sample();
        // Simulate a tag-only update and a separate change to the page tree.
        let catalog = ObjectRef::new(1, 0);
        let mut root = source.catalog().unwrap().as_dict().unwrap().clone();
        root.insert("MarkInfo".into(), Object::Dictionary(HashMap::new()));
        root.insert(
            "StructTreeRoot".into(),
            Object::Reference(ObjectRef::new(11, 0)),
        );
        source
            .object_cache
            .lock_or_recover()
            .insert(catalog, Object::Dictionary(root));
        source.reuse_header_spans();
        source.extract_spans(0).unwrap();
        copy.reuse_running_headers_from(&source);
        let signatures =
            |doc: &PdfDocument| doc.running_artifact_signatures.lock_or_recover().clone();
        assert!(Arc::ptr_eq(
            &signatures(&source).unwrap(),
            &signatures(&copy).unwrap()
        ));
        assert!(copy.pending_spans.lock_or_recover().pages.is_empty());
        assert_eq!(read(&copy, 1), read(&sample(), 1));
        changed
            .xref
            .add_entry(3, crate::xref::XRefEntry::uncompressed(42, 0));
        changed.reuse_running_headers_from(&source);
        assert!(signatures(&changed).is_none());
    }

    #[test]
    fn pass_only_hands_off_replayable_pages() {
        let mut doc = sample();
        doc.reuse_header_spans();
        let control = sample();
        for pdf in [&doc, &control] {
            assert!(!pdf.extract_spans(0).unwrap().is_empty());
        }
        {
            let pending = doc.pending_spans.lock_or_recover();
            assert_eq!(pending.pages.len(), 2);
            assert!(pending.pages[&1].glyphs.is_some());
            assert!(pending.pages[&2].glyphs.is_some());
            assert!(control.pending_spans.lock_or_recover().pages.is_empty());
        }
        assert_eq!(read(&doc, 2), read(&control, 2));
        assert_eq!(doc.pending_spans.lock_or_recover().pages.len(), 1);
        assert_eq!(
            doc.extract_chars(2).unwrap(),
            control.extract_chars(2).unwrap()
        );
        let drawn = read(&doc, 1);
        assert!(drawn.iter().any(|s| s.0 == "inside"));
        assert_eq!(drawn, read(&control, 1));
        assert_eq!(
            doc.extract_chars(1).unwrap(),
            control.extract_chars(1).unwrap()
        );
        assert!(doc.pending_spans.lock_or_recover().pages.is_empty());
    }

    #[test]
    fn a_parent_tag_can_be_shared_unless_its_text_changes_during_the_form() {
        let form = "BT /F 12 Tf 12 80 Td (inside) Tj ET";
        for (call, reusable) in [
            ("/Artifact BMC /X Do EMC ", true),
            ("/Span <</MCID 2>> BDC /X Do EMC ", true),
            ("/Span <</ActualText (caption)>> BDC /X Do EMC ", false),
        ] {
            let mut doc = invocation(form, call);
            doc.reuse_header_spans();
            let control = invocation(form, call);
            for pdf in [&doc, &control] {
                pdf.extract_spans(0).unwrap();
            }
            assert_eq!(
                doc.pending_spans.lock_or_recover().pages.contains_key(&1),
                reusable,
                "{call}"
            );
            assert_eq!(read(&doc, 1), read(&control, 1), "{call}");
            assert_eq!(
                doc.extract_chars(1).unwrap(),
                control.extract_chars(1).unwrap(),
                "{call}"
            );
        }
    }

    #[test]
    fn forms_that_change_page_state_are_read_again() {
        for form in [
            "BT /F 10 Tf [(first) -800 (second)] TJ ET",
            "/Artifact BMC BT /F 8 Tf (footer) Tj ET EMC",
            "/Missing Do BT /F 8 Tf (tail) Tj ET",
            "BT /F 8 Tf 30 90 Td (item) Tj ET 1 2 3 4 re",
        ] {
            let mut doc = with_form(form);
            doc.reuse_header_spans();
            let control = with_form(form);
            for pdf in [&doc, &control] {
                pdf.extract_spans(0).unwrap();
            }
            assert!(
                !doc.pending_spans.lock_or_recover().pages.contains_key(&1),
                "{form}"
            );
            assert_eq!(read(&doc, 1), read(&control, 1));
            assert_eq!(
                doc.extract_chars(1).unwrap(),
                control.extract_chars(1).unwrap()
            );
        }
    }

    #[test]
    fn character_lookups_share_the_page() {
        let doc = sample();
        doc.extract_spans(0).unwrap();
        let first = doc.extract_chars(0).unwrap();
        assert!(!first.is_empty());
        assert!(Arc::ptr_eq(&first, &doc.extract_chars(0).unwrap()));
        assert!(!Arc::ptr_eq(&first, &doc.extract_chars(2).unwrap()));
        assert!(doc.extract_chars(10).is_err());
        let page = doc.cached_page_content(0).unwrap();
        assert!(Arc::ptr_eq(&page, &doc.cached_page_content(0).unwrap()));
        assert_eq!(*page, doc.get_page_content_data(0).unwrap());
    }

    #[test]
    fn pending_positions_keep_every_bit_and_fall_back_for_different_origins() {
        let mut chars: Vec<_> = (0..240)
            .map(|i| {
                let x = i as f32 * 0.1234;
                let y = if i < 80 { -0.0 } else { 0.0 };
                TextChar {
                    char: if i % 2 == 0 { 'A' } else { '文' },
                    bbox: crate::geometry::Rect::new(x, y, 3.25, 12.5),
                    origin_x: x,
                    origin_y: y,
                    advance_width: 3.25,
                    rotation_degrees: if i < 160 { 0.0 } else { 90.0 },
                    ..TextChar::default()
                }
            })
            .collect();
        let packed = PendingGlyphs::new(chars.clone());
        assert!(packed.bytes() < std::mem::size_of_val(&chars[..]) / 2);
        let unpacked = packed.into_chars();
        assert_eq!(chars, unpacked);
        assert_eq!(unpacked[0].bbox.y.to_bits(), (-0.0f32).to_bits());
        assert_eq!(unpacked[80].origin_y.to_bits(), 0);
        chars[8].origin_x += 0.5;
        let plain = PendingGlyphs::new(chars.clone());
        assert!(matches!(plain, PendingGlyphs::Plain(_)));
        assert_eq!(plain.into_chars(), chars);
    }

    #[test]
    fn a_coalesced_run_does_not_hold_its_input_buffer() {
        let mut spans = Vec::with_capacity(4096);
        spans.push(TextSpan::default());
        let mut pending = PendingSpans {
            remaining: 4096,
            ..Default::default()
        };
        pending.keep(0, spans, None);
        assert_eq!(
            pending
                .pages
                .remove(&0)
                .unwrap()
                .into_raw()
                .spans
                .capacity(),
            1
        );
        assert!(pending.remaining < 4096);
    }

    #[test]
    fn charge_spare_storage_and_skip_oversized_pages() {
        let mut pending = PendingSpans {
            remaining: 4096,
            ..Default::default()
        };
        pending.keep(0, Vec::new(), None);
        pending.keep(
            1,
            vec![TextSpan {
                char_widths: Vec::with_capacity(1024),
                ..Default::default()
            }],
            None,
        );
        assert_eq!(pending.remaining, 4096);
        // Keep collecting small span-only pages after a larger one no
        // longer fits, without repeatedly filling a doomed glyph buffer.
        assert_eq!(pending.glyph_room(), 0);
        for page in 2..100 {
            pending.keep(page, vec![TextSpan::default()], None);
        }
        assert!(pending.pages.contains_key(&2));
        assert!(!pending.pages.contains_key(&99));
    }

    #[test]
    fn topological_block_order_keeps_mixed_size_same_baseline_runs_left_to_right() {
        let mk = |text: &str, x: f32, y: f32, w: f32, fs: f32, seq: usize| TextSpan {
            text: text.to_string(),
            bbox: crate::geometry::Rect::new(x, y, w, fs),
            font_size: fs,
            sequence: seq,
            ..Default::default()
        };
        let mut spans = Vec::new();
        let mut seq = 0;
        // Two dense side-by-side columns with 8pt prose and 7pt inline code on the exact
        // same baseline (`y`). Sorting block members by top edge (`y + height`) used to
        // emit every 8pt span before every 7pt span (`function, 146defer`, `148, 149panic`).
        for row in 0..8 {
            let y = 500.0 - row as f32 * 9.0;
            spans.push(mk("function,", 40.0, y, 32.0, 8.0, seq));
            seq += 1;
            spans.push(mk("defer", 74.0, y, 22.0, 7.0, seq));
            seq += 1;
            spans.push(mk(&format!("14{row}"), 98.0, y, 16.0, 8.0, seq));
            seq += 1;

            spans.push(mk("panic", 200.0, y, 22.0, 7.0, seq));
            seq += 1;
            spans.push(mk(&format!("148, 14{row}"), 225.0, y, 42.0, 8.0, seq));
            seq += 1;
        }
        let ordered = PdfDocument::topological_block_order(&spans)
            .expect("two dense columns must engage topological_block_order");
        let texts: Vec<&str> = ordered.iter().map(|s| s.text.as_str()).collect();
        // Left column emitted first, row by row, with 7pt `defer` between `function,` and `140`.
        assert_eq!(&texts[0..3], &["function,", "defer", "140"]);
        assert_eq!(&texts[3..6], &["function,", "defer", "141"]);
        // Right column follows, with 7pt `panic` before 8pt `148, 140`.
        assert_eq!(&texts[24..26], &["panic", "148, 140"]);
        assert_eq!(&texts[26..28], &["panic", "148, 141"]);
    }

    #[test]
    fn stamp_char_x_offsets_does_not_steal_later_space_for_synthetic_gap() {
        // `(large,) Tj` followed by a word-space `Td` move and `(this could) Tj`:
        // span merging inserts a synthetic space between `,` and `t`, while
        // `extract_chars` has no space glyph there and has a real space 4 glyphs
        // later after `this`. Stamping must keep `char_x_offsets` monotonic and
        // never steal the real space after `this` for the synthetic space before it.
        let stream = b"BT /F1 10 Tf 72 700 Td (large,) Tj 28 0 Td (this could) Tj ET";
        let objects = [
            b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
            b"<</Type/Pages/Kids[3 0 R]/Count 1>>".to_vec(),
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>".to_vec(),
            format!("<</Length {}>>\nstream\n{}\nendstream", stream.len(), std::str::from_utf8(stream).unwrap()).into_bytes(),
            b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_vec(),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for o in &offs {
            out.extend_from_slice(format!("{:010} 00000 n \n", o).as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{}\n%%EOF\n",
                objects.len() + 1,
                xref
            )
            .as_bytes(),
        );
        let doc = PdfDocument::from_bytes(out).unwrap();
        let (spans, _) = doc.layout_spans(0).unwrap();
        let merged = spans
            .iter()
            .find(|s| s.text == "large, this could")
            .unwrap_or_else(|| panic!("expected merged span, got {:?}", spans));
        assert_eq!(merged.char_x_offsets.len(), merged.text.chars().count());
        for pair in merged.char_x_offsets.windows(2) {
            assert!(
                pair[1] > pair[0],
                "char_x_offsets jumped backwards: {:?}",
                merged.char_x_offsets
            );
        }
        // Index 7 is `'t'` of `"this"`, placed at `72 + 28 = 100.0`.
        assert!(
            (merged.char_x_offsets[7] - 100.0).abs() < 0.1,
            "expected 't' at ~100.0, got {:?}",
            merged.char_x_offsets
        );
    }
}

#[cfg(test)]
mod resolving_tests {
    use super::*;

    #[test]
    fn a_panic_leaves_no_object_marked() {
        let id = ObjectRef::new(7, 0);
        let broken = std::panic::catch_unwind(|| {
            let _resolving = Resolving::enter(id);
            assert!(RESOLVING_STACK.with(|s| s.borrow().contains(&id)));
            panic!("inside the object");
        });
        assert!(broken.is_err());
        assert!(RESOLVING_STACK.with(|s| s.borrow().is_empty()));
        assert_eq!(RECURSION_DEPTH.with(|d| *d.borrow()), 0);
    }
}
