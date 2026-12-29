// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Text extraction from PDF content streams.
//!
//! This module executes content stream operators to extract positioned
//! text characters with their Unicode mappings, font information,
//! bounding boxes.

#![forbid(unsafe_code)]

use crate::color::cmyk_to_rgb;
use doctwill_core::letters::Letter;

use super::cells::{spread, Columns, Parted};
use super::placed;
use super::scopes::{Key, Names, Scopes};
use crate::content::graphics_state::{GraphicsState, GraphicsStateStack, Matrix};
use crate::content::operators::{Operator, TextElement};
use crate::content::parser::{execute_with_drawings, execute_with_recovery};
use crate::error::Result;
use crate::fonts::unicode_decode::{DecodePolicy, TextCharIter};
use crate::fonts::{listed, lost_font, of_state, FontInfo, FontList, FontSet, PageFont};
use crate::geometry::Rect;

// Keep the marker while building spans. It fixes the glyph's advance and
// attributes the missing text to the right page, including repeated forms.
fn decode_text_to_unicode(bytes: &[u8], font: Option<&FontInfo>) -> String {
    crate::fonts::unicode_decode::decode_text_to_unicode(
        bytes,
        font,
        DecodePolicy {
            preserve_unmapped: true,
            decompose_ligatures: false,
        },
    )
}

// Some CAD and office writers put a complete UTF-8 string into a
// single-byte Latin font. An accented letter and a quotation mark can
// also form a UTF-8 pair. Require independent letters from a single
// script and no mixture with Latin text inside a word (Unicode UAX #24).
fn simple_utf8<'a>(font: &FontInfo, bytes: &'a [u8]) -> Option<&'a str> {
    use unicode_script::{Script, UnicodeScript};
    if font.to_unicode.is_some()
        || bytes.is_ascii()
        || font.substituted
        // The letters of such a font stand at any codes, and two of them can look like UTF-8.
        || font.named_glyphs().old.is_some()
        || !matches!(&font.encoding, crate::fonts::Encoding::Standard(name)
            if matches!(name.as_str(), "StandardEncoding" | "WinAnsiEncoding" | "MacRomanEncoding"))
    {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    // CJK labels mix scripts and meet Latin identifiers without a word
    // space. Two adjacent CJK letters give a complete sequence in their
    // own right, including a Han letter next to kana.
    let cjk = |c: char| {
        c.is_letter()
            && matches!(
                c.script(),
                Script::Han
                    | Script::Hiragana
                    | Script::Katakana
                    | Script::Hangul
                    | Script::Bopomofo
            )
    };
    if text
        .chars()
        .zip(text.chars().skip(1))
        .any(|(a, b)| cjk(a) && cjk(b))
    {
        return Some(text);
    }
    let mut script = None;
    let mut letters = 0;
    let (mut latin, mut other) = (false, false);
    for c in text.chars() {
        if !c.is_letter() {
            if !unicode_normalization::char::is_combining_mark(c) {
                (latin, other) = (false, false);
            }
            continue;
        }
        let current = c.script();
        if c <= '\u{ff}' || current == Script::Latin {
            latin |= current == Script::Latin;
        } else {
            if matches!(
                current,
                Script::Common | Script::Inherited | Script::Unknown
            ) || script.is_some_and(|s| s != current)
            {
                return None;
            }
            script = Some(current);
            letters += 1;
            other = true;
        }
        if latin && other {
            return None;
        }
    }
    (letters >= 2).then_some(text)
}

// Legacy Chinese/Japanese/Korean PDF writers (older Word/WPS/Acrobat/Founder)
// emit simple TrueType fonts with `/Encoding /WinAnsiEncoding` (no `/ToUnicode`)
// and a legacy CJK `/BaseFont` (either ASCII like `SimSun` / `FangSong_GB2312`
// or `#XX`-escaped raw GBK/Big5/Shift-JIS/EUC-KR bytes like `/#CB#CE#CC#E5` =
// "宋体") while placing raw multi-byte CJK strings directly in `Tj`/`TJ`.
fn simple_legacy_cjk_encoding(font: &FontInfo) -> Option<&'static encoding_rs::Encoding> {
    if font.to_unicode.is_some()
        || !matches!(&font.encoding, crate::fonts::Encoding::Standard(name)
            if matches!(name.as_str(), "StandardEncoding" | "WinAnsiEncoding" | "MacRomanEncoding"))
    {
        return None;
    }
    let stripped = font
        .base_font
        .split_once('+')
        .filter(|(p, _)| p.len() == 6 && p.bytes().all(|b| b.is_ascii_uppercase()))
        .map_or(font.base_font.as_str(), |(_, rest)| rest);

    let upper = stripped.to_ascii_uppercase();
    if upper.contains("GB2312") || upper.contains("GBK") || upper.contains("GB18030") {
        return Some(encoding_rs::GBK);
    }
    if upper.contains("BIG5") {
        return Some(encoding_rs::BIG5);
    }

    if !stripped.is_ascii() && stripped.chars().all(|c| (c as u32) <= 0xFF) {
        let raw: Vec<u8> = stripped.chars().map(|c| c as u8).collect();
        if std::str::from_utf8(&raw).is_err() {
            const GBK_STEMS: &[char] = &[
                '宋', '黑', '楷', '仿', '明', '圆', '隶', '幼', '雅', '书', '体', '标', '正', '细',
                '粗', '华', '文', '方', '汉', '微', '新', '小',
            ];
            if let Some(name) =
                encoding_rs::GBK.decode_without_bom_handling_and_without_replacement(&raw)
            {
                if name.chars().any(|c| GBK_STEMS.contains(&c)) {
                    return Some(encoding_rs::GBK);
                }
            }
            const BIG5_STEMS: &[char] = &['體', '細', '標', '正', '圓', '書', '華', '微'];
            if let Some(name) =
                encoding_rs::BIG5.decode_without_bom_handling_and_without_replacement(&raw)
            {
                if name.chars().any(|c| BIG5_STEMS.contains(&c)) {
                    return Some(encoding_rs::BIG5);
                }
            }
            const SJIS_STEMS: &[char] = &['明', '朝', 'ゴ', 'シ', 'ッ', 'ク', 'メ', 'イ', '游'];
            if let Some(name) =
                encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(&raw)
            {
                if name.chars().any(|c| SJIS_STEMS.contains(&c)) {
                    return Some(encoding_rs::SHIFT_JIS);
                }
            }
            if let Some(name) =
                encoding_rs::EUC_KR.decode_without_bom_handling_and_without_replacement(&raw)
            {
                if name.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)) {
                    return Some(encoding_rs::EUC_KR);
                }
            }
        }
    }

    let stem = stripped.split([',', '-', ' ']).next().unwrap_or(stripped);
    match stem {
        "SimSun" | "NSimSun" | "SimHei" | "SimKai" | "SimFang" | "SimLi" | "SimYou"
        | "FangSong" | "KaiTi" | "STSong" | "STFangsong" | "STKaiti" | "STHeiti"
        | "STZhongsong" | "STXihei" | "FZXBSJW" | "FZSSJW" | "FZHTJW" | "FZKTJW" | "FZFSJW"
        | "MicrosoftYaHei" => Some(encoding_rs::GBK),
        "MingLiU" | "PMingLiU" | "DFKai" | "MicrosoftJhengHei" => Some(encoding_rs::BIG5),
        "MSMincho" | "MSPMincho" | "MSGothic" | "MSPGothic" | "Meiryo" | "YuGothic"
        | "YuMincho" => Some(encoding_rs::SHIFT_JIS),
        "Batang" | "Dotum" | "Gulim" | "Gungsuh" | "MalgunGothic" => Some(encoding_rs::EUC_KR),
        _ => None,
    }
}

fn simple_legacy_cjk(font: &FontInfo, bytes: &[u8]) -> Option<(String, Vec<usize>, &'static str)> {
    if bytes.is_ascii() {
        return None;
    }
    let enc = simple_legacy_cjk_encoding(font)?;
    let decoded = enc
        .decode_without_bom_handling_and_without_replacement(bytes)?
        .into_owned();
    if !decoded.chars().any(|c| c >= '\u{2000}') {
        return None;
    }
    let is_sjis = std::ptr::eq(enc, encoding_rs::SHIFT_JIS);
    let mut lens = Vec::with_capacity(decoded.chars().count());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let step = if b < 0x80 || (is_sjis && (0xA1..=0xDF).contains(&b)) {
            1
        } else {
            2.min(bytes.len() - i)
        };
        lens.push(step);
        i += step;
    }
    Some((decoded, lens, enc.name()))
}

/// Whether the byte shows a glyph without a letter.
fn append_byte(out: &mut String, font: &FontInfo, byte: u8, table: &[char; 256]) -> bool {
    let ch = table[byte as usize];
    if ch != '\0' {
        out.push(ch);
        return false;
    }
    if let Some(text) = font.glyph_text(byte.into(), 0) {
        // A replacement entry for a control slot is still a positioned
        // blank for layout. Suppress only its unreadable-ink diagnostic
        // when no glyph is assigned, retaining the advance in show_text.
        if byte < 32 && &*text == "\u{fffd}" {
            if let Some(blank) = font.blank_text(byte.into()) {
                out.push_str(&blank);
                return false;
            }
        }
        out.extend(
            text.chars()
                .filter(|&ch| ch >= ' ' || matches!(ch, '\t' | '\n' | '\r')),
        );
        return &*text == "\u{fffd}";
    }
    out.push('\u{fffd}');
    true
}

use crate::layout::{Color, FontWeight, TextChar, TextSpan};
use crate::object::{Held, Object, ObjectRef};
use crate::pipeline::config::WordBoundaryMode;
use crate::text::ideographs;
use crate::text::rtl_line::{self, Painted};
use crate::text::{BoundaryContext, CharacterInfo, DocumentScript, WordBoundaryDetector};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

#[path = "drop_initial.rs"]
mod drop_initial;
#[path = "indic_order.rs"]
mod indic_order;
#[path = "large_signs.rs"]
mod large_signs;
#[path = "old_fonts.rs"]
mod old_fonts;
#[path = "rtl_spaces.rs"]
mod rtl_spaces;
#[path = "scripts.rs"]
pub(super) mod scripts;
#[path = "struck_signs.rs"]
mod struck_signs;
#[path = "traced.rs"]
mod traced;
#[path = "vowel_signs.rs"]
mod vowel_signs;

/// Source of a space decision in the unified pipeline.
///
/// This enum tracks why a space was inserted (or not), which helps with
/// debugging and understanding the text extraction behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceSource {
    /// Space triggered by TJ offset value (negative offset > threshold)
    /// Confidence: 0.95 (explicit PDF positioning signal)
    TjOffset,

    /// Space triggered by geometric gap between spans
    /// Confidence: 0.8 (heuristic based on font metrics)
    GeometricGap,

    /// Space triggered by character transition heuristic (e.g., CamelCase, number->letter)
    /// Confidence: 0.6 (pattern-based heuristic)
    CharacterHeuristic,

    /// Space already present in boundary (no insertion needed)
    /// Confidence: 1.0 (deterministic)
    AlreadyPresent,

    /// No space inserted
    /// Confidence: varies (default when no rule matches)
    NoSpace,

    /// No space: suppressed specifically by the intra-word kerning guard
    /// (a lowercase↔lowercase gap below 0.75× the space-glyph advance). Kept
    /// distinct from `NoSpace` so the #847 per-line bimodal rescue can override
    /// ONLY this purely-geometric suppression, never the semantic ones
    /// (complex-script, CJK, ligature) that also return no-space.
    IntraWordKerning,

    /// Space triggered by WordBoundaryDetector analysis
    /// Confidence: 0.85 (combines TJ offset, geometric, and CJK signals per PDF Spec 9.4.4)
    WordBoundaryAnalysis,
}

/// Result of unified space decision process.
///
/// This struct is the single source of truth for whether a space should be inserted
/// between two text spans. It combines all available signals:
/// - TJ offset values from PDF content stream
/// - Geometric gaps between spans
/// - Character transition heuristics
/// - Existing boundary whitespace
///
/// Per PDF Spec ISO 32000-1:2008, Section 9.4.4 NOTE 6:
/// "The identification of what constitutes a word is unrelated to how the text
/// happens to be grouped into show strings... text strings should be as long as possible."
#[derive(Debug, Clone)]
pub struct SpaceDecision {
    /// Whether a space should be inserted
    pub insert_space: bool,

    /// Source/reason for this decision
    pub source: SpaceSource,

    /// Confidence score (0.0-1.0) indicating certainty
    pub confidence: f32,
}

impl SpaceDecision {
    /// Create a decision to insert a space from a specific source.
    pub fn insert(source: SpaceSource, confidence: f32) -> Self {
        Self {
            insert_space: true,
            source,
            confidence: confidence.clamp(0.0, 1.0),
        }
    }

    /// Create a decision to not insert a space.
    pub fn no_space(source: SpaceSource, confidence: f32) -> Self {
        Self {
            insert_space: false,
            source,
            confidence: confidence.clamp(0.0, 1.0),
        }
    }
}

/// Configuration for text extraction heuristics.
///
/// PDF spec does not define explicit rules for many spacing scenarios.
/// These configurable thresholds allow tuning extraction behavior.
///
/// # PDF Spec Reference
///
/// ISO 32000-1:2008, Section 9.4.4 - Text Positioning operators (TJ, Tj)
/// The spec defines how positioning works but NOT when a position offset
/// represents a word boundary vs. tight kerning.
#[derive(Debug, Clone)]
pub struct TextExtractionConfig {
    /// Threshold for inserting space characters in TJ arrays.
    ///
    /// **HEURISTIC**: When a TJ array contains a negative offset (in text space units),
    /// and that offset exceeds this threshold, a space character is inserted.
    ///
    /// **Default**: -120.0 units ≈ 0.12em
    /// - Typical word space: 0.25-0.33em (250-330 units)
    /// - Typical letter kerning: <0.1em (<100 units)
    ///
    /// **Lower values** (e.g., -80): More sensitive, inserts more spaces (may add spurious spaces)
    /// **Higher values** (e.g., -200): Less sensitive, inserts fewer spaces (may miss word boundaries)
    ///
    /// Set to `f32::NEG_INFINITY` to disable space insertion entirely.
    pub space_insertion_threshold: f32,

    /// Word margin ratio for geometry-based adaptive TJ threshold.
    ///
    /// When `use_adaptive_tj_threshold` is true and font metrics are available,
    /// the TJ offset threshold is calculated as:
    ///
    /// This approach adapts to different font sizes and families by using the
    /// actual glyph metrics instead of a static value. This matches pdfplumber's
    /// `word_margin` parameter (default 0.1).
    ///
    /// **Default**: 0.1 (10% of average glyph width)
    ///
    /// **Typical values**:
    /// - 0.05: Tighter spacing (fewer spaces inserted, better for narrow fonts)
    /// - 0.1: Standard word spacing (default, matches pdfplumber)
    /// - 0.15: Looser spacing (more spaces inserted, better for wide fonts)
    ///
    /// **Note**: If font metrics are unavailable, falls back to `space_insertion_threshold`.
    ///
    /// # PDF Spec Reference
    ///
    /// ISO 32000-1:2008, Section 9.4.4 - TJ offsets are in thousandths of em.
    /// Average glyph width is also in thousandths of em, making this ratio
    /// dimensionally correct.
    pub word_margin_ratio: f32,

    /// Enable adaptive TJ threshold based on font geometry.
    ///
    /// When true, uses font metrics to calculate the TJ offset threshold dynamically:
    /// `adaptive_threshold = -(average_glyph_width * word_margin_ratio)`
    ///
    /// This replaces the static `space_insertion_threshold` with a value that adapts
    /// to different font sizes, families, and document layouts.
    ///
    /// **Default**: true (adaptive approach enabled)
    ///
    /// Set to `false` for backward compatibility with legacy behavior, which
    /// uses only the static `space_insertion_threshold`.
    ///
    /// # Benefits
    ///
    /// - Handles font size variations (8pt vs 24pt documents)
    /// - Adapts to different character widths (serif vs sans-serif, monospace vs proportional)
    /// - Reduces spurious spaces in policy documents with tight kerning
    /// - Maintains word boundary detection in academic documents
    pub use_adaptive_tj_threshold: bool,

    /// Word boundary detection mode for TJ array processing
    ///
    /// Controls whether WordBoundaryDetector is used as:
    /// - Tiebreaker: Only when TJ and geometric signals conflict (default)
    /// - Primary: Before creating TextSpans from tj_character_array
    ///
    /// **Default**: WordBoundaryMode::Tiebreaker (backward compatible)
    pub word_boundary_mode: WordBoundaryMode,
}

impl Default for TextExtractionConfig {
    fn default() -> Self {
        Self {
            space_insertion_threshold: -120.0,
            word_margin_ratio: 0.1,
            use_adaptive_tj_threshold: false,
            word_boundary_mode: WordBoundaryMode::default(),
        }
    }
}

impl TextExtractionConfig {
    /// Create a new configuration with default values.
    pub fn new() -> Self {
        Self::default()
    }
}

/// Configuration for span merging behavior.
///
/// These thresholds control how adjacent text spans are merged together and when
/// spaces are inserted between them. All thresholds are in PDF points (1/72 inch).
///
/// # Rationale
///
/// PDF content streams don't explicitly mark word boundaries - text can be rendered
/// with arbitrary gaps. These configurable thresholds allow tuning extraction to
/// different document types:
/// - Academic papers: tight column spacing, small gaps between words
/// - Documents with tables: larger gaps to preserve structure
/// - Dense grids (author lists): very small gaps that are still word boundaries
///
/// # References
///
/// Typography standards: word spacing typically 0.25-0.33em (25-33% of font size)
/// See: SPAN_SPACING_INVESTIGATION.md for empirical measurements
#[derive(Clone, Debug, PartialEq)]
pub struct SpanMergingConfig {
    /// Minimum gap (in multiples of font size) to trigger space insertion.
    ///
    /// When the gap between two spans exceeds this threshold, a space is inserted.
    /// Expressed as a ratio of font size (em).
    ///
    /// **Default**: 0.25
    /// - Based on typography standards: typical word spacing is 0.25-0.33em
    /// - For 12pt font: 0.25em * 12pt = 3pt
    /// - For 10pt font: 0.25em * 10pt = 2.5pt
    ///
    /// **Tuning guidance**:
    /// - Lower values (0.15-0.20): More aggressive space insertion, catches dense layouts
    /// - Higher values (0.33-0.50): Conservative, only clear word boundaries
    pub space_threshold_em_ratio: f32,

    /// Conservative threshold for font transitions (in points).
    ///
    /// Below this gap, don't insert a space even if gap > 0, to avoid spurious spaces
    /// from font metric changes or very tight kerning.
    ///
    /// **Default**: 0.1
    /// - Avoids spaces from font metric alignment issues (very tight threshold)
    /// - Smaller than typical letter spacing in justified text
    /// - Catches actual overlaps/reversals while preserving character adjacency
    ///
    /// **Note**: Changed from 0.3 to 0.1 after regression testing revealed
    /// that 0.3pt was too conservative for policy documents (0.1-0.3pt word spacing),
    /// causing word fusion. Adaptive threshold analysis recommended for future improvement.
    ///
    /// **Tuning guidance**:
    /// - Lower values (0.1-0.2): More aggressive, inserts more spaces
    /// - Higher values (0.5-1.0): Conservative, only clear separations
    pub conservative_threshold_pt: f32,

    /// Column boundary threshold (in points).
    ///
    /// Gaps larger than this indicate column separation and prevent span merging.
    /// Used to preserve document structure (e.g., multi-column layouts, tables).
    ///
    /// **Default**: 5.0
    /// - Typical character width for 10-12pt font: 4-6pt
    /// - Word spacing: 2-4pt
    /// - Column gaps in academic papers: 5-15pt
    /// - Table column gaps: 10-50pt
    ///
    /// **Tuning guidance**:
    /// - Lower values (3.0-4.0): Merge more spans, risk merging across columns
    /// - Higher values (8.0-10.0): Keep columns separate, preserve structure
    pub column_boundary_threshold_pt: f32,

    /// Negative gap threshold for severe overlaps (in points).
    ///
    /// When gaps are negative (spans overlap), values more severe than this
    /// indicate genuine overlap and should prevent merging.
    ///
    /// **Default**: -0.5
    /// - Typical font metric variations: 0 to -0.3pt
    /// - Small overlaps from kerning: -0.3 to -0.5pt
    /// - Real overlap errors: worse than -0.5pt
    ///
    /// **Tuning guidance**:
    /// - Less negative (-0.2, -0.1): More conservative on overlaps
    /// - More negative (-1.0, -2.0): Allow some overlap to merge adjacent text
    pub severe_overlap_threshold_pt: f32,

    /// Enable adaptive threshold analysis (default: true).
    ///
    /// When true, the `conservative_threshold_pt` is automatically calculated
    /// based on the gap distribution within the document. This overrides the fixed
    /// threshold value and adapts to different document types.
    ///
    /// **Default**: true (adaptive enabled)
    /// Enabled by default to improve extraction quality across document types.
    /// Use `SpanMergingConfig::legacy()` for the old fixed-threshold behavior.
    ///
    /// # Performance
    ///
    /// Adaptive analysis adds minimal overhead (O(n log n) for gap analysis where n = spans).
    /// Expected overhead: <5% of total extraction time.
    pub use_adaptive_threshold: bool,

    /// Configuration for adaptive threshold analysis.
    ///
    /// Only used when `use_adaptive_threshold` is true.
    /// If None, uses `AdaptiveThresholdConfig::default()`.
    ///
    /// Allows fine-tuning the adaptive analysis for specific document types:
    /// - `AdaptiveThresholdConfig::policy_documents()` - For tight spacing
    /// - `AdaptiveThresholdConfig::academic()` - For standard spacing
    /// - `AdaptiveThresholdConfig::aggressive()` - For dense layouts
    /// - `AdaptiveThresholdConfig::conservative()` - For formal documents
    pub adaptive_config: Option<crate::extractors::gap_statistics::AdaptiveThresholdConfig>,

    /// Enable email pattern detection for spacing decisions.
    ///
    /// When true, detects email-like patterns in surrounding text
    /// (e.g., "user@domain" separated by spaces) and applies special spacing rules
    /// to preserve email addresses.
    ///
    /// Per PDF Spec ISO 32000-1:2008 Section 9.10, only extracted text patterns
    /// are used - no domain-specific semantics.
    ///
    /// **Default**: false
    pub detect_email_patterns: bool,

    /// Multiplier for email pattern threshold detection.
    ///
    /// Controls how aggressively email patterns are detected by adjusting the gap threshold.
    /// A multiplier > 1.0 makes detection more lenient (allows larger gaps to be considered email context).
    /// A multiplier < 1.0 makes detection stricter.
    ///
    /// Calculated as: `email_threshold = geometric_threshold * email_threshold_multiplier`
    ///
    /// **Default**: 2.5
    /// - At 2.5×, handles typical email address separations with spaces
    /// - Typical gap between email parts: 4-8pt (after @, before TLD)
    pub email_threshold_multiplier: f32,

    /// Enable citation marker detection for spacing decisions.
    ///
    /// When true, detects superscript citation markers (typically smaller font size)
    /// and adjusts spacing rules to preserve citation formatting.
    ///
    /// Per PDF Spec ISO 32000-1:2008 Section 9.10, font size ratios from extracted content
    /// are used for detection.
    ///
    /// **Default**: false
    pub detect_citation_markers: bool,

    /// Font size ratio for citation marker detection.
    ///
    /// Citation markers typically have font size between this ratio and 1.0 of the base text.
    /// Values below this ratio are considered citation markers.
    ///
    /// **Default**: 0.75
    /// - Typical citation markers: 70-80% of text font size
    /// - Superscript usually: 50-80% of base font
    pub citation_font_size_ratio: f32,

    /// When `false`, each `Tm` operator starts a fresh span regardless of position.
    /// Use this to preserve column boundaries for callers that need per-positioned-run spans
    /// (e.g. pdftotext `-bbox-layout` parity).
    ///
    /// # Warning
    /// Disabling this on character-by-character-positioned PDFs (common in academic typesetting)
    /// can produce very large span counts per page (100× or more).
    ///
    /// Default: `true` (existing behaviour preserved).
    ///
    /// Reference: ISO 32000-1 §9.4.2 / §9.4.4 NOTE 6.
    pub merge_tm_tj_runs: bool,
}

impl Default for SpanMergingConfig {
    fn default() -> Self {
        Self {
            space_threshold_em_ratio: 0.25,
            conservative_threshold_pt: 0.1, // Reverted from 0.3 after regression testing
            column_boundary_threshold_pt: 5.0,
            severe_overlap_threshold_pt: -0.5,
            use_adaptive_threshold: true, // Enabled by default for better quality
            adaptive_config: None,
            detect_email_patterns: false,
            email_threshold_multiplier: 2.5,
            detect_citation_markers: false,
            citation_font_size_ratio: 0.75,
            merge_tm_tj_runs: true,
        }
    }
}

impl SpanMergingConfig {
    /// Create a new configuration with default values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a configuration with aggressive space insertion (for dense layouts).
    ///
    /// Uses lower thresholds to insert spaces more readily:
    /// - space_threshold_em_ratio: 0.15 (instead of 0.25)
    /// - conservative_threshold_pt: 0.1 (instead of 0.3)
    ///
    /// Good for documents with many short words close together (author lists, grids).
    pub fn aggressive() -> Self {
        Self {
            space_threshold_em_ratio: 0.15,
            conservative_threshold_pt: 0.1,
            column_boundary_threshold_pt: 5.0,
            severe_overlap_threshold_pt: -0.5,
            use_adaptive_threshold: false,
            adaptive_config: None,
            detect_email_patterns: false,
            email_threshold_multiplier: 2.5,
            detect_citation_markers: false,
            citation_font_size_ratio: 0.75,
            merge_tm_tj_runs: true,
        }
    }

    /// Create a configuration with conservative space insertion (for formal documents).
    ///
    /// Uses higher thresholds to insert spaces less readily:
    /// - space_threshold_em_ratio: 0.33 (instead of 0.25)
    /// - conservative_threshold_pt: 0.3 (instead of 0.1)
    ///
    /// Good for formal documents where spacing is reliable.
    ///
    /// **Note**: After regression testing, 0.5pt threshold was found to cause
    /// excessive word fusion in policy documents. Reduced to 0.3pt.
    pub fn conservative() -> Self {
        Self {
            space_threshold_em_ratio: 0.33,
            conservative_threshold_pt: 0.3, // Reduced from 0.5 (was too aggressive for policy docs)
            column_boundary_threshold_pt: 5.0,
            severe_overlap_threshold_pt: -0.5,
            use_adaptive_threshold: false,
            adaptive_config: None,
            detect_email_patterns: false,
            email_threshold_multiplier: 2.5,
            detect_citation_markers: false,
            citation_font_size_ratio: 0.75,
            merge_tm_tj_runs: true,
        }
    }

    /// Create a configuration with custom thresholds.
    ///
    /// # Arguments
    ///
    /// * `space_threshold_em` - Space threshold as em ratio
    /// * `conservative_pt` - Conservative gap threshold in points
    /// * `column_boundary_pt` - Column boundary threshold in points
    /// * `overlap_pt` - Severe overlap threshold in points
    pub fn custom(
        space_threshold_em: f32,
        conservative_pt: f32,
        column_boundary_pt: f32,
        overlap_pt: f32,
    ) -> Self {
        Self {
            space_threshold_em_ratio: space_threshold_em,
            conservative_threshold_pt: conservative_pt,
            column_boundary_threshold_pt: column_boundary_pt,
            severe_overlap_threshold_pt: overlap_pt,
            use_adaptive_threshold: false,
            adaptive_config: None,
            detect_email_patterns: false,
            email_threshold_multiplier: 2.5,
            detect_citation_markers: false,
            citation_font_size_ratio: 0.75,
            merge_tm_tj_runs: true,
        }
    }

    /// Create a configuration using the legacy fixed-threshold approach.
    ///
    /// This provides backward compatibility with legacy behavior where
    /// adaptive threshold was disabled by default. All thresholds are fixed values.
    ///
    /// **Default values**:
    /// - space_threshold_em_ratio: 0.25 (standard word spacing)
    /// - conservative_threshold_pt: 0.1 (tight font metric threshold)
    /// - column_boundary_threshold_pt: 5.0 (standard column separation)
    /// - severe_overlap_threshold_pt: -0.5 (standard overlap tolerance)
    /// - use_adaptive_threshold: false (no automatic adjustment)
    ///
    /// # When to Use
    ///
    /// Use this when you need the fixed-threshold behavior:
    /// - Testing regression against old baselines
    /// - Documents with known quirks that required specific thresholds
    /// - Performance-critical applications where adaptive overhead is unacceptable
    pub fn legacy() -> Self {
        Self {
            space_threshold_em_ratio: 0.25,
            conservative_threshold_pt: 0.1,
            column_boundary_threshold_pt: 5.0,
            severe_overlap_threshold_pt: -0.5,
            use_adaptive_threshold: false, // Fixed thresholds, no adaptive
            adaptive_config: None,
            detect_email_patterns: false,
            email_threshold_multiplier: 2.5,
            detect_citation_markers: false,
            citation_font_size_ratio: 0.75,
            merge_tm_tj_runs: true,
        }
    }
}

/// Unified space decision function - SINGLE SOURCE OF TRUTH for space insertion.
///
/// This function consolidates all space insertion logic into one place per the
/// design principle in the comprehensive plan. It evaluates multiple signals
/// returns a definitive decision about whether to insert a space between spans.
///
/// # Rules (in priority order)
///
/// **Rule 0**: Check if boundary space already exists (from trailing/leading whitespace)
/// - If preceding text ends with space OR following text starts with space, don't insert
/// - Confidence: 1.0 (deterministic)
///
/// **Rule 1**: TJ offset triggered flag
/// - If the TJ processor set the flag due to negative offset > threshold, insert space
/// - This is explicit PDF positioning information
/// - Confidence: 0.95 (highest, explicit signal)
///
/// **Rule 2**: Dual threshold (PDFBox pattern) with document-type adjustment
/// - Calculate both space-width-based and char-width-based thresholds
/// - Adjust thresholds based on document type (Academic/Policy/Mixed)
/// - Use MINIMUM of the two for robustness
/// - If gap exceeds this threshold, insert space
/// - Confidence: 0.8 (geometric measurement)
///
/// **Rule 3**: Character heuristic (CamelCase, number->letter, etc.)
/// - Detect character transitions indicating word boundaries
/// - If heuristic fires, insert space
/// - Confidence: 0.6 (pattern-based)
///
/// **Rule 4**: Conservative threshold (document-type aware)
/// - If gap exceeds conservative threshold (very small), insert space
/// - Catches small intentional gaps that are still word boundaries
/// - Adaptive to document type (Policy uses lower threshold, Academic uses higher)
/// - Confidence: 0.5 (conservative)
///
/// **Default**: No space inserted
///
/// # Document Type Adjustment
///
/// When document_type is provided, thresholds are adjusted:
/// - **Academic** (1.4x multiplier): Higher thresholds for loose spacing
/// - **Policy** (0.6x multiplier): Lower thresholds for tight justified text
/// - **Mixed** (1.0x multiplier): Default/balanced approach
///
/// This matches research findings from LA-PDFText, pdfminer.six, PDFBox, and iText
/// that adaptive thresholds provide better results than fixed values.
///
/// # PDF Spec Reference
///
/// ISO 32000-1:2008, Section 9.4.4 NOTE 6:
/// "The identification of what constitutes a word is unrelated to how the text
/// happens to be grouped into show strings... text strings should be as long as possible."
/// Recover an honest inter-glyph gap for the space-insertion decision.
///
/// Per ISO 32000-1:2008 §9.4.4, the spacing between two glyphs is the
/// text-space displacement between their origins; a word space exists when
/// that displacement reaches the font's space advance. We measure it from
/// the bounding boxes (`raw_gap = next.x − prev.right_edge`).
///
/// When neither PDF widths nor standard metrics are available,
/// `FontInfo` substitutes a fixed fallback advance (~0.55 em) that
/// systematically OVER-reports proportional Latin glyphs. That inflates
/// `bbox.width`, pushing `prev.right_edge` past the real glyph end so it can
/// swallow a true word gap and drive `raw_gap` NEGATIVE — glyphs that do not
/// actually overlap appear to. Only in that overlap case do we
/// divide out the fallback inflation (0.55 em ÷ 0.45 em ≈ 1.22) to restore a
/// believable gap.
///
/// Crucially, the correction is applied ONLY when `raw_gap < 0`. When the
/// glyphs do not overlap (`raw_gap ≥ 0`) the layout is already honest
/// must not be second-guessed: inflating a non-overlapping gap manufactures
/// a phantom word space and splits single words that were positioned
/// edge-to-edge — e.g. a CamelCase brand "SalesForce" emitted as
/// "SalesF" + "orce" with `raw_gap == 0` would otherwise be torn into
/// "SalesF orce". (`bbox.width × (1 − 1/1.22)` is the algebraic form of
/// `next.x − (prev.x + width/1.22)` once `raw_gap` is substituted in.)
fn corrected_space_gap(
    raw_gap: f32,
    reliable_widths: bool,
    bbox_width: f32,
    text_empty: bool,
) -> f32 {
    if !reliable_widths && raw_gap < 0.0 && bbox_width > 0.0 && !text_empty {
        raw_gap + bbox_width * (1.0 - 1.0 / 1.22)
    } else {
        raw_gap
    }
}

/// detect whether a glyph's mapped text
/// represents an AGL Latin ligature (`/ff` / `/fi` / `/fl` / `/ffi` /
/// `/ffl`). When the upstream space-emission heuristic processes a
/// glyph adjacent to a ligature, the small intra-word kerning that
/// surrounds the ligature glyph can trigger spurious space
/// insertion (producing `di ff cult` for `difficult`). The detection
/// here lets the heuristic suppress space insertion at ligature
/// boundaries.
///
/// Returns true when the text *is* a bare AGL ligature glyph — a
/// single codepoint in the Latin Ligatures block (U+FB00..U+FB06) or
/// the multi-char ASCII fallback ("ff"/"fi"/"fl"/"ffi"/"ffl"). The
/// suppression at the call site targets the pdfTeX-style emission
/// pattern where the ligature is its own cluster between two
/// intra-word fragments (e.g. "di"→"ﬃ"→"cult" or "di"→"ffi"→"cult").
/// A multi-char cluster that merely starts with a ligature
/// (e.g. "ﬂuid" or "ffective") is a full word whose boundary with the
/// previous span is a legitimate space, so we return false in that
/// case.
#[inline]
pub(crate) fn starts_with_agl_ligature(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    // Bare single-codepoint ligature glyph from the Latin Ligatures
    // block.
    if ('\u{FB00}'..='\u{FB06}').contains(&first) && chars.next().is_none() {
        return true;
    }
    // Multi-character AGL outputs from non-PUA fallbacks — match only
    // when the cluster IS the ligature, never when it just begins
    // with one.
    matches!(text, "ff" | "fi" | "fl" | "ffi" | "ffl")
}

/// detect monospace fonts by name.
/// Monospace fonts emit one show-text op per glyph with one-em
/// advance positioning, which triggers the proportional-font space-
/// emission heuristic to fire inside ordinary tokens. Bumping the
/// threshold for these fonts closes the `function add (a , b )` repro
/// from `code_and_formula.pdf` (issue ). Used by
/// [`should_insert_space`] to switch its `word_margin_ratio` to
/// `1.2` for monospace.
///
/// Names matched case-insensitively. Covers the major monospace
/// families on macOS / Linux / Windows + the pdfTeX-emitted
/// Computer Modern Typewriter (CMTT*) and Latin Modern Mono
/// (LMMono*) families that frequently appear in academic PDFs.
pub(crate) fn is_monospace_font(font_name: &str) -> bool {
    let lower = font_name.to_lowercase();
    const MONO_MARKERS: &[&str] = &[
        "mono",
        "courier",
        "consolas",
        "menlo",
        "fira code",
        "firacode",
        "fira mono",
        "firamono",
        "source code",
        "sourcecode",
        "jetbrains",
        "cascadia",
        "inconsolata",
        "nimbusmon", // URW Ghostscript Nimbus Mono L (Type1 Courier clone)
        "monaco",
        "lucida console",
        "lucidaconsole",
        "cousine",
        "cmtt",   // pdfTeX Computer Modern Typewriter
        "lmmono", // Latin Modern Mono (pdfTeX)
        "letter gothic",
        "ocr ", // OCR-A, OCR-B
        "fixedsys",
        "terminal",
    ];
    MONO_MARKERS.iter().any(|m| lower.contains(m))
}

/// Whether the last font that was asked for has letters of one width. Runs beside each other mostly
/// have the same font.
#[derive(Default)]
struct LastFont {
    name: String,
    is_monospace: bool,
}

impl LastFont {
    fn is_monospace(&mut self, name: &str) -> bool {
        if self.name != name {
            name.clone_into(&mut self.name);
            self.is_monospace = is_monospace_font(name);
        }
        self.is_monospace
    }
}

/// True for codepoints in the main emoji / pictographic blocks.
///
/// Used only as a word-spacing hint — ISO 32000-1:2008 §9.10 leaves word
/// segmentation to the reader. Deliberately **excludes** arrows
/// (U+2190–U+21FF) and the math-operator blocks so symbolic/technical text is
/// unaffected; restricted to clearly pictographic ranges plus the VS16 emoji
/// presentation selector.
pub(crate) fn is_pictographic(c: char) -> bool {
    matches!(c as u32,
        0x1F300..=0x1FAFF   // Misc & Supplemental Symbols and Pictographs, Ext-A
        | 0x1F000..=0x1F0FF // Mahjong / Dominoes / Playing cards
        | 0x2600..=0x27BF   // Misc Symbols + Dingbats
        | 0xFE0F) // VS16 emoji presentation selector
}

/// Remove an ASCII space sitting directly between a CJK ideograph/kana and an
/// ASCII digit (either direction). In Chinese and Japanese an embedded number
/// attaches to the surrounding ideographs with no space (e.g. "公元前1000年",
/// "10,000年"); some producers — notably headless-browser print-to-PDF — emit a
/// stray space glyph at that script transition. CJK↔CJK and CJK↔letter spacing
/// is left untouched, so genuine word/term spacing is preserved.
///
/// Hangul is deliberately EXCLUDED: Korean, unlike Chinese/Japanese, is written
/// with inter-word spaces, so a space between a Korean syllable and a number is
/// a real word boundary (e.g. "14 예" = "14 cases", "7 예중") — stripping it
/// corrupts the text. Only the space-less scripts (CJK ideographs + kana) are
/// treated as number-adjacent.
pub(crate) fn strip_cjk_digit_boundary_spaces(text: &str) -> String {
    if !text.contains(' ') {
        return text.to_string();
    }
    let is_cjk = |c: char| {
        matches!(c as u32,
            0x3040..=0x30FF      // Hiragana + Katakana
            | 0x3400..=0x4DBF    // CJK Ext A
            | 0x4E00..=0x9FFF    // CJK Unified
            | 0x20000..=0x2A6DF  // CJK Ext B
            | 0xFF66..=0xFF9F    // Halfwidth Katakana
        )
    };
    // A bracket hugs its content in every script, so a space between a CJK or
    // Hangul character and an adjacent bracket is a layout artifact, not a word
    // break (e.g. Korean "고양이(학명: …)" / "카투스[*]" — the paren and the
    // reference marker sit flush against the syllable). Hangul IS included here,
    // unlike the digit case above: the digit boundary is a real Korean word
    // break, but the bracket boundary never is. Full-width CJK brackets carry
    // their own spacing and are left alone.
    let is_cjk_or_hangul = |c: char| {
        is_cjk(c)
            || matches!(c as u32,
                0xAC00..=0xD7A3   // Hangul syllables
                | 0x1100..=0x11FF // Hangul Jamo
                | 0x3130..=0x318F // Hangul Compatibility Jamo
            )
    };
    let is_hug_bracket = |c: char| matches!(c, '(' | ')' | '[' | ']' | '{' | '}');
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == ' ' && i > 0 && i + 1 < chars.len() {
            let (p, n) = (chars[i - 1], chars[i + 1]);
            if (is_cjk(p) && n.is_ascii_digit()) || (p.is_ascii_digit() && is_cjk(n)) {
                i += 1; // drop the artifact space
                continue;
            }
            if (is_cjk_or_hangul(p) && is_hug_bracket(n))
                || (is_hug_bracket(p) && is_cjk_or_hangul(n))
            {
                i += 1; // drop the artifact space hugging a bracket
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Remove an ASCII space that the geometric word-break heuristic injected inside
/// a prime-notation number, e.g. `0′′.28` → `0′′ .28` or `0′′. 28`.
///
/// Arc-second / arc-minute values attach their decimal fraction to the prime
/// without a break (`0′′.28`, `1′′.47`). A prime glyph's metric advance (w0,
/// ISO 32000-1 §9.4.4) is narrow relative to its inked form, so the gap to the
/// following `.NN` reads as wider than a space and the heuristic splits the
/// token. Two artifact positions are repaired:
///   • prime → `.`   (`′ .` → `′.`)
///   • `.` → digit, when the `.` directly follows a prime (`′. 2` → `′.2`)
///
/// Feet-and-inches like `5′ 6″` are left untouched: the space there sits between
/// a prime and a *digit* (not a `.`), which is a genuine measurement boundary.
pub(crate) fn strip_prime_decimal_boundary_spaces(text: &str) -> String {
    if !text.contains(' ') {
        return text.to_string();
    }
    let is_prime = |c: char| matches!(c, '\u{2032}' | '\u{2033}' | '\u{2034}');
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == ' ' && i > 0 && i + 1 < chars.len() {
            let (p, n) = (chars[i - 1], chars[i + 1]);
            // `′ .28` — space between the prime and the decimal point.
            if is_prime(p) && n == '.' {
                i += 1;
                continue;
            }
            // `′. 28` — space between the prime's decimal point and its digits.
            if p == '.' && n.is_ascii_digit() && i >= 2 && is_prime(chars[i - 2]) {
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// The most pieces of one amount with its signs, so that a line of thousands
/// of single digits is not looked through for each of them.
const AMOUNT_PARTS: usize = 32;

/// Places written in a content stream differ by their rounding only: a
/// hundredth of a point covers the two or three decimals that producers
/// write and the f32 arithmetic on page coordinates.
const PLACE_SLACK_PT: f32 = 0.01;
/// A script set by position starts where its base ends, up to this share of
/// the base's em: the producer moves the pen to the end of the base's advance,
/// and places are rounded.
const SCRIPT_TOUCH: f32 = 0.05;
/// A smaller script set lower is moved by at least this share of the base's
/// em; runs of mixed fonts on one baseline differ by less.
const SCRIPT_SHIFT: f32 = 0.05;
/// A script set by position is short: an index or an exponent, which holds a
/// letter or digit. Accents and stops drawn apart are no scripts.
const SCRIPT_CHARS: usize = 6;
/// A word of this many glyphs is still a script when it is lowered by no more
/// than a third of the em, as an index is: the next line stands lower.
const SCRIPT_WORD: usize = 16;
/// The words of one line of recognized text stand off each other by less than
/// this share of their em, a sign from its letter by more.
const WORD_SHIFT: f32 = 0.15;
/// A sign that touches the end of its base is raised by at most this share of
/// the base's em. Marks set flush with the capitals, or with the top of a
/// bracket, stand up to 0.65 em high; what stands higher is nearer to the line
/// above.
pub const SCRIPT_RISE: f32 = 0.66;

/// The runs of a page that can be the base of a raised or lowered run, by
/// size class: class `k` holds the sizes from 2^k up to 2^(k+1). Within a
/// class, half an em and one em are known within a factor of two, so the
/// bases that a run can rest on lie in a few bands of baselines and, in each
/// band, in a short stretch of right edges. A run therefore looks only at the
/// bases around where it starts, however many runs the nearby lines hold.
struct Bases {
    /// Per class: its exponent and its runs as (band, right edge, index),
    /// sorted.
    classes: Vec<(i32, Vec<(i64, f32, usize)>)>,
}

impl Bases {
    /// Runs as (x, y, width, size), all of them finite numbers. A run of no
    /// size is no base.
    fn new(runs: &[(f32, f32, f32, f32)]) -> Self {
        let mut all: Vec<(i32, i64, f32, usize)> = runs
            .iter()
            .enumerate()
            .filter(|(_, run)| run.3 > 0.0)
            .map(|(j, &(x, y, w, size))| {
                let class = Self::class(size);
                (class, Self::band(y, class), x + w, j)
            })
            .collect();
        all.sort_unstable_by(|a, b| {
            (a.0, a.1)
                .cmp(&(b.0, b.1))
                .then(a.2.total_cmp(&b.2))
                .then(a.3.cmp(&b.3))
        });
        let mut classes: Vec<(i32, Vec<(i64, f32, usize)>)> = Vec::new();
        for (class, band, right, j) in all {
            match classes.last_mut() {
                Some((last, members)) if *last == class => members.push((band, right, j)),
                _ => classes.push((class, vec![(band, right, j)])),
            }
        }
        Self { classes }
    }

    /// The exponent of the largest power of two at or below a positive size.
    /// Sizes below the normal range of f32 share the lowest class.
    fn class(size: f32) -> i32 {
        ((size.to_bits() >> 23) & 0xff) as i32 - 127
    }

    /// The sizes of a class are below this bound.
    fn bound(class: i32) -> f64 {
        2f64.powi(class + 1)
    }

    /// Bands are as high as the bound of their class, and no lower than the
    /// slack of places that the reach below adds.
    fn band(y: f32, class: i32) -> i64 {
        let height = Self::bound(class).max(f64::from(PLACE_SLACK_PT));
        (f64::from(y) / height).floor() as i64
    }

    /// Every base on which a run at `x`, `y` of size `size` can rest, and a
    /// few more. A base stands at most half its em below or above the run,
    /// plus the slack of places; its last glyph ends from one em and the
    /// spacing after it (at most three quarters of an em) before to a quarter em
    /// after the start of the run; and it is at least the run's size over 1.15.
    /// The reach here is one band and a quarter of the bound or more wider on
    /// each side, which covers the rounding of those tests.
    fn near(&self, x: f32, y: f32, size: f32, out: &mut Vec<usize>) {
        let (x, y) = (f64::from(x), f64::from(y));
        let slack = f64::from(PLACE_SLACK_PT);
        for (class, members) in &self.classes {
            let bound = Self::bound(*class);
            if bound * 1.2 < f64::from(size) {
                continue;
            }
            let height = bound.max(slack);
            let low = ((y - bound / 2.0) / height).floor() as i64;
            let high = ((y + bound / 2.0 + slack) / height).floor() as i64;
            let (left, right) = (x - bound * 2.0, x + bound * 0.5);
            for band in low.saturating_sub(1)..=high.saturating_add(1) {
                let from = members
                    .partition_point(|&(b, r, _)| b < band || (b == band && f64::from(r) < left));
                out.extend(
                    members[from..]
                        .iter()
                        .take_while(|&&(b, r, _)| b == band && f64::from(r) <= right)
                        .map(|&(_, _, j)| j),
                );
            }
        }
    }
}

/// Off the base's line by half an em of the run or of the base.
fn half_line(y_offset: f32, size: f32, base: f32) -> bool {
    [size, base]
        .iter()
        .any(|size| (y_offset.abs() - size * 0.5).abs() <= PLACE_SLACK_PT)
}

/// The places of the runs that have one text, each with its cell of the page.
/// They are looked through while they are few, and only in the cells around a
/// place when a page repeats one label many times.
#[derive(Default)]
struct Copies {
    few: Vec<((i32, i32), Rect)>,
    many: HashMap<(i32, i32), Vec<Rect>>,
}

impl Copies {
    const FEW: usize = 32;

    /// Whether one of those in the same cell or in one beside it is the same.
    fn near(&self, (x, y): (i32, i32), same: impl Fn(&Rect) -> bool) -> bool {
        if self.many.is_empty() {
            let close = |at: (i32, i32)| at.0.abs_diff(x) <= 1 && at.1.abs_diff(y) <= 1;
            return self.few.iter().any(|(at, place)| close(*at) && same(place));
        }
        // A box far out of the page can have a cell at the limits of the number.
        let around = |at: i32| at.saturating_sub(1)..=at.saturating_add(1);
        around(x).any(|x| {
            let mut cells = around(y).filter_map(|y| self.many.get(&(x, y)));
            cells.any(|places| places.iter().any(&same))
        })
    }

    fn add(&mut self, at: (i32, i32), place: Rect) {
        self.few.push((at, place));
        if self.few.len() > Self::FEW || !self.many.is_empty() {
            for (at, place) in self.few.drain(..) {
                self.many.entry(at).or_default().push(place);
            }
        }
    }
}

/// The runs of a page by their baseline and size. On most pages no baseline is
/// near enough to another one for a script, whatever stands on it, and there
/// are far fewer of them than runs.
struct Levels {
    /// The level of each run.
    of: Vec<usize>,
    /// Whether a run of this level can be a script of any other one.
    near: Vec<bool>,
}

impl Levels {
    /// More levels than this are not compared: the runs themselves are.
    const MOST: usize = 1 << 10;

    /// Runs as (x, y, width, size), all of them finite numbers, and their order
    /// by y. `None` if they have too many levels.
    fn of(runs: &[(f32, f32, f32, f32)], by_order: &[usize]) -> Option<Self> {
        let mut levels: Vec<(f32, f32)> = Vec::new();
        let mut of = vec![0; runs.len()];
        for &i in by_order {
            let (_, y, _, size) = runs[i];
            let same = levels.iter().rev().take_while(|level| level.0 == y);
            let known = same.clone().position(|level| level.1 == size);
            of[i] = known.map_or(levels.len(), |back| levels.len() - 1 - back);
            if known.is_none() {
                if levels.len() == Self::MOST || same.count() > SCRIPT_CHARS {
                    return None;
                }
                levels.push((y, size));
            }
        }
        // Farther away than this no base stands, with room for the rounding.
        let reach = levels.iter().map(|level| level.1).fold(0.0, f32::max);
        let near = levels.iter().map(|&(y, size)| {
            let reach = f64::from(reach) + 1.0 + f64::from(y).abs() * 1e-5;
            let from = levels.partition_point(|l| f64::from(l.0) < f64::from(y) - reach);
            (levels[from..].iter())
                .take_while(|l| f64::from(l.0) <= f64::from(y) + reach)
                .any(|&(by, base)| Self::script(y - by, size, base))
        });
        let near = near.collect();
        Some(Self { of, near })
    }

    /// Whether a run can be a script so far above or below the line of a base,
    /// by the first tests that each pair of runs has to pass.
    fn script(y_offset: f32, size: f32, base: f32) -> bool {
        if base <= size * 1.15 {
            return half_line(y_offset, size, base);
        }
        y_offset <= base * SCRIPT_RISE && y_offset >= -(base * 0.5 + PLACE_SLACK_PT)
    }
}

/// Contiguous horizontal text runs on each baseline, built lazily for raised
/// superscript verification in [`TextExtractor::snap_superscript_baselines`].
///
/// Prevents oversized / vertically-stretched glyphs (e.g. a 126 pt grouping
/// brace `{` or a 36 pt display numeral) from vacuuming adjacent body-prose
/// lines — or the leading glyphs of glyph-by-glyph prose lines — onto their
/// baseline as if they were raised superscripts.
struct LineCluster {
    y: f32,
    left: f32,
    right: f32,
    font_size: f32,
    nonspace_chars: usize,
    /// How many words of two letters or more it holds.
    words: usize,
}

struct RaisedClusters {
    /// Same-baseline contiguous prose clusters (gap <= 0.65 em), sorted by `y`
    /// ascending.
    lines: Vec<LineCluster>,
    /// Index into `lines` for each span (`usize::MAX` for non-finite / rotated).
    span_line: Vec<usize>,
    /// The first span of each span's tightly joined word (intra-word gap
    /// <= 0.15 em), `usize::MAX` for non-finite / rotated spans.
    word_first: Vec<usize>,
    /// What a word holds, by its first span.
    words: Vec<RaisedWord>,
}

/// Whether a run is one bracket, root, sum or integral, the signs that a
/// formula sets in a larger size than its letters.
fn large_sign(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| {
        "()[]{}|‖⟨⟩⌈⌉⌊⌋√∏∐∑".contains(c)
            || matches!(c as u32, 0x222B..=0x2233 | 0x22C0..=0x22C3 | 0x2A00..=0x2A3F)
    }) && chars.next().is_none()
}

/// Where a form is drawn, as the text of forms is kept by it. Modified by
/// DocTwill: a function of its own, so that a caller can count the places.
///
/// Rounded to the nearest millipoint, not cut off with `as i64`, so that
/// floating-point noise in the same matrix gives the same key.
pub fn form_place(ctm: &Matrix) -> [i64; 6] {
    [ctm.a, ctm.b, ctm.c, ctm.d, ctm.e, ctm.f].map(|v| (v * 1000.0).round() as i64)
}

/// Whether a character says something in a script: a letter, a digit or a sign
/// of a formula. Accents, stops and quotes are drawn apart for other reasons.
fn says(c: char) -> bool {
    c.is_letter_or_digit()
        || matches!(c, '+' | '±' | '×' | '<' | '=' | '>')
        || matches!(c as u32, 0x2190..=0x22FF | 0x27C0..=0x27EF | 0x2900..=0x2AFF)
}

/// A tightly joined word: glyphs of one size that follow each other on one
/// baseline, in however many runs the producer drew them.
#[derive(Clone, Copy, Default)]
struct RaisedWord {
    glyphs: usize,
    /// The word before it on its line, one more than its first span.
    before: usize,
    /// It holds a letter, a digit or a sign of a formula.
    says: bool,
}

impl RaisedClusters {
    fn new(snapshot: &[(f32, f32, f32, f32)], by_order: &[usize], spans: &[TextSpan]) -> Self {
        let n = spans.len();
        let mut span_line = vec![usize::MAX; n];
        let mut word_first = vec![usize::MAX; n];
        let mut words = vec![RaisedWord::default(); n];
        let mut lines: Vec<LineCluster> = Vec::new();
        let mut band: Vec<usize> = Vec::new();
        let mut band_y = f32::NAN;

        let flush = |band: &mut Vec<usize>,
                     lines: &mut Vec<LineCluster>,
                     span_line: &mut [usize],
                     word_first: &mut [usize],
                     words: &mut [RaisedWord]| {
            if band.is_empty() {
                return;
            }
            band.sort_by(|&a, &b| {
                crate::utils::safe_float_cmp(snapshot[a].0, snapshot[b].0).then_with(|| a.cmp(&b))
            });
            let mut cur_line: Option<usize> = None;
            let mut prev_right = f32::NEG_INFINITY;
            let mut prev_fs = 0.0f32;
            let mut cur_word = 0usize;
            let mut prev_word_right = f32::NEG_INFINITY;
            let mut prev_nonspace = false;
            // The letters of the word that goes on.
            let mut letters = 0;
            // Counts the words of two letters or more of a run, the first of
            // which may go on with the word before.
            let mut count = |idx: usize, goes_on: bool, line: &mut LineCluster| {
                for (at, word) in spans[idx].text.split_whitespace().enumerate() {
                    let before = if goes_on && at == 0 { letters } else { 0 };
                    letters = before + word.chars().filter(|c| c.is_alphabetic()).count();
                    line.words += usize::from(before < 2 && letters >= 2);
                }
            };
            let says = |idx: usize| spans[idx].text.chars().any(says);

            for &idx in band.iter() {
                let (x, y, raw_w, fs) = snapshot[idx];
                let w = raw_w.max(0.0);
                let right = x + w;
                let nonspace = spans[idx]
                    .text
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .count();
                let same_size = cur_line.is_some() && fs >= prev_fs * 0.85 && fs <= prev_fs * 1.18;
                let max_fs = prev_fs.max(fs);
                let gap = x - prev_right;

                if let Some(li) = cur_line {
                    if same_size && gap <= max_fs * 0.65 && gap >= -max_fs {
                        let line = &mut lines[li];
                        if x >= line.right - max_fs * 0.3 {
                            line.nonspace_chars += nonspace;
                        }
                        line.right = line.right.max(right);
                        span_line[idx] = li;
                        let word_gap = x - prev_word_right;
                        let goes_on = nonspace > 0
                            && prev_nonspace
                            && word_gap <= max_fs * 0.15
                            && word_gap >= -max_fs * 0.35;
                        count(idx, goes_on, line);
                        if goes_on {
                            words[cur_word].glyphs += nonspace;
                            words[cur_word].says |= says(idx);
                        } else {
                            words[idx] = RaisedWord {
                                glyphs: nonspace,
                                before: cur_word + 1,
                                says: says(idx),
                            };
                            cur_word = idx;
                        }
                        word_first[idx] = cur_word;
                        prev_right = prev_right.max(right);
                        prev_word_right = right;
                        prev_fs = fs;
                        prev_nonspace = nonspace > 0;
                        continue;
                    }
                }

                let li = lines.len();
                let mut line = LineCluster {
                    y,
                    left: x,
                    right,
                    font_size: fs,
                    nonspace_chars: nonspace,
                    words: 0,
                };
                count(idx, false, &mut line);
                lines.push(line);
                span_line[idx] = li;
                cur_line = Some(li);
                cur_word = idx;
                word_first[idx] = idx;
                words[idx] = RaisedWord {
                    glyphs: nonspace,
                    before: 0,
                    says: says(idx),
                };
                prev_right = right;
                prev_word_right = right;
                prev_fs = fs;
                prev_nonspace = nonspace > 0;
            }
            band.clear();
        };

        for &idx in by_order {
            let (x, y, w, fs) = snapshot[idx];
            if !x.is_finite()
                || !y.is_finite()
                || !w.is_finite()
                || !fs.is_finite()
                || fs <= 0.0
                || spans[idx].wmode != 0
                || spans[idx].rotation_degrees != 0.0
            {
                continue;
            }
            if !band.is_empty() && (y - band_y).abs() > PLACE_SLACK_PT {
                flush(
                    &mut band,
                    &mut lines,
                    &mut span_line,
                    &mut word_first,
                    &mut words,
                );
            }
            if band.is_empty() {
                band_y = y;
            }
            band.push(idx);
        }
        flush(
            &mut band,
            &mut lines,
            &mut span_line,
            &mut word_first,
            &mut words,
        );

        Self {
            lines,
            span_line,
            word_first,
            words,
        }
    }

    /// Whether run `i` is a part of running text and no sign: the runs of its
    /// size that follow each other on its line are longer together than any
    /// sign. Text recognition gives each word of a line a baseline of its own,
    /// so runs that stand off by less than [`WORD_SHIFT`] are on the line too.
    fn in_text(&self, i: usize) -> bool {
        // The runs of a line of print that are looked at.
        const NEAR: usize = 256;
        let own = &self.lines[self.span_line[i]];
        let em = own.font_size;
        let long =
            |left: f32, right: f32, glyphs: usize| right - left > em * 10.0 || glyphs > SCRIPT_WORD;
        let (mut left, mut right, mut glyphs) = (own.left, own.right, own.nonspace_chars);
        if long(left, right, glyphs) {
            return true;
        }
        let shift = em * WORD_SHIFT;
        let from = self.lines.partition_point(|c| c.y < own.y - shift);
        let line = self.lines[from..]
            .iter()
            .take_while(|c| c.y <= own.y + shift);
        let mut near: Vec<&LineCluster> = line
            .take(NEAR)
            .filter(|c| c.font_size >= em * 0.85 && c.font_size <= em * 1.18)
            .filter(|c| !std::ptr::eq(*c, own))
            .collect();
        near.sort_by(|a, b| a.left.total_cmp(&b.left));
        let mut grow = |c: &LineCluster| {
            let gap = (c.left - right).max(left - c.right);
            if (-em * 0.35..=em * 0.65).contains(&gap) {
                (left, right) = (left.min(c.left), right.max(c.right));
                glyphs += c.nonspace_chars;
            }
            long(left, right, glyphs)
        };
        near.iter().any(|c| grow(c)) || near.iter().rev().any(|c| grow(c))
    }

    /// Whether run `i` stands in a line of two words or more that is longer
    /// than the line of run `j`: the text beside a large mark or number, whose
    /// second line is lower than the mark. No script is longer than its line.
    fn next_line(&self, i: usize, j: usize) -> bool {
        let line = |i: usize| self.lines.get(self.span_line[i]);
        line(i).zip(line(j)).is_some_and(|(own, base)| {
            own.words > 1 && own.right - own.left > base.right - base.left
        })
    }

    /// Give each run of a word the base of its first run, and each word of a
    /// short line of signs that has no base the one of the word before it:
    /// what begins beside a letter belongs to it whole.
    fn follow(&self, snapshot: &[(f32, f32, f32, f32)], base_of: &mut [Option<usize>]) {
        for first in 0..base_of.len() {
            if self.word_first[first] != first || base_of[first].is_some() {
                continue;
            }
            let line = &self.lines[self.span_line[first]];
            if line.nonspace_chars > SCRIPT_WORD || line.right - line.left > line.font_size * 10.0 {
                continue;
            }
            let mut at = first;
            for _ in 0..SCRIPT_WORD {
                let before = self.words[at].before;
                if before == 0 {
                    break;
                }
                at = before - 1;
                if let Some(base) = base_of[at] {
                    if snapshot[base].3 > snapshot[at].3 * 1.15 {
                        base_of[first] = Some(base);
                    }
                    break;
                }
            }
        }
        self.go_on(snapshot, base_of);
        for i in 0..base_of.len() {
            let first = self.word_first[i];
            if first != i && first != usize::MAX {
                base_of[i] = base_of[i].or(base_of[first]);
            }
        }
    }

    /// A raised line goes on behind the small letter that hangs on its last
    /// sign: the index in `0 < θᵢ ≤ 75` stands on a line of its own, and the
    /// signs on both sides of it are one line.
    fn go_on(&self, snapshot: &[(f32, f32, f32, f32)], base_of: &mut [Option<usize>]) {
        let hangs = |base_of: &[Option<usize>], i: usize| {
            let letter = base_of[i]?;
            Some((letter, base_of[letter]?))
        };
        if !(0..base_of.len()).any(|i| hangs(base_of, i).is_some()) {
            return;
        }
        let mut words: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, &first) in self.word_first.iter().enumerate() {
            if first == i {
                words.entry(self.span_line[i]).or_default().push(i);
            }
        }
        let mut small: Vec<usize> = (0..base_of.len())
            .filter(|&i| base_of[i].is_some())
            .collect();
        small.sort_by(|&a, &b| snapshot[a].0.total_cmp(&snapshot[b].0));
        for i in small {
            let Some((letter, base)) = hangs(base_of, i) else {
                continue;
            };
            // A lowered line can hold accents, which belong to letters above it.
            if snapshot[letter].1 < snapshot[base].1 {
                continue;
            }
            let next = self.behind(snapshot, i, letter);
            for &word in next.and_then(|line| words.get(&line)).into_iter().flatten() {
                if snapshot[base].3 > snapshot[word].3 * 1.15 && !self.in_text(word) {
                    base_of[word] = base_of[word].or(Some(base));
                }
            }
        }
    }

    /// The short line that goes on behind the index `i` of a letter, on the
    /// height of the letter and in its size.
    fn behind(&self, snapshot: &[(f32, f32, f32, f32)], i: usize, letter: usize) -> Option<usize> {
        // The lines on one height that are looked at.
        const NEAR: usize = 256;
        let own = self.lines.get(self.span_line[letter])?;
        let em = own.font_size;
        let (x, _, width, size) = snapshot[i];
        if size * 1.15 > em {
            return None;
        }
        let from = self.lines.partition_point(|c| c.y < own.y - PLACE_SLACK_PT);
        let level = self.lines[from..]
            .iter()
            .take_while(|c| c.y <= own.y + PLACE_SLACK_PT);
        let at = level.take(NEAR).position(|c| {
            let gap = c.left - (x + width.max(0.0));
            c.left > own.left
                && (em * 0.85..=em * 1.18).contains(&c.font_size)
                && (-em * 0.35..=em * 0.65).contains(&gap)
                && c.nonspace_chars <= SCRIPT_WORD
                && c.right - c.left <= c.font_size * 10.0
        })?;
        Some(from + at)
    }

    /// True when another baseline of comparable-sized text also sits beside
    /// base `j` within its vertical extent `[by, by + bfs]`, proving `j` is a
    /// multi-line display/grouping glyph (brace, drop-cap, oversized numeral)
    /// rather than the base of an inline superscript.
    fn has_stacked_line_beside(
        &self,
        cand_y: f32,
        sfs: f32,
        by: f32,
        bfs: f32,
        base_right: f32,
    ) -> bool {
        let min_sep = sfs * 0.9;
        let min_fs = sfs * 0.8;
        let max_fs = sfs * 1.25;
        let x_lo = base_right - bfs * 0.25;
        let x_hi = base_right + bfs;
        let matches = |c: &LineCluster| {
            c.font_size >= min_fs && c.font_size <= max_fs && c.left >= x_lo && c.left <= x_hi
        };
        let below_lo = self.lines.partition_point(|c| c.y < by - PLACE_SLACK_PT);
        let below_hi = self.lines.partition_point(|c| c.y <= cand_y - min_sep);
        if below_lo < below_hi && self.lines[below_lo..below_hi].iter().any(matches) {
            return true;
        }
        let above_lo = self.lines.partition_point(|c| c.y < cand_y + min_sep);
        let above_hi = self.lines.partition_point(|c| c.y <= by + bfs);
        above_lo < above_hi && self.lines[above_lo..above_hi].iter().any(matches)
    }
}

/// What is known of the letters of a line while its runs are put together. To
/// look through the whole line for each run would take time by the square.
#[derive(Default)]
struct Letters {
    count: usize,
    are_digits: bool,
    touch_arabic: bool,
    /// Whether the last letter is a joined one.
    end_joined: bool,
    /// How wide the blanks behind the last letter are, if the widths of the run tell it.
    blanks: Option<f32>,
}

impl Letters {
    fn of(span: &TextSpan) -> Self {
        let text = span.text.as_str();
        let is_arabic = |c| matches!(c, '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' | '\u{08A0}'..='\u{08FF}');
        let count = text.chars().count();
        let ends = text.trim_end_matches(' ');
        let blanks = text.len() - ends.len();
        let (letters, behind) =
            (span.char_widths).split_at(span.char_widths.len().saturating_sub(blanks));
        let has_blanks = blanks > 0 && has_widths_of_ends(span, count, blanks);
        Self {
            count,
            are_digits: text.bytes().all(|b| b.is_ascii_digit()),
            touch_arabic: !text.is_ascii() && text.chars().any(is_arabic),
            end_joined: ends_joined(ends, || count - blanks, letters),
            blanks: has_blanks.then(|| behind.iter().sum()),
        }
    }

    /// Add the letters of the next run, behind `separators` that were put in.
    fn join(&mut self, next: Self, separators: usize) {
        self.count += separators + next.count;
        self.are_digits &= next.are_digits && separators == 0;
        self.touch_arabic |= next.touch_arabic;
        (self.end_joined, self.blanks) = (next.end_joined, next.blanks);
    }
}

/// True when any drawn glyph run puts ink inside the horizontal gap between
/// `left` and `right`, overlapping their vertical band.
///
/// Used by the decimal-value merge: two pure-digit runs a split-box-sized
/// gap apart merge into one decimal amount ONLY if the gap is empty. A
/// separator glyph occupying the gap — the comma of a subscript index pair
/// (`P_{1,0}`), a list delimiter — proves the runs are distinct tokens, no
/// matter where in the content stream it was drawn. The pair's own boxes
/// bound the gap exactly, so a small epsilon keeps them (and touching
/// neighbours) from counting as intruders.
fn decimal_gap_has_ink(ink_boxes: &[Rect], left: &Rect, right: &Rect) -> bool {
    const EPS: f32 = 0.01;
    let gap_start = left.x + left.width;
    let gap_end = right.x;
    if gap_end - gap_start <= 2.0 * EPS {
        return false;
    }
    let band_bottom = left.y.min(right.y);
    let band_top = (left.y + left.height).max(right.y + right.height);
    ink_boxes.iter().any(|b| {
        b.x + b.width > gap_start + EPS
            && b.x < gap_end - EPS
            && b.y < band_top
            && b.y + b.height > band_bottom
    })
}

/// True when a *full intervening glyph* occupies the horizontal gap between
/// `left` and `right` — e.g. a subscript drawn between a variable and the next
/// symbol (`λᵢr…`), which inflates the `λ`→`r` gap though both share a
/// baseline. Distinct from [`decimal_gap_has_ink`]: it requires an ink box to
/// cover a substantial fraction (>= 35%) of the gap width, so a mere
/// descender/ascender edge of an adjacent glyph clipping the gap band does NOT
/// count. Used by the #847 narrow-word-gap rescue to suppress splitting a math
/// sub/superscript from its base while still recovering ordinary prose word
/// gaps (whose gaps are empty of intervening ink).
fn gap_has_intervening_glyph(ink_boxes: &[Rect], left: &Rect, right: &Rect) -> bool {
    let gap_start = left.x + left.width;
    let gap_end = right.x;
    let gap_w = gap_end - gap_start;
    if gap_w <= 0.5 {
        return false;
    }
    let band_bottom = left.y.min(right.y);
    let band_top = (left.y + left.height).max(right.y + right.height);
    ink_boxes.iter().any(|b| {
        let overlap = (b.x + b.width).min(gap_end) - b.x.max(gap_start);
        overlap > gap_w * 0.35 && b.y < band_top && b.y + b.height > band_bottom
    })
}

/// Whether `c` belongs to a script written without spaces between its words:
/// the ideographic and South East Asian classes of Unicode line breaking
/// (UAX #14 `ID` and `SA`: Han, kana, Bopomofo, Yi, Thai, Lao, Khmer,
/// Myanmar) with the ideographic punctuation and full-width forms they use.
/// A gap after such a letter is spacing between letters, not between words.
fn written_without_spaces(c: char) -> bool {
    matches!(
        c as u32,
        0x0E00..=0x0EFF // Thai, Lao
            | 0x1000..=0x109F // Myanmar
            | 0x1780..=0x17FF // Khmer
            | 0x2E80..=0x2FDF // CJK radicals, Kangxi radicals
            | 0x3000..=0x30FF // CJK symbols and punctuation, Hiragana, Katakana
            | 0x3100..=0x312F // Bopomofo
            | 0x31A0..=0x31FF // Bopomofo extended, CJK strokes, Katakana extensions
            | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xA000..=0xA4CF // Yi
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFE30..=0xFE4F // CJK compatibility forms
            | 0xFF00..=0xFFEF // Half-width and full-width forms
            | 0x20000..=0x3134F // CJK Unified Ideographs Extensions B to G
    )
}

/// Whether the move at the start of `rest` is a blank between two Chinese or
/// Japanese characters, told by the gaps beside it. The character spacing moves
/// the pen as well, and can take back what the array gives.
fn blank_of_ideographs(buffer: &TjBuffer, rest: &[TextElement]) -> Option<bool> {
    let font = buffer.cached_font.as_deref()?;
    let (left, before) =
        ideographs::end_of(&buffer.unicode, &buffer.char_widths, buffer.font_size)?;
    let spacing = buffer.char_space / buffer.font_size.abs().max(1e-3);
    let mut gap = spacing;
    let mut right = None;
    // Empty strings hold no place, so a few elements are enough.
    for element in rest.iter().take(16) {
        let string = match element {
            TextElement::Offset(by) => {
                gap -= by / 1000.0;
                continue;
            }
            TextElement::String(string) => string,
        };
        for (code, bytes) in TextCharIter::new(string, Some(font)) {
            let next = font.glyph_text(u32::from(code), bytes)?.chars().next()?;
            let Some((right, between)) = right else {
                right = Some((next, gap)).filter(|(c, _)| ideographs::ideographic(*c));
                right?;
                gap = spacing;
                continue;
            };
            let behind = ideographs::tells(right, next, gap);
            return Some(ideographs::blank(left, right, between, [before, behind]));
        }
    }
    right.map(|(right, gap)| ideographs::blank(left, right, gap, [before, None]))
}

/// The share of a proportional font's own space glyph that a gap between two
/// runs must exceed before [`should_insert_space`] reads it as a word space.
/// A `Tm` that moves the pen on inside a run by as much becomes a space in
/// the run (see `note_word_space`).
const WORD_MARGIN: f32 = 0.5;

/// Decide only close, computed gaps. Printed blanks, marked boundaries and
/// adjacent amounts need to survive even on a tightly spaced line.
fn number_continues(left: &TextSpan, right: &TextSpan, gap: f32, font: Option<&FontInfo>) -> bool {
    let em = left.font_size;
    if !(gap > 0. && gap < 0.23 * em)
        || (right.font_size - em).abs() > 0.02 * em
        || left.text.len() > 128
        || right.text.len() > 64
        || !left.text.ends_with(|c: char| c.is_ascii_digit())
    {
        return false;
    }
    let first = left
        .text
        .rsplit(char::is_whitespace)
        .next()
        .unwrap_or_default();
    let rest = right
        .text
        .split(char::is_whitespace)
        .next()
        .unwrap_or_default();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if let Some(end) = rest.strip_prefix(['-', '‐', '‑']) {
        // Two four-digit endpoints printed very close together. A minus
        // sign or a gap wide enough for a word is not such a hyphen.
        return gap < 0.1 * em
            && first.len() == 4
            && end.len() == 4
            && digits(first)
            && digits(end)
            && first < end;
    }
    if !digits(rest) || rest.len() > 2 {
        return false;
    }
    // A single trailing digit in tracked type can be drawn with a fresh
    // text matrix. The remaining gap fits within one tracking step.
    if rest.len() == 1 && first.len() >= 3 && digits(first) {
        // Some text operators include tracking in the measured advances
        // and reset Tc on the resulting span. Check each digit against
        // the actual typeface instead of assuming a standard digit width.
        if let Some(font) = font.filter(|f| {
            f.subtype != "Type0"
                && f.subtype != "Type3"
                && left.char_widths.len() == left.text.chars().count()
        }) {
            let scale = em * font.letter_unit() * left.horizontal_scaling / 100.;
            let widths = font.get_byte_to_width_table();
            let advances = left.char_widths.iter().rev().zip(first.bytes().rev());
            let mut tracking = advances.map(|(step, b)| step - widths[b as usize] * scale);
            let step = tracking.next().unwrap_or_default();
            return step > 0.08 * em
                && gap <= step
                && tracking.all(|t| (t - step).abs() < 0.02 * em);
        }
        return gap <= left.char_spacing && left.char_spacing > 0.08 * em;
    }
    // To distinguish a grouping mark from a decimal point we need at
    // least one complete group, then the same separator a second time.
    let Some(mark) = first.bytes().find(|b| matches!(b, b',' | b'.')) else {
        return false;
    };
    let mut groups = first.split(char::from(mark));
    let lead = groups.next().unwrap_or_default();
    let tail = groups.next_back().unwrap_or_default();
    lead.len() <= 3
        && digits(lead)
        && tail.len() + rest.len() == 3
        && digits(tail)
        && groups.clone().next().is_some()
        && groups.all(|group| group.len() == 3 && digits(group))
}

fn should_insert_space(
    preceding_text: &str,
    following_text: &str,
    gap_pt: f32,
    font_size: f32,
    font_name: &str,
    is_monospace: bool,
    font: Option<&FontInfo>,
    tj_offset_triggered: bool,
    config: &SpanMergingConfig,
    prev_bbox: Option<&crate::geometry::Rect>,
    next_bbox: Option<&crate::geometry::Rect>,
    prev_font_size: f32,
    next_font_size: f32,
    horizontal_scaling: f32,
    is_invisible: bool,
) -> SpaceDecision {
    // PHASE 10: PDF Spec-Compliant Space Detection
    // Per ISO 32000-1:2008 Section 9.4.3 and 9.4.4
    //
    // Text positioning is determined by the text matrix and glyph positioning.
    // Only spec-defined signals are used; linguistic heuristics are excluded.
    //
    // Allowed signals (from PDF Spec):
    // 1. Boundary whitespace: spaces already present in text strings
    // 2. TJ array offsets: negative offsets < -100 thousandths of em
    // 3. Geometric gaps: gaps between character bounding boxes vs font metrics

    // Rule 0: Boundary Space (Section 9.4.3 - Text Showing)
    // Spaces already present in text strings should not be duplicated
    if has_boundary_space(preceding_text, following_text) {
        return SpaceDecision::no_space(SpaceSource::AlreadyPresent, 1.0);
    }

    // Rule 0.3: Complex-script combining-mark guard (#656-class Indic gap).
    // A Brahmic/Thai/Khmer dependent vowel sign, virama, or tone mark followed
    // by another character of a complex script is intra-word — the mark carries
    // its own advance, so the geometric gap and consensus paths below would
    // otherwise emit a spurious word space (the dominant matra→consonant error
    // for Tamil/Bengali/Devanagari). Genuine word breaks carry an explicit
    // space glyph, already handled by Rule 0. This guards the strong-geometric
    // and consensus branches, which never consult `WordBoundaryDetector`.
    if let (Some(pc), Some(nc)) = (
        preceding_text.chars().next_back(),
        following_text.chars().next(),
    ) {
        use crate::text::complex_script_detector::{detect_complex_script, is_complex_script_mark};
        if is_complex_script_mark(pc as u32) && detect_complex_script(nc as u32).is_some() {
            return SpaceDecision::no_space(SpaceSource::NoSpace, 0.9);
        }
    }

    // Rule 0.4: Emoji / pictographic → letter boundary.
    // A wide pictographic glyph (e.g. 📄) advances far, so the residual gap to
    // the next token falls below the proportional-font space threshold and the
    // inter-token space would otherwise be dropped (`📄README` instead of
    // `📄 README`). In practice the emoji glyph's right edge abuts the next
    // token (gap ≈ 0). Word boundaries are reader latitude (§9.10), so when an
    // emoji is immediately followed by a letter, keep the space. The
    // `is_alphabetic` requirement on the following char already excludes combined
    // ZWJ/VS emoji sequences (whose next char is a selector or another pictograph,
    // never a letter), so a non-negative gap is the correct gate.
    if gap_pt >= 0.0
        && preceding_text
            .chars()
            .next_back()
            .is_some_and(is_pictographic)
        && following_text
            .chars()
            .next()
            .is_some_and(char::is_alphabetic)
    {
        return SpaceDecision::insert(SpaceSource::GeometricGap, 0.85);
    }

    // Rule 0.5: Email Pattern Detection
    // Per ISO 32000-1:2008 Section 9.10, email formatting preservation
    if config.detect_email_patterns && is_email_context(preceding_text, following_text) {
        let geometric_threshold = if let Some(font_info) = font {
            let space_width_units = font_info.get_space_glyph_width();
            let space_width_pt = (space_width_units / 1000.0) * font_size;
            let word_margin_ratio = 0.5;
            space_width_pt * word_margin_ratio
        } else {
            font_size * 0.25
        };

        let email_threshold = geometric_threshold * config.email_threshold_multiplier;

        if gap_pt > email_threshold {
            log::debug!(
                "Email context detected: gap={:.2}pt > {:.2}pt email threshold - inserting space",
                gap_pt,
                email_threshold
            );
            return SpaceDecision::insert(SpaceSource::GeometricGap, 0.85);
        }

        log::debug!(
            "Email context detected: gap={:.2}pt <= {:.2}pt email threshold - suppressing space",
            gap_pt,
            email_threshold
        );
        return SpaceDecision::no_space(SpaceSource::NoSpace, 1.0);
    }

    // Line Break Handling
    // ==============================================================================
    // Per ISO 32000-1:2008 Section 5.2 (geometric positioning):
    // Line breaks are detected using bbox Y-coordinates (vertical positioning).
    // Words split across lines need special handling:
    // - Soft hyphen breaks: Previous text ends with '-' → NO space (word continuation)
    // - Hard line breaks: Normal breaks → INSERT space (new word on next line)
    //
    // Spec Reference: Section 5.2 states coordinates are in user space units.
    // Font size is used as reference for vertical gap detection threshold.

    if let (Some(prev_box), Some(next_box)) = (prev_bbox, next_bbox) {
        // Calculate vertical positioning for line break detection.
        // Use Y-coordinate difference (not bottom-to-top gap) to detect actual line breaks.
        // Two spans on the same line have nearly identical Y positions regardless of height.
        let y_diff = (prev_box.y - next_box.y).abs();

        // Line break threshold: if Y positions differ by more than 0.5× font size
        let line_break_threshold = font_size * 0.5;
        let is_line_break = y_diff > line_break_threshold;

        if is_line_break {
            // Verify same-column layout: X-positions within 2× font width
            let same_column = (prev_box.left() - next_box.left()).abs() < (font_size * 2.0);

            if same_column {
                log::debug!(
                    "Detected line break: y_diff={:.2}pt > {:.2}pt threshold, same_column=true",
                    y_diff,
                    line_break_threshold
                );

                // Check if previous text ends with hyphen (soft line break)
                if preceding_text.ends_with('-') {
                    log::debug!(
                        "Soft hyphen detected: '{}' ends with '-', suppressing space insertion",
                        preceding_text
                    );
                    return SpaceDecision::no_space(SpaceSource::NoSpace, 1.0);
                } else {
                    log::debug!("Hard line break detected: inserting space for word continuation");
                    return SpaceDecision::insert(SpaceSource::GeometricGap, 0.9);
                }
            }
        }
    }

    // NEW: Rule 1.5: Citation Marker Detection
    // ==============================================================================
    // Per ISO 32000-1:2008 Section 9.3, citation markers have distinct visual properties
    if config.detect_citation_markers
        && is_citation_context(
            prev_bbox,
            next_bbox,
            font_size,
            prev_font_size,
            next_font_size,
        )
    {
        // For citations, use single-signal detection (don't require consensus)
        // Compute geometric threshold for citation context
        let citation_geometric_threshold = if let Some(font_info) = font {
            let space_width_units = font_info.get_space_glyph_width();
            let space_width_pt = (space_width_units / 1000.0) * font_size;
            space_width_pt * 0.5
        } else {
            font_size * 0.25
        };

        if tj_offset_triggered || gap_pt > citation_geometric_threshold {
            log::debug!(
                "Citation context detected: using relaxed spacing rules (gap={:.2}pt, tj={})",
                gap_pt,
                tj_offset_triggered
            );
            return SpaceDecision::insert(SpaceSource::TjOffset, 0.90);
        }
    }

    // Consensus-Based Spacing Logic
    // ==============================================================================
    // Per ISO 32000-1:2008 Section 9.4.4 and 9.10:
    // "Determining word boundaries is not specified by PDF."
    // TJ offsets are typographic hints only, not definitive word boundaries.
    //
    // Solution: Require CONSENSUS between multiple PDF-spec-defined signals:
    // - TJ offset signal (explicit typography positioning)
    // - Geometric signal (bounding box analysis)
    // - Strong geometric signal alone is sufficient (gap > 2× threshold)

    // Rule 1: TJ Offset Signal (Section 9.4.3) - PDF-spec explicit signal
    // Calculate font-aware geometric threshold for consensus checking.
    // Per ISO 32000-1 §9.3.4, horizontal scaling (`Tz`) scales glyph advances
    // (including space width). Invisible OCR text layers (`3 Tr` / `7 Tr` /
    // `GlyphLessFont`) frequently use Courier purely for positioning; treat
    // them as proportional rather than applying visible monospace's 1.2×
    // Courier cell-width margin.
    let h_scale = if horizontal_scaling.is_finite() && horizontal_scaling > 0.0 {
        (horizontal_scaling / 100.0).clamp(0.1, 10.0)
    } else {
        1.0
    };
    let invisible_mono_ocr =
        is_invisible && (is_monospace || font_name.to_ascii_uppercase().contains("GLYPHLESS"));
    let geometric_threshold = if let Some(font_info) = font {
        // Font found: use space glyph width for calculation
        let mut space_width_units = font_info.get_space_glyph_width(); // in 1000ths of em
        if invisible_mono_ocr {
            space_width_units = space_width_units.min(300.0);
        }
        let space_width_pt = (space_width_units / 1000.0) * font_size * h_scale;
        // monospace fonts emit one show-text
        // op per glyph at one-em-advance positioning, so the gap
        // between glyphs in normal tokens briefly exceeds the
        // proportional-font threshold. Use a 1.2× ratio for monospace
        // so spurious spaces around punctuation in code listings
        // (`function add (a , b )` → `function add(a, b)`) don't fire.
        let mut word_margin_ratio = if !is_invisible && is_monospace {
            1.2
        } else {
            WORD_MARGIN // 50% of space width (proportional default)
        };
        // when prev_font_size
        // next_font_size differ significantly, we're at a font-run
        // boundary (italic → roman, bold → regular, or a font-family
        // switch). PdfTeX-typeset titles like
        // `Astronomy & Astrophysicsmanuscript no.` exhibit this when
        // the writer doesn't emit an explicit space-glyph at the font
        // switch. Reduce the threshold by 30% at boundaries so a
        // smaller gap suffices to trigger space insertion. The full
        // fix (font-name plumbing for italic→roman within same size)
        // is tracked in — many italic transitions
        // share font_size, so this only catches the size-changing
        // subset.
        if (prev_font_size - next_font_size).abs() > 0.5 {
            word_margin_ratio *= 0.7;
        }
        let threshold = space_width_pt * word_margin_ratio;

        log::debug!(
            "Font-aware spacing for '{}' @ {:.1}pt: space_width={:.1}pt, threshold={:.1}pt (mono={})",
            font_name,
            font_size,
            space_width_pt,
            threshold,
            is_monospace,
        );

        threshold
    } else {
        // Font not found: fallback to fixed 0.25em threshold
        log::debug!(
            "Font '{}' not found in font map, using default 0.25em threshold for {:.1}pt",
            font_name,
            font_size
        );
        font_size * 0.25 * h_scale
    };

    // suppress space insertion at AGL-
    // ligature boundaries. When the preceding or following text
    // starts with one of the Latin ligature codepoints (U+FB00..U+FB04)
    // or matches the multi-char AGL ligature names, the small kerning
    // gap that surrounds the ligature glyph is NOT a word boundary —
    // it's an intra-word position artefact from pdfTeX-style ligature
    // emission. Inflating the threshold by 1.5× at these positions
    // catches the `di ff cult` → `difficult` repro from issue .
    let ligature_boundary = starts_with_agl_ligature(following_text)
        || preceding_text
            .chars()
            .last()
            .map(|c| ('\u{FB00}'..='\u{FB06}').contains(&c))
            .unwrap_or(false);
    let geometric_threshold = if ligature_boundary {
        geometric_threshold * 1.5
    } else {
        geometric_threshold
    };

    let geometric_suggests_space = gap_pt > geometric_threshold;

    // #365 / B8b: Intra-word kerning guard (letter-letter branch).
    //
    // On TJ-heavy producers (LaTeX, MS Word → PDF) the Primary
    // word-boundary detector hands `should_insert_space` two adjacent
    // clusters like "cha"→"nge", "diffe"→"rent", "equivalen"→"t"
    // whose gap sits just above `geometric_threshold` (= 0.5 ×
    // space-glyph width) but well below a real word gap. The
    // consensus rule below would then emit a spurious space mid-word.
    // Real word gaps in real producers reach one full space-glyph
    // width or sit next to punctuation/digits, both of which fall
    // through this guard.
    //
    // The guard fires regardless of `tj_offset_triggered` because the
    // gap can also be geometric-only (when WordBoundaryDetector splits
    // the cluster but no explicit TJ offset crossed the threshold).
    // See the sibling guard in `process_tj_array_tiebreaker` for the
    // upstream space-as-span insertion path.
    //
    // Ceiling = 1.5 × `geometric_threshold` (= 0.75 × space-glyph width,
    // ≈ 0.2 em for a typical 0.25-em space). Inter-letter kerning is a
    // property of font size — realistic microtype / Word letter-spacing
    // is a few percent of the em and sits just above the 0.5-space-width
    // threshold, never far beyond it. The previous 2.4× ceiling
    // (≈ 1.2 × a full space-glyph advance, ≈ 0.33 em for Helvetica) was
    // far wider than any real kerning and swallowed genuine *tight* word
    // gaps between lowercase words — the dominant cause of
    // "MasterofScience" / "Resultsdriven" gluing on resume-style PDFs
    // that position words via small Td offsets. 1.5× still clears
    // worst-case ~0.19-em intra-word kerning (including the ~0.15-em
    // LaTeX/microtype letter-spacing case) while letting a
    // 0.2-em-and-wider word gap through to the consensus path — the same
    // ~0.18-0.2-em word-break point PyMuPDF / poppler use. Gaps in the
    // overlap zone (wide letter-tracking in titles, ~0.28 em) are not
    // separable from real word gaps by magnitude alone and fall through.
    //
    // Only fires when the font is available so the threshold is
    // computed from the font's own space-glyph advance — the no-font
    // fallback (`font_size * 0.25`) is a wider, deliberately
    // conservative value that already separates real word gaps from
    // kerning at the consensus level.
    let kerning_guard_threshold = if font.is_some() {
        Some(geometric_threshold * 1.5)
    } else {
        None
    };
    if let Some(thr) = kerning_guard_threshold {
        if gap_pt < thr {
            let prev_last = preceding_text.chars().last();
            let next_first = following_text.chars().next();
            if let (Some(pc), Some(nc)) = (prev_last, next_first) {
                // Use is_lowercase on both sides: LaTeX/microtype intra-word kerning
                // occurs within lowercase letter runs. Real word boundaries in
                // professional PDFs frequently involve uppercase letters (headings,
                // abbreviations, proper nouns) — those fall through to the consensus
                // path, avoiding word-gluing like "APPENDIXA" or "OLIVERA.".
                if pc.is_lowercase() && nc.is_lowercase() {
                    log::debug!(
                        "intra-word kerning guard: suppressing space between '{pc}' and '{nc}' (gap={gap_pt:.2}pt < {thr:.2}pt, threshold = 0.75× space-glyph width)"
                    );
                    return SpaceDecision::no_space(SpaceSource::IntraWordKerning, 0.9);
                }
            }
        }
    }

    // Consensus checking
    // Only insert space if BOTH signals agree OR geometric signal is very strong
    // This reduces false positives in justified text where TJ offsets are arbitrary
    if tj_offset_triggered && geometric_suggests_space {
        // HIGH CONFIDENCE: Both TJ and geometric signals agree
        log::debug!(
            "Space decision: CONSENSUS - both TJ and geometric signals triggered (gap={:.2}pt > {:.2}pt) - inserting space",
            gap_pt,
            geometric_threshold
        );
        return SpaceDecision::insert(SpaceSource::TjOffset, 1.0);
    }

    // TJ offset with relaxed geometric confirmation
    // In tight typesetting (e.g., LaTeX academic papers), word gaps are narrower than
    // the standard 50% space-width threshold. When the PDF producer explicitly encoded
    // a TJ offset, accept a lower geometric bar (25% of space width).
    if tj_offset_triggered && gap_pt > geometric_threshold * 0.5 {
        log::debug!(
            "Space decision: TJ + relaxed geometric (gap={:.2}pt > {:.2}pt relaxed threshold) - inserting space",
            gap_pt,
            geometric_threshold * 0.5
        );
        return SpaceDecision::insert(SpaceSource::TjOffset, 0.9);
    }

    // WordBoundaryDetector tiebreaker when TJ and geometric signals conflict
    // Per ISO 32000-1:2008 Section 9.4.4, use multiple signals to determine word boundaries
    if tj_offset_triggered != geometric_suggests_space {
        if let (Some(prev_box), Some(next_box)) = (prev_bbox, next_bbox) {
            let (characters, context) = build_boundary_characters(
                preceding_text,
                following_text,
                prev_box,
                next_box,
                font_size,
                tj_offset_triggered,
            );

            // Use WordBoundaryDetector with geometric gap ratio matching our threshold
            // OPTIMIZATION: Detect document script profile to skip unnecessary detectors
            let script = DocumentScript::detect_from_characters(&characters);
            let detector = WordBoundaryDetector::new()
                .with_document_script(script)
                .with_geometric_gap_ratio(0.5);
            let boundaries = detector.detect_word_boundaries(&characters, &context);

            if !boundaries.is_empty() {
                log::debug!(
                    "Space decision: WordBoundaryDetector resolved conflict (TJ={}, geo={}) - inserting space",
                    tj_offset_triggered,
                    geometric_suggests_space
                );
                return SpaceDecision::insert(SpaceSource::WordBoundaryAnalysis, 0.85);
            }
        }
    }

    // Strong geometric signal alone.
    //
    // `geometric_threshold` is already `space_width_pt * 0.5`. A gap that
    // clears this threshold is >= 50 % of the font's own space-glyph
    // advance, which is what pdfium (Chrome/pypdfium2) uses as the
    // word-break heuristic in its default text-extraction path —
    // the reason pdf_oxide was glueing adjacent words like
    // "atBirmingham", "LIFESCIENCESRESEARCH", "STATIONFREEDOM",
    // "proteincrystals" before this change. The previous 2× multiplier
    // required gaps >= 100 % of a full space glyph, which is stricter
    // than the gaps modern tightly-kerned typesetters emit between
    // real words (often 60-80 % of a space glyph).
    //
    // Intra-word kerning and letter-spacing adjustments are well below
    // 50 % of a space glyph (typically under 5 % of font-size), so
    // lowering this threshold does not produce false word breaks
    // inside words. Pure digit-digit sequences are separately protected
    // in the value/token branch below via `digit_digit_gap_ok`.
    //
    // See issue #326 for the corpus-wide measurement that motivated
    // this change (NASA Apollo 11 jaccard 0.449 → target >= 0.90 vs
    // pypdfium2 on the 60-PDF regression corpus).
    if gap_pt > geometric_threshold {
        log::debug!(
            "Space decision: STRONG GEOMETRIC - gap={:.2}pt > {:.2}pt threshold - inserting space",
            gap_pt,
            geometric_threshold
        );
        return SpaceDecision::insert(SpaceSource::GeometricGap, 0.95);
    }

    // Separate token detection: when two spans have a positive gap and look like
    // distinct values (not fragments of the same word), insert a space.
    //
    // This catches adjacent table cell values like "$0.00" "$0.00" that have small
    // gaps (1-2pt) which fall below the standard geometric threshold but are clearly
    // separate tokens. Word fragments within the same word have zero or near-zero
    // gaps; any meaningful positive gap between non-fragment tokens indicates a
    // word boundary.
    //
    // Heuristic: gap > 0 AND spans look like separate tokens based on boundary characters.
    // Use near-zero threshold for currency boundaries (any positive gap = separate)
    let min_token_gap = 0.01; // Essentially any positive gap triggers token check
    if gap_pt > min_token_gap {
        let prev_last = preceding_text.chars().last();
        let next_first = following_text.chars().next();

        if let (Some(pc), Some(nc)) = (prev_last, next_first) {
            // Separate value tokens: digit/currency/punctuation boundaries that
            // indicate two distinct values rather than fragments of one word.
            // Examples: "$0.00" + "$0.00", "100" + "200", "Subtotal" + "$500.00"
            let prev_is_value_end = pc.is_ascii_digit() || pc == '%' || pc == ')' || pc == ']';

            // Pure digit→digit boundaries require a larger gap than the
            // global `min_token_gap`: a long number emitted as multiple
            // spans (e.g. due to glyph-level kerning or TJ positioning
            // rounding) can have a tiny positive gap between adjacent
            // digit spans, which must NOT become "123 456". Anything less
            // than half the font-aware geometric threshold is treated as
            // intra-number kerning, not a token boundary.
            let digit_digit = nc.is_ascii_digit() && pc.is_ascii_digit();
            let digit_digit_gap_ok = !digit_digit || gap_pt > geometric_threshold * 0.5;

            let next_is_value_start = nc == '$'
                || nc == '('
                || nc == '['
                || (nc == '-' && following_text.len() > 1)
                || (nc.is_ascii_digit() && prev_is_value_end && digit_digit_gap_ok);

            // Also detect: any text followed by currency symbol
            // e.g., "Subtotal" + "$500.00" or "49" + "$0.00"
            let text_then_currency = (pc.is_ascii_alphabetic() || pc.is_ascii_digit())
                && (nc == '$' || nc == '€' || nc == '£');

            if (prev_is_value_end && next_is_value_start) || text_then_currency {
                log::debug!(
                    "Space decision: SEPARATE VALUES - gap={:.2}pt > {:.2}pt min, prev='{}', next='{}' - inserting space",
                    gap_pt,
                    min_token_gap,
                    crate::utils::safe_suffix(preceding_text, 5),
                    crate::utils::safe_prefix(following_text, 5),
                );
                return SpaceDecision::insert(SpaceSource::GeometricGap, 0.85);
            }
        }
    }

    // Default: No space
    // Per ISO 32000-1:2008 Section 9.10, when PDF doesn't encode a clear word boundary,
    // we cannot reliably recover it. Requiring consensus prevents false positives in justified text.
    log::trace!(
        "Space decision: Insufficient consensus (TJ={}, gap={:.2}pt <= {:.2}pt) - no space",
        tj_offset_triggered,
        gap_pt,
        geometric_threshold
    );
    SpaceDecision::no_space(SpaceSource::NoSpace, 1.0)
}

/// Check if a boundary between spans already has whitespace.
///
/// Returns true if:
/// - The preceding text ends with whitespace, OR
/// - The following text starts with whitespace
///
/// This prevents double-spacing when text already contains space characters.
fn has_boundary_space(preceding: &str, following: &str) -> bool {
    // Use ends_with/starts_with patterns instead of .chars().last() to avoid
    // O(n) iteration over the entire accumulated text
    let has_trailing_space = preceding.ends_with(|c: char| c.is_whitespace());
    let has_leading_space = following.starts_with(|c: char| c.is_whitespace());

    has_trailing_space || has_leading_space
}

/// Build CharacterInfo for word boundary analysis between two text segments.
///
/// Creates minimal character info for the last character of the preceding text
/// and the first character of the following text. This allows WordBoundaryDetector
/// to determine if a word boundary exists between two spans.
///
/// Per ISO 32000-1:2008 Section 9.4.4, word boundaries can be identified through:
/// - TJ array offsets (passed via tj_offset_triggered)
/// - Geometric gaps between glyphs (calculated from bbox positions)
/// - Space characters in the text stream
/// - CJK character transitions
fn build_boundary_characters(
    prev_text: &str,
    next_text: &str,
    prev_bbox: &Rect,
    next_bbox: &Rect,
    font_size: f32,
    tj_offset_triggered: bool,
) -> (Vec<CharacterInfo>, BoundaryContext) {
    let prev_last_char = prev_text.chars().last().unwrap_or(' ');
    let next_first_char = next_text.chars().next().unwrap_or(' ');

    // Estimate character widths from bbox and character count
    // Use byte length as fast O(1) approximation (accurate for ASCII, close for UTF-8)
    // to avoid O(n) char counting on the accumulated merge text
    let prev_char_count = prev_text.len().max(1) as f32;
    let prev_char_width = prev_bbox.width / prev_char_count;
    let prev_last_x = prev_bbox.x + prev_bbox.width - prev_char_width;

    let next_char_count = next_text.len().max(1) as f32;
    let next_char_width = next_bbox.width / next_char_count;

    // Build CharacterInfo for boundary analysis
    let characters = vec![
        CharacterInfo {
            code: prev_last_char as u32,
            glyph_id: None,
            width: prev_char_width,
            x_position: prev_last_x,
            // Convert TJ trigger to offset value: -200 indicates word boundary
            tj_offset: if tj_offset_triggered {
                Some(-200)
            } else {
                None
            },
            font_size,
            is_ligature: false, // Not relevant for tiebreaker mode
            original_ligature: None,
            protected_from_split: false,
        },
        CharacterInfo {
            code: next_first_char as u32,
            glyph_id: None,
            width: next_char_width,
            x_position: next_bbox.x,
            tj_offset: None,
            font_size,
            is_ligature: false, // Not relevant for tiebreaker mode
            original_ligature: None,
            protected_from_split: false,
        },
    ];

    let context = BoundaryContext {
        font_size,
        horizontal_scaling: 100.0, // Default; actual value not available at span level
        word_spacing: 0.0,
        char_spacing: 0.0,
    };

    (characters, context)
}

/// Check if surrounding text forms an email-like pattern.
/// Per PDF spec, uses only extracted text pattern matching.
///
/// Patterns detected:
/// - "user@outlook" + "." + "com" (space before TLD)
/// - "user@" + "domain.com" (space after @)
fn is_email_context(preceding_text: &str, following_text: &str) -> bool {
    // Only check the last ~64 bytes for email patterns to avoid O(n) scan
    // of the entire accumulated text (which would cause O(n²) in merge loop)
    let prev_start = preceding_text.len().saturating_sub(64);
    // Round up to the next UTF-8 char boundary. `str::ceil_char_boundary`
    // would do this in one line but it's only stable since Rust 1.91,
    // above our MSRV (1.88 — pinned by transitive deps).
    let prev_start = {
        let mut i = prev_start;
        while i < preceding_text.len() && !preceding_text.is_char_boundary(i) {
            i += 1;
        }
        i
    };
    let prev = preceding_text[prev_start..].trim_end();
    let next = following_text.trim_start();

    // Pattern 1: @ followed by domain part
    if prev.contains('@') {
        let after_at = prev.split('@').next_back().unwrap_or("");

        // Pattern 1a: "outlook" + "." → likely email
        if !after_at.is_empty() && next.starts_with('.') {
            return true;
        }

        // Pattern 1b: "outlook." + "com" → likely email
        if after_at.ends_with('.') && next.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            return true;
        }
    }

    // Pattern 2: Previous ends with @ (immediate after @)
    if prev.ends_with('@')
        && next
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        return true;
    }

    false
}

/// Detect if bounding boxes indicate citation marker context.
/// Per PDF spec Section 9.3, citation markers have distinct visual properties:
/// - Smaller font size (typically 50-75% of body text)
/// - Raised position (superscript)
fn is_citation_context(
    prev_bbox: Option<&crate::geometry::Rect>,
    next_bbox: Option<&crate::geometry::Rect>,
    current_font_size: f32,
    prev_font_size: f32,
    next_font_size: f32,
) -> bool {
    let prev_ratio = prev_font_size / current_font_size;
    let next_ratio = next_font_size / current_font_size;

    // Superscript range: 50-75% of body text size
    const SUPERSCRIPT_MIN: f32 = 0.5;
    const SUPERSCRIPT_MAX: f32 = 0.75;

    let prev_is_superscript = (SUPERSCRIPT_MIN..=SUPERSCRIPT_MAX).contains(&prev_ratio);
    let next_is_superscript = (SUPERSCRIPT_MIN..=SUPERSCRIPT_MAX).contains(&next_ratio);

    if let (Some(prev_box), Some(next_box)) = (prev_bbox, next_bbox) {
        let vertical_offset = (prev_box.y - next_box.y).abs();
        let is_raised = vertical_offset > (current_font_size * 0.2);

        // Either previous OR next is superscript + raised
        if (prev_is_superscript || next_is_superscript) && is_raised {
            return true;
        }
    }

    // Fallback: just font size check if bbox unavailable
    prev_is_superscript || next_is_superscript
}

/// Whether glyphs show by a thin line along their edges: they are not filled, or in white.
///
/// Added by DocTwill.
fn is_outlined(state: &GraphicsState, size: f32) -> bool {
    let is_white = |(red, green, blue): (f32, f32, f32)| red.min(green).min(blue) > 0.95;
    let is_open = match state.render_mode {
        1 | 5 => true,
        2 | 6 => is_white(state.fill_color_rgb) && !is_white(state.stroke_color_rgb),
        _ => false,
    };
    let scale = (state.ctm.a * state.ctm.d - state.ctm.b * state.ctm.c)
        .abs()
        .sqrt();
    is_open && state.line_width * scale < size / 10.0
}

/// The sign that a filled one becomes when only its edges show.
///
/// Added by DocTwill.
fn without_fill(sign: char) -> char {
    match sign {
        '■' => '□',
        '▪' => '▫',
        '◼' => '◻',
        '●' => '○',
        '◆' => '◇',
        '▲' => '△',
        '▶' => '▷',
        '▼' => '▽',
        '◀' => '◁',
        '★' => '☆',
        _ => sign,
    }
}

/// Buffer for accumulating text from TJ array elements into a single span.
///
/// Per PDF Spec ISO 32000-1:2008, Section 9.4.4 NOTE 6:
/// "The performance of text searching (and other text extraction operations) is
/// significantly better if the text strings are as long as possible."
///
/// This buffer accumulates consecutive string elements from TJ arrays into
/// a single logical text span, only breaking on explicit word boundaries.
#[derive(Debug)]
struct TjBuffer {
    /// Accumulated Unicode text
    unicode: String,
    /// Multi-character destinations in UTF-8. Each is one painted unit.
    clusters: Vec<std::ops::Range<usize>>,
    /// Explicit Tm origins within a continuing RTL buffer, by UTF-8 offset.
    origins: Vec<(usize, f32)>,
    keep_order: bool,
    /// The painted text, if its order depends on what stands beside it.
    unturned: Option<Box<Painted>>,
    /// The width of the first glyph, before a move behind it changes it.
    first_width: Option<f32>,
    /// The text goes to the left, as it is read (see `turn_left`).
    leftward: bool,
    shaped: bool,
    joining_forms: bool,
    /// Codes and letters painted by a composite font, from its first Arabic
    /// glyph on, while no other evidence of shaping is known.
    painted: Vec<(u32, char)>,
    /// The code of the last glyph without a letter.
    unnamed: Option<u32>,
    replacement: bool,
    /// Text matrix at the start of this buffer
    start_matrix: Matrix,
    /// Font name when buffer started
    font_name: Option<String>,
    /// Fill color RGB when buffer started
    fill_color_rgb: (f32, f32, f32),
    /// Font size (Tfs) in text-space units when buffer started
    font_size: f32,
    /// Character spacing (Tc) when buffer started
    char_space: f32,
    /// Word spacing (Tw) when buffer started
    word_space: f32,
    /// Horizontal scaling (Th) when buffer started
    horizontal_scaling: f32,
    /// MCID when buffer started
    mcid: Option<u32>,
    /// Accumulated width from advance_position_for_string calls.
    /// Avoids redundant per-byte width recalculation in flush.
    accumulated_width: f32,
    /// Cached font reference — avoids per-Tj HashMap lookup in append.
    /// Set once at buffer creation, never changes (font change flushes buffer).
    cached_font: Option<PageFont>,
    /// Whether only the edges of the glyphs show, so that a filled box is an empty one.
    outlined: bool,
    /// Pre-computed effective font size (CTM × text_matrix scaling × font_size).
    /// Computed once at buffer creation to avoid matrix multiply + sqrt per flush.
    effective_font_size: f32,
    /// Pre-computed font weight from cached font reference.
    font_weight: FontWeight,
    /// Pre-computed italic flag from cached font reference.
    is_italic: bool,
    /// Whether the font is monospaced (from FixedPitch flag or name heuristic).
    is_monospace: bool,
    /// Whether the run was emitted in an invisible / glyphless OCR mode.
    is_invisible: bool,
    /// Per-character advance widths in text-space units (before user_h_scale).
    char_widths: Vec<f32>,
    /// Pre-computed user-space position (CTM applied to text matrix origin).
    /// Avoids two transform_point calls per flush.
    user_pos_x: f32,
    user_pos_y: f32,
    /// Pre-computed horizontal scale factor (CTM × text_matrix).
    /// Used to convert accumulated_width from text space to user space for bbox.
    user_h_scale: f32,
    /// Display rotation of this run in degrees, snapped to a quadrant when near
    /// one; `0.0` for ordinary horizontal text (see `snap_run_rotation`).
    rotation_degrees: f32,
    /// Negative determinant of the composed matrix — mirrored text (see
    /// `run_is_mirrored`), carried onto the emitted span so `page_bbox`
    /// reflects rather than rotates its across-axis.
    mirrored: bool,
    /// Writing mode (0 = horizontal, 1 = vertical) captured from the
    /// graphics state when the buffer started, so each emitted span
    /// carries the wmode it was rendered under. A font change flushes the
    /// buffer, so a single buffer never spans mixed writing modes.
    wmode: u8,
    /// Baseline shift as a ratio of font size (`Ts ÷ Tf size`, ISO 32000-1
    /// §9.3.7), captured from the graphics state when the buffer started.
    /// `> 0` superscript, `< 0` subscript, `0.0` on-baseline. Stored as a
    /// ratio so it is text/CTM-scale-independent and directly comparable to a
    /// font-size fraction by the sub/superscript rejoin.
    text_rise: f32,
    /// Text render mode (`Tr`, ISO 32000-1 §9.3.6), captured from the
    /// graphics state when the buffer started. `3`/`7` (invisible — neither
    /// filled nor stroked) means this run has no rendering-correctness
    /// pressure: an OCR-sandwich producer has no visual reason to mirror
    /// already-logical RTL glyph positions the way a *visible*-text
    /// producer would, so the geometric visual/logical detector's ascending-
    /// x signal is uninformative here (#826) — see TjBuffer::take_text.
    render_mode: u8,
    /// A word space that a `Tm` inside the run left, in text space, to be
    /// written before the next string shown (see `note_word_space`).
    pending_space: Option<f32>,
    /// How far such a `Tm` moved the pen beyond the last glyph, in text space.
    /// The run ends at that glyph unless another one follows.
    moved: f32,
    /// How far the pen lies beyond `accumulated_width` in text space. A `Tm`
    /// inside the run sets that width to its move as measured in the space
    /// the matrix maps into, which is text space only for a matrix of scale 1.
    pen_offset: f32,
    /// True while a visual-order RTL `TJ` buffer is held in `tj_span_buffer`
    /// awaiting a possible touching same-baseline `tx 0 Td` + `TJ` continuation
    /// (e.g. Ghostscript `pdfwrite` splitting long lines mid-word across `TJ`s).
    deferred_rtl_tj: bool,
    /// Modified by DocTwill: where the last string begins, as a place in text
    /// space and in the text.
    last_shown: (f32, usize),
    /// The letter that stands where a `Tm` has put the pen back to, and the
    /// width of the run before that move.
    under_pen: Option<(char, f32)>,
    /// Where the last letter ends, as a place in text space, and how wide the
    /// blanks are that were painted behind it.
    letter_end: (f32, f32),
    /// Whether that letter is a joined one.
    ends_joined: bool,
    /// So many bytes at the beginning of the text hold no letter of a script that is
    /// written from right to left. The largest number if one of the others does.
    forwards: usize,
}

/// Modified by DocTwill: how far, in em, the next letter may stand from the end of the last
/// one if a blank between them is only painted over it. The two touch, but for rounding.
const COVERED_BLANK: f32 = 0.01;
/// How far it may reach into a joined letter. Programs that paint blanks over one place the
/// next letter by the widths of the single letters.
const INTO_JOINED: f32 = 0.1;

/// So many blanks behind a letter are no slip of a program.
const MOST_BLANKS: usize = 64;

/// The hyphen at the end of a line touches the letter before it too. Each program writes another
/// one of these.
const HYPHENS: [char; 3] = ['-', '\u{ad}', '\u{2010}'];

/// Modified by DocTwill: whether a text of so many letters ends with a joined one. Its letters
/// have equal parts of its width, or one width in common.
fn ends_joined(text: &str, count: impl FnOnce() -> usize, widths: &[f32]) -> bool {
    let mut last = text.chars().rev();
    let ends = (last.next(), last.next());
    matches!(ends, (Some('b' | 'f' | 'h'..='l' | 't'), Some('f' | 't')))
        && (matches!(widths, [.., a, b] if a == b) || widths.len() != count())
}

/// Modified by DocTwill: whether so many blanks at an end of a run of `count` signs have widths
/// of their own there. The letters of a joined one can have one width in common. The widths at
/// the ends are right all the same if all of them add up to the run.
fn has_widths_of_ends(span: &TextSpan, count: usize, blanks: usize) -> bool {
    let adds_up = || {
        let rest = span.char_widths.iter().sum::<f32>() - span.bbox.width;
        rest.abs() <= COVERED_BLANK * span.font_size
    };
    let widths = span.char_widths.len();
    widths > blanks && (widths == count || widths < count && adds_up())
}

/// Modified by DocTwill: whether the next letter, `gap` em behind the last one, touches it.
fn touches(gap: f32, joined: bool) -> bool {
    let into = if joined { INTO_JOINED } else { COVERED_BLANK };
    (-into..=COVERED_BLANK).contains(&gap)
}

/// Modified by DocTwill: take away the blanks between two runs, at the end of the first or at
/// the start of the second one, if they are painted over a letter: then the next letter begins
/// where the last one ends, and nobody sees a gap.
///
/// Only between two letters of one size, whose gap would part a word. The letters of a layer
/// that nobody sees do not tell where the words of the picture end. Whether there were some.
fn drop_blanks_over_letters(
    (last, known): (&mut TextSpan, &mut Letters),
    (next, letters): (&mut TextSpan, &mut Letters),
) -> bool {
    let level = |span: &TextSpan| {
        span.rotation_degrees == 0.0 && span.wmode == 0 && !span.mirrored && !span.is_invisible
    };
    let behind = last.text.ends_with(' ');
    if behind == next.text.starts_with(' ')
        || (last.bbox.y - next.bbox.y).abs() >= 1.0
        || (last.font_size - next.font_size).abs() > 0.02 * last.font_size
        || !last
            .text
            .trim_end_matches(' ')
            .ends_with(char::is_alphabetic)
        || !next
            .text
            .trim_start_matches(' ')
            .starts_with(|c: char| c.is_alphabetic() || HYPHENS.contains(&c))
        || !level(last)
        || !level(next)
    {
        return false;
    }
    let count = match behind {
        true => last.text.len() - last.text.trim_end_matches(' ').len(),
        false => next.text.len() - next.text.trim_start_matches(' ').len(),
    };
    let blanks = match behind {
        true => known.blanks,
        false => has_widths_of_ends(next, letters.count, count)
            .then(|| next.char_widths[..count].iter().sum()),
    };
    let Some(blanks) = blanks.filter(|blanks| *blanks > 0.1 * last.font_size) else {
        return false;
    };
    // The way back to the end of the last letter is as long as the blanks.
    let gap = next.bbox.x - last.bbox.right() + blanks;
    if !touches(gap / last.font_size, known.end_joined) {
        return false;
    }
    if behind {
        (known.count, known.blanks) = (known.count - count, None);
        last.text.truncate(last.text.len() - count);
        last.char_widths.truncate(last.char_widths.len() - count);
        last.bbox.width -= blanks;
    } else {
        letters.count -= count;
        next.text.drain(..count);
        next.char_widths.drain(..count);
        next.bbox.x += blanks;
        next.bbox.width -= blanks;
    }
    true
}

/// Modified by DocTwill: whether the strings on both sides of a move show one
/// letter, the last one before it and the first one behind it. Where the text
/// goes from right to left, the pen steps back to the next letter.
fn same_letter_again(before: &[TextElement], behind: &[TextElement], buffer: &TjBuffer) -> bool {
    let wide = buffer
        .cached_font
        .as_ref()
        .is_some_and(|font| font.subtype == "Type0");
    let bytes = if wide { 2 } else { 1 };
    let backwards = |c| crate::text::rtl_detector::is_rtl_text(c as u32);
    if buffer.unicode.ends_with(char::is_whitespace) || buffer.unicode.contains(backwards) {
        return false;
    }
    match (before.last(), behind.first()) {
        (Some(TextElement::String(before)), Some(TextElement::String(behind))) => {
            let last = before
                .len()
                .checked_sub(bytes)
                .and_then(|at| before.get(at..));
            last.is_some() && last == behind.get(..bytes)
        }
        _ => false,
    }
}

/// Modified by DocTwill: whether a move goes back by `way` over all that was
/// painted since the move before it. A line that is read from the right can be
/// painted so, word by word from the right and the letters of each word from
/// the left: each word and each blank is a run of its own then. A blank that
/// the pen only takes back stands under the letter beside it.
fn back_over_word(buffer: &TjBuffer, mut way: f32, behind: &[TextElement]) -> bool {
    let em = buffer.font_size.abs();
    let (mut letters, mut blank) = (0, true);
    let widths = buffer.char_widths.iter().rev();
    // No word has more letters.
    for (c, width) in buffer.unicode.chars().rev().zip(widths).take(64) {
        if *width < 0.0 {
            break;
        }
        way -= width;
        if way < 0.0 {
            return false;
        }
        letters += usize::from(crate::text::bidi::rtl_letter(c));
        blank &= c.is_whitespace();
    }
    let next = || {
        let font = buffer.cached_font.as_deref()?;
        let string = behind.iter().find_map(|element| match element {
            TextElement::String(string) if !string.is_empty() => Some(string),
            _ => None,
        })?;
        let (code, bytes) = TextCharIter::new(string, Some(font)).next()?;
        font.glyph_text(u32::from(code), bytes)?.chars().next()
    };
    letters > 1 || blank && way > 0.3 * em && next().is_some_and(crate::text::bidi::rtl_letter)
}

/// The direction in which a run is painted. Mirrored text along the axes of
/// the page keeps the sign of the two matrices in the other order.
fn run_rotation(text: &Matrix, ctm: &Matrix) -> f32 {
    let layout = snap_run_rotation(&ctm.multiply(text));
    if ctm.b == 0. && ctm.c == 0. && ctm.a == ctm.d {
        return layout;
    }
    let combined = text.multiply(ctm);
    let painted = snap_run_rotation(&combined);
    if !run_is_mirrored(&combined)
        || crate::layout::is_slanted(painted)
        || crate::layout::is_slanted(layout)
    {
        painted
    } else {
        layout
    }
}

/// Modified by DocTwill: the text matrix as the glyphs see it. The matrix of a bitmap font can turn them
/// over (ISO 32000-1, 9.6.5), and a text matrix that turns them back mirrors nothing. Distiller writes the
/// fonts of TeX like that.
fn glyph_matrix(state: &GraphicsState) -> Matrix {
    let mut matrix = state.text_matrix;
    if state
        .font
        .as_ref()
        .is_some_and(|font| font.turns_over && font.font_matrix_a.abs() >= 0.01)
    {
        (matrix.c, matrix.d) = (-matrix.c, -matrix.d);
    }
    matrix
}

/// Snap a run's display rotation (from the composed `T_m × CTM` rotation block,
/// `θ = atan2(b, a)`) to the nearest of `0 / 90 / 180 / -90` when it is within
/// `SNAP_TOL_DEG` of one, and treat everything within tolerance of `0` as exactly
/// horizontal (`0.0`). Mirrored text (negative matrix determinant) is reported as
/// its raw angle, not snapped, so it is never confused with a clean rotation.
fn snap_run_rotation(combined: &Matrix) -> f32 {
    const SNAP_TOL_DEG: f32 = 5.0;
    let (a, b, c, d) = (combined.a, combined.b, combined.c, combined.d);
    // Pure horizontal/180° fast path: b and c ~ 0 covers both 0° (a,d > 0)
    // and 180° (a,d < 0) — sin(0°) and sin(180°) are both 0, so the
    // off-diagonal terms alone can't tell them apart. Check the sign of
    // `a` (cos(0°)=1, cos(180°)=-1) to disambiguate.
    if b.abs() < 1e-4 && c.abs() < 1e-4 {
        return if a < 0.0 { 180.0 } else { 0.0 };
    }
    let mut deg = b.atan2(a).to_degrees();
    // Normalise to (-180, 180].
    while deg > 180.0 {
        deg -= 360.0;
    }
    while deg <= -180.0 {
        deg += 360.0;
    }
    // Mirror (det < 0): leave the raw angle; the reading-order path treats any
    // non-zero rotation as a separate block regardless, and snapping a mirror to
    // a quadrant would misrepresent it.
    let det = a * d - b * c;
    if det < 0.0 {
        return if deg.abs() < SNAP_TOL_DEG { 0.0 } else { deg };
    }
    for &q in &[0.0_f32, 90.0, 180.0, -90.0] {
        if (deg - q).abs() <= SNAP_TOL_DEG {
            return q;
        }
    }
    deg
}

/// Negative determinant of the composed text rendering matrix: the run is
/// mirrored, so `rotation_degrees` alone cannot describe its frame (a mirrored
/// 90° run and a clean 90° run carry the same angle but opposite across-axes).
fn run_is_mirrored(combined: &Matrix) -> bool {
    combined.a * combined.d - combined.b * combined.c < 0.0
}

/// True when a negative `Tw` (ISO 32000-1 §9.3.3) collapses ASCII 0x20's
/// rendered advance to a tiny intra-word kerning adjustment (`< 0.08 em` and
/// `< 35%` of the font's nominal space width), as emitted by Adobe Distiller /
/// Ghostscript / Troff (`-1.98 Tw (pi l) Tj`). Such bytes advance the pen as
/// kerning rather than separating words.
fn is_collapsed_tw_space(
    word_space_scaled: f32,
    space_glyph_adv: f32,
    net_space_adv: f32,
    font_size_scaled: f32,
) -> bool {
    word_space_scaled < 0.0
        && space_glyph_adv > 0.0
        && font_size_scaled > 0.0
        && net_space_adv > -0.20 * font_size_scaled
        && net_space_adv < (0.08 * font_size_scaled).min(space_glyph_adv * 0.35)
}

/// Letters with an outline of so much of their size, or more, are bold.
const OUTLINE: f32 = 0.02;

/// The weight of the letters that are painted now: that of their font, or bold if they have an outline in
/// their own colour. So programs make letters bold for which there is no bold font, as for most Chinese,
/// Japanese and Thai ones. Office takes 1/35 of the size for the outline, LibreOffice 1/30.
fn weight_of(state: &crate::content::graphics_state::GraphicsState, size: f32) -> FontWeight {
    let outlined = || {
        let (fill, line) = (state.fill_color_rgb, state.stroke_color_rgb);
        let alike = |a: f32, b: f32| (a - b).abs() < 0.02;
        let ctm = &state.ctm;
        let scale = (ctm.a * ctm.d - ctm.b * ctm.c).abs().sqrt();
        matches!(state.render_mode, 2 | 6)
            && state.stroke_alpha != 0.0
            && alike(fill.0, line.0)
            && alike(fill.1, line.1)
            && alike(fill.2, line.2)
            && state.line_width * scale > OUTLINE * size
    };
    if state.font.as_ref().is_some_and(|font| font.is_bold()) {
        FontWeight::Bold
    } else if outlined() {
        FontWeight::OUTLINED
    } else {
        FontWeight::Normal
    }
}

impl TjBuffer {
    /// The run's width in text space, up to the end of its last glyph. A `Tm`
    /// inside the run leaves `accumulated_width` in the units its matrix maps
    /// into and may note a word space that no string has followed yet: under
    /// `/F 1 Tf` and a matrix of scale 10 the run came out ten times too wide,
    /// and the letter of another font behind it seemed to step back a line.
    ///
    /// The invisible text layer of a scan keeps the width as it was counted.
    /// There each word has a matrix of its own, and the steps that put such a
    /// page in order do not yet stand its true widths: a third column, a run
    /// over the gutter and wide word gaps then mix the lines of its columns.
    fn text_width(&self) -> f32 {
        if self.is_invisible {
            return self.accumulated_width;
        }
        self.accumulated_width + self.pen_offset - self.moved
    }

    /// A glyph follows a move of the pen. Between two Chinese or Japanese
    /// characters no blank is written for it, so the room belongs to the first
    /// of them, as after a number in an array: the widths add up to the run.
    fn close_move(&mut self) {
        let room = std::mem::take(&mut self.moved);
        if room > 0.0 && self.unicode.ends_with(ideographs::ideographic) {
            if let Some(width) = self.char_widths.last_mut() {
                *width += room;
            }
        }
    }

    /// Modified by DocTwill: note where the last letter ends, and how wide the blanks
    /// behind it are, when the text from `at` on has been painted. Letters that are set
    /// wide apart end before the pen does, and nothing is told there.
    fn note_letter_end(&mut self, (at, index): (usize, usize), spacing: f32) {
        if spacing.abs() > 0.1 * self.font_size.abs() {
            self.letter_end.1 = 0.0;
            return;
        }
        let shown = self.unicode.get(at..).unwrap_or_default();
        let letters = shown.trim_end_matches(' ').len();
        let count = shown.len() - letters;
        let blanks = self.char_widths.iter().rev().take(count).sum::<f32>();
        if letters > 0 {
            let (shown, widths) = (&shown[..letters], self.char_widths.get(index..));
            let widths = widths.unwrap_or_default();
            let widths = &widths[..widths.len().saturating_sub(count)];
            self.ends_joined = ends_joined(shown, || shown.chars().count(), widths);
            self.letter_end = (self.accumulated_width + self.pen_offset - blanks, blanks);
        } else {
            self.letter_end.1 += blanks;
        }
    }

    /// Modified by DocTwill: take the blanks off the end of the run if the pen, `way` from
    /// here, comes back to where the last letter ends. They are painted over that letter,
    /// as some programs do beside joined letters, and the next letter touches it.
    fn drop_covered_blanks(&mut self, way: f32, folded: bool) -> bool {
        let (end, blanks) = self.letter_end;
        let em = (self.font_size * self.horizontal_scaling / 100.0).abs();
        let pen = self.accumulated_width + self.pen_offset + way;
        if blanks <= 0.1 * em || !touches((pen - end) / em, self.ends_joined) {
            return false;
        }
        let tail = self.unicode.bytes().rev().take(MOST_BLANKS);
        let count = tail.take_while(|b| *b == b' ').count();
        let letters = self.unicode.len() - count;
        let backwards = |c| crate::text::rtl_detector::is_rtl_text(c as u32);
        if count == 0
            || count == MOST_BLANKS
            || letters == 0
            || count >= self.char_widths.len()
            || self.wmode != 0
            || matches!(self.render_mode, 3 | 7)
        {
            return false;
        }
        // Each letter is looked at once.
        let new = self.unicode.get(self.forwards..letters);
        if new.is_none_or(|new| new.contains(backwards)) {
            self.forwards = usize::MAX;
            return false;
        }
        self.forwards = letters;
        self.unicode.truncate(letters);
        let widths = self.char_widths.split_off(self.char_widths.len() - count);
        if let Some(last) = self.char_widths.last_mut().filter(|_| folded) {
            // The moves of an array belong to the glyph before them.
            *last += widths.iter().sum::<f32>();
        }
        self.letter_end.1 = 0.0;
        true
    }

    /// The character spacing behind the last glyph of the run in user space.
    /// None where it is narrower than the slack that a script has beside its
    /// letter, which is so in nearly every run, and where the letters stand so
    /// far apart that they are no word.
    fn spacing_after(&self) -> Option<f32> {
        let spacing = self.char_space * self.horizontal_scaling / 100.0 * self.user_h_scale;
        let wide = self.effective_font_size * SCRIPT_TOUCH..=self.effective_font_size * 0.75;
        (self.wmode == 0 && wide.contains(&spacing)).then_some(spacing)
    }

    /// Create a new empty buffer with current state.
    fn new(state: &crate::content::graphics_state::GraphicsState, mcid: Option<u32>) -> Self {
        let cached_font = state.font.clone();
        // Pre-compute effective font size: CTM × text_matrix scaling × font_size
        let combined = state.ctm.multiply(&state.text_matrix);
        let effective_font_size =
            state.font_size * (combined.d * combined.d + combined.b * combined.b).sqrt();
        // Pre-compute horizontal scale for converting text-space widths to user
        // space per ISO 32000-1 §9.4.4 (`T_rm = T_m × CTM`, mapping `(1, 0)` to
        // `(rm.a, rm.b)`). Using `hypot(a, c)` conflated synthetic oblique shear
        // (`c`) with horizontal advance, inflating widths by ~3% per character.
        let rm = state.text_matrix.multiply(&state.ctm);
        let user_h_scale = rm.a.hypot(rm.b);
        let font_weight = weight_of(state, effective_font_size);
        let is_italic = cached_font.as_ref().map(|f| f.is_italic()).unwrap_or(false);
        // Invisible text (Tr 3, ISO 32000-1 §9.3.6) is never real visible
        // monospace content — it's an OCR text-sandwich layer sitting under
        // a scanned page image, or deliberately hidden text. Such layers
        // commonly use a synthetic font (conventionally named
        // "GlyphLessFont" by ocrmypdf/Tesseract and similar tools) whose
        // FontDescriptor sets the FixedPitch flag purely for positioning
        // simplicity — the glyphs are never rendered, so "monospace" has no
        // visual meaning to categorize by. Downstream markdown conversion
        // uses `is_monospace` to fence a line/paragraph as a code block; an
        // OCR'd scanned novel's dialogue tripping this on FixedPitch alone
        // fences narrative prose as code (#1024).
        let is_invisible_or_glyphless =
            state.render_mode == 3 || cached_font.as_ref().is_some_and(|f| f.named_glyphs().none);
        let is_monospace = !is_invisible_or_glyphless
            && cached_font.as_ref().is_some_and(|f| {
                f.flags.is_some_and(|flags| flags & 1 != 0) || f.named_glyphs().monospace
            });
        // Transform the writing axis in the same order as the origin
        // (§9.4.4). Reversing the factors makes sheared upright letters
        // appear diagonal when a page is turned by a quarter.
        let rotation_degrees = run_rotation(&glyph_matrix(state), &state.ctm);
        // Pre-compute user-space position: text_matrix origin → CTM transform
        let text_pos = state.text_matrix.transform_point(0.0, 0.0);
        let user_pos = state.ctm.transform_point(text_pos.x, text_pos.y);
        Self {
            unicode: String::new(),
            clusters: Vec::new(),
            origins: Vec::new(),
            keep_order: false,
            unturned: None,
            first_width: None,
            leftward: false,
            shaped: false,
            joining_forms: false,
            painted: Vec::new(),
            unnamed: None,
            replacement: false,
            start_matrix: state.text_matrix,
            font_name: state.font_name.clone(),
            fill_color_rgb: state.fill_color_rgb,
            font_size: state.font_size,
            char_space: state.char_space,
            word_space: state.word_space,
            horizontal_scaling: state.horizontal_scaling,
            mcid,
            accumulated_width: 0.0,
            cached_font,
            outlined: is_outlined(state, effective_font_size),
            effective_font_size,
            font_weight,
            is_italic,
            is_monospace,
            is_invisible: is_invisible_or_glyphless,
            char_widths: Vec::new(),
            user_pos_x: user_pos.x,
            user_pos_y: user_pos.y,
            user_h_scale,
            rotation_degrees,
            mirrored: run_is_mirrored(&state.ctm.multiply(&glyph_matrix(state))),
            wmode: state.text_wmode,
            text_rise: if state.font_size > 0.0 {
                state.text_rise / state.font_size
            } else {
                0.0
            },
            render_mode: state.render_mode,
            pending_space: None,
            moved: 0.0,
            pen_offset: 0.0,
            deferred_rtl_tj: false,
            last_shown: (0.0, 0),
            under_pen: None,
            letter_end: (0.0, 0.0),
            ends_joined: false,
            forwards: 0,
        }
    }

    /// The letter of the run that begins at `along`, the pen in text space, and
    /// the width of the run: its first letter or the first one of the last string.
    fn begins_at(&self, along: f32, font_size: f32) -> Option<(char, f32)> {
        // Bold by a second painting: the copy stands a hair beside the letter.
        let near = 0.05 * font_size;
        let end = self.accumulated_width + self.pen_offset - self.pending_space.unwrap_or(0.0);
        let at = |(place, at): (f32, usize)| {
            let letter = self.unicode.get(at..).and_then(|s| s.chars().next());
            letter.filter(|c| (along - place).abs() <= near && !c.is_whitespace())
        };
        let back = self.wmode == 0 && along < end - near;
        let letter = back
            .then(|| at(self.last_shown).or_else(|| at((0.0, 0))))
            .flatten();
        // The pen steps back to each next letter where text goes from right to left.
        let backwards = |c| crate::text::rtl_detector::is_rtl_text(c as u32);
        letter
            .filter(|_| !self.unicode.contains(backwards))
            .map(|letter| (letter, end))
    }

    /// Check if the buffer is empty.
    fn is_empty(&self) -> bool {
        self.unicode.is_empty()
    }

    /// Some writers show right-to-left text as it is read and move the pen back
    /// over each glyph (§9.4.3), so the last one stands at the left. Such a run
    /// gets the place and the widths that it has from left to right. A blank is
    /// often painted under the letter beside it, so blanks do not tell. Signs
    /// alone are taken as they stand on the page: their line tells how it is read.
    fn turn_left(&mut self) {
        let back = |from: usize, to: usize| {
            let moved: f32 = self.char_widths[from..to].iter().sum();
            moved < -0.1 * self.font_size.abs()
        };
        let ink = |c: char| !c.is_whitespace();
        let first = self.unicode.chars().position(ink);
        let last = self.unicode.chars().rev().position(ink);
        let last = last.and_then(|n| self.char_widths.len().checked_sub(n + 1));
        if !first.zip(last).is_some_and(|(a, b)| a < b && back(a, b))
            || self.wmode != 0
            || self.mirrored
            || self.replacement
            || self.render_mode == 3
            || self.user_h_scale <= 0.
            || !self.clusters.is_empty()
            || self.char_widths.len() != self.unicode.chars().count()
        {
            return;
        }
        self.leftward = self.unicode.chars().any(crate::text::bidi::rtl_letter);
        if !self.leftward {
            if self.unicode.chars().any(char::is_letter_or_digit) {
                return;
            }
            self.unicode = self.unicode.chars().rev().collect();
        }
        let first = self.first_width.unwrap_or(self.char_widths[0]).max(0.);
        let mut at = 0.;
        let mut left = 0f32;
        // Each glyph reaches as far as the one that was shown before it.
        let mut end = first;
        let mut widths: Vec<f32> = Vec::with_capacity(self.char_widths.len());
        for step in &self.char_widths {
            left = left.min(at);
            widths.push((end - at).max(0.));
            end = at;
            at += step;
        }
        widths.reverse();
        self.user_pos_x += left * self.user_h_scale;
        self.accumulated_width = first - left;
        (self.pen_offset, self.pending_space, self.moved) = (0., None, 0.);
        self.char_widths = widths;
    }

    /// Resolve one painted buffer before sorting destroys the order
    /// of the advances (§9.4.4). Widths were adjusted for TJ offsets.
    /// An OCR layer and an explicit replacement already supply text.
    ///
    /// Returns `(text, rtl_draw_logical, still_visual_reversed)` where
    /// `still_visual_reversed` is true when the buffer was painted inside a
    /// `/ReversedChars` marked-content sequence (ISO 32000-1 §14.8.2.3.2) and
    /// has not yet been reversed to logical order.
    fn take_text(
        &mut self,
        candidates: &mut HashMap<usize, bool>,
        proofs: &mut HashSet<usize>,
        sequence: usize,
        in_reversed_chars: bool,
    ) -> (String, bool, bool) {
        use crate::text::bidi::{
            attach_marks, logical_run, lone_word, presentation, rtl_letter, stands_still,
            visual_order,
        };
        let mut text = std::mem::take(&mut self.unicode);
        if self.outlined {
            text = text.chars().map(without_fill).collect();
        }
        if self.leftward {
            return (text, true, false);
        }
        // The tags tell a text for a picture of letters as they do for glyphs.
        let told = self
            .cached_font
            .as_ref()
            .is_some_and(|font| font.base_font == crate::TOLD_FONT);
        let replacement = self.replacement || told;
        let hidden = self.render_mode == 3 && !told;
        let mut numeric_or_mark = false;
        let mut letters = text.chars().filter(|&c| {
            if !crate::text::rtl_detector::is_rtl_text(c as u32) {
                return false;
            }
            numeric_or_mark = true;
            rtl_letter(c)
        });
        if letters.next().is_none() {
            // A number or punctuation from an RTL block alone is not
            // evidence for the new run pass. Retain the numeric path, but
            // never turn the letters of another script.
            let other = |c| unicode_bidi::bidi_class(c) == unicode_bidi::BidiClass::L;
            if numeric_or_mark && !text.contains(other) && self.accumulated_width > 0.0 && !hidden {
                return (
                    crate::text::bidi::reverse_rtl_keep_numbers(&text),
                    false,
                    false,
                );
            }
            return (text, false, in_reversed_chars);
        }
        let resolved = letters.next().is_some();
        // A composite font paints shaped glyphs in visual order when its
        // codes alternate with the joining context of each letter. A simple
        // run takes part in the decision for its face on the page.
        let painted = std::mem::take(&mut self.painted);
        if !self.shaped && Self::joined_codes(painted.windows(3).map(|t| [t[0], t[1], t[2]]), 2) {
            if self.origins.is_empty() && self.clusters.is_empty() {
                self.joining_forms = true;
            } else {
                self.shaped = true;
            }
        }
        let plain = self.clusters.is_empty() && crate::text::bidi::plain_hebrew(&text);
        // One joined form and blanks show their order by their places alone.
        if (!resolved && !plain && !self.shaped)
            || hidden
            || self.wmode != 0
            || self.mirrored
            || replacement
        {
            // Inside `/ReversedChars BMC ... EMC` (§14.8.2.3.2), Chrome/Skia
            // emits per-glyph `/Span<</ActualText ...>>` (including 2-char
            // logical Lam-Alef ligatures like `لأ`) in visual LTR order. Keep
            // a multi-char ligature cluster indivisible (`rtl_draw_logical = true`)
            // without setting `keep_order = true`, which would lock the entire
            // enclosing `/ReversedChars` line backwards.
            if in_reversed_chars
                && !hidden
                && self.wmode == 0
                && !self.mirrored
                && (!resolved || replacement)
            {
                self.keep_order = false;
                return (text, resolved, true);
            }
            if !self.mirrored && self.wmode == 0 && !hidden {
                if replacement {
                    // The file says what these glyphs mean, often a lam-alef alone. That
                    // is in reading order, and stands as one word at the place of the glyphs.
                    self.unturned = Painted::of(&text, std::slice::from_ref(&(0..text.len())));
                    return (text, resolved, false);
                }
                if !resolved {
                    // One letter has no order, but the signs beside it have one.
                    self.unturned = Painted::of(&text, &self.clusters);
                }
            }
            self.keep_order = resolved;
            return (text, resolved, false);
        }

        // With unshaped Arabic at increasing x the file may have supplied
        // the original logical text. Without evidence of contextual
        // shaping do not infer its direction from the advance alone —
        // unless `/ReversedChars` explicitly declares visual LTR order.
        let needs_position = !self.shaped
            && !text.chars().any(presentation)
            && text
                .chars()
                .any(|c| crate::text::rtl_detector::is_arabic_letter(c as u32));
        let composite = self
            .cached_font
            .as_ref()
            .is_some_and(|font| font.subtype == "Type0");
        let mut x = self.user_pos_x;
        let mut widths = self.char_widths.iter();
        let mut clusters = self.clusters.iter().peekable();
        let mut positions = Vec::new();
        let mut origins = self.origins.iter().peekable();
        let mut previous_letter = false;
        // A run without its own evidence waits for the page. Its marks advance
        // by nothing; its letters must still advance one after the other.
        let mut deferred = false;
        for (i, c) in text.char_indices() {
            let explicit = origins.next_if(|&&(at, _)| at == i);
            if let Some(&(_, along)) = explicit {
                x = self.user_pos_x + along * self.user_h_scale;
            }
            while clusters.peek().is_some_and(|r| r.end <= i) {
                clusters.next();
            }
            let inside = clusters.peek().is_some_and(|r| r.start < i && i < r.end);
            if !inside {
                if needs_position && rtl_letter(c) {
                    deferred |= previous_letter && explicit.is_none();
                    previous_letter = true;
                }
                positions.push((c, x));
            }
            if !inside || !composite {
                let Some(w) = widths.next() else {
                    self.keep_order = resolved;
                    return (text, resolved, false);
                };
                x += w * self.user_h_scale;
            }
        }
        if deferred {
            if in_reversed_chars {
                self.keep_order = false;
                return (text, false, true);
            }
            if widths.as_slice().is_empty()
                && (visual_order(&positions)
                    || stands_still(&positions, self.effective_font_size.abs()))
            {
                candidates.insert(sequence, self.joining_forms);
                let (grouped, words) = attach_marks(&text, &positions, &self.clusters);
                self.unturned = (grouped != text || !words.is_empty()).then(|| {
                    let text = grouped;
                    Box::new(Painted { text, words })
                });
            }
            self.keep_order = resolved;
            return (text, resolved, false);
        }
        if plain
            && positions.len() >= 2
            && positions.windows(2).all(|w| w[0].1 < w[1].1)
            && widths.as_slice().is_empty()
        {
            // It is in reading order now, and no later pass may turn it again.
            // One that tells by the measured glyphs cannot match a string whose
            // last blank is taken back under a letter, and turned it back.
            self.unturned = Painted::of(&text, &[]);
            return (text.chars().rev().collect(), true, false);
        }
        if widths.next().is_none() && (visual_order(&positions) || lone_word(&positions)) {
            // Shaped Arabic in visual order also decides for the other runs
            // of its face and size on the page.
            if !needs_position
                && visual_order(&positions)
                && text
                    .chars()
                    .any(|c| crate::text::rtl_detector::is_arabic_letter(c as u32))
            {
                proofs.insert(sequence);
            }
            if positions.iter().any(|&(c, _)| crate::text::bidi::mark(c)) {
                let (grouped, clusters) = attach_marks(&text, &positions, &self.clusters);
                self.unturned = Painted::of(&grouped, &clusters);
                return (logical_run(&grouped, &clusters), true, false);
            }
            self.unturned = Painted::of(&text, &self.clusters);
            return (logical_run(&text, &self.clusters), true, false);
        }
        (text, resolved, in_reversed_chars && !resolved)
    }

    fn append_replacement(&mut self, text: &str) {
        (self.pending_space, self.moved) = (None, 0.);
        self.replacement = true;
        self.unicode.push_str(text);
    }

    fn record_destination(
        text: &str,
        clusters: &mut Vec<std::ops::Range<usize>>,
        shaped: &mut bool,
        start: usize,
    ) {
        let value = &text[start..];
        if value.chars().nth(1).is_none() {
            return;
        }
        clusters.push(start..text.len());
        // A lam-alef may be a single glyph in a simple or a CID font.
        *shaped |= value
            .chars()
            .filter(|c| crate::text::rtl_detector::is_arabic_letter(*c as u32))
            .nth(1)
            .is_some();
    }

    /// Whether two codes of a simple font for one letter can only be two of its
    /// joined forms. Codes that the file names itself can also be two styles of
    /// one glyph, such as `uni064A` and `uni064A.bold`.
    fn codes_tell_forms(font: &FontInfo) -> bool {
        font.subtype != "Type0" && font.to_unicode.is_some() && font.diff_glyph_names.is_empty()
    }

    /// In visual order a dual-joining letter between two Arabic letters
    /// connects on its right only if the next glyph joins to its left.
    /// Look for two source codes that distinguish those contexts within the
    /// words of one show. Aliases in different fonts, sizes or styles do not
    /// count.
    fn joining_forms(words: &[&[u8]], table: &[char; 256]) -> bool {
        let coded = |b: u8| (u32::from(b), table[b as usize]);
        Self::joined_codes(
            words
                .iter()
                .flat_map(|word| word.windows(3))
                .map(|t| [coded(t[0]), coded(t[1]), coded(t[2])]),
            1,
        )
    }

    /// The same test over painted (code, letter) triples, also for fonts
    /// whose codes are wider than a byte. A face whose text map gives only
    /// base letters still shows its shaping in the codes it paints. Each form
    /// must occur `seen` times: a writer that gives every painted glyph a code
    /// of its own repeats no code, and the test then proves nothing.
    fn joined_codes(triples: impl Iterator<Item = [(u32, char); 3]>, seen: usize) -> bool {
        use crate::text::rtl_detector::{is_arabic_letter, is_right_joining_arabic};
        let joins = |c: char| c != 'ء' && is_arabic_letter(c as u32);
        let dual = |c: char| joins(c) && !is_right_joining_arabic(c as u32);
        let mut forms: HashMap<char, [Option<(u32, usize)>; 2]> = HashMap::new();
        for [(_, left), (code, letter), (_, right)] in triples {
            if dual(letter) && joins(left) && joins(right) {
                let pair = forms.entry(letter).or_insert([None, None]);
                match &mut pair[usize::from(dual(right))] {
                    slot @ None => *slot = Some((code, 1)),
                    Some((known, _)) if *known != code => return false,
                    Some((_, count)) => *count += 1,
                }
            }
        }
        forms.values().any(
            |p| matches!(p, [Some((a, m)), Some((b, n))] if a != b && *m >= seen && *n >= seen),
        )
    }

    // Tj and TJ both advance by the source bytes. Distribute that advance
    // over the decoded characters (ISO 32000-1 §9.4.4), never UTF-8 bytes.
    fn append_simple(
        &mut self,
        font: &FontInfo,
        bytes: &[u8],
        scale: (f32, f32),
        spacing: f32,
        word: f32,
    ) -> f32 {
        let widths = font.get_byte_to_width_table();
        let advance = |b: u8| {
            widths[b as usize] * scale.0 * scale.1 + spacing + if b == 32 { word } else { 0. }
        };
        if let Some(decoded) = simple_utf8(font, bytes) {
            let width = bytes.iter().map(|&b| advance(b)).sum::<f32>();
            let n = decoded.chars().count();
            self.unicode.push_str(decoded);
            self.char_widths
                .extend(std::iter::repeat_n(width / n as f32, n));
            return width;
        }
        if let Some((decoded, lens, _)) = simple_legacy_cjk(font, bytes) {
            let width = bytes.iter().map(|&b| advance(b)).sum::<f32>();
            let n = decoded.chars().count();
            self.unicode.push_str(&decoded);
            if lens.len() == n {
                let mut pos = 0;
                for len in lens {
                    let w: f32 = bytes[pos..pos + len].iter().map(|&b| advance(b)).sum();
                    self.char_widths.push(w);
                    pos += len;
                }
            } else {
                self.char_widths
                    .extend(std::iter::repeat_n(width / n as f32, n));
            }
            return width;
        }
        let table = font.get_byte_to_char_table();
        let space_glyph_adv = widths[32] * scale.0 * scale.1;
        let space_is_kern = is_collapsed_tw_space(
            word,
            space_glyph_adv,
            space_glyph_adv + spacing + word,
            self.font_size * scale.1.abs(),
        ) && (table[32] == ' '
            || (table[32] == '\0' && font.char_to_unicode(32).as_deref() == Some(" ")));
        let mut total = 0.;
        let mut leading_kern = 0.0f32;
        let start_of_show = self.unicode.len();
        for &byte in bytes {
            let width = advance(byte);
            total += width;
            if byte == 32 && space_is_kern {
                if let Some(last_w) = self.char_widths.last_mut() {
                    *last_w = (*last_w + width).max(0.0);
                } else {
                    leading_kern += width;
                }
                continue;
            }
            let start = self.unicode.len();
            if append_byte(&mut self.unicode, font, byte, table) {
                self.unnamed = Some(byte.into());
            }
            let n = self.unicode[start..].chars().count();
            if n > 1 {
                Self::record_destination(
                    &self.unicode,
                    &mut self.clusters,
                    &mut self.shaped,
                    start,
                );
            }
            if n > 0 {
                let eff_w = if leading_kern != 0.0 {
                    let w = (width + leading_kern).max(0.0);
                    leading_kern = 0.0;
                    w
                } else {
                    width
                };
                self.char_widths
                    .extend(std::iter::repeat_n(eff_w / n as f32, n));
            }
        }
        if !self.joining_forms
            && Self::codes_tell_forms(font)
            && !self.unicode[start_of_show..].is_ascii()
        {
            self.joining_forms = Self::joining_forms(&[bytes], table);
        }
        total
    }

    /// Append a text string to the buffer.
    fn append(&mut self, bytes: &[u8]) -> Result<()> {
        // PDF spec Section 7.3.4.2: implementation limit of 32,767 bytes per string.
        // Malformed PDFs may exceed this, causing text blowup.
        let bytes = if bytes.len() > 32_767 {
            &bytes[..32_767]
        } else {
            bytes
        };

        let font = self.cached_font.as_deref();

        // Fast path: OneByte fonts push chars directly into buffer via lookup table.
        // Avoids String allocation in decode_text_to_unicode (2 allocations per call).
        if let Some(font) = font {
            if font.subtype != "Type0" {
                if let Some(decoded) = simple_utf8(font, bytes) {
                    self.unicode.push_str(decoded);
                    return Ok(());
                }
                if let Some((decoded, _, _)) = simple_legacy_cjk(font, bytes) {
                    self.unicode.push_str(&decoded);
                    return Ok(());
                }
                let table = font.get_byte_to_char_table();
                for &byte in bytes {
                    let start = self.unicode.len();
                    if append_byte(&mut self.unicode, font, byte, table) {
                        self.unnamed = Some(byte.into());
                    }
                    Self::record_destination(
                        &self.unicode,
                        &mut self.clusters,
                        &mut self.shaped,
                        start,
                    );
                }
                return Ok(());
            }
            crate::fonts::unicode_decode::decode_cid_glyphs(bytes, font, |code, width, value| {
                let arabic = matches!(value.as_bytes().first(), Some(0xd8..=0xdb));
                if !self.shaped && arabic {
                    self.shaped = font.is_contextual_form(code, width);
                }
                if !self.shaped && (arabic || !self.painted.is_empty()) {
                    let mut chars = value.chars();
                    self.painted.push(match (chars.next(), chars.next()) {
                        (Some(c), None) => (code, c),
                        _ => (code, ' '),
                    });
                }

                if value == "\u{fffd}" {
                    self.unnamed = Some(code);
                }
                let start = self.unicode.len();
                self.unicode.extend(
                    value
                        .chars()
                        .filter(|&c| c >= ' ' || matches!(c, '\t' | '\n' | '\r')),
                );
                Self::record_destination(
                    &self.unicode,
                    &mut self.clusters,
                    &mut self.shaped,
                    start,
                );
            });
        } else {
            self.unicode.push_str(&decode_text_to_unicode(bytes, None));
        }

        Ok(())
    }
}

/// Artifact type classification per PDF Spec Section 14.8.2.2
///
/// Artifacts are content that is not part of the document's logical structure,
/// such as headers, footers, page numbers, and decorative elements.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum ArtifactType {
    /// Pagination artifacts (headers, footers, page numbers)
    Pagination(PaginationSubtype),
    /// Layout artifacts (ruled lines, backgrounds, borders)
    Layout,
    /// Page artifacts (full-page backgrounds, watermarks)
    Page,
    /// Background graphics or decorations
    Background,
}

/// Pagination artifact subtypes per PDF Spec Section 14.8.2.2.1
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum PaginationSubtype {
    /// Page header content
    Header,
    /// Page footer content
    Footer,
    /// Watermark overlay
    Watermark,
    /// Page number
    PageNumber,
    /// Other pagination element
    Other,
    /// Modified by DocTwill: a line that the library takes for a page number
    /// or a running line by its shape and its place on other pages, where the
    /// file tags nothing. A reader can tell it from the file's own tags.
    Guessed,
}

/// Scripts that part their words with spaces: not Thai, Lao, Myanmar, Khmer,
/// Han, Kana or the full-width forms.
pub(crate) fn spaced_script(c: char) -> bool {
    !matches!(
        c,
        '\u{e00}'..='\u{eff}'
            | '\u{1000}'..='\u{109f}'
            | '\u{1780}'..='\u{17ff}'
            | '\u{2e80}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{ff00}'..='\u{ffef}'
            | '\u{20000}'..='\u{3ffff}'
    )
}

/// Whether the pen goes out of its way for a vowel sign at the start of `rest`:
/// the moves before and behind the sign count together, and are no word space.
fn moves_for_mark(rest: &[TextElement], font: Option<&FontInfo>, space: f32) -> bool {
    let [TextElement::Offset(there), TextElement::String(sign), TextElement::Offset(back), ..] =
        rest
    else {
        return false;
    };
    // A sign is one glyph, of at most two letters and four bytes.
    there + back >= space
        && sign.len() <= 4
        && font.is_some()
        && rtl_line::only_marks(&decode_text_to_unicode(sign, font))
}

/// The bound beyond which a move of a TJ array parts words, when the array
/// spaces its letters by moves (ISO 32000-1, 9.4.3). A heading set with
/// tracking may write its letters one by one, a fifth of an em apart, and
/// part its words further, by a space glyph or a wider move. When moves of
/// one size stand at most places between two glyphs of the array, between
/// letters, and every word stands clearly further apart, these moves are
/// letter spacing, however wide: two groups of gaps in one line, and the
/// smaller one is spacing of letters. Without both groups the usual
/// threshold stays: single letters one move apart may be words; a drawn
/// space narrower than the moves, as inside the cells of a row, parts no
/// tracked words; rows of signs, such as leaders, bars or the cells of a
/// font table, are no words to join; letters whose starts, middles or ends
/// stand at one pitch while their moves differ, as the widths of their glyphs
/// do, are cells of a table, since letter spacing adds one amount to every
/// advance (ISO 32000-1, 9.3.2) and leaves the moves alike; two digits apart
/// are joined only where blanks are drawn, as far apart as letters are,
/// since two numbers must stay two; and letters of scripts that part no
/// words with spaces, such as Han, Kana or Thai, stand apart for their cells,
/// not as words. An array can hold one word alone. Its moves are letter
/// spacing if they are alike and clearly less than a blank of the font. Codes
/// are cut and read as the font says (ISO 32000-1, 9.4.3 and 9.10).
fn letter_spacing(array: &[TextElement], font: Option<&FontInfo>) -> Option<f32> {
    #[derive(Clone, Copy, PartialEq)]
    enum Glyph {
        Letter,
        Digit,
        Sign,
    }
    let leftward = array
        .iter()
        .filter(|e| matches!(e, TextElement::Offset(o) if *o < 0.0))
        .count();
    if leftward < 3 {
        return None;
    }
    // Moves to the right between two letters, in thousandths of an em, with
    // the widths of the letters before and after each.
    let mut moves: Vec<f32> = Vec::new();
    let mut pairs: Vec<(f32, f32, f32)> = Vec::new();
    let mut advance = 0.0f32;
    // Moves to the right beside a sign, and between two digits.
    let mut signs: Vec<f32> = Vec::new();
    let mut digits: Vec<f32> = Vec::new();
    // Places between two glyphs that are no spaces.
    let mut places = 0usize;
    // Gaps across drawn spaces: their advance and the moves around them.
    let mut spaces: Vec<f32> = Vec::new();
    let mut first = None;
    let mut varied = false;
    let mut before: Option<Glyph> = None;
    let mut gap = 0.0f32;
    let mut spaced = false;
    let mut pending = 0.0f32;
    for element in array {
        match element {
            TextElement::String(s) => {
                for (code, bytes) in TextCharIter::new(s, font) {
                    gap -= pending;
                    pending = 0.0;
                    // An unassigned slot advances the pen but provides
                    // no letter to measure tracking between words.
                    let text = font.and_then(|f| f.glyph_text(u32::from(code), bytes));
                    let text = text.as_deref().unwrap_or_default();
                    if !text.is_empty() && text.chars().all(char::is_whitespace) {
                        gap += font.map_or(0.0, |f| f.width_for_code(code, bytes));
                        spaced = true;
                        continue;
                    }
                    varied |= *first.get_or_insert(code) != code;
                    let glyph = if text.is_empty()
                        || !text
                            .chars()
                            .all(|c| c.is_alphanumeric() && spaced_script(c))
                    {
                        Glyph::Sign
                    } else if text.chars().all(char::is_numeric) {
                        Glyph::Digit
                    } else {
                        Glyph::Letter
                    };
                    let width = font.map_or(0.0, |f| f.width_for_code(code, bytes));
                    if let Some(prev) = before {
                        if spaced {
                            spaces.push(gap);
                        } else {
                            places += 1;
                            if gap > 0.0 {
                                match (prev, glyph) {
                                    (Glyph::Digit, Glyph::Digit) => digits.push(gap),
                                    (Glyph::Sign, _) | (_, Glyph::Sign) => signs.push(gap),
                                    _ => {
                                        moves.push(gap);
                                        pairs.push((gap, advance, width));
                                    }
                                }
                            }
                        }
                    }
                    before = Some(glyph);
                    advance = width;
                    gap = 0.0;
                    spaced = false;
                }
            }
            TextElement::Offset(o) => pending += *o,
        }
    }
    if spaces.is_empty() {
        if !digits.is_empty() {
            return None;
        }
        // One word alone with even tracking narrower than a blank of
        // the font. Words of one letter each would stand further apart.
        let open = || moves.iter().chain(&signs).copied();
        let (least, most) = (
            open().fold(f32::INFINITY, f32::min),
            open().fold(0.0, f32::max),
        );
        let alike = most < 1.5 * least && 4 * open().count() >= 3 * places;
        // Evenly spaced copies of one glyph can be a row of marks.
        // Without another glyph or a word gap there is no evidence
        // to override the ordinary separation between them.
        if varied && moves.len() >= 3 && alike {
            let bound = 0.75 * font.map_or(250.0, FontInfo::get_space_glyph_width);
            if most < bound {
                return Some(-bound);
            }
        }
    }
    // A number and its separators may share the tracking that the
    // letters establish. A wider gap inside a number remains ambiguous.
    let number = if digits.is_empty() {
        0
    } else {
        digits.len() + signs.len()
    };
    let found = tracking_threshold(&moves, &pairs, &spaces, places - number)?;
    if number > 0
        && !digits
            .iter()
            .chain(&signs)
            .all(|gap| tracked_move(*gap, found))
    {
        return None;
    }
    // TJ subtracts its offsets from the pen position.
    Some(-found)
}

// The threshold is 1.75 times the usual advance added to each letter.
// Keep the tolerance small enough to distinguish a row of separate cells.
fn tracked_move(gap: f32, limit: f32) -> bool {
    (1.75 * gap - limit).abs() < 0.15 * limit
}

/// A line written by positioning each letter has the same two gap
/// populations as a TJ array. Work in points or in thousandths of an em
/// throughout. Only ratios of distances within the line enter the test.
fn tracking_threshold(
    moves: &[f32],
    pairs: &[(f32, f32, f32)],
    spaces: &[f32],
    places: usize,
) -> Option<f32> {
    if moves.len() < 3
        || !moves
            .iter()
            .chain(spaces)
            .chain(pairs.iter().flat_map(|p| [&p.1, &p.2]))
            .all(|m| m.is_finite())
    {
        return None;
    }
    let mut sorted = moves.to_vec();
    sorted.sort_by(f32::total_cmp);
    let usual = sorted[sorted.len() / 2];
    let letters = moves.iter().filter(|m| **m <= 1.5 * usual).count();
    // How far the moves between letters, and the distances of their starts,
    // middles and ends, stray from their middle value: letters at one pitch
    // whose moves stray more are cells.
    let stray = |values: Vec<f32>| {
        let mut values = values;
        values.sort_by(f32::total_cmp);
        let middle = values[values.len() / 2];
        let mut off: Vec<f32> = values.iter().map(|v| (v - middle).abs()).collect();
        off.sort_by(f32::total_cmp);
        off[off.len() / 2]
    };
    let inner: Vec<(f32, f32, f32)> = pairs
        .iter()
        .copied()
        .filter(|p| p.0 <= 1.5 * usual)
        .collect();
    if !inner.is_empty() {
        let gaps = stray(inner.iter().map(|p| p.0).collect());
        let starts = stray(inner.iter().map(|p| p.1 + p.0).collect());
        let middles = stray(inner.iter().map(|p| p.0 + (p.1 + p.2) * 0.5).collect());
        let ends = stray(inner.iter().map(|p| p.0 + p.2).collect());
        // Many letters of a font share one width, so equal moves stray by
        // rounding alone.
        if starts.min(middles).min(ends) < gaps - 0.01 * usual {
            return None;
        }
    }
    let words = moves.iter().filter(|m| **m >= 2.0 * usual).count();
    // A move between the two groups leaves the line undecided.
    let clear = letters + words == moves.len();
    let parted = spaces.iter().all(|g| *g >= 2.0 * usual) && (words > 0 || !spaces.is_empty());
    (clear && parted && letters >= 3 && 4 * letters >= 3 * places).then_some(1.75 * usual)
}

/// Td moves from the *line* matrix (§9.4.2). Subtract each glyph's
/// own advance (§9.4.4) to get the residual move, as for TJ.
/// Independent positions also set labels and columns, and a gap without
/// a drawn space may part two cells. Without one the gaps have to be
/// those of letter spacing, see [`spaced_by_gaps`].
fn positioned_tracking(line: &[TextSpan]) -> Option<f32> {
    let first = line.first()?;
    if first.text.chars().nth(1).is_some() || line.len() < 4 {
        return None;
    }
    let mut moves = Vec::new();
    let mut pairs = Vec::new();
    let mut spaces = Vec::new();
    let mut places = 0;
    let mut numbers = Vec::new();
    let mut previous: Option<&TextSpan> = None;
    let mut space = false;
    for s in line {
        if s.wmode != 0
            || s.rotation_degrees != 0.
            || s.mirrored
            || s.text_rise != 0.
            || s.offset_semantic
            || s.split_boundary_before
            || s.bbox.y != first.bbox.y
            || s.mcid_scope != first.mcid_scope
            || s.mcid != first.mcid
            || s.font_size != first.font_size
            || s.font_name != first.font_name
            || s.font_weight != first.font_weight
            || s.is_italic != first.is_italic
        {
            return None;
        }
        if s.text == " " {
            space = true;
            continue;
        }
        let part = |c: char| {
            let sign =
                c.is_ascii_punctuation() || matches!(c, '\u{2010}'..='\u{2026}' | '©' | '®' | '·');
            (c.is_alphanumeric() || sign)
                && spaced_script(c)
                && !crate::text::rtl_detector::is_rtl_text(c as u32)
        };
        if s.text.is_empty() || !s.text.chars().all(part) {
            return None;
        }
        // Digits, signs and two letters that kerning keeps together stand in a
        // tracked line as well, but prove nothing.
        let letter = |s: &TextSpan| {
            let mut text = s.text.chars();
            text.next().is_some_and(char::is_alphabetic) && text.next().is_none()
        };
        places += s.text.chars().count() - 1;
        if let Some(p) = previous {
            let gap = s.bbox.x - (p.bbox.x + p.bbox.width);
            places += usize::from(!space);
            if space {
                spaces.push(gap);
            } else if gap <= 0. {
                return None;
            } else if letter(s) && letter(p) {
                moves.push(gap);
                pairs.push((gap, p.bbox.width, s.bbox.width));
            } else if [p, s].iter().all(|s| {
                s.text.len() == 1 && s.text.starts_with(|c: char| c.is_ascii_digit() || c == '-')
            }) {
                numbers.push(gap);
            }
        }
        previous = Some(s);
        space = false;
    }
    if spaces.is_empty() {
        // A wider gap between two runs of the same mark separates groups,
        // but adds no evidence that either group is a tracked word.
        if line.iter().all(|s| s.text == first.text) {
            return None;
        }
        places -= spaced_by_gaps(&moves, first.font_size)?;
    } else if !numbers.is_empty() {
        let limit = tracking_threshold(&moves, &pairs, &spaces, places - numbers.len())?;
        return numbers
            .iter()
            .all(|gap| tracked_move(*gap, limit))
            .then_some(limit);
    }
    tracking_threshold(&moves, &pairs, &spaces, places)
}

/// How many words of a line end, if only its gaps tell it: letter spacing adds
/// one amount to every advance, so the gaps inside the words are all alike, and
/// those between two words are wider by a blank. Cells and labels stand at
/// places of their own, and a narrow gap is kerning, which joins letters anyway.
fn spaced_by_gaps(moves: &[f32], size: f32) -> Option<usize> {
    let mut sorted = moves.to_vec();
    sorted.sort_by(f32::total_cmp);
    let usual = *sorted.get(sorted.len() / 2)?;
    let (inner, outer) = sorted.split_at(sorted.partition_point(|m| *m <= 1.5 * usual));
    let (least, most, next) = (inner.first()?, inner.last()?, outer.first()?);
    let alike = inner.len() >= 6 && most - least <= 0.04 * size && usual >= 0.08 * size;
    (alike && *next >= 2.0 * usual + 0.15 * size).then_some(outer.len())
}

#[derive(Clone, Copy)]
enum LineGap {
    Ordinary,
    SeparateAbove(f32),
    TrackBelow(f32),
    /// Every wider gap parts two words, see [`word_by_word`].
    Words(f32),
}

/// The least gap between two words that are set one by one, in ems. A narrow
/// justified line has gaps of 0.1.
const LEAST_WORD_GAP: f32 = 0.08;

/// The least width of a gutter between two columns, in points.
const GUTTER: f32 = 15.0;

/// Whether each word of a line is a run of its own and no blank is drawn, so
/// that also a narrow gap parts two words. Most of these gaps, and more than
/// one, stand between two runs of two letters and more then. Letters that are
/// kerned or set apart stand alone in their runs, and where a word is cut in two
/// the line has blanks elsewhere.
fn word_by_word(line: &[TextSpan], em: f32) -> bool {
    let letter = |c: char| {
        c.is_alphabetic() && spaced_script(c) && !crate::text::rtl_detector::is_rtl_text(c as u32)
    };
    if line.iter().any(|s| s.text.contains(char::is_whitespace)) {
        return false;
    }
    let (mut narrow, mut words) = (0, 0);
    for pair in line.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let gap = b.bbox.x - (a.bbox.x + a.bbox.width);
        if gap < LEAST_WORD_GAP * em || gap >= 0.25 * em {
            continue;
        }
        narrow += 1;
        let (left, right) = (a.text.chars().rev(), b.text.chars());
        let whole = left.take_while(|c| letter(*c)).nth(1).is_some()
            && right.take_while(|c| letter(*c)).nth(1).is_some();
        words += usize::from(whole);
    }
    words > 1 && 2 * words > narrow
}

/// Where char mode put the characters of an `/ActualText`: their range in
/// the extractor's characters and the line of the glyphs that they replace.
#[derive(Debug, Clone, Copy)]
struct Replaced {
    first: usize,
    end: usize,
    /// Device point where the replaced glyphs begin.
    origin: (f32, f32),
    /// Device vector of one unit of text space along the writing direction.
    along: (f32, f32),
    /// Font size in device space, for telling the line from the next one.
    size: f32,
}

/// Context for marked content sequences (per PDF Spec Section 14.6)
///
/// Tracks nested marked content tags to implement artifact filtering.
/// When content is marked as `/Artifact`, it should be excluded from text extraction.
#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
struct MarkedContentContext {
    tag: String,
    is_artifact: bool,
    /// Artifact type classification for filtered content (PDF Spec Section 14.8.2.2)
    artifact_type: Option<ArtifactType>,
    /// ActualText for marked content (PDF Spec Section 14.9.4)
    /// Used to replace extracted text with correct representation
    /// e.g., ligatures (fi, fl, ffi, ffl), decorated glyphs
    actual_text: Option<String>,
    /// True once an ActualText replacement has been emitted from this
    /// MC scope. Per ISO 32000-1:2008 §14.9.4 the `/ActualText` of a
    /// marked-content sequence is the replacement for the ENTIRE
    /// sequence — even if it contains multiple `Tj` / `TJ` operators
    /// the replacement is emitted ONCE. The first Tj inside a scope
    /// flips this flag; subsequent Tj operators see it and skip the
    /// replacement path.
    actual_text_emitted: bool,
    /// The characters that char mode made of `actual_text`, to spread them
    /// over the glyphs that the scope draws after its first show-text.
    replaced: Option<Replaced>,
    /// Expansion text for abbreviations (PDF Spec Section 14.9.5)
    /// The /E entry provides the expansion of an abbreviation or acronym.
    /// e.g., "PDF" might expand to "Portable Document Format"
    expansion: Option<String>,
    /// Whether this marked content context is an excluded Optional Content Group (layer).
    ///
    /// Set when tag is "OC" and the OCG /Name matches one of the excluded layers.
    is_excluded_layer: bool,
    /// MCID declared by this BDC (only BDC; BMC carries no /MCID).
    ///
    /// Stored here so EMC can restore the outer scope's MCID instead
    /// of blanking `current_mcid` unconditionally. A `Tj` issued
    /// AFTER an inner EMC must still attribute to its enclosing
    /// MCID-bearing scope (the PDF spec specifies marked-content
    /// nesting at §14.6).
    own_mcid: Option<u32>,
    inside: Inside,
}

/// What holds inside a marked sequence, because of its own properties or of
/// those around it. A page can open a hundred thousand of them, one in the
/// other, so nothing looks through all that are open.
#[derive(Debug, Clone, Copy, Default)]
struct Inside {
    artifact: bool,
    excluded_layer: bool,
    placed_pdf: bool,
    /// A figure or an artifact.
    illustration: bool,
    reversed_chars: bool,
    mcid: Option<u32>,
    /// The innermost sequences with a replacement text and with a type of
    /// artifact, by their places in the stack.
    actual_text: Option<usize>,
    artifact_type: Option<usize>,
}

/// How many marks are followed into each other. Text deeper than that counts to the last one that is.
const OPEN_MARKS: usize = 10_000;

/// A form can paint using the font already selected by its caller. Retain
/// the allocation identity without keeping an unused font program alive.
#[derive(Debug, Clone)]
struct FontKey(Weak<FontInfo>);

impl PartialEq for FontKey {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl Eq for FontKey {}

impl std::hash::Hash for FontKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.as_ptr().hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct InheritedFont {
    font: Option<FontKey>,
    size: u32,
}

/// Modified by DocTwill: the work of drawing a form with text or other forms in
/// it is the size of its content, and this for each place, in bytes. A small
/// form takes up to 30 µs until its text stands on the page.
pub const FORM_WORK: usize = 1 << 10;
/// Every page reads this many forms, and more while their work is not larger
/// than this. A caller that has weighed the whole document can allow a page
/// more: see [`crate::document::PdfDocument::allow_forms`].
pub const FORMS: usize = 500;
pub const ANY_PAGE: usize = 1 << 20;

/// What the names of a form stand for.
#[derive(Debug, Default)]
struct FormScope {
    resources: Option<Object>,
    fonts: FontSet,
    names: Option<Names>,
}

/// Two views through different clips can expose different parts of the
/// same drawing at exactly the same coordinates (ISO 32000-1 §8.10.1).
#[derive(Debug, PartialEq, Eq, Hash)]
struct DrawingState {
    clip: Option<[u32; 4]>,
    render: u8,
    clear_fill: bool,
    clear_stroke: bool,
    excluded_ink: bool,
}

/// Added by DocTwill: InDesign names each place where a word may be divided by a soft
/// hyphen, also two and three of them behind each other. The last one is printed at most.
/// It names its own signs for the layout too, such as U+0007 where a paragraph is set in
/// and U+0008 for a tab from the right. No page shows a control character.
fn one_soft_hyphen(mut text: String) -> String {
    let mut last = ' ';
    text.retain(|c| {
        let again = c == '\u{ad}' && last == c;
        last = c;
        !again && (!c.is_control() || c.is_whitespace())
    });
    text
}

/// Modified by DocTwill: what else a form takes from the page that shows it
/// (ISO 32000-1 §8.10.1) and its text depends on.
fn text_state(state: &GraphicsState) -> u64 {
    use std::hash::{Hash, Hasher};
    let (ctm, fill, stroke) = (&state.ctm, state.fill_color_rgb, state.stroke_color_rgb);
    let numbers = [
        [ctm.a, ctm.b, ctm.c, ctm.d, ctm.e, ctm.f],
        [fill.0, fill.1, fill.2, stroke.0, stroke.1, stroke.2],
        [
            state.char_space,
            state.word_space,
            state.horizontal_scaling,
            state.leading,
            state.text_rise,
            state.fill_alpha,
        ],
    ];
    let clip = state.text_clip.map(|r| [r.x, r.y, r.width, r.height]);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    numbers.map(|part| part.map(f32::to_bits)).hash(&mut hasher);
    clip.map(|part| part.map(f32::to_bits)).hash(&mut hasher);
    state.stroke_alpha.to_bits().hash(&mut hasher);
    (state.render_mode, &state.font_name).hash(&mut hasher);
    hasher.finish()
}

/// A fallback used at a specific place in an otherwise reusable form.
type FormSubstitution = (Rect, PageFont, &'static str);

pub(crate) struct FormSpans {
    substitutions: Option<Arc<[FormSubstitution]>>,
    inherited: InheritedFont,
    taken: u64,
    mcid: Option<u32>,
    artifact: Option<ArtifactType>,
    /// The size of the form's content.
    bytes: usize,
    /// Each run with its font and the spacing behind its last glyph.
    spans: Vec<(TextSpan, Option<PageFont>, Option<f32>)>,
}

/// Text extractor that processes content streams.
///
/// This structure maintains the graphics state stack and font information
/// while processing operators to extract positioned text.
///
/// The extractor can work in two modes:
/// - **Span mode** (default): Extracts complete text strings as PDF provides them (PDF spec compliant)
/// - **Character mode**: Extracts individual characters (for special use cases)
#[derive(Debug)]
pub struct TextExtractor<'doc> {
    /// Graphics state stack for handling q/Q operators
    state_stack: GraphicsStateStack,
    /// Loaded fonts (name -> FontInfo). Arc-wrapped to avoid deep cloning across pages.
    fonts: FontSet,
    /// Cells that the words of this content stream are spread over, once an
    /// array looks like it.
    columns: Option<Columns>,
    /// Added by DocTwill: whether codes of two bytes are characters in this content stream,
    /// once a string without a font asks for it.
    lost_codes: Option<bool>,
    /// For damaged forms that select an undeclared name, try the caller's
    /// resources as before. Such placements cannot be cached across pages.
    parent_fonts: Vec<FontSet>,
    font_fallbacks: usize,
    form_substitutions: Option<Vec<FormSubstitution>>,
    /// Modified by DocTwill: the fonts that graphics states set.
    state_fonts: HashMap<ObjectRef, Option<PageFont>>,
    /// Extracted text spans (complete strings from Tj/TJ operators)
    spans: Vec<TextSpan>,
    /// Extracted characters (for backward compatibility)
    chars: Vec<TextChar>,
    /// Resources dictionary (for accessing XObjects and fonts)
    resources: Option<Object>,
    /// Reference to the document (for loading XObjects)
    document: Option<&'doc crate::document::PdfDocument>,
    /// Each placement can use an inherited font even with local resources.
    processed_xobjects: HashSet<(ObjectRef, [i64; 6], InheritedFont, Option<DrawingState>)>,
    /// XObject names of the current resources context, once one was asked for.
    /// Avoids expensive repeated resolution of the resources/XObject dict chain.
    names: Option<Names>,
    /// Modified by DocTwill: the same for the forms that were drawn before,
    /// with their fonts.
    form_scopes: Scopes<FormScope>,
    /// Current XObject recursion depth (0 = page level)
    xobject_depth: u32,
    /// Modified by DocTwill: the forms with text or other forms in them that
    /// this page has drawn, and their work (see [`FORM_WORK`]).
    forms_drawn: usize,
    form_work: usize,
    /// Whether the page has no work left for a form that it draws. The forms
    /// behind that one are left out too.
    forms_left_out: bool,
    /// Whether a form could not be read in full. A page with such a form is
    /// read again: the next reading may find what this one missed.
    form_failed: bool,
    /// Configuration for text extraction heuristics
    config: TextExtractionConfig,
    /// Configuration for span merging behavior
    merging_config: SpanMergingConfig,
    /// Current marked content ID (for Tagged PDFs)
    ///
    /// Tracks the MCID of the currently active marked content sequence.
    /// Used to associate extracted text with structure tree elements.
    current_mcid: Option<u32>,
    /// Set of MCIDs whose BDC carried inline `/ActualText` on this
    /// page.
    ///
    /// Populated by the BDC handler whenever it observes
    /// `/ActualText` on the properties dictionary. The struct-tree-
    /// scope ActualText applier (in `document.rs`) uses this set to
    /// honour MC-scope-wins precedence: an ancestor StructElem's
    /// `/ActualText` must NOT override an MCID whose in-stream
    /// /ActualText has already been applied at extraction time
    /// (ISO 32000-1:2008 §14.6, §14.9.4).
    mc_actualtext_mcids: HashSet<u32>,
    /// Stack of marked content contexts (per PDF Spec Section 14.6)
    ///
    /// Tracks nested marked content tags to enable artifact filtering.
    /// When content is marked as `/Artifact`, it should be excluded from text extraction.
    marked_content_stack: Vec<MarkedContentContext>,
    /// How many marks are open above [`OPEN_MARKS`].
    deeper_marks: usize,
    /// True once a `/ReversedChars` marked-content sequence (ISO 32000-1
    /// §14.8.2.3.3) has been seen on this page. Such producers draw RTL glyphs
    /// individually with explicit positioning and mark real word boundaries with
    /// explicit space glyphs — so oxide must NOT additionally insert geometric
    /// word spaces between cursively-adjacent Arabic letters (which would shatter
    /// words, e.g. `إسبريسو` → `إس بر يسو`).
    saw_reversed_chars: bool,
    /// Span sequences emitted inside `/ReversedChars BMC ... EMC`
    /// (ISO 32000-1 §14.8.2.3.2) whose text is still in visual LTR order.
    reversed_chars_runs: HashSet<usize>,
    /// Whether we're currently inside an /Artifact marked content context
    ///
    /// Per PDF Spec Section 14.6, artifact content should be excluded from text extraction.
    /// This flag is true when any ancestor in the marked_content_stack has is_artifact=true.
    inside_artifact: bool,
    /// Layer names (Optional Content Groups) to exclude from extraction.
    ///
    /// When a BDC operator with tag "OC" references an OCG whose /Name matches
    /// one of these entries, all content within that marked content scope is suppressed.
    excluded_layers: HashSet<String>,
    /// Whether we're currently inside an excluded OCG layer.
    ///
    /// True when any ancestor in the marked_content_stack has is_excluded_layer=true.
    inside_excluded_layer: bool,
    /// Paint sequences of outermost /PlacedPDF regions, before layout.
    /// Sequence numbers survive the clipping of individual form spans.
    placements: Vec<(std::ops::Range<usize>, bool)>,
    inside_placed_pdf: bool,
    /// Ink / separation names to exclude from extraction.
    ///
    /// When a `cs` operator sets a Separation or DeviceN color space whose ink name(s)
    /// match one of these entries, subsequent text is suppressed until the color space changes.
    excluded_inks: HashSet<String>,
    /// Whether the current fill color space is an excluded ink.
    ///
    /// Set when SetFillColorSpace resolves to a Separation or DeviceN color space
    /// whose ink name(s) intersect with `excluded_inks`.
    inside_excluded_ink: bool,
    /// Extraction mode: true for spans, false for characters
    extract_spans: bool,
    /// When the two readings share a stream, only their text cursors differ.
    glyph_limit: usize,
    /// Buffer for accumulating consecutive Tj operators into single spans
    ///
    /// Per PDF Spec ISO 32000-1:2008 Section 9.4.4 NOTE 6, text strings should
    /// be as long as possible. This buffer accumulates consecutive Tj operators
    /// until a positioning command or state change is encountered.
    tj_span_buffer: Option<TjBuffer>,
    /// Indexed by TextSpan::sequence through sorting and merging. Aliases
    /// may already have a different meaning when a form returns to the page.
    span_fonts: Vec<Option<PageFont>>,
    /// How much of a run follows its last glyph, by its number in
    /// `span_fonts`: the character spacing (`Tc`), where it is wide enough to
    /// part a sign from its letter.
    spacing_after: HashMap<usize, f32>,
    /// Modified by DocTwill: the runs that begin with a letter which the page
    /// paints again at its own place, by number.
    painted_again: Vec<usize>,
    /// Modified by DocTwill: the code of each run that shows one glyph without
    /// a letter and nothing else, by number.
    unnamed: HashMap<usize, u32>,
    /// The raised and lowered runs of the body, found before the snap.
    raised: Option<super::raised::Scripts>,
    /// How far the figures that stand on the line of their word now were drawn
    /// above it, by the number of the run.
    figures: Vec<(usize, f32)>,
    /// Simple Arabic runs with increasing origins, by original span number.
    arabic_runs: HashMap<usize, bool>,
    /// Spans whose own glyphs proved shaped Arabic in visual order.
    arabic_proofs: HashSet<usize>,
    /// History of TJ array offsets for statistical analysis
    ///
    /// Tracks TJ offset values to detect justified vs. normal text through
    /// statistical distribution analysis (coefficient of variation).
    /// Used to dynamically adjust spacing thresholds per ISO 32000-1:2008 Section 9.4.4.
    tj_offset_history: Vec<f32>,
    /// Running sum / sum-of-squares so `analyze_tj_distribution` is O(1) rather
    /// than re-scanning the offset history (called once per TJ offset → O(n²)
    /// per page). `tj_stats_len` is the history length they cover; if the
    /// history is replaced wholesale, `analyze` recomputes once. f64 for precision.
    tj_sum: f64,
    tj_sum_sq: f64,
    tj_stats_len: usize,
    /// Character-level tracking for word boundary detection
    ///
    /// Collects CharacterInfo for each character during TJ array processing.
    /// This provides character-level positioning, width, and TJ offset data
    /// to WordBoundaryDetector for primary word boundary detection.
    /// Per ISO 32000-1:2008 Section 9.4.4, character-level analysis improves accuracy.
    tj_character_array: Vec<CharacterInfo>,
    /// Current X position in text space for character tracking
    ///
    /// Updated as each character in a TJ array is processed. Used to calculate
    /// x_position for CharacterInfo entries (not used after character collection).
    current_x_position: f32,
    /// Word boundary detection mode
    ///
    /// Controls whether WordBoundaryDetector is used as:
    /// - Tiebreaker: Only when TJ and geometric signals conflict (default)
    /// - Primary: Before creating TextSpans from tj_character_array
    word_boundary_mode: WordBoundaryMode,
    /// Stack of MCID content-stream scopes (ISO 32000-1:2008 §14.7.4.3).
    ///
    /// Bottom of the stack is the page's own content-stream scope
    /// (`McidScope::Page(page_index)`). Each entry into a Form XObject
    /// via `Do` pushes a `McidScope::Form(form_ref)`; the matching
    /// pop restores the outer scope. The top of the stack stamps every
    /// `TextSpan` emitted while it is active. Tiling-Pattern walks are
    /// not currently traversed by the extractor (patterns rasterize
    /// independently); the spec-strict three-variant scope still
    /// covers `Pattern(_)` in the data model so future pattern-content
    /// walks can populate it.
    mcid_scope_stack: Vec<crate::structure::McidScope>,
    appearance: Option<ObjectRef>,
    /// Rectangular clipping paths. A non-rectangular path does not
    /// establish that text is clipped, so it cannot suppress a warning.
    pending_clip: Option<Rect>,
    complex_path: bool,
}

impl<'doc> TextExtractor<'doc> {
    /// Fraction of a glyph's advance width considered "overlap" for
    /// duplicate detection. Used by both `deduplicate_overlapping_chars`
    /// and `deduplicate_overlapping_spans`.
    ///
    /// 0.30 comfortably catches real render-pass duplicates
    /// (stroke+fill, bold shadow, outline+fill) which sit well under
    /// 5 % of one advance apart, while staying below typical heaviest
    /// kerning (≤ 20 % of advance) so legitimate narrow-glyph
    /// neighbours (`ll`, `rr`, `II`, `ii`) are preserved.
    const DEDUP_OVERLAP_RATIO: f32 = 0.30;

    /// Absolute cap on the overlap window (in PDF points).
    ///
    /// Preserves pre-ratio v0.3.x behaviour for pathologically
    /// oversized advance values (drop-caps, large display text) where
    /// 30 % of the advance would swallow legitimate neighbours.
    const DEDUP_OVERLAP_CAP_PT: f32 = 2.0;

    /// Create a new text extractor with default configuration.
    pub fn new() -> Self {
        Self::with_config(TextExtractionConfig::default())
    }

    /// Create a new text extractor with custom configuration.
    ///
    /// # Arguments
    ///
    /// * `config` - Configuration for text extraction heuristics
    pub fn with_config(config: TextExtractionConfig) -> Self {
        let word_boundary_mode = config.word_boundary_mode;
        Self {
            state_stack: GraphicsStateStack::new(),
            fonts: FontSet::default(),
            columns: None,
            lost_codes: None,
            parent_fonts: Vec::new(),
            font_fallbacks: 0,
            form_substitutions: None,
            state_fonts: HashMap::new(),
            spans: Vec::new(),
            chars: Vec::new(),
            resources: None,
            document: None,
            processed_xobjects: HashSet::new(),
            names: None,
            form_scopes: Scopes::default(),
            xobject_depth: 0,
            forms_drawn: 0,
            form_work: 0,
            forms_left_out: false,
            form_failed: false,
            config,
            merging_config: SpanMergingConfig::default(),
            current_mcid: None,
            mc_actualtext_mcids: HashSet::new(),
            glyph_limit: 0,
            extract_spans: true,  // Default to span mode (PDF spec compliant)
            tj_span_buffer: None, // No buffer initially
            span_fonts: Vec::new(),
            spacing_after: HashMap::new(),
            painted_again: Vec::new(),
            unnamed: HashMap::new(),
            raised: None,
            figures: Vec::new(),
            arabic_runs: HashMap::new(),
            arabic_proofs: HashSet::new(),
            marked_content_stack: Vec::new(), // Track marked content contexts
            deeper_marks: 0,
            saw_reversed_chars: false,
            reversed_chars_runs: HashSet::new(),
            inside_artifact: false, // Track artifact state
            excluded_layers: HashSet::new(),
            inside_excluded_layer: false,
            inside_placed_pdf: false,
            placements: Vec::new(),
            excluded_inks: HashSet::new(),
            inside_excluded_ink: false,
            tj_offset_history: Vec::with_capacity(1000), // Track TJ offsets for statistical analysis
            tj_sum: 0.0,
            tj_sum_sq: 0.0,
            tj_stats_len: 0,
            tj_character_array: Vec::new(), // Character tracking for word boundaries
            current_x_position: 0.0,        // Start at origin
            word_boundary_mode,             // Word boundary detection mode
            // Default to Page(0); `set_page_index` overrides before
            // extraction. Form XObject `Do` invocations push their
            // own scope on top.
            mcid_scope_stack: vec![crate::structure::McidScope::Page(0)],
            appearance: None,
            pending_clip: None,
            complex_path: false,
        }
    }

    /// Stamp this extractor with the page index it is processing.
    ///
    /// Used so spans (and the lookup keys for `/ActualText`) carry the
    /// correct `McidScope::Page(page_index)` when the extractor is not
    /// currently inside a Form XObject.
    pub fn set_page_index(&mut self, page_index: u32) {
        // The first entry is always the page scope (Form scopes are
        // pushed on top by `Do` and popped before the extractor
        // finishes); update it in place.
        if let Some(first) = self.mcid_scope_stack.first_mut() {
            *first = crate::structure::McidScope::Page(page_index);
        } else {
            self.mcid_scope_stack
                .push(crate::structure::McidScope::Page(page_index));
        }
    }

    /// Current MCID scope (top of the stack) — what should be stamped
    /// on every new `TextSpan`.
    fn current_mcid_scope(&self) -> crate::structure::McidScope {
        self.mcid_scope_stack
            .last()
            .cloned()
            .unwrap_or(crate::structure::McidScope::Page(0))
    }

    /// Set the resources dictionary for this extractor.
    ///
    /// This allows the extractor to access XObjects and fonts during extraction.
    pub fn set_resources(&mut self, resources: Object) {
        self.resources = Some(resources);
        self.names = None;
    }

    /// Set the document reference for loading XObjects.
    pub fn set_document(&mut self, document: &'doc crate::document::PdfDocument) {
        self.excluded_layers
            .extend(document.default_off().iter().cloned());
        self.document = Some(document);
    }

    pub(crate) fn set_appearance(&mut self, index: usize, object: ObjectRef) {
        self.set_page_index(index as u32);
        self.appearance = Some(object);
    }

    /// Take ownership of the set of MCIDs whose marked-content
    /// sequence carried an inline `/ActualText` property on this
    /// extraction.
    ///
    /// The set is observed by the BDC handler; this method drains it
    /// out so the document layer can stash it on a per-page side
    /// channel for the struct-tree-scope ActualText applier.
    pub fn take_mc_actualtext_mcids(&mut self) -> HashSet<u32> {
        std::mem::take(&mut self.mc_actualtext_mcids)
    }

    /// Set layer names (Optional Content Groups) to exclude from extraction.
    ///
    /// Content within BDC/EMC scopes tagged "OC" whose OCG /Name matches one of
    /// the provided names will be suppressed during text extraction.
    pub fn set_excluded_layers(&mut self, layers: HashSet<String>) {
        self.excluded_layers = layers;
    }

    /// Set ink / separation names to exclude from extraction.
    ///
    /// When the fill color space is a Separation or DeviceN whose ink name(s)
    /// intersect with any of the provided names, subsequent text is suppressed
    /// until the color space changes to a non-excluded one.
    ///
    /// **DeviceN behavior:** For DeviceN color spaces (e.g.
    /// `[/DeviceN [/Cyan /SpotGold] ...]`), text is suppressed if ANY ink in
    /// the array matches — even process colors sharing the DeviceN definition.
    /// This is because tint values are not evaluated during extraction.
    pub fn set_excluded_inks(&mut self, inks: HashSet<String>) {
        self.excluded_inks = inks;
    }

    // ========================================================================
    // Debug/profiling helpers — exposed for examples/debug_katalog.rs
    // ========================================================================

    /// Tc is added to the advance and TJ subtracts its move (§9.4.4).
    /// In a run that writes its word spaces — or a glyph-by-glyph TJ array
    /// with a move at most places between two glyphs (e.g. InDesign/Acrobat
    /// small-caps runs setting `-0.385 Tc` and cancelling it with `-385`
    /// moves) — a move can just undo negative character spacing. Compare the
    /// remaining gap in thousandths of an em. Scaling and the text matrix
    /// affect both displacements equally. Leave multi-character runs without
    /// explicit spaces to the usual spacing rules.
    fn negative_tracking(&self, array: &[TextElement]) -> f32 {
        let state = self.state_stack.current();
        if state.char_space >= 0. || state.font_size <= 0. || state.text_wmode != 0 {
            return 0.;
        }
        let font = state.font.as_deref();
        let mut has_space = false;
        let (mut strings, mut glyphs) = (0usize, 0usize);
        for element in array {
            if let TextElement::String(s) = element {
                strings += usize::from(!s.is_empty());
                for (code, n) in TextCharIter::new(s, font) {
                    glyphs += 1;
                    if n == 1
                        && code == 32
                        && font.is_none_or(|f| f.glyph_text(32, n).as_deref() == Some(" "))
                    {
                        has_space = true;
                    }
                }
            }
        }
        // Two glyphs have one place between them, and two strings one move.
        if has_space || 2 * strings > glyphs + 1 {
            1000. * state.char_space / state.font_size
        } else {
            0.
        }
    }

    /// Calculate adaptive TJ offset threshold based on font size and text justification.
    ///
    /// When `use_adaptive_tj_threshold` is enabled, this method calculates the TJ offset
    /// threshold dynamically using the formula:
    ///
    /// Where `margin_ratio` is adjusted based on justified vs normal text detection:
    /// - **Justified text** (high CV > 0.5): Uses 3× the normal ratio (conservative)
    ///   to prevent false space insertions from arbitrary TJ offsets
    /// - **Normal text** (low CV ≤ 0.5): Uses the default ratio (aggressive)
    ///
    /// # Adaptive Threshold Enhancement
    ///
    /// Per ISO 32000-1:2008 Section 9.4.4, justified text uses arbitrary TJ offsets to
    /// distribute whitespace. This method detects justified text through statistical
    /// analysis (coefficient of variation) and adapts the threshold accordingly.
    ///
    /// # Fallback Behavior
    ///
    /// If adaptive thresholds are disabled, this method returns the static
    /// `space_insertion_threshold` from the configuration.
    ///
    /// # PDF Spec Compliance
    ///
    /// Per Section 9.10: "Determining word boundaries is not specified by PDF."
    /// This method uses only spec-defined TJ values and geometric positions.
    fn calculate_adaptive_tj_threshold(&self) -> f32 {
        // Check if adaptive thresholds are enabled
        if !self.config.use_adaptive_tj_threshold {
            return self.config.space_insertion_threshold;
        }

        // Get current text state
        let state = self.state_stack.current();

        // ==============================================================================
        // FONT-AWARE ADAPTIVE THRESHOLD WITH JUSTIFIED TEXT DETECTION
        // (ISO 32000-1:2008 Section 9.4.4, 9.6.3, 9.10)
        // ==============================================================================

        let font_size = state.font_size;

        // Get font from current text state to access space glyph width
        // ISO 32000-1:2008 Section 9.6.3: Font metrics (glyph widths)
        let space_width_units = state
            .font
            .as_ref()
            .map(|font| font.get_space_glyph_width())
            .unwrap_or(250.0); // Fallback: Times-Roman typical space width

        // Detect justified vs normal text
        let (is_justified, cv) = self.analyze_tj_distribution();

        // Adjust margin ratio based on text justification
        // Justified text: use 3× conservative ratio (reduce false spaces)
        // Normal text: use default ratio
        let margin_ratio = if is_justified {
            self.config.word_margin_ratio * 3.0 // Conservative for justified
        } else {
            self.config.word_margin_ratio // Normal for non-justified
        };

        // Calculate threshold: negative offset required to trigger space insertion
        // Normalized by 1000 (PDF spec font units are 1/1000em)
        let adaptive_threshold = -((space_width_units * font_size * margin_ratio) / 1000.0);

        log::debug!(
            "TJ threshold: {} (justified={}, cv={:.2}, margin_ratio={:.3}, ISO 32000-1 §9.4.4)",
            adaptive_threshold,
            is_justified,
            cv,
            margin_ratio
        );

        adaptive_threshold
    }

    /// Analyze TJ offset distribution to detect justified vs normal text.
    ///
    /// This method performs statistical analysis on collected TJ offsets to determine
    /// if the document uses justified alignment. Justified text has high variance in TJ
    /// offsets (to distribute whitespace), while normally-spaced text has low variance.
    ///
    /// # Returns
    ///
    /// A tuple `(is_justified: bool, coefficient_of_variation: f32)` where:
    /// - `is_justified`: true if CV > 0.5 (high variance = justified text)
    /// - `coefficient_of_variation`: standard deviation / mean (normalized spread)
    ///
    /// # Algorithm
    ///
    /// Per ISO 32000-1:2008 Section 9.4.4, TJ array offsets are in font-relative units
    /// (1/1000 of text space). The distribution is analyzed as:
    ///
    /// 1. Calculate mean of all TJ offsets
    /// 2. Calculate variance: average of squared deviations from mean
    /// 3. Calculate standard deviation: sqrt(variance)
    /// 4. Calculate coefficient of variation: std_dev / |mean|
    ///
    /// # Thresholds
    ///
    /// - CV > 0.5: Justified text (high variance in offsets)
    /// - CV ≤ 0.5: Normal text (consistent spacing)
    ///
    /// # PDF Spec Compliance
    ///
    /// Per ISO 32000-1:2008 Section 9.10 ("Extraction of Text Content"):
    /// "Determining word boundaries is not specified by PDF." This method uses only
    /// spec-defined TJ offset values to infer text characteristics, not semantic assumptions.
    fn analyze_tj_distribution(&self) -> (bool, f32) {
        let n = self.tj_offset_history.len();
        if n == 0 {
            return (false, 0.0);
        }

        // Use the accumulators when current; recompute from the slice if the
        // history was replaced wholesale (same sum order → same result).
        let (sum, sum_sq) = if self.tj_stats_len == n {
            (self.tj_sum, self.tj_sum_sq)
        } else {
            let mut s = 0.0f64;
            let mut sq = 0.0f64;
            for &x in &self.tj_offset_history {
                let x = x as f64;
                s += x;
                sq += x * x;
            }
            (s, sq)
        };

        let nf = n as f64;
        let mean = sum / nf;
        // Variance from accumulators: E[x²] − E[x]². Clamp to ≥0 to absorb
        // floating-point cancellation when the spread is tiny.
        let variance = ((sum_sq / nf) - mean * mean).max(0.0);
        let std_dev = variance.sqrt();

        // Coefficient of variation (normalized spread); guard zero mean.
        let cv = if mean.abs() > 0.001 {
            (std_dev / mean.abs()) as f32
        } else {
            0.0
        };

        let is_justified = cv > 0.5;

        log::debug!(
            "TJ distribution analysis: mean={:.2}, std_dev={:.2}, cv={:.2}, justified={}",
            mean,
            std_dev,
            cv,
            is_justified
        );

        (is_justified, cv)
    }

    /// Update the artifact state based on the marked content stack.
    ///
    /// This method computes whether we're currently inside an artifact region
    /// by checking if any ancestor in the marked_content_stack has is_artifact=true.
    /// Per PDF Spec Section 14.6, artifact content should be excluded from text extraction.
    /// Called each time a marked content boundary is crossed (BMC/BDC/EMC).
    fn update_artifact_state(&mut self) {
        self.inside_artifact = self.inside().artifact;
    }

    /// What holds where the page is now.
    fn inside(&self) -> Inside {
        let innermost = self.marked_content_stack.last();
        innermost.map(|ctx| ctx.inside).unwrap_or_default()
    }

    /// Open a marked sequence inside those that are open.
    fn open_sequence(&mut self, mut ctx: MarkedContentContext) {
        let (place, around) = (self.marked_content_stack.len(), self.inside());
        let tag = ctx.tag.as_str();
        ctx.inside = Inside {
            artifact: around.artifact || ctx.is_artifact,
            excluded_layer: around.excluded_layer || ctx.is_excluded_layer,
            placed_pdf: around.placed_pdf || tag == "PlacedPDF",
            illustration: around.illustration || matches!(tag, "Figure" | "Artifact"),
            reversed_chars: around.reversed_chars || tag == "ReversedChars",
            mcid: ctx.own_mcid.or(around.mcid),
            actual_text: match ctx.actual_text {
                Some(_) => Some(place),
                None => around.actual_text,
            },
            artifact_type: match ctx.artifact_type {
                Some(_) => Some(place),
                None => around.artifact_type,
            },
        };
        self.marked_content_stack.push(ctx);
        self.update_artifact_state();
        self.update_layer_state();
    }

    /// The innermost open sequence with a replacement text.
    fn replaced_sequence(&mut self) -> Option<&mut MarkedContentContext> {
        let place = self.inside().actual_text?;
        self.marked_content_stack.get_mut(place)
    }

    /// Update the excluded-layer state based on the marked content stack.
    ///
    /// True if any ancestor in the stack is an excluded OCG layer.
    /// Called each time a marked content boundary is crossed (BMC/BDC/EMC).
    fn update_layer_state(&mut self) {
        let inside = self.inside();
        self.inside_excluded_layer = inside.excluded_layer;
        let placed = inside.placed_pdf;
        if placed && !self.inside_placed_pdf {
            let start = self.span_fonts.len();
            self.placements.push((start..start, inside.illustration));
        } else if !placed && self.inside_placed_pdf {
            if let Some((region, _)) = self.placements.last_mut() {
                region.end = self.span_fonts.len();
            }
        }
        self.inside_placed_pdf = placed;
    }

    /// Marked content (ISO 32000-1 §14.6) groups operators. A placement
    /// says nothing about visibility or whether its words occur elsewhere.
    fn is_content_suppressed(&self) -> bool {
        self.inside_excluded_layer || self.inside_excluded_ink
    }

    fn can_emit(&self, bounds: Rect) -> bool {
        !self.is_content_suppressed() && (!self.inside_placed_pdf || self.can_show(bounds))
    }

    /// A placement shows what its clip lets through. An invisible text
    /// layer (render mode 3, ISO 32000-1 §9.3.6) under a placed scan is
    /// that image's text, and the page keeps it outside placements too.
    fn can_show(&self, bounds: Rect) -> bool {
        let state = self.state_stack.current();
        self.can_paint(bounds)
            || (state.render_mode == 3
                && state.font_size != 0.
                && bounds.height != 0.
                && state.text_clip.is_none_or(|clip| {
                    clip.width > 0. && clip.height > 0. && clip.intersects(&bounds)
                }))
    }

    /// Parse artifact type and subtype from artifact properties dictionary.
    ///
    /// Per PDF Spec Section 14.8.2.2, artifacts have optional /Type and /Subtype entries:
    /// - /Type: Pagination, Layout, Page, or Background
    /// - /Subtype: For Pagination artifacts: Header, Footer, Watermark, etc.
    ///
    /// # Arguments
    ///
    /// * `props_dict` - The properties dictionary from BDC operator
    ///
    /// # Returns
    ///
    /// The classified artifact type, or None if no type is specified
    fn parse_artifact_type(props_dict: &HashMap<String, Object>) -> Option<ArtifactType> {
        // Extract /Type entry (PDF Spec Section 14.8.2.2)
        let artifact_type_name = props_dict
            .get("Type")
            .and_then(|obj| obj.as_name())
            .map(|s| s.to_lowercase());

        // Extract /Subtype entry for Pagination artifacts
        let subtype_name = props_dict
            .get("Subtype")
            .and_then(|obj| obj.as_name())
            .map(|s| s.to_lowercase());

        match artifact_type_name.as_deref() {
            Some("pagination") => {
                let subtype = match subtype_name.as_deref() {
                    Some("header") => PaginationSubtype::Header,
                    Some("footer") => PaginationSubtype::Footer,
                    Some("watermark") => PaginationSubtype::Watermark,
                    Some("pagenumber") | Some("page") => PaginationSubtype::PageNumber,
                    _ => PaginationSubtype::Other,
                };
                Some(ArtifactType::Pagination(subtype))
            }
            Some("layout") => Some(ArtifactType::Layout),
            Some("page") => Some(ArtifactType::Page),
            Some("background") => Some(ArtifactType::Background),
            None => {
                // No /Type specified - check if /Subtype alone indicates pagination
                // Some PDFs use /Subtype without /Type
                match subtype_name.as_deref() {
                    Some("header") => Some(ArtifactType::Pagination(PaginationSubtype::Header)),
                    Some("footer") => Some(ArtifactType::Pagination(PaginationSubtype::Footer)),
                    Some("watermark") => {
                        Some(ArtifactType::Pagination(PaginationSubtype::Watermark))
                    }
                    _ => None,
                }
            }
            _ => None, // Unknown type
        }
    }

    /// Decode a PDF text string (handles UTF-16BE/LE with BOM and PDFDocEncoding).
    ///
    /// Thin delegate to [`crate::optional_content::decode_pdf_text_string`] — that
    /// module owns the canonical implementation shared with the rendering path
    /// (UTF-16BE/LE with BOM, PDFDocEncoding fallback per ISO 32000-1:2008 §7.9.2).
    fn decode_pdf_text_string(bytes: &[u8]) -> String {
        crate::optional_content::decode_pdf_text_string(bytes)
    }

    /// Resolve BDC properties: can be an inline dictionary or a name referencing /Properties resource.
    ///
    /// Thin delegate to [`crate::optional_content::resolve_bdc_properties`].
    /// Passing `self.document` as `Option` lets the inline-dict fast path work
    /// even on a freshly-constructed extractor with no document attached (used
    /// by unit tests).
    fn resolve_bdc_properties(
        &self,
        properties: &Object,
    ) -> Option<std::collections::HashMap<String, Object>> {
        crate::optional_content::resolve_bdc_properties(
            properties,
            self.resources.as_ref(),
            self.document,
        )
    }

    /// Resolve a named color space from the /Resources /ColorSpace dictionary.
    ///
    /// PDF content streams reference color spaces by name (e.g. `cs /CS1`).
    /// Device color spaces like "DeviceRGB" are built-in, but Separation and
    /// DeviceN color spaces live in the page resources:
    ///
    /// Returns the resolved color space array if the name refers to a resource entry.
    fn resolve_color_space(&self, name: &str) -> Option<Vec<Object>> {
        let res_dict = self.resource(self.resources.as_ref()?)?;
        let cs_dict = self.resource(res_dict.as_dict()?.get("ColorSpace")?)?;
        let resolved = self.resource(cs_dict.as_dict()?.get(name)?)?;
        resolved.as_array().cloned()
    }

    /// Check if a color space name refers to an excluded ink.
    ///
    /// Resolves the color space from resources and checks:
    /// - `[/Separation /InkName /AlternateCS /TintTransform]` — single ink name
    /// - `[/DeviceN [/Ink1 /Ink2 ...] /AlternateCS /TintTransform]` — multiple ink names
    ///
    /// Returns true if any ink name in the color space matches `excluded_inks`.
    ///
    /// **Note:** For DeviceN, this is all-or-nothing — if any ink matches, the
    /// entire color space is treated as excluded. Tint values are not evaluated.
    fn is_excluded_ink_color_space(&self, name: &str) -> bool {
        if self.excluded_inks.is_empty() {
            return false;
        }
        if let Some(cs_array) = self.resolve_color_space(name) {
            if cs_array.len() >= 2 {
                if let Some(cs_type) = cs_array[0].as_name() {
                    // §8.6.6.2 / §8.6.6.3: the colorant slot (Separation's
                    // ink-name, DeviceN's names array) can be an indirect
                    // reference. Some subsetters share the names list across
                    // multiple DeviceN spaces, emitting
                    // `[/DeviceN 4 0 R /DeviceCMYK <attrs>]` where `4 0 R`
                    // points to the actual names list. Resolve before
                    // pattern-matching.
                    let deref = |obj: &Object| -> Object {
                        match (obj.as_reference(), self.document) {
                            (Some(r), Some(d)) => d.load_object(r).unwrap_or_else(|_| obj.clone()),
                            _ => obj.clone(),
                        }
                    };
                    match cs_type {
                        "Separation" => {
                            // [/Separation /InkName /AlternateCS /TintTransform]
                            let name_obj = deref(&cs_array[1]);
                            if let Some(ink_name) = name_obj.as_name() {
                                return self.excluded_inks.contains(ink_name);
                            }
                        }
                        "DeviceN" => {
                            // [/DeviceN <names-array> /AlternateCS /TintTransform <attrs>]
                            let names_obj = deref(&cs_array[1]);
                            if let Some(ink_names) = names_obj.as_array() {
                                return ink_names.iter().any(|obj| {
                                    obj.as_name()
                                        .map(|n| self.excluded_inks.contains(n))
                                        .unwrap_or(false)
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        false
    }

    /// Check whether a BDC properties dict represents an excluded OCG or OCMD.
    ///
    /// Thin delegate to [`crate::optional_content::check_ocg_excluded`] — that
    /// module is the single source of truth for OCG/OCMD evaluation, including
    /// OCMD `/P` visibility-policy handling.
    fn check_ocg_excluded(&self, props_dict: &std::collections::HashMap<String, Object>) -> bool {
        let doc = match self.document {
            Some(d) => d,
            None => return false,
        };
        crate::optional_content::check_ocg_excluded(props_dict, doc, &self.excluded_layers)
    }

    /// Return the innermost active `/ActualText`, alongside a flag
    /// indicating whether it has ALREADY been emitted in the current
    /// MC scope.
    ///
    /// Per ISO 32000-1:2008 §14.9.4 the `/ActualText` of a marked-
    /// content sequence replaces the ENTIRE sequence — even if the
    /// sequence contains multiple `Tj` / `TJ` operators the replacement
    /// is emitted ONCE.
    ///
    /// Returns `(text, already_emitted)`:
    /// - `(Some(text), false)` on the FIRST show-text inside a scope
    ///   that carries `/ActualText` — the caller should emit `text`
    ///   AND mark the scope's `actual_text_emitted` via
    ///   [`Self::mark_actual_text_emitted`].
    /// - `(Some(text), true)` on subsequent show-text operators inside
    ///   the same scope — the caller must suppress emission entirely
    ///   (no raw glyphs, no replacement). The text matrix advance
    ///   still runs so positioning stays consistent.
    /// - `(None, _)` when no `/ActualText` is active.
    fn peek_current_actual_text(&self) -> (Option<String>, bool) {
        let place = self.inside().actual_text;
        match place.and_then(|place| self.marked_content_stack.get(place)) {
            Some(ctx) => (ctx.actual_text.clone(), ctx.actual_text_emitted),
            None => (None, false),
        }
    }

    /// Shaped words may have one complete logical destination and a
    /// sequence of explicit empty destinations on the other glyphs. Read
    /// the single replacement once, before TJ positions split the word.
    /// A missing entry, a second nonempty one or an ordinary LTR string
    /// still follows the normal decoding path.
    fn rtl_replacement<'a>(&self, strings: impl Iterator<Item = &'a [u8]>) -> Option<String> {
        let font = self.state_stack.current().font.as_deref()?;
        let map = font.to_unicode.as_ref()?.get()?;
        if map.empty_sources.is_empty() {
            return None;
        }
        let mut replacement = None;
        let mut continuation = false;
        let mut leading_space = false;
        for bytes in strings {
            if bytes.len() > 32767 {
                return None;
            }
            for (code, width) in TextCharIter::new(bytes, Some(font)) {
                let key = (u32::from(code), width);
                if map.empty_sources.contains(&key) {
                    if !continuation && replacement.is_none() {
                        leading_space = font.text_for_width(key.0, key.1).as_deref() == Some(" ");
                    }
                    continuation = true;
                } else {
                    let value = map.get_with_width(key.0, key.1)?;
                    if replacement.is_some()
                        || value
                            .chars()
                            .filter(|&c| crate::text::bidi::rtl_letter(c))
                            .nth(1)
                            .is_none()
                    {
                        return None;
                    }
                    replacement = Some(value.into_owned());
                }
            }
        }
        let mut word = replacement.filter(|_| continuation)?;
        // The physical leading space of a visual RTL word can be the
        // last character of its logical replacement. It separates this
        // run from the preceding one at the left edge of the span.
        if leading_space && word.ends_with(' ') && !word.starts_with(' ') {
            word.pop();
            word.insert(0, ' ');
        }
        Some(word)
    }

    /// Added by DocTwill: whether a soft hyphen stands for blanks alone. InDesign names
    /// one at each place where a word may be divided, and writes a blank: nothing is
    /// printed, and the pen goes back for the next letter. A hyphen that shows is drawn.
    fn unprinted_hyphen<'a>(
        &self,
        replacement: &str,
        mut strings: impl Iterator<Item = &'a [u8]>,
    ) -> bool {
        let font = self.state_stack.current().font.as_deref();
        replacement.trim() == "\u{ad}"
            && font.is_some_and(|font| {
                strings.all(|bytes| {
                    TextCharIter::new(bytes, Some(font)).all(|(code, width)| {
                        let text = font.glyph_text(u32::from(code), width);
                        text.is_some_and(|text| text.trim().is_empty())
                    })
                })
            })
    }

    /// Mark the innermost scope's `/ActualText` as emitted. See
    /// [`Self::peek_current_actual_text`].
    fn mark_actual_text_emitted(&mut self) {
        if let Some(ctx) = self.replaced_sequence() {
            ctx.actual_text_emitted = true;
        }
    }

    /// Show `replacement`, the `/ActualText` of a marked-content sequence,
    /// in place of the glyphs over which `draw` moves the pen (ISO 32000-1,
    /// 14.9.4). The pen goes where the drawn glyphs take it, never by the
    /// widths that the replacement's letters would have in the font: one
    /// glyph may name two letters, two glyphs one letter, and the codes of
    /// the letters are no codes of the font. The replacement's characters
    /// share the extent of the drawn glyphs, as the letters of a ligature
    /// share the extent of its glyph.
    fn show_replacement(
        &mut self,
        replacement: &str,
        draw: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let state = self.state_stack.current();
        let (ctm, tm) = (state.ctm, state.text_matrix);
        let device = |x: f32, y: f32| {
            let p = tm.transform_point(x, y);
            let p = ctm.transform_point(p.x, p.y);
            (p.x, p.y)
        };
        let origin = device(0.0, 0.0);
        let unit = if state.text_wmode == 0 {
            device(1.0, 0.0)
        } else {
            device(0.0, 1.0)
        };
        let along = (unit.0 - origin.0, unit.1 - origin.1);
        let combined = ctm.multiply(&tm);
        let size = state.font_size * (combined.d * combined.d + combined.b * combined.b).sqrt();
        let template = TextChar {
            char: ' ',
            bbox: Rect::new(origin.0, origin.1, 0.0, size),
            font_size: size,
            origin_x: origin.0,
            origin_y: origin.1,
            rotation_degrees: combined.b.atan2(combined.a).to_degrees(),
            advance_width: 0.0,
        };
        let first = self.chars.len();
        if self.can_emit(template.bbox) {
            // The limit of a string (ISO 32000-1, C.2) bounds the letters too.
            for c in replacement
                .chars()
                .filter(|c| *c != '\0' && (!c.is_control() || matches!(c, '\t' | '\n' | '\r')))
                .take(32_767)
            {
                self.chars.push(TextChar {
                    char: c,
                    ..template.clone()
                });
            }
        }
        draw(self)?;
        let replaced = Replaced {
            first,
            end: self.chars.len(),
            origin,
            along,
            size,
        };
        self.place_replacement(replaced, false);
        if let Some(ctx) = self.replaced_sequence() {
            ctx.replaced = Some(replaced);
        }
        Ok(())
    }

    /// Spread the characters of the innermost `/ActualText` again, over all
    /// glyphs that its scope has drawn so far on the line where it began.
    fn stretch_replacement(&mut self) {
        let replaced = self.replaced_sequence().and_then(|ctx| ctx.replaced);
        if let Some(replaced) = replaced {
            self.place_replacement(replaced, true);
        }
    }

    /// Put the characters of a replacement evenly from where its glyphs
    /// begin to where the pen stands now. A pen that went back or to
    /// another line leaves a stretched replacement where it was.
    fn place_replacement(&mut self, replaced: Replaced, stretch: bool) {
        let Replaced {
            first,
            end,
            origin,
            along,
            size,
        } = replaced;
        if first >= end || end > self.chars.len() {
            return;
        }
        let state = self.state_stack.current();
        let pen = state.text_matrix.transform_point(0.0, 0.0);
        let pen = state.ctm.transform_point(pen.x, pen.y);
        let (vx, vy) = (pen.x - origin.0, pen.y - origin.1);
        let unit = along.0 * along.0 + along.1 * along.1;
        if !(unit > 0.0 && unit.is_finite() && vx.is_finite() && vy.is_finite()) {
            return;
        }
        let advance = (vx * along.0 + vy * along.1) / unit;
        let across = (vx * along.1 - vy * along.0).abs() / unit.sqrt();
        if stretch && (advance < 0.0 || across > 0.5 * size) {
            return;
        }
        let n = (end - first) as f32;
        // Widths in device space as show_text gives them: text-space width
        // times the horizontal scale of the matrix.
        let width = (advance / n).abs() * along.0.abs();
        for (i, ch) in self.chars[first..end].iter_mut().enumerate() {
            let k = i as f32 / n;
            let (x, y) = (origin.0 + vx * k, origin.1 + vy * k);
            ch.bbox = Rect::new(x, y, width, ch.bbox.height);
            ch.origin_x = x;
            ch.origin_y = y;
            ch.advance_width = width;
        }
    }

    /// Add a font to the extractor.
    ///
    /// Fonts must be added before processing content streams that reference them.
    ///
    /// # Arguments
    ///
    /// * `name` - The font resource name (e.g., "F1", "TT1")
    /// * `font` - The font information
    pub fn add_font(&mut self, name: String, font: FontInfo) {
        self.add_font_shared(name, Arc::new(font));
    }

    /// Add a pre-shared font (Arc-wrapped) to the extractor. Avoids deep cloning.
    pub(crate) fn add_font_shared(&mut self, name: String, font: Arc<FontInfo>) {
        self.fonts.insert(name, font);
    }

    /// Modified by DocTwill: add the fonts of a list. The first list is not
    /// copied.
    pub(crate) fn add_fonts(&mut self, list: Arc<FontList>) {
        if self.fonts.list().is_empty() {
            self.fonts = list.into();
            return;
        }
        for (name, font) in list.iter() {
            self.add_font_shared(name.clone(), Arc::clone(font));
        }
    }

    /// Modified by DocTwill: the fonts that were loaded.
    pub(crate) fn into_fonts(self) -> FontSet {
        self.fonts
    }

    /// Return the current font set for caching purposes.
    pub(crate) fn font_list(&self) -> Arc<FontList> {
        Arc::clone(self.fonts.list())
    }

    /// ISO 32000-1 §9.6.4 names a subset with six uppercase ASCII
    /// letters and a plus sign before the original PostScript name.
    fn strip_subset(name: &str) -> &str {
        if name.len() > 7
            && name.as_bytes()[6] == b'+'
            && name.as_bytes()[..6].iter().all(u8::is_ascii_uppercase)
        {
            &name[7..]
        } else {
            name
        }
    }

    /// Extract text from a content stream.
    ///
    /// Parses the content stream and executes operators to extract positioned
    /// characters with Unicode mappings and font information.
    ///
    /// # Arguments
    ///
    /// * `content_stream` - The raw content stream data (should be decoded first)
    ///
    /// # Returns
    ///
    /// A vector of TextChar structures containing positioned characters.
    ///
    /// # Errors
    ///
    /// Returns an error if the content stream cannot be parsed.
    ///
    /// Extract text as complete spans (PDF spec compliant).
    ///
    /// This is the recommended method for text extraction. It extracts complete
    /// text strings as the PDF provides them via Tj/TJ operators, following the
    /// PDF specification ISO 32000-1:2008.
    ///
    /// # Benefits
    /// - Avoids overlapping character issues
    /// - Preserves PDF's text positioning intent
    /// - More robust for complex layouts
    /// - Matches industry best practices
    ///
    /// # Arguments
    ///
    /// * `content_stream` - The PDF content stream data
    ///
    /// # Returns
    ///
    /// Vector of TextSpan objects in reading order
    pub fn extract_text_spans(&mut self, content_stream: &[u8]) -> Result<Vec<TextSpan>> {
        Ok(self.read_spans(content_stream, false)?.0)
    }

    /// The raised and lowered runs of the body that was read last.
    pub(crate) fn take_raised(&mut self) -> Option<super::raised::Scripts> {
        self.raised.take()
    }

    /// How far the raised and lowered figures of that body stood above the line
    /// of their word, by the number of the run.
    pub(crate) fn take_figures(&mut self) -> Vec<(usize, f32)> {
        std::mem::take(&mut self.figures)
    }

    /// The page reader lays out separately placed drawings as blocks. A
    /// caller asking for just spans still receives all the visible text.
    pub(crate) fn read_spans(
        &mut self,
        content_stream: &[u8],
        separate: bool,
    ) -> Result<(Vec<TextSpan>, Vec<Vec<TextSpan>>)> {
        // Enable span extraction mode
        self.extract_spans = true;
        self.spans.clear();
        self.span_fonts.clear();
        self.spacing_after.clear();
        self.painted_again.clear();
        self.unnamed.clear();
        self.arabic_runs.clear();
        self.arabic_proofs.clear();
        self.reversed_chars_runs.clear();
        self.placements.clear();

        self.run_content_stream(content_stream)?;

        // Flush any remaining Tj buffer at end of content stream
        self.flush_tj_span_buffer()?;

        self.resolve_arabic_forms();
        self.turn_hidden_layer();

        if let (Some(doc), Some(crate::structure::McidScope::Page(page))) =
            (self.document, self.mcid_scope_stack.first())
        {
            super::unnamed::mark(&mut self.spans, &self.unnamed, &self.span_fonts);
            let before = self.spans.len();
            doc.omit_unmapped(
                *page as usize,
                self.appearance,
                &mut self.spans,
                &self.span_fonts,
            );
            if self.spans.len() != before && self.placements.is_empty() {
                // A form can bind the same resource name as its caller.
                // Keep each surviving span paired with the actual font.
                let (mut after, mut again) = (HashMap::new(), Vec::new());
                self.span_fonts = self
                    .spans
                    .iter_mut()
                    .enumerate()
                    .map(|(n, span)| {
                        let old = std::mem::replace(&mut span.sequence, n);
                        after.extend(self.spacing_after.get(&old).map(|&after| (n, after)));
                        again.extend(self.painted_again.binary_search(&old).ok().map(|_| n));
                        self.span_fonts[old].clone()
                    })
                    .collect();
                (self.spacing_after, self.painted_again) = (after, again);
            }
        }

        let mut drawings = if separate {
            self.separate_drawings()
        } else {
            Vec::new()
        };
        for drawing in &mut drawings {
            std::mem::swap(&mut self.spans, drawing);
            struck_signs::join(&mut self.spans);
            vowel_signs::join(&mut self.spans, &self.span_fonts);
            self.detect_rtl_draw_direction();
            self.simple_sort_spans();
            self.deduplicate_overlapping_spans(&[]);
            std::mem::swap(&mut self.spans, drawing);
        }

        // Merge consecutive rotated glyph spans emitted in separate `BT..ET`
        // blocks (e.g. SolidWorks/AutoCAD/Matplotlib rotated dimensions and
        // axis labels) while spans are still in content-stream draw order,
        // before `sort_spans_by_reading_order` flips +90° runs backward.
        self.merge_rotated_glyph_spans();

        // A diagonal run has no horizontal baseline. Separate it before
        // columns, raised letters and overprints are decided, even when
        // the same words are painted at the same origin in both directions.
        let slanted: Vec<_> = self.spans.extract_if(.., |s| s.is_slanted()).collect();
        struck_signs::join(&mut self.spans);
        vowel_signs::join(&mut self.spans, &self.span_fonts);

        rtl_spaces::scan(&mut self.spans, &self.span_fonts);
        rtl_spaces::close(&mut self.spans);

        // Detect RTL glyph DRAW DIRECTION on the raw stream order, BEFORE the
        // reading-order sort destroys it (ISO 32000-1 §14.8.2.3.3 method 1).
        let has_rtl = self.detect_rtl_draw_direction();
        if has_rtl {
            self.join_rtl_number_fields();
        }

        // Sort spans by reading order (top-to-bottom, left-to-right)
        if log::log_enabled!(log::Level::Debug) {
            let space_spans = self
                .spans
                .iter()
                .filter(|s| s.text.chars().all(|c| c.is_whitespace()))
                .count();
            let offset_semantic = self.spans.iter().filter(|s| s.offset_semantic).count();
            log::debug!(
                "Before sort_spans_by_reading_order(): {} spans total, {} space-only, {} offset_semantic=true",
                self.spans.len(),
                space_spans,
                offset_semantic
            );
        }

        // A dropped initial spans several lines. Identify it before
        // the first words of those lines can be mistaken for scripts.
        drop_initial::place(&mut self.spans);

        // Snap super/subscript glyph spans onto the baseline of an
        // adjacent base span BEFORE row-aware sorting. PDFs raise
        // or lower the text matrix via the `Ts` (text-rise) operator
        // for super/subscripts (§9.3.7); the rendered glyphs end up
        // at a Y offset of typically 0.3–0.5 × font_size from the
        // baseline. Without the snap, sorting groups all raised
        // glyphs into a separate Y-band above the body, producing
        // output like `"1,2 ★ 3,4 5 / Chibueze, …"` instead of
        // `"Chibueze,1,2★ Caleb,3,4† …"`.
        // Small-unit Type 3 fonts often paint whole paragraphs under a
        // reflected text matrix. Keep the paragraph's original frame for
        // layout. A lone sign or raised number needs the effective glyph
        // orientation now, before deciding whether it is part of a word.
        for s in &mut self.spans {
            if s.mirrored
                && s.rotation_degrees == 0.
                && s.wmode == 0
                && s.text.chars().nth(1).is_none()
                && !s.text.contains(char::is_alphabetic)
                && self
                    .span_fonts
                    .get(s.sequence)
                    .and_then(|f| f.as_ref())
                    .is_some_and(|font| font.turns_over && font.font_matrix_a.abs() < 0.01)
            {
                s.mirrored = false;
            }
        }
        scripts::open_lines(&mut self.spans, &self.spacing_after);
        large_signs::set(&mut self.spans);
        // The heights are lost with the snap.
        self.raised = super::raised::find(&self.spans, &self.spacing_after);
        let heights = self.snap_superscript_baselines();
        if let Some(raised) = &mut self.raised {
            raised.settle(&mut self.spans);
        }

        self.sort_spans_by_reading_order();

        // Deduplicate overlapping spans
        traced::drop_copies(&mut self.spans, &heights, &self.painted_again);
        self.deduplicate_overlapping_spans(&heights);

        // Merge adjacent spans on the same line to reconstruct complete words
        Self::settle_blanks(&mut self.spans);
        if let (None, Some(doc), Some(crate::structure::McidScope::Page(page))) = (
            self.appearance,
            self.document,
            self.mcid_scope_stack.first(),
        ) {
            doc.join_printed_numbers(*page as usize, &mut self.spans);
        }
        self.merge_adjacent_spans(has_rtl);
        self.figures = scripts::figures(&self.spans, &heights);

        if !slanted.is_empty() {
            let mut body = std::mem::replace(&mut self.spans, slanted);
            self.deduplicate_overlapping_spans(&[]);
            body.append(&mut self.spans);
            self.spans = body;
        }

        // The words are whole now, and each run still knows its font.
        indic_order::repair(&mut self.spans, &self.span_fonts);
        let runs = self.spans.iter_mut().chain(drawings.iter_mut().flatten());
        let coded = old_fonts::read(runs, &self.span_fonts);
        if let (Some(doc), Some(crate::structure::McidScope::Page(page))) =
            (self.document, self.mcid_scope_stack.first())
        {
            doc.note_coded(*page as usize, &coded);
        }

        // Resolve metadata from the same font that decoded these bytes.
        for span in self.spans.iter_mut().chain(drawings.iter_mut().flatten()) {
            if let Some(font) = &self.span_fonts[span.sequence] {
                if !font.base_font.is_empty() {
                    span.font_name.clone_from(&font.base_font);
                }
                span.provenance = Some(font.best_mapping_provenance());
            }
        }
        self.span_fonts.clear();

        Ok((std::mem::take(&mut self.spans), drawings))
    }

    /// Isolate drawings before words, columns and tables are inferred.
    /// A whole page can itself be a placement with just running matter
    /// outside it, or its articles are placements one by one. In that case
    /// keep the normal paragraph reading order.
    fn separate_drawings(&mut self) -> Vec<Vec<TextSpan>> {
        self.placements.retain(|(range, _)| !range.is_empty());
        if self.placements.is_empty() {
            return Vec::new();
        }
        if let (Some(doc), Some(crate::structure::McidScope::Page(page))) =
            (self.document, self.mcid_scope_stack.first())
        {
            self.spans.retain(doc.on_page(*page as usize));
        }
        let regions = &self.placements;
        let mut at = 0;
        let mut drawings = Vec::new();
        let mut last = None;
        let mut body = Vec::new();
        for span in self.spans.drain(..) {
            while at < regions.len() && span.sequence >= regions[at].0.end {
                at += 1;
            }
            if regions
                .get(at)
                .is_some_and(|(r, _)| r.contains(&span.sequence))
            {
                if last != Some(at) {
                    drawings.push(Vec::new());
                    last = Some(at);
                }
                drawings.last_mut().unwrap().push(span);
            } else {
                body.push(span);
            }
        }
        drawings.retain(|spans| spans.iter().any(|s| !s.text.trim().is_empty()));
        // An entire spread can consist of several imported pages. A
        // figure or artifact with surrounding text is its own illustration,
        // even when the only other text is a heading in the upper margin.
        let whole = body.iter().all(|s| s.text.trim().is_empty());
        let margins_only = || {
            if !matches!(regions.as_slice(), [(_, false)]) {
                return false;
            }
            let page = self.mcid_scope_stack.first().and_then(|scope| match scope {
                crate::structure::McidScope::Page(p) => {
                    self.document?.get_page_media_box(*p as usize).ok()
                }
                _ => None,
            });
            page.is_some_and(|(x, y, right, top)| {
                body.iter().all(|s| {
                    let mut rect = s.bbox;
                    rect.y -= y;
                    s.text.trim().is_empty()
                        || crate::PdfDocument::in_chrome_band(&rect, right - x, top - y, false)
                })
            })
        };
        let mut texts: Vec<bool> = vec![whole || margins_only(); drawings.len()];
        if !texts.contains(&true) {
            // The articles of a page can each be placed, marked as a figure or not. If they are most of what it says,
            // they are its text.
            texts = drawings
                .iter()
                .map(|spans| placed::is_text(spans))
                .collect();
            let mut letters = [placed::letters(&body), 0];
            for (spans, &text) in drawings.iter().zip(&texts) {
                letters[usize::from(text)] += placed::letters(spans);
            }
            if letters[1] <= letters[0] {
                texts.fill(false);
            }
        }
        if texts.contains(&true) {
            let (articles, others): (Vec<_>, Vec<_>) =
                drawings.into_iter().zip(texts).partition(|(_, text)| *text);
            body.extend(articles.into_iter().flat_map(|(spans, _)| spans));
            body.sort_by_key(|s| s.sequence);
            drawings = others.into_iter().map(|(spans, _)| spans).collect();
        }
        self.spans = body;
        drawings
    }

    /// Feed a content stream's operators to `execute_operator`.
    ///
    /// The single parser dispatch for every extraction mode (chars, spans,
    /// Form XObject recursion). The modes must differ only in how
    /// `execute_operator` handles the show-text operators, never in which
    /// operators reach it: char and span mode once used different parsers
    /// (`parse_content_stream_text_only` vs `parse_and_execute_text_only`),
    /// which reconstruct the graphics state around a text region by different
    /// routes, so they could agree on every text operator and still hand the
    /// extractor a different CTM. On govdocs_003_003181.pdf page 4 that cost
    /// a 90°-rotated chart axis: char mode returned 2322 glyphs, all at
    /// rotation 0, where span mode saw 2590 glyphs, 122 at 90°.
    /// Whether this extraction carries an **emission filter** — a caller
    /// decision about what to leave out of the result.
    ///
    /// Every such filter is evaluated against interpreted state that the
    /// text-only parser's >256 KB prescan route does not deliver: it keeps
    /// only `BT..ET`/`Do` regions and the marks that are open there, and
    /// discards everything else between them.
    /// Ink filtering needs the colour operators (`cs`, `rg`, `g`, `k`); layer
    /// exclusion must hold for a damaged stream too, whose `BDC`/`EMC` pairs
    /// two scans may count differently. Both therefore take the full parser.
    ///
    /// This is one predicate rather than a condition per filter because the
    /// list had already been forgotten once: the gate tested inks alone, so
    /// `set_excluded_layers()` was silently ignored above the threshold — the
    /// caller asked for exclusion, got no error, and got the content. A new
    /// filter is added here, with its reason, or it inherits the same defect.
    ///
    /// This localises the class; it does not close it. ISO 32000-1:2008
    /// §8.11.3 requires that when optional content is hidden "the content
    /// shall not be drawn" while "graphics state operations … shall still be
    /// applied", so visibility is a decision about marking the page, taken
    /// after interpretation — never a licence to stop parsing. The structural
    /// answer is one sequential interpreter with suppression at emission,
    /// which retires this predicate along with the prescan branch.
    fn has_emission_filter(&self) -> bool {
        !self.excluded_inks.is_empty() || !self.excluded_layers.is_empty()
    }

    fn run_content_stream(&mut self, content_stream: &[u8]) -> Result<()> {
        let outer = (self.columns.take(), self.lost_codes.take());
        let result = self.run_operators(content_stream);
        (self.columns, self.lost_codes) = outer;
        result
    }

    /// Added by DocTwill: find out what the codes of the page are, once a string has no font.
    fn look_for_codes(&mut self, op: &Operator, content: &[u8]) {
        let is_known = self.lost_codes.is_some() || self.state_stack.current().font.is_some();
        if is_known || lost_font::strings(op).is_empty() {
            return;
        }
        let mut codes = lost_font::Codes::default();
        // What cannot be read of the page says nothing.
        let _ = execute_with_recovery(content, |op| {
            lost_font::strings(&op)
                .iter()
                .for_each(|text| codes.add(text));
            Ok(())
        });
        self.lost_codes = Some(codes.are_characters());
    }

    /// Look for words spread over cells, once an array may hold one.
    fn look_for_columns(&mut self, op: &Operator, content: &[u8]) {
        if let (None, Operator::TJ { array }) = (&self.columns, op) {
            if spread(array) {
                self.columns = Some(Columns::find(content, &self.fonts));
            }
        }
    }

    /// Which moves of an array part words, if its letters fill cells.
    fn parted(&self, array: &[TextElement]) -> Option<Parted> {
        let state = self.state_stack.current();
        let plain = state.char_space == 0.0 && state.word_space == 0.0 && state.text_wmode == 0;
        let columns = self.columns.as_ref().filter(|_| plain)?;
        columns.parted(array, state.font.as_deref()?, state.font_size.abs())
    }

    fn run_operators(&mut self, content_stream: &[u8]) -> Result<()> {
        // The large-stream pre-scan visits isolated text objects and can
        // lose an enclosing placement or clip, also in a nested form.
        let drawing =
            self.inside_placed_pdf || memchr::memmem::find(content_stream, b"PlacedPDF").is_some();
        let lost = if self.has_emission_filter() || drawing {
            execute_with_drawings(content_stream, |op| {
                if self.state_stack.is_full() || drawing && self.clip_points(&op) {
                    return Ok(());
                }
                self.look_for_columns(&op, content_stream);
                self.look_for_codes(&op, content_stream);
                self.execute_operator(op)
            })?
        } else {
            execute_with_recovery(content_stream, |op| {
                if self.state_stack.is_full() {
                    return Ok(());
                }
                self.look_for_columns(&op, content_stream);
                self.look_for_codes(&op, content_stream);
                self.execute_operator(op)
            })?
        };
        if let Some(document) = self.document {
            if lost.operand {
                document.note_incomplete_operands();
            }
            if let (true, Some(crate::structure::McidScope::Page(page))) = (
                lost.rest || self.state_stack.is_full(),
                self.mcid_scope_stack.first(),
            ) {
                document.note_unread_rest(*page as usize);
            }
        }
        Ok(())
    }

    /// A placed drawing often has a rounded frame. A Bézier curve
    /// stays inside its control hull (§8.5.2.2), so a label entirely
    /// outside these bounds cannot show. Use only with the full parser,
    /// which supplies every path segment, including before the tag.
    fn clip_points(&mut self, op: &Operator) -> bool {
        let ctm = self.state_stack.current().ctm;
        let mut add = |x, y| {
            let p = ctm.transform_point(x, y);
            let point = Rect::new(p.x, p.y, 0., 0.);
            self.pending_clip = Some(self.pending_clip.map_or(point, |r| r.union(&point)));
        };
        match *op {
            Operator::MoveTo { x, y } | Operator::LineTo { x, y } => add(x, y),
            Operator::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                add(x1, y1);
                add(x2, y2);
                add(x3, y3);
            }
            Operator::CurveToV { x2, y2, x3, y3 }
            | Operator::CurveToY {
                x1: x2,
                y1: y2,
                x3,
                y3,
            } => {
                add(x2, y2);
                add(x3, y3);
            }
            _ => return false,
        }
        true
    }

    /// Extract individual characters from a PDF content stream.
    ///
    /// This is a low-level method that extracts characters one by one.
    /// For most use cases, prefer using `extract_text_spans()` which groups
    /// characters into text spans according to PDF semantics.
    pub fn extract(&mut self, content_stream: &[u8]) -> Result<Vec<TextChar>> {
        self.extract_into_self(content_stream)?;
        Ok(self.chars.clone())
    }

    /// Run the character extraction and leave the result in `self.chars`.
    fn extract_into_self(&mut self, content_stream: &[u8]) -> Result<()> {
        // Enable character extraction mode
        self.extract_spans = false;
        self.chars.clear();
        self.spans.clear(); // Ensure spans are clear so they don't poison xobject_spans_cache
        self.placements.clear();

        self.run_content_stream(content_stream)?;

        self.finish_chars();
        Ok(())
    }

    fn finish_chars(&mut self) {
        self.sort_by_reading_order();
        self.deduplicate_overlapping_chars();
    }

    /// Try to capture character positions while interpreting the span operators.
    /// The limit is in bytes of glyph storage, including spare vector capacity.
    pub(crate) fn collect_glyphs(&mut self, bytes: usize) {
        self.glyph_limit = bytes / std::mem::size_of::<TextChar>();
    }

    pub(crate) fn take_glyphs(&mut self) -> Option<Vec<TextChar>> {
        if self.glyph_limit == 0 {
            return None;
        }
        self.finish_chars();
        Some(std::mem::take(&mut self.chars))
    }

    /// Return the extracted glyphs without copying the buffer.
    pub fn extract_owned(&mut self, content_stream: &[u8]) -> Result<Vec<TextChar>> {
        self.extract_into_self(content_stream)?;
        Ok(std::mem::take(&mut self.chars))
    }

    /// Deduplicate overlapping characters on the same line.
    ///
    /// Some PDFs render text multiple times at slightly different X positions
    /// (e.g., for bold effect or shadowing). This causes garbled text output when
    /// all renders are extracted. We keep only one character when multiple chars
    /// at nearly the same position exist.
    ///
    /// Heuristic: If two consecutive characters on the same line (Y rounded to
    /// integer) overlap by a fraction of their own advance width, keep only the
    /// first one.
    ///
    /// The threshold is expressed as a fraction of the glyph's `advance_width`
    /// (see [`Self::DEDUP_OVERLAP_RATIO`]) rather than an absolute point
    /// value. Real rendering duplicates (stroke+fill, bold shadow,
    /// outline+fill) sit at nearly identical positions — well under 30 % of
    /// one advance apart. Legitimate adjacent doublets of narrow glyphs
    /// (`ll`, `rr`, `II`, `ii` at small font sizes) are separated by one
    /// full advance; an absolute threshold of e.g. 2 pt would wrongly
    /// collapse them on fonts where a narrow glyph's advance drops below
    /// ~2 pt (e.g. Helvetica at ≤ 9 pt).
    ///
    /// Capped at [`Self::DEDUP_OVERLAP_CAP_PT`] to preserve the existing
    /// behaviour for pathologically oversized advance values, and falls
    /// back to `bbox.width` when `advance_width` is missing from the font
    /// dictionary.
    fn deduplicate_overlapping_chars(&mut self) {
        if self.chars.is_empty() {
            return;
        }

        let before = self.chars.len();
        // The last letter that was kept, and where it stands.
        let mut prev: Option<(char, f32, f32)> = None;

        // Retained in place: the predicate only looks back at the previously
        // kept glyph, which `retain`'s in-order visit preserves.
        self.chars.retain(|ch| {
            let (x, y) = (ch.bbox.x, ch.bbox.y);

            // Same character, same line, and within a threshold horizontally
            let should_skip = prev.is_some_and(|(prev_ch, prev_x, prev_y)| {
                // Reference width: advance_width if known, else bbox.width,
                // else the legacy cap (keeps behaviour for pathological
                // inputs without advance metrics).
                let threshold = || {
                    let ref_width = if ch.advance_width > 0.0 {
                        ch.advance_width
                    } else if ch.bbox.width > 0.0 {
                        ch.bbox.width
                    } else {
                        Self::DEDUP_OVERLAP_CAP_PT
                    };
                    (ref_width * Self::DEDUP_OVERLAP_RATIO).min(Self::DEDUP_OVERLAP_CAP_PT)
                };
                ch.char == prev_ch
                    && (x - prev_x).abs() < threshold()
                    && y.round() as i32 == prev_y.round() as i32
            });

            if !should_skip {
                prev = Some((ch.char, x, y));
            } else {
                log::trace!(
                    "Deduplicating overlapping char '{}' at X={:.1}, Y={:.1} (too close to previous)",
                    ch.char,
                    x,
                    ch.bbox.y
                );
            }
            !should_skip
        });

        log::debug!(
            "Deduplicated {} overlapping characters ({} -> {} chars)",
            before - self.chars.len(),
            before,
            self.chars.len()
        );
    }

    /// Snap super/subscript glyph spans onto the baseline of an
    /// adjacent base span so downstream row-aware sorting keeps
    /// them inline.
    ///
    /// PDF §9.3.7 defines text rise (`Ts`) as a per-text-state
    /// vertical offset added to the rendering position; the
    /// resulting glyphs sit above (super) or below (sub) the
    /// surrounding baseline. The raw extracted bbox preserves
    /// that offset, so sorting by Y descending interprets a
    /// superscript line of affiliation markers (`1,2 ★ 3,4 …`)
    /// as a row that precedes the author names that they actually
    /// annotate. Snapping each candidate's Y to the matched base
    /// puts them back in the same Y-band.
    ///
    /// A span is a snap candidate when its Y is above or below a base by
    /// ≤ 50 % of the base's font_size, and either:
    /// - it is raised, its font_size is < 85 % of the base's, and its X
    ///   falls between the base's right edge and one base font_size
    ///   beyond (the position a superscript would appear when typeset
    ///   directly after the base); one that touches the base may stand
    ///   [`SCRIPT_RISE`] high; or
    /// - it is raised by exactly half an em, about as large as the base, short,
    ///   and starts right where the base ends. WeasyPrint sets every `<sup>`
    ///   and `<sub>` half an em of its own size off the line, and its smaller
    ///   size is often more than nine tenths of the size around it; or
    /// - it is short and holds a letter or digit (an index or an exponent,
    ///   not an accent or a stop drawn apart), is lowered, smaller than
    ///   the base or of its size, and starts right where the base ends
    ///   ([`SCRIPT_TOUCH`]). Producers set scripts by position without
    ///   rise or a smaller font (groff, Ghostscript), and a run of the
    ///   body's size half an em off a line is no line of its own.
    ///
    /// Smaller signs move by the word: a formula set glyph by glyph has the
    /// `q`, the `−` and the `1` of one index in runs of their own, and what is
    /// true of the first is true of the others. A sign on a sign goes to the
    /// line of the letter below both.
    ///
    /// The characters stay as drawn: a lowered `2` stays `2`.
    fn snap_superscript_baselines(&mut self) -> Vec<(usize, f32)> {
        let n = self.spans.len();
        if n < 2 {
            return Vec::new();
        }

        // Snapshot the read-side fields we need; the moves are made after
        // the loop, from the places as drawn.
        let snapshot: Vec<(f32, f32, f32, f32)> = self
            .spans
            .iter()
            .map(|s| (s.bbox.x, s.bbox.y, s.bbox.width, s.font_size))
            .collect();
        // The tests of a run's text are made only for a run set lower that
        // touches the end of a base, which few runs of a page are.
        let spans = &self.spans;
        // Short: at most SCRIPT_CHARS glyphs, a letter or a digit among them.
        let short = |i: usize| {
            let text = spans[i].text.trim();
            text.chars().take(SCRIPT_CHARS + 1).count() <= SCRIPT_CHARS
                && text.chars().any(char::is_alphanumeric)
        };
        // Signs that stand raised beside a word, as letters and digits do.
        let sign = |i: usize| {
            let text = spans[i].text.trim();
            let mut signs = text.chars().take(SCRIPT_CHARS);
            !text.is_empty() && signs.all(|c| "®™℠©*†‡§¶".contains(c))
        };
        // How a run ends: with a glyph at all, and with a digit.
        let ends = |j: usize| {
            let last = spans[j].text.chars().next_back();
            (
                last.is_some_and(|c| !c.is_whitespace()),
                last.is_some_and(|c| c.is_numeric()),
            )
        };
        let starts_digit = |i: usize| {
            spans[i]
                .text
                .trim_start()
                .chars()
                .next()
                .is_some_and(char::is_numeric)
        };
        // Set upright in horizontal writing, the only frame in which a run set
        // lower is a script.
        let upright = |i: usize| spans[i].wmode == 0 && spans[i].rotation_degrees == 0.0;
        // Whether the glyphs of a run are a full em wide on average, as the
        // glyphs of a square grid are, where rows and columns half an em
        // apart are common and none of them is a script.
        let full_width = |i: usize| {
            let glyphs = spans[i]
                .text
                .chars()
                .filter(|c| !c.is_whitespace())
                .count()
                .max(1);
            spans[i].bbox.width >= spans[i].font_size * 0.9 * glyphs as f32
        };
        // Whether a run goes on in another of its size on its own baseline that
        // starts where it ends with a glyph: such a run is a piece of a longer
        // word or index, and a piece moved alone would tear it. The runs are
        // put by baseline and start once, for the first run that needs it; a
        // spot that holds more runs than a word has letters counts as going
        // on, so a page of runs on one spot costs no more than one.
        let baseline = |y: f32| (y / PLACE_SLACK_PT).round() as i64;
        let starts: std::cell::OnceCell<std::collections::HashMap<i64, Vec<(f32, usize)>>> =
            std::cell::OnceCell::new();
        let continued = |i: usize| {
            let starts = starts.get_or_init(|| {
                let mut starts: std::collections::HashMap<i64, Vec<(f32, usize)>> =
                    std::collections::HashMap::new();
                for (idx, run) in snapshot.iter().enumerate() {
                    starts
                        .entry(baseline(run.1))
                        .or_default()
                        .push((run.0, idx));
                }
                for runs in starts.values_mut() {
                    runs.sort_by(|a, b| crate::utils::safe_float_cmp(a.0, b.0));
                }
                starts
            });
            let (x, y, w, fs) = snapshot[i];
            let (end, touch) = (x + w, fs * SCRIPT_TOUCH);
            (baseline(y) - 1..=baseline(y) + 1).any(|key| {
                let Some(runs) = starts.get(&key) else {
                    return false;
                };
                let from = runs.partition_point(|&(rx, _)| rx < end - touch);
                let mut near = 0;
                let mut goes_on = false;
                for &(_, k) in runs[from..]
                    .iter()
                    .take_while(|&&(rx, _)| rx <= end + touch)
                    .take(SCRIPT_CHARS + 1)
                {
                    near += 1;
                    goes_on |= k != i
                        && (snapshot[k].1 - y).abs() <= PLACE_SLACK_PT
                        && (snapshot[k].3 - fs).abs() < 0.01
                        && spans[k]
                            .text
                            .chars()
                            .next()
                            .is_some_and(|c| !c.is_whitespace());
                }
                goes_on || near > SCRIPT_CHARS
            })
        };

        // A valid base candidate `j` always has `y_offset = sy - by` in
        // `[-bfs*0.5, bfs*0.5]` up to the slack of places (see the gates
        // below), so `by` lies within `max_fs*0.5` of `sy`. Sort span indices by
        // Y once and, per candidate, binary-search that Y-window instead of
        // rescanning all spans — this turns the previous O(n²) double loop
        // (which hung for >30 s on archive.org / Google-Books pages whose
        // invisible hOCR layer emits thousands of spans, #575) into roughly
        // O(n log n + n·window). The window is a strict superset of the
        // acceptable bases, so the result is identical to the full scan.
        let max_fs = snapshot.iter().map(|s| s.3).fold(0.0f32, f32::max);
        let regular_sizes = snapshot.iter().all(|s| s.3.is_finite());
        let max_half_em = max_fs * 0.5;
        let max_rise = max_fs * SCRIPT_RISE;
        let mut by_order: Vec<usize> = (0..n).collect();
        by_order.sort_by(|&a, &b| crate::utils::safe_float_cmp(snapshot[a].1, snapshot[b].1));
        let finite = regular_sizes
            && snapshot
                .iter()
                .all(|s| s.0.is_finite() && s.1.is_finite() && s.2.is_finite());
        let levels = finite.then(|| Levels::of(&snapshot, &by_order)).flatten();
        if levels.as_ref().is_some_and(|l| !l.near.contains(&true)) {
            return Vec::new();
        }
        let ys_sorted: Vec<f32> = by_order.iter().map(|&idx| snapshot[idx].1).collect();
        // The width of all runs on a baseline. A script of the body's size
        // stands on a baseline of its own that holds far less text than the
        // line it belongs to, while the words after it touch it as well.
        let mut prefix = Vec::with_capacity(n + 1);
        prefix.push(0.0f32);
        for &idx in &by_order {
            let last = prefix.last().copied().unwrap_or(0.0);
            prefix.push(last + snapshot[idx].2.max(0.0));
        }
        let line_width = |y: f32| {
            let a = ys_sorted.partition_point(|&v| v < y - PLACE_SLACK_PT);
            let b = ys_sorted.partition_point(|&v| v <= y + PLACE_SLACK_PT);
            prefix[b] - prefix[a]
        };
        // Whether a run of the same size stands over the middle of run `i`
        // within `reach` em above it. A spot under more runs than a word has
        // letters counts as one below another.
        let below = |i: usize, reach: f32, other: &dyn Fn(usize) -> bool| {
            let (x, y, w, fs) = snapshot[i];
            let middle = x + w * 0.5;
            let a = ys_sorted.partition_point(|&v| v <= y + PLACE_SLACK_PT);
            let b = ys_sorted.partition_point(|&v| v <= y + fs * reach + PLACE_SLACK_PT);
            let over = &by_order[a..b];
            over.len() > 64
                || over.iter().any(|&k| {
                    let (kx, _, kw, kfs) = snapshot[k];
                    (kfs - fs).abs() < 0.01 && kx < middle && middle < kx + kw && other(k)
                })
        };
        // The glyph before run `i` in a column of glyphs, as vertical writing
        // set glyph by glyph has.
        let stacked = |i: usize| below(i, 1.0, &|_| true);
        // The upper number of a fraction of which run `i` is the lower one.
        let divides = |i: usize| starts_digit(i) && below(i, 1.5, &starts_digit);

        // The window above grows with the runs of the nearby lines: one large
        // title widens it to whole lines of glyphs set one by one, and a page
        // of thirty thousand of them took seconds. When every size and place
        // is a finite number, the bases are found by size class and place.
        // Where the last glyph of a run ends, a sign may start, as well as
        // behind the character spacing that follows it.
        let mut after = Vec::new();
        if !self.spacing_after.is_empty() {
            let known = |s: &TextSpan| self.spacing_after.get(&s.sequence).copied();
            after.extend(spans.iter().map(|s| known(s).unwrap_or(0.0)));
        }
        let bases = finite.then(|| {
            let mut inked = snapshot.clone();
            for (run, after) in inked.iter_mut().zip(&after) {
                run.2 -= after;
            }
            Bases::new(&inked)
        });
        let raised: std::cell::OnceCell<RaisedClusters> = std::cell::OnceCell::new();
        let mut near = Vec::new();
        // Runs that are piled up on one spot are all near each other. The rest
        // of such a page stays as it is, or its time would grow by the square.
        let mut looks = 200_000_000usize;
        // The base of each script.
        let mut base_of: Vec<Option<usize>> = Vec::new();
        // The short lines that go up to the line of the word beside them, and
        // how far.
        let mut boxes: Vec<(usize, f32)> = Vec::new();
        let written = |j: usize| {
            let first = spans[j].text.trim_start().chars().next();
            first.is_some_and(|c| c.is_ascii_graphic() || c.is_alphanumeric())
        };
        for i in 0..n {
            let (sx, sy, _sw, sfs) = snapshot[i];
            if sfs <= 0.0 || levels.as_ref().is_some_and(|l| !l.near[l.of[i]]) {
                continue;
            }
            // Find the closest base candidate that satisfies the
            // super/subscript geometry.
            let mut best_base: Option<usize> = None;
            let mut best_rank: Option<(bool, f32, f32, f32)> = None;
            near.clear();
            if let Some(bases) = &bases {
                bases.near(sx, sy, sfs, &mut near);
            } else {
                // A raised script has its base at most SCRIPT_RISE below it, a
                // lowered one at most half the base's em above it, and that half
                // em is no more than the script's own size, since the base is at
                // most twice its size. Restrict the scan to that contiguous slice
                // of the Y-sorted index.
                let lo = ys_sorted.partition_point(|&y| y < sy - max_rise);
                let hi =
                    ys_sorted.partition_point(|&y| y <= sy + max_half_em.min(sfs) + PLACE_SLACK_PT);
                // A long line of equal-size glyphs has no larger base at or
                // below its baseline. Skip that whole prefix in one search.
                // Keep the original range on non-finite coordinates or sizes.
                // But one of its own size, raised by half an em, has its base
                // about that far below it.
                let lo = if sy.is_finite() && max_fs <= sfs * 1.15 && regular_sizes {
                    let below = ys_sorted[lo..hi].partition_point(|&y| y <= sy - sfs * 0.4);
                    near.extend_from_slice(&by_order[lo..lo + below]);
                    lo + ys_sorted[lo..hi].partition_point(|&y| y <= sy)
                } else {
                    lo
                };
                near.extend_from_slice(&by_order[lo..hi]);
            }
            looks = looks.saturating_sub(near.len());
            if looks == 0 {
                break;
            }
            for &j in &near {
                if i == j {
                    continue;
                }
                let (bx, by, bw, bfs) = snapshot[j];
                let y_offset = sy - by;
                let smaller = bfs > sfs * 1.15;
                let half_line = || half_line(y_offset, sfs, bfs);
                // A run on or above the base's baseline is a script only when
                // it is smaller or half an em above it: most pairs of a line
                // leave here.
                let raised_line = y_offset >= 0.0 && !smaller;
                if raised_line && !half_line() {
                    continue;
                }
                let half_em = bfs * 0.5;
                let base_right = bx + bw;
                let mut dx = sx - base_right;
                if let Some(after) = after.get(j) {
                    dx = dx.max(0.0) + (dx + after).min(0.0);
                }
                let rise = match dx.abs() <= bfs * SCRIPT_TOUCH * 2.0 {
                    true => bfs * SCRIPT_RISE,
                    false => half_em,
                };
                if !raised_line && (y_offset > rise || y_offset < -(half_em + PLACE_SLACK_PT)) {
                    continue;
                }
                if raised_line {
                    // As large as its base, it is short, touches the end of the
                    // last glyph, and its baseline holds far less text than the
                    // base's line. Its glyphs are no part of a square grid or
                    // of a column of glyphs.
                    let script = dx.abs() <= bfs * SCRIPT_TOUCH
                        && sfs <= bfs * 1.15
                        && upright(i)
                        && upright(j)
                        && (short(i) || sign(i))
                        && ends(j).0
                        && !full_width(i)
                        && line_width(sy) * 2.0 <= line_width(by)
                        && !continued(i)
                        && !stacked(i);
                    if !script {
                        continue;
                    }
                } else if y_offset >= 0.0 {
                    // X adjacency: the candidate's left edge must sit
                    // near the base's right edge — within one base
                    // font_size to the right and a small slack to the
                    // left for kerning. Combining diacritics are
                    // excluded by the size-ratio gate above (they
                    // typically share font_size with their base
                    // letter, failing `bfs > sfs * 1.15`).
                    //
                    // Reject non-script prose standing beside a tall or
                    // vertically-stretched glyph (grouping braces `{`/`}`,
                    // oversized section numerals, display letters): a real
                    // superscript is at least a quarter of its base's size,
                    // belongs to a short contiguous run whose word starts
                    // next to a non-blank base, and does not share the
                    // base's vertical span with stacked sibling lines.
                    if dx < -bfs * 0.25
                        || dx > bfs
                        || sfs < bfs * 0.25
                        || !upright(i)
                        || !upright(j)
                        || spans[j].text.trim().is_empty()
                    {
                        continue;
                    }
                    // A bracket or a sum larger than the letters after it is
                    // set lower, so that both have their middle on one line.
                    // That takes less than a quarter of its em, and a script
                    // is raised by more.
                    if y_offset < bfs * 0.25 && large_sign(spans[j].text.trim()) {
                        continue;
                    }
                    let rc =
                        raised.get_or_init(|| RaisedClusters::new(&snapshot, &by_order, spans));
                    // The other runs of a word follow the first one.
                    if rc.word_first[i] != i {
                        continue;
                    }
                    if rc.in_text(i) {
                        // Text recognition gives each word the size and the
                        // place of its box. The box of a word with a letter
                        // that reaches below the line is larger and lower, by
                        // a tenth of its size at least: a word that is nearer
                        // stands on the line already.
                        let line = rc.span_line[j];
                        if bfs <= sfs * 1.5
                            && y_offset >= bfs * 0.1
                            && y_offset <= bfs * WORD_SHIFT
                            && dx <= bfs * 0.5
                            && written(j)
                            && line < rc.lines.len()
                            && !rc.in_text(j)
                        {
                            boxes.push((line, y_offset));
                        }
                        continue;
                    }
                    if bfs >= sfs * 2.0
                        && rc.has_stacked_line_beside(
                            rc.lines[rc.span_line[i]].y,
                            sfs,
                            by,
                            bfs,
                            base_right,
                        )
                    {
                        continue;
                    }
                } else {
                    // A lowered run is a script only when it is short and
                    // whole, starts where the last glyph of the base ends, has
                    // the base's colour and stands on a baseline of its own
                    // that holds far less text than the base's line: a label,
                    // a mark or an icon set beside a word is none, nor is the
                    // next line of a table or the next column of vertical
                    // writing. A smaller one is at least half the base's size,
                    // as the smallest scripts of TeX are, is lowered by a
                    // visible share of the em, as runs of mixed fonts on one
                    // line are not, and joins no number to a number. One of
                    // the base's own size cannot be told from the next line of
                    // a table or chart by its size, so it is lowered by the
                    // full half em that bounds every script, a half line, or by
                    // half an em of its own, and follows no digit. Its glyphs are narrower than an em, as
                    // the glyphs of a square grid are not, and no glyph stands
                    // one em above it, as the glyph before it does in a column
                    // of vertical writing set glyph by glyph.
                    // An index as formulas have it may stand a little apart
                    // from its letter, but so does the lower number of a
                    // fraction.
                    let index = |i: usize| smaller && -y_offset >= bfs * 0.1 && !divides(i);
                    let near = dx.abs() <= bfs * SCRIPT_TOUCH
                        || (-bfs * 0.25..=bfs * 0.15).contains(&dx) && index(i);
                    let script = y_offset < 0.0
                        && near
                        && if smaller {
                            sfs >= bfs * 0.5 && -y_offset >= bfs * SCRIPT_SHIFT
                        } else {
                            sfs <= bfs * 1.15 && half_line()
                        }
                        && spans[i].color == spans[j].color
                        && upright(i)
                        && upright(j)
                        && (smaller || short(i))
                        && {
                            let (base_ends_glyph, base_ends_digit) = ends(j);
                            base_ends_glyph
                                && if smaller {
                                    !(base_ends_digit && starts_digit(i))
                                } else {
                                    !base_ends_digit && !full_width(i)
                                }
                        }
                        && match smaller {
                            true => {
                                let rc = raised.get_or_init(|| {
                                    RaisedClusters::new(&snapshot, &by_order, spans)
                                });
                                let word = rc.words[i];
                                let most = match -y_offset * 3.0 <= bfs {
                                    true => SCRIPT_WORD,
                                    false => SCRIPT_CHARS,
                                };
                                rc.word_first[i] == i
                                    && word.says
                                    && word.glyphs <= most
                                    && rc.lines[rc.span_line[i]].nonspace_chars <= SCRIPT_WORD
                                    && !rc.next_line(i, j)
                                    && !rc.in_text(i)
                            }
                            false => {
                                line_width(sy) * 2.0 <= line_width(by)
                                    && !continued(i)
                                    && !stacked(i)
                            }
                        };
                    if !script {
                        continue;
                    }
                }
                // The letter that the sign touches comes first, then the
                // nearest line, of two as near the lower one, and on one line
                // the letter with the least space before the sign.
                let apart = dx.abs();
                let rank = (apart > bfs * SCRIPT_TOUCH, y_offset.abs(), by, apart);
                if best_rank.is_none_or(|best| rank < best) {
                    best_rank = Some(rank);
                    best_base = Some(j);
                }
            }
            if best_base.is_some() {
                base_of.resize(n, None);
                base_of[i] = best_base;
            }
        }
        if let Some(rc) = raised.get().filter(|_| !boxes.is_empty()) {
            let mut up = vec![0.0; rc.lines.len()];
            for (line, height) in boxes {
                up[line] = height;
            }
            for (span, line) in self.spans.iter_mut().zip(&rc.span_line) {
                span.bbox.y += up.get(*line).copied().unwrap_or(0.0);
            }
        }
        if let Some(rc) = raised.get().filter(|_| !base_of.is_empty()) {
            rc.follow(&snapshot, &mut base_of);
        }
        if let Some(told) = &mut self.raised {
            told.complete(&mut base_of, n);
        }
        if base_of.is_empty() {
            return Vec::new();
        }
        scripts::set(&mut self.spans, &base_of)
    }

    /// Sort extracted text spans by reading order (top-to-bottom, left-to-right).
    fn sort_spans_by_reading_order(&mut self) {
        if self.spans.is_empty() {
            return;
        }

        // Vertical-mode (tategaki) routing. Each span carries the writing
        // mode it was emitted under (`wmode == 1` for vertical text). When
        // the page is *predominantly* vertical we apply column-aware
        // top-to-bottom + right-to-left ordering. When the page is
        // predominantly horizontal we fall through to the existing
        // horizontal sort; the rare mixed-mode case stays governed by the
        // dominant mode here. Per-span wmode is preserved on every span
        // either way, so downstream consumers (export, search) can still
        // distinguish them.
        let vertical_count = self.spans.iter().filter(|s| s.wmode == 1).count();
        let total = self.spans.len();
        if total > 0 && vertical_count * 2 >= total {
            log::trace!(
                "Reading order: {}/{} spans are vertical — using tategaki sort",
                vertical_count,
                total
            );
            self.sort_spans_vertical_tategaki();
            return;
        }

        // Detect columns first
        let columns = self.detect_span_columns();

        log::trace!(
            "Column detection: found {} columns from {} spans",
            columns.len(),
            self.spans.len()
        );
        for (i, (left, right)) in columns.iter().enumerate() {
            log::trace!(
                "  Column {}: X range [{:.1}, {:.1}] (width: {:.1})",
                i,
                left,
                right,
                right - left
            );
        }

        if columns.len() <= 1 {
            // Single column or no columns detected: use simple sort
            log::trace!("Using simple Y-then-X sorting (single column)");
            self.simple_sort_spans();
        } else {
            // Multi-column layout: sort within each column, then across columns
            log::trace!("Using column-aware sorting ({} columns)", columns.len());
            self.sort_spans_by_columns(&columns);
        }
    }

    /// Sort spans in vertical writing (tategaki) order: right-to-left
    /// across columns, top-to-bottom within each column. See
    /// `crate::utils::sort_vertical_tategaki` for the column-clustering
    /// algorithm and the total-order rationale.
    fn sort_spans_vertical_tategaki(&mut self) {
        self.spans =
            crate::utils::sort_vertical_tategaki(std::mem::take(&mut self.spans), |s| &s.bbox);
    }

    /// Simple Y-then-X sorting for single-column layouts.
    fn simple_sort_spans(&mut self) {
        self.spans.sort_by(|a, b| {
            // Round Y coordinates for stable comparison
            let a_y_rounded = a.bbox.y.round() as i32;
            let b_y_rounded = b.bbox.y.round() as i32;

            match b_y_rounded.cmp(&a_y_rounded) {
                std::cmp::Ordering::Equal => {
                    // Same line: sort by X ascending (left to right)
                    crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x)
                }
                other => other,
            }
        });
    }

    /// Detect columns by analyzing X-coordinate distribution.
    ///
    /// Returns column boundaries as (left_x, right_x) pairs, sorted left-to-right.
    fn detect_span_columns(&self) -> Vec<(f32, f32)> {
        if self.spans.is_empty() {
            return vec![];
        }

        // Find page bounds
        let min_x = self
            .spans
            .iter()
            .map(|s| s.bbox.x)
            .fold(f32::INFINITY, f32::min);
        let max_x = self
            .spans
            .iter()
            .map(|s| s.bbox.x + s.bbox.width)
            .fold(f32::NEG_INFINITY, f32::max);

        let page_width = max_x - min_x;

        // Build X-coordinate histogram to find vertical gaps
        let bins = 100;
        let bin_width = page_width / bins as f32;
        let mut histogram = vec![0; bins];

        for span in &self.spans {
            let start_bin = ((span.bbox.x - min_x) / bin_width) as usize;
            let end_bin = ((span.bbox.x + span.bbox.width - min_x) / bin_width) as usize;

            for i in start_bin..=end_bin.min(bins - 1) {
                histogram[i] += 1;
            }
        }

        // Find gaps (bins with zero or very low content)
        let avg_density: f32 = histogram.iter().sum::<i32>() as f32 / bins as f32;
        let gap_threshold = (avg_density * 0.2).max(1.0); // 20% of average or at least 1

        let mut gaps = vec![];
        let mut in_gap = false;
        let mut gap_start = 0;

        for (i, &count) in histogram.iter().enumerate() {
            if count as f32 <= gap_threshold {
                if !in_gap {
                    gap_start = i;
                    in_gap = true;
                }
            } else if in_gap {
                // End of gap - record if significant
                // Use 2% of page width OR absolute 15pt minimum (catches narrow column gutters)
                let gap_width = (i - gap_start) as f32 * bin_width;
                if gap_width > (page_width * 0.02).max(GUTTER) {
                    let gap_x = min_x + gap_start as f32 * bin_width;
                    gaps.push(gap_x);
                }
                in_gap = false;
            }
        }

        // No significant gaps found - single column
        if gaps.is_empty() {
            return vec![(min_x, max_x)];
        }

        // Build column boundaries from gaps
        let mut columns = vec![];
        let mut left = min_x;

        for gap_x in gaps {
            columns.push((left, gap_x));
            left = gap_x;
        }
        columns.push((left, max_x));

        log::debug!("Detected {} columns: {:?}", columns.len(), columns);

        columns
    }

    /// Sort spans by column-aware reading order.
    ///
    /// Process columns left-to-right, and within each column, top-to-bottom.
    fn sort_spans_by_columns(&mut self, columns: &[(f32, f32)]) {
        // Assign each span to a column
        let mut column_spans: Vec<Vec<TextSpan>> = vec![vec![]; columns.len()];
        // Modified by DocTwill: no column begins inside of a word. What stands nearer to the
        // end of the one before it than its size, and than any gutter is wide, goes on with the
        // same line, also where a page sets its letters one by one.
        let mut before: Option<(usize, f32, f32)> = None;

        for span in self.spans.drain(..) {
            let span_center_x = span.bbox.x + span.bbox.width / 2.0;
            let goes_on = |(col, line, end): &(usize, f32, f32)| {
                *line == span.bbox.y
                    && (0.0..span.font_size.min(GUTTER)).contains(&(span.bbox.x - end))
                    && span.text.chars().count() == 1
                    && column_spans[*col].last().is_some_and(|last| {
                        last.text.chars().count() == 1
                            && last.font_name == span.font_name
                            && last.font_size == span.font_size
                            && last.mcid == span.mcid
                            && last.mcid_scope == span.mcid_scope
                            && last.wmode == 0
                            && span.wmode == 0
                            && !last.mirrored
                            && !span.mirrored
                    })
            };

            // Find which column this span belongs to
            let col_idx = match before.filter(goes_on) {
                Some((column, _, _)) => column,
                None => columns
                    .iter()
                    .position(|&(left, right)| span_center_x >= left && span_center_x <= right)
                    .unwrap_or(0), // Default to first column if not found
            };
            before = Some((col_idx, span.bbox.y, span.bbox.x + span.bbox.width));

            column_spans[col_idx].push(span);
        }

        // Sort within each column (top-to-bottom, then left-to-right)
        for col_spans in &mut column_spans {
            col_spans.sort_by(|a, b| {
                let a_y_rounded = a.bbox.y.round() as i32;
                let b_y_rounded = b.bbox.y.round() as i32;

                match b_y_rounded.cmp(&a_y_rounded) {
                    std::cmp::Ordering::Equal => crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x),
                    other => other,
                }
            });
        }

        // Reassemble: read columns left-to-right
        for col_spans in column_spans {
            self.spans.extend(col_spans);
        }
    }

    /// Deduplicate overlapping text spans on the same line.
    ///
    /// Uses hybrid geometric + content-based deduplication:
    /// - Geometric check (same Y, X within a fraction of the span's per-glyph
    ///   advance) — catches identical positions
    /// - Content check (same text, same line Y, different X) — catches
    ///   duplicates across columns
    ///
    /// The geometric threshold is expressed as a fraction of the span's
    /// per-glyph width (bbox.width / char_count), capped by
    /// [`Self::DEDUP_OVERLAP_CAP_PT`] and scaled by
    /// [`Self::DEDUP_OVERLAP_RATIO`]. An absolute threshold would wrongly
    /// collapse legitimate single-glyph spans of adjacent narrow glyphs
    /// (`ll`, `rr`, `II`, `ii` at small font sizes) in PDFs that emit text
    /// glyph-by-glyph with kerning.
    fn deduplicate_overlapping_spans(&mut self, heights: &[(usize, f32)]) {
        if self.spans.is_empty() {
            return;
        }

        // Phase 0 (B7): same-text overlapping spans from stroke+fill render
        // passes. Maps (newspaper / poster) frequently draw every label
        // twice — once stroked for outline, once filled — and both passes
        // land at essentially the same CTM. Without this up-front filter,
        // the merge step later concatenates them into "EverestEverest" /
        // "CentralCentral". We bucket by lowercased text and compare each
        // new span's bbox against prior entries via IoU; any later span
        // whose bbox overlaps an earlier one by >= 70 % is dropped.
        self.dedup_stroke_fill_overlap(heights);

        let old_len = self.spans.len();
        let spans = std::mem::take(&mut self.spans);
        // The last span that was kept: its text, and where it stands.
        let mut prev: Option<(&str, f32, f32)> = None;
        // Every place a given string has been kept, not merely the last one.
        //
        // One slot per string cannot see an overprint. A page that draws each
        // glyph twice — a grey pass and a black pass a fraction of a point
        // apart, the usual way of faking a bold — yields single-glyph spans, so
        // a title like `SICHERHEITS` stores `S` at its first position and then
        // overwrites it with the `S` at the end of the same word. The second
        // pass then compares its `S` against the wrong one and finds no
        // duplicate.
        const MAX_TRACKED_POSITIONS: usize = 32;
        // Each place with the one before it of the same string. A string has the
        // number of its places and the last of them.
        let mut places: Vec<(f32, f32, usize)> = Vec::with_capacity(old_len);
        let mut seen_content: crate::QuickMap<&str, (usize, usize)> =
            HashMap::with_capacity_and_hasher(old_len, Default::default());

        let mut geometric_skips = 0;
        let mut content_skips = 0;

        let mut kept: Vec<bool> = Vec::with_capacity(old_len);
        for span in &spans {
            let (text, x) = (span.text.as_str(), span.bbox.x);
            let y = scripts::height(span, heights);
            // Threshold scales with the span's per-glyph advance so that
            // single-glyph narrow spans (`l`, `r`, `I`) are never wrongly
            // treated as overlapping with their legitimate neighbour.
            let threshold = || {
                let char_count = text.chars().count().max(1) as f32;
                let per_glyph_width = (span.bbox.width / char_count).max(0.1);
                (per_glyph_width * Self::DEDUP_OVERLAP_RATIO).min(Self::DEDUP_OVERLAP_CAP_PT)
            };

            // PHASE 1: Geometric deduplication — require BOTH position AND text match
            let geometric_duplicate = prev.is_some_and(|(prev_text, prev_x, prev_y)| {
                text == prev_text
                    && y.round() as i32 == prev_y.round() as i32
                    && (x - prev_x).abs() < threshold()
            });

            // PHASE 2: Content-based deduplication — require positions to OVERLAP
            //
            // Short runs are included. They were excluded because a five-byte
            // floor is a cheap stand-in for "this string is distinctive enough
            // that repeating it at one position means a duplicate", but it also
            // exempts every overprinted glyph, and PHASE 1 cannot cover them:
            // it compares against the immediately preceding span only, and the
            // sort that decides adjacency uses the same integer-rounded row key
            // that the overprint's sub-point offset straddles, so the two
            // copies are never neighbours — a page's whole grey pass is emitted
            // before its black pass begins.
            //
            // What replaces the floor for a short run is a tighter bar on
            // position: the same per-glyph advance PHASE 1 uses, so two
            // legitimate repeats of one letter — the `ll` in `callibrator`, an
            // `SS` — stand a full advance apart and are never confused with a
            // pair that differs by a fraction of one.
            let (count, last) = seen_content.entry(text).or_default();
            let content_duplicate = *count > 0 && {
                let x_bar = if text.len() >= 5 { 5.0 } else { threshold() };
                let mut at = *last;
                (0..*count).any(|_| {
                    let (prev_x, prev_y, before) = places[at];
                    at = before;
                    (y - prev_y).abs() < 2.0 && (x - prev_x).abs() < x_bar
                })
            };

            if geometric_duplicate {
                geometric_skips += 1;
            } else if content_duplicate {
                content_skips += 1;
            } else {
                prev = Some((text, x, y));
                // Track content for duplicate detection. Bounded, so a page
                // repeating one string thousands of times cannot grow this
                // without limit; the positions that matter for an overprint are
                // the recent ones.
                if *count < MAX_TRACKED_POSITIONS {
                    places.push((x, y, *last));
                    (*count, *last) = (*count + 1, places.len() - 1);
                }
            }
            kept.push(!geometric_duplicate && !content_duplicate);
        }
        drop(seen_content);

        let mut kept = kept.into_iter();
        self.spans = spans;
        self.spans.retain(|_| kept.next().unwrap_or(true));

        log::debug!(
            "Deduplicated {} spans (geometric: {}, content: {}) ({} -> {} spans)",
            geometric_skips + content_skips,
            geometric_skips,
            content_skips,
            old_len,
            self.spans.len()
        );
    }

    /// Drop same-text spans whose bounding boxes overlap heavily with an
    /// earlier span. This is the canonical stroke+fill pattern on maps,
    /// posters, and marketing materials: a label is drawn twice (once
    /// stroked for the outline, once filled for the glyph) at identical
    /// positions. Both passes surface as distinct spans; without this
    /// filter the downstream merge pass concatenates them.
    ///
    /// Keyed by lowercased text + rounded (x, y) bucket to make the
    /// lookup O(1) without quadratic bbox comparisons on large pages.
    /// The actual overlap check falls through to a real IoU on collision.
    fn dedup_stroke_fill_overlap(&mut self, heights: &[(usize, f32)]) {
        if self.spans.len() < 2 {
            return;
        }
        let old_len = self.spans.len();
        let spans = std::mem::take(&mut self.spans);
        // The IoU ≥ 0.7 test looks at copies in the same cell of a coarse
        // (cx,cy) grid and in its neighbours, where a partner with that overlap
        // of a short label stands. Only runs for text ≥ 2 chars (shorter
        // candidates rely on downstream positional dedup).
        const CELL: f32 = 16.0;
        let mut seen: HashMap<Cow<str>, Copies> = HashMap::with_capacity(old_len);
        let mut kept: Vec<bool> = Vec::with_capacity(old_len);
        for span in &spans {
            let trimmed = span.text.trim();
            if trimmed.chars().nth(1).is_none() {
                kept.push(true);
                continue;
            }
            let key = if trimmed.bytes().any(|c| c.is_ascii_uppercase()) {
                Cow::Owned(trimmed.to_ascii_lowercase())
            } else {
                Cow::Borrowed(trimmed)
            };
            let mut b = span.bbox;
            b.y = scripts::height(span, heights);
            let cx = ((b.x + b.width * 0.5) / CELL).floor() as i32;
            let cy = ((b.y + b.height * 0.5) / CELL).floor() as i32;
            // IoU — intersection over union. >= 0.7 means the two bboxes are
            // almost the same rectangle, which is what stroke+fill produces.
            let same = |other: &Rect| {
                let ix1 = b.x.max(other.x);
                let iy1 = b.y.max(other.y);
                let ix2 = (b.x + b.width).min(other.x + other.width);
                let iy2 = (b.y + b.height).min(other.y + other.height);
                if ix2 <= ix1 || iy2 <= iy1 {
                    return false;
                }
                let inter = (ix2 - ix1) * (iy2 - iy1);
                let area_a = b.width * b.height;
                let area_b = other.width * other.height;
                let union = area_a + area_b - inter;
                union > 0.0 && inter / union >= 0.7
            };
            let copies = seen.entry(key).or_default();
            let copy = copies.near((cx, cy), same);
            if !copy {
                copies.add((cx, cy), b);
            }
            kept.push(!copy);
        }
        drop(seen);
        let mut kept = kept.into_iter();
        self.spans = spans;
        self.spans.retain(|_| kept.next().unwrap_or(true));
        let skipped = old_len - self.spans.len();
        if skipped > 0 {
            log::debug!("Stroke+fill dedup: dropped {skipped} duplicate spans of {old_len}");
        }
    }

    /// Restore an unbroken number before the line sort. Some writers
    /// paint whole digit fields in decreasing x, others paint the digits
    /// first and fill the gaps with punctuation in a fallback face.
    fn join_rtl_number_fields(&mut self) {
        let digits = |s: &TextSpan| {
            !s.text.is_empty()
                && s.text
                    .chars()
                    .all(|c| matches!(c, '0'..='9' | '٠'..='٩' | '۰'..='۹'))
        };
        let sign =
            |s: &TextSpan| matches!(s.text.as_str(), "-" | "/" | ":" | "." | "," | "٫" | "٬");
        let percent = |s: &TextSpan| matches!(s.text.as_str(), "%" | "٪" | "％" | "‰");
        let currency = |s: &TextSpan| matches!(s.text.as_str(), "$" | "£" | "€" | "¥" | "₪");
        let unit = |s: &TextSpan| percent(s) || currency(s);
        let field = |s: &TextSpan| {
            s.text.starts_with(char::is_numeric)
                && s.text.ends_with(char::is_numeric)
                && s.text
                    .chars()
                    .all(|c| c.is_numeric() || matches!(c, '.' | ',' | '٫' | '٬'))
        };
        if !self.spans.iter().any(|s| sign(s) || unit(s)) {
            return;
        }
        let touches = |a: &TextSpan, b: &TextSpan| {
            a.bbox.x < b.bbox.x
                && (a.bbox.x + a.bbox.width - b.bbox.x).abs() <= a.font_size * SCRIPT_TOUCH
        };
        let number = |parts: &[TextSpan]| {
            let mut ink: Vec<_> = parts.iter().filter(|s| !s.text.trim().is_empty()).collect();
            // UAX #9 W2, W5. A percent sign may be painted to the
            // left of Arabic digits, or to the right of European ones.
            // Retain the digit order. Only use a separately painted unit
            // at an edge of a continuous number. On a page with tags the
            // order of the tags joins them.
            if ink.len() >= 2 && ink.iter().any(|s| unit(s)) {
                ink.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
                if !ink.windows(2).all(|w| touches(w[0], w[1])) {
                    return None;
                }
                let left = ink[0].bbox.x;
                let right = ink.last()?.bbox.x + ink.last()?.bbox.width;
                let polarity = |s: &TextSpan| matches!(s.text.as_str(), "+" | "-" | "−");
                if polarity(ink.last()?) {
                    ink.rotate_right(1);
                }
                let begin = usize::from(polarity(ink[0]));
                let body = &mut ink[begin..];
                if body.len() < 2 {
                    return None;
                }
                if percent(body[0]) {
                    body.rotate_left(1);
                } else if currency(body.last()?) {
                    body.rotate_right(1);
                }
                let amount = if percent(body.last()?) {
                    &body[..body.len() - 1]
                } else if currency(body[0]) {
                    &body[1..]
                } else {
                    return None;
                };
                if amount.len().is_multiple_of(2)
                    || !amount.iter().enumerate().all(|(i, s)| {
                        if i.is_multiple_of(2) {
                            field(s)
                        } else {
                            sign(s) && !matches!(s.text.as_str(), "-" | "/" | ":")
                        }
                    })
                {
                    return None;
                }
                let mut out = (*amount[0]).clone();
                out.bbox.x = left;
                out.bbox.width = right - left;
                out.text.clear();
                out.char_widths.clear();
                for s in ink {
                    out.text.push_str(&s.text);
                    out.char_widths.extend_from_slice(&s.char_widths);
                }
                out.rtl_draw_logical = true;
                return Some(out);
            }
            if ink.len() < 3 || ink.len().is_multiple_of(2) {
                return None;
            }
            // UAX #9 W2 and W4 can leave a hyphen between numbers at
            // the paragraph level. Keep the order of whole shows when
            // the writer moved left for each field and each hyphen.
            let descending =
                parts.len() == ink.len() && ink.windows(2).all(|w| touches(w[1], w[0]));
            if descending {
                if parts[0].mcid.is_some() || ink.iter().skip(1).step_by(2).any(|s| s.text != "-") {
                    return None;
                }
            } else {
                // A placeholder blank occupies the same origin as the
                // actual glyph in the other face. Do not close real gaps.
                // Without a blank, the signs must come after all fields.
                let fields = ink.iter().take_while(|s| digits(s)).count();
                let filled = ink.len() + 1 == 2 * fields
                    && ink[..fields].windows(2).all(|w| w[0].bbox.x < w[1].bbox.x);
                if !sign(parts.last()?) || parts.len() == ink.len() && !filled {
                    return None;
                }
                ink.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
                if !ink.windows(2).all(|w| touches(w[0], w[1])) {
                    return None;
                }
                for blank in parts.iter().filter(|s| s.text.trim().is_empty()) {
                    let i = ink.partition_point(|s| {
                        s.bbox.x < blank.bbox.x - blank.font_size * SCRIPT_TOUCH
                    });
                    if !ink.get(i).is_some_and(|s| {
                        s.font_name != blank.font_name
                            && (s.bbox.x - blank.bbox.x).abs() <= blank.font_size * SCRIPT_TOUCH
                            && s.bbox.width + blank.font_size * SCRIPT_TOUCH >= blank.bbox.width
                    }) {
                        return None;
                    }
                }
            }
            let first = ink[0];
            if !ink.iter().enumerate().all(|(i, s)| {
                if i.is_multiple_of(2) {
                    digits(s) && s.font_name == first.font_name && s.font_size == first.font_size
                } else {
                    sign(s)
                }
            }) {
                return None;
            }
            let last = ink.last()?;
            let (left, right) = if descending {
                (*last, first)
            } else {
                (first, *last)
            };
            let mut out = first.clone();
            out.bbox.x = left.bbox.x;
            out.bbox.width = right.bbox.x + right.bbox.width - left.bbox.x;
            for next in &ink[1..] {
                out.text.push_str(&next.text);
                out.char_widths.extend_from_slice(&next.char_widths);
            }
            out.rtl_draw_logical = true;
            Some(out)
        };
        let mut joined = Vec::with_capacity(self.spans.len());
        let mut source = std::mem::take(&mut self.spans).into_iter();
        while let Some(first) = source.as_slice().first() {
            let same_line = |s: &TextSpan| {
                s.bbox.y == first.bbox.y
                    && s.bbox.width > 0.
                    && s.rotation_degrees == 0.
                    && !s.mirrored
                    && s.wmode == 0
                    && s.artifact_type.is_none()
                    && s.mcid == first.mcid
                    && s.mcid_scope == first.mcid_scope
            };
            let part = |s: &TextSpan| digits(s) || sign(s) || s.text == " ";
            let loose = |s: &TextSpan| field(s) || unit(s) || matches!(s.text.as_str(), "+" | "−");
            let rest = source.as_slice();
            let plain = rest.iter().take_while(|s| same_line(s) && part(s)).count();
            let whole = rest.iter().take(AMOUNT_PARTS);
            let whole = whole.take_while(|s| same_line(s) && (part(s) || loose(s)));
            let whole = whole.count();
            let rtl = |s: &TextSpan| {
                s.bbox.y == first.bbox.y
                    && s.mcid_scope == first.mcid_scope
                    && s.text.chars().any(crate::text::bidi::rtl_letter)
            };
            let beside = |n: usize| {
                n >= 2 && (joined.last().is_some_and(rtl) || rest.get(n).is_some_and(rtl))
            };
            let amount = (first.mcid.is_none() && beside(whole)).then(|| number(&rest[..whole]));
            if let Some(group) = amount.flatten() {
                joined.push(group);
                source.nth(whole - 1);
                continue;
            }
            if let Some(group) = beside(plain).then(|| number(&rest[..plain])).flatten() {
                joined.push(group);
                source.nth(plain - 1);
                continue;
            }
            // A sign at either end may have been painted between the fields
            // and their separators. It must not keep them apart.
            if beside(whole) && whole < AMOUNT_PARTS {
                let fields = || rest[..whole].iter().filter(|s| digits(s)).map(|s| s.bbox.x);
                let left = fields().fold(f32::INFINITY, f32::min);
                let right = fields().fold(f32::NEG_INFINITY, f32::max);
                let (mut before, mut inside, mut after) = (Vec::new(), Vec::new(), Vec::new());
                for s in &rest[..whole] {
                    if part(s) && (left..=right).contains(&s.bbox.x) {
                        inside.push(s.clone());
                    } else if inside.is_empty() {
                        before.push(s.clone());
                    } else {
                        after.push(s.clone());
                    }
                }
                // The blank under the last field leads to the next sign. It
                // may be the only one that shows the second face.
                let last = inside.iter().rposition(|s| s.text != " ");
                inside.rotate_left(last.map_or(0, |i| i + 1));
                if let Some(group) = number(&inside) {
                    joined.append(&mut before);
                    joined.push(group);
                    joined.append(&mut after);
                    source.nth(whole - 1);
                    continue;
                }
            }
            joined.extend(source.by_ref().take(plain.max(1)));
        }
        self.spans = joined;
    }

    /// The hidden text over a scan has its words as they are read, but some programs write the letters as
    /// they are painted, from the left. The spelling of the page tells: letters that only end words begin
    /// them there. Its runs are put in order like those of any painted line then.
    fn turn_hidden_layer(&mut self) {
        /// So many words tell, and so many times as many as those that say the opposite.
        const WORDS: usize = 3;
        let kept = |span: &TextSpan| span.is_invisible && span.rtl_keep_order;
        let words = self.spans.iter().filter(|span| kept(span));
        let words = words.map(|span| crate::text::bidi::last_letters(&span.text));
        let (first, last) = words.fold((0, 0), |sum, n| (sum.0 + n.0, sum.1 + n.1));
        if first < WORDS || first < WORDS * last {
            return;
        }
        for span in self.spans.iter_mut().filter(|span| kept(span)) {
            span.rtl_painted = Painted::of(&span.text, &[]);
            span.text = crate::text::bidi::logical_run(&span.text, &[]);
            span.rtl_keep_order = false;
        }
    }

    /// Contextual Arabic may occur after the first use of the face. Do
    /// this in page scope, before the spans lose their original indices.
    fn resolve_arabic_forms(&mut self) {
        if self.arabic_runs.is_empty() {
            return;
        }
        let key = |s: &TextSpan| {
            self.span_fonts[s.sequence]
                .as_ref()
                .map(|font| (Arc::as_ptr(font.shared()), s.font_size.to_bits()))
        };
        let shaped: HashSet<_> = self
            .spans
            .iter()
            .filter(|s| {
                self.arabic_runs.get(&s.sequence) == Some(&true)
                    || self.arabic_proofs.contains(&s.sequence)
            })
            .filter_map(key)
            .collect();
        if shaped.is_empty() {
            return;
        }
        // One program writes all the text of a page in one way, so a run in a face or size
        // of its own, such as a headline, is painted like the others. A line that a second
        // program has put on the page without shaping it tells by its spelling.
        for span in &mut self.spans {
            if self.arabic_runs.contains_key(&span.sequence)
                && (key(span).is_some_and(|k| shaped.contains(&k))
                    || !crate::text::bidi::spelled_in_order(&span.text))
            {
                let Painted { text, words } = match span.rtl_painted.take() {
                    Some(waiting) => *waiting,
                    None => Painted {
                        text: std::mem::take(&mut span.text),
                        words: Vec::new(),
                    },
                };
                span.rtl_painted = Painted::of(&text, &words);
                span.text = crate::text::bidi::logical_run(&text, &words);
                span.rtl_keep_order = false;
            }
        }

        // Some writers paint the words right-to-left but the letters
        // inside each word left-to-right (§14.8.2.3.3). When an untagged
        // Latin word touches an explicit space, retain the order of the
        // shows before the x sort moves it to the other end of the line.
        let mut joined: Vec<TextSpan> = Vec::with_capacity(self.spans.len());
        for mut next in self.spans.drain(..) {
            if let Some(prev) = joined.last_mut() {
                let arabic = |s: &TextSpan| self.arabic_runs.contains_key(&s.sequence);
                let latin = |s: &TextSpan| {
                    s.text.trim().chars().all(|c| c.is_ascii_alphabetic())
                        && !s.text.trim().is_empty()
                };
                if prev.mcid.is_none()
                    && next.mcid.is_none()
                    && prev.mcid_scope == next.mcid_scope
                    && prev.artifact_type.is_none()
                    && next.artifact_type.is_none()
                    && prev.bbox.y == next.bbox.y
                    && prev.rotation_degrees == 0.
                    && next.rotation_degrees == 0.
                    && !prev.mirrored
                    && !next.mirrored
                    && prev.bbox.x > next.bbox.x
                    && (prev.bbox.x - next.bbox.x - next.bbox.width).abs()
                        <= prev.font_size * SCRIPT_TOUCH
                    && key(prev) == key(&next)
                    && key(prev).is_some_and(|k| shaped.contains(&k))
                    && (prev.text.ends_with(' ') || next.text.starts_with(' '))
                    && ((arabic(prev) && latin(&next))
                        || (arabic(&next)
                            && (latin(prev) || (arabic(prev) && prev.rtl_keep_order))))
                {
                    prev.bbox.width += prev.bbox.x - next.bbox.x;
                    prev.bbox.x = next.bbox.x;
                    prev.text.push_str(&next.text);
                    prev.char_widths.append(&mut next.char_widths);
                    prev.rtl_draw_logical = true;
                    prev.rtl_keep_order = true;
                    continue;
                }
            }
            joined.push(next);
        }
        self.spans = joined;
    }

    /// Merge adjacent text spans on the same line to reconstruct complete words.
    ///
    /// PDF content streams often break words into multiple Tj operators for precise
    /// kerning/positioning. This causes word fragmentation like "Intr oduction" instead
    /// of "Introduction". We merge spans that are:
    /// - On the same line (Y coordinates within 1pt)
    /// - Very close horizontally (gap < 3pt, approximately average char width)
    ///
    /// Mark spans whose RTL glyphs were drawn **right-to-left** — the producer
    /// stored the text in LOGICAL order and positioned each glyph individually at
    /// decreasing x (ISO 32000-1 §14.8.2.3.3 method 1). Such spans' characters are
    /// already logical and must NOT be character-reversed by the structure-path
    /// `push_span_text_bidi`. Runs resolved internally in the buffer are
    /// already marked when we start looking across spans.
    ///
    /// MUST run on the raw stream order (right after the content stream is parsed),
    /// before `sort_spans_by_reading_order`, which reorders the spans into
    /// left-to-right and erases the draw direction.
    ///
    /// The draw direction is the only signal that separates logical-stored RTL
    /// from visual-stored RTL when both use base-form characters with no Arabic
    /// presentation forms and no `/ReversedChars` (the two are otherwise
    /// indistinguishable yet need opposite treatment).
    fn detect_rtl_draw_direction(&mut self) -> bool {
        let mut any_rtl = false;
        fn is_rtl_span(s: &TextSpan) -> bool {
            let mut rtl = false;
            for c in s.text.chars() {
                if c.is_ascii_alphabetic() {
                    return false;
                }
                if crate::text::bidi::rtl_letter(c) {
                    rtl = true;
                }
            }
            rtl
        }
        let n = self.spans.len();
        // Index of the previous RTL span in stream order; a pure-whitespace span
        // between two RTL glyphs (a word break) does not break the run.
        let mut prev: Option<usize> = None;
        for i in 0..n {
            if self.spans[i].text.chars().all(char::is_whitespace) {
                continue;
            }
            any_rtl |= self.spans[i].rtl_draw_logical;
            if !is_rtl_span(&self.spans[i]) {
                prev = None;
                continue;
            }
            if self.reversed_chars_runs.contains(&self.spans[i].sequence) {
                prev = None;
                continue;
            }
            if let Some(p) = prev {
                let same_line = (self.spans[i].bbox.y - self.spans[p].bbox.y).abs()
                    < self.spans[p].font_size.max(1.0) * 0.6;
                // The incoming glyph sits to the LEFT of the previous one on the
                // same baseline ⇒ right-to-left placement ⇒ logical storage.
                // Require the same MCID so separate RTL table cells painted
                // right-to-left across a row are never mistaken for one word.
                // Word marks each word of a line by itself. Hebrew is turned
                // string by string before, so there it is enough to stand
                // beside each other.
                let (before, after) = (&self.spans[p], &self.spans[i]);
                let hebrew = |span: &TextSpan| {
                    let letter = |c| crate::text::rtl_detector::is_hebrew_letter(c as u32);
                    span.text.chars().any(letter)
                };
                let gap = before.bbox.x - after.bbox.x - after.bbox.width;
                let beside = gap < 1.5 * before.font_size && (hebrew(before) || hebrew(after));
                if same_line
                    && (before.mcid == after.mcid || beside)
                    && after.bbox.x < before.bbox.x - 0.5
                {
                    self.spans[i].rtl_draw_logical = true;
                    self.spans[p].rtl_draw_logical = true;
                }
            }
            prev = Some(i);
            any_rtl = true;
        }
        any_rtl
    }

    /// Per-line bimodal word-gap thresholds for the narrow-space rescue (#847).
    ///
    /// The fixed intra-word kerning guard in `should_insert_space`
    /// (0.75× the space-glyph advance) suppresses genuine but *narrow* word
    /// gaps on condensed/tracked lines — a bold heading or a running footer
    /// typeset with NO space glyph, whose inter-word gaps are ~0.18 em, just
    /// under the guard. A fixed magnitude cannot separate a 0.18 em word gap
    /// from ~0.15 em intra-word kerning. But within one line the intra-word
    /// glyph gaps cluster near zero (tight/slightly-overlapping side-bearings)
    /// while the inter-word gaps form a distinct larger cluster: a clean
    /// bimodal split that pins the word boundary *regardless of absolute
    /// magnitude*.
    ///
    /// This walks the content-order span list, groups it into baseline runs,
    /// and for each run whose inter-span gaps are clearly bimodal returns the
    /// gap value separating the two clusters (indexed per span). Spans on
    /// unimodal or too-short lines keep the default guard. The
    /// merge loop rescues a suppressed word gap. For separately positioned
    /// letters with explicit word spaces it can instead recognize tracking.
    fn bimodal_line_gap_thresholds(spans: &[TextSpan]) -> Vec<LineGap> {
        let n = spans.len();
        let mut out = vec![LineGap::Ordinary; n];
        let mut i = 0;
        while i < n {
            // Extend a run of consecutive same-baseline spans.
            let mut j = i;
            while j + 1 < n && (spans[j].bbox.y - spans[j + 1].bbox.y).abs() < 1.0 {
                j += 1;
            }
            if j > i {
                let fs = spans[i..=j]
                    .iter()
                    .map(|s| s.font_size)
                    .fold(0.0f32, f32::max)
                    .max(1.0);
                // ALL consecutive gaps (intra-word gaps are near-zero or
                // slightly negative, so they must be kept, not filtered) — but
                // ONLY between glyphs sharing a baseline. A super/subscript sits
                // at a baseline shift (~0.15 em) and its horizontal gap to the
                // base is the same ~0.10 em magnitude as a condensed footer's
                // word gap; including it would let the narrow-gap rescue split a
                // math subscript from its variable (`λᵢ` → `λ i`), which the
                // advance-aware extractors correctly do NOT do. Excluding
                // baseline-shifted pairs keeps the footer word gap (same
                // baseline) while leaving dense math untouched.
                let gaps: Vec<f32> = (i..j)
                    .filter(|&k| (spans[k].bbox.y - spans[k + 1].bbox.y).abs() < fs * 0.04)
                    .map(|k| spans[k + 1].bbox.x - (spans[k].bbox.x + spans[k].bbox.width))
                    .collect();
                if let Some(tracking) = positioned_tracking(&spans[i..=j]) {
                    out[i + 1..=j].fill(LineGap::TrackBelow(tracking));
                } else {
                    if let Some(split) = Self::bimodal_gap_split(&gaps, fs) {
                        out[i..=j].fill(LineGap::SeparateAbove(split));
                    }
                    // What stands far apart, as the names below two charts, says
                    // nothing about the gaps of the other.
                    let mut from = i;
                    for k in i..=j {
                        let end = spans[k].bbox.x + spans[k].bbox.width;
                        if k == j || spans[k + 1].bbox.x - end > fs {
                            if word_by_word(&spans[from..=k], fs) {
                                out[from + 1..=k].fill(LineGap::Words(LEAST_WORD_GAP * fs));
                            } else if k - from < j - i {
                                if let Some(tracking) = positioned_tracking(&spans[from..=k]) {
                                    out[from + 1..=k].fill(LineGap::TrackBelow(tracking));
                                }
                            }
                            from = k + 1;
                        }
                    }
                }
            }
            i = j + 1;
        }
        out
    }

    /// Given the consecutive inter-span gaps of one baseline run, return the
    /// threshold separating an intra-word cluster from an inter-word cluster
    /// when the distribution is clearly bimodal, else `None`. `fs` is the
    /// run's font size; all bounds are expressed as em fractions so headings
    /// and body calibrate independently.
    fn bimodal_gap_split(gaps: &[f32], fs: f32) -> Option<f32> {
        if gaps.len() < 3 {
            return None;
        }
        let mut sorted = gaps.to_vec();
        // A gap is no number between two places that are too far away to be one.
        sorted.sort_by(f32::total_cmp);
        // Return the LOWEST cluster border, not the widest jump: walking the
        // sorted gaps from the bottom, the first jump that leaves the intra-word
        // cluster for a real word gap. A qualifying border needs
        //   * an intra-word-sized low side (< 0.10 em — kerning, tight
        //     side-bearings, or overlap),
        //   * a high side that is a real (if narrow) word gap (>= 0.09 em) —
        //     reaching the ~0.10 em gaps of condensed running footers that
        //     pymupdf/pdfplumber's fixed thresholds miss (an explicit positive
        //     advance IS a word-boundary signal, ISO 32000-1 §9.4.4), and
        //   * a real separation between them (>= 0.08 em), not a smooth spread.
        // Taking the LOWEST such border handles a *multi-level* condensed line —
        // tight intra-word gaps, a narrow ~0.10 em word gap, AND a wide real
        // space glyph — splitting at every level above intra-word, matching the
        // advance-aware extractors (pdfminer, poppler). A single-word line (all
        // gaps low) yields no qualifying border and returns None. The caller
        // feeds only SAME-BASELINE gaps, so a math subscript gap of the same
        // magnitude (which sits at a baseline shift) never enters this
        // distribution and is not split.
        for w in sorted.windows(2) {
            let (lo, hi) = (w[0], w[1]);
            if lo < fs * 0.10 && hi >= fs * 0.09 && (hi - lo) >= fs * 0.08 {
                return Some((lo + hi) * 0.5);
            }
        }
        None
    }

    /// Takes out the blanks that are painted over the words before them.
    ///
    /// Acrobat can write the blanks between the words of a page once more, in a layer of their own
    /// (§14.8.2.2), and other programs paint one over the number of a field. Over the words they say
    /// nothing, and would part a word or a column. A blank that is painted after one word and before the
    /// next one parts them, also where a letter reaches over it. Where the next words of the line begin
    /// over these words too, the widths of the font are wrong, and only the blank tells that a word ends.
    fn settle_blanks(spans: &mut Vec<TextSpan>) {
        let level = |s: &TextSpan| s.wmode == 0 && s.rotation_degrees == 0. && !s.mirrored;
        let beside = |a: &TextSpan, b: &TextSpan| {
            level(b) && (a.bbox.y - b.bbox.y).abs() <= 0.5 * a.font_size.max(b.font_size)
        };
        let mut over = Vec::new();
        let mut last = None;
        for at in 0..spans.len() {
            if spans[at].text.trim().is_empty() {
                continue;
            }
            let Some(from) = last.replace(at).filter(|from| from + 1 < at) else {
                continue;
            };
            let (words, blanks, next) = (&spans[from], &spans[from + 1..at], &spans[at]);
            let end = words.bbox.x + words.bbox.width;
            let near = words.font_size * SCRIPT_TOUCH;
            let known = level(words) && !(beside(words, next) && next.bbox.x + near < end);
            let turns = words.sequence.min(next.sequence)..words.sequence.max(next.sequence);
            for (n, blank) in blanks.iter().enumerate() {
                let right = blank.bbox.x + blank.bbox.width;
                if known
                    && beside(words, blank)
                    && blank.bbox.x > words.bbox.x
                    && right + near < end
                    && !turns.contains(&blank.sequence)
                {
                    over.push(from + 1 + n);
                }
            }
        }
        let (mut at, mut over) = (0, over.into_iter().peekable());
        spans.retain(|_| {
            at += 1;
            over.next_if_eq(&(at - 1)).is_none()
        });
    }

    /// Strict intra-word merge for consecutive rotated (`rotation != 0`)
    /// spans emitted in separate `BT ... Tm (ch) Tj ET` blocks (e.g.
    /// SolidWorks/AutoCAD/Matplotlib rotated dimensions and axis labels).
    ///
    /// Runs while `self.spans` is still in content-stream draw order, before
    /// `sort_spans_by_reading_order` sorts by page-Y descending (which flips
    /// +90° runs backward and interleaves side-by-side rotated tokens).
    /// Projects origin displacement onto the span's own writing axis so
    /// parallel rotated lines and out-of-order subscripts never merge, and
    /// refuses to cross whitespace (preserving piece-by-piece labels like
    /// `Percent `, `of all `, `loans`).
    fn merge_rotated_glyph_spans(&mut self) {
        if self.inside_placed_pdf
            || self.spans.len() < 2
            || !self.spans.iter().any(|s| s.rotation_degrees != 0.0)
        {
            return;
        }
        let spans = std::mem::take(&mut self.spans);
        let mut out = Vec::with_capacity(spans.len());
        // The run so far, with the number of its letters and whether one of them
        // is read from right to left, so that no run looks through all of it.
        let mut current: Option<(TextSpan, usize, bool)> = None;

        for span in spans {
            let span_chars = span.text.chars().count();
            let span_rtl = crate::text::bidi::looks_rtl(&span.text);
            let Some((mut cur, cur_chars, cur_rtl)) = current.take() else {
                current = Some((span, span_chars, span_rtl));
                continue;
            };
            let same_face = match (
                self.span_fonts[cur.sequence].as_ref(),
                self.span_fonts[span.sequence].as_ref(),
            ) {
                (Some(a), Some(b)) => {
                    a.is(b)
                        && (cur.mcid_scope != span.mcid_scope || cur.font_name == span.font_name)
                }
                (None, None) => cur.font_name == span.font_name,
                _ => false,
            };
            let can_merge = cur.wmode == 0
                && span.wmode == 0
                && !cur.mirrored
                && !span.mirrored
                && cur.rotation_degrees != 0.0
                && (cur.rotation_degrees - span.rotation_degrees).abs() < 1.0
                && same_face
                && (cur.font_size - span.font_size).abs() < 0.01
                && cur.font_weight == span.font_weight
                && cur.is_italic == span.is_italic
                && cur.mcid == span.mcid
                && cur.mcid_scope == span.mcid_scope
                && cur.artifact_type == span.artifact_type
                && (cur.text_rise - span.text_rise).abs() < 0.01
                && !cur.text.is_empty()
                && !span.text.is_empty()
                && !cur
                    .text
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace)
                && !span.text.chars().next().is_some_and(char::is_whitespace)
                && !cur_rtl
                && !span_rtl;
            if can_merge {
                let rad = cur.rotation_degrees.to_radians();
                let (ux, uy) = (rad.cos(), rad.sin());
                let dx = span.bbox.x - cur.bbox.x;
                let dy = span.bbox.y - cur.bbox.y;
                let along = ux * dx + uy * dy;
                let perp = -uy * dx + ux * dy;
                let fs = cur.font_size.max(span.font_size);
                let perp_tol = (0.08 * fs).max(0.5);
                let rot_gap = along - cur.bbox.width;
                if along.is_finite()
                    && perp.abs() <= perp_tol
                    && along > 0.0
                    && rot_gap >= -0.25 * fs
                    && rot_gap <= 0.22 * fs
                {
                    let pad = if fs > 0.0 { fs * 0.25 } else { 1.0 };
                    if cur.char_widths.is_empty() && cur_chars > 0 {
                        let per = (cur.bbox.width / cur_chars as f32).max(0.0);
                        cur.char_widths.resize(cur_chars, per);
                    } else if cur.char_widths.len() != cur_chars {
                        cur.char_widths.resize(cur_chars, pad);
                    }
                    if let Some(last_w) = cur.char_widths.last_mut() {
                        *last_w = (*last_w + rot_gap).max(0.0);
                    }
                    cur.text.push_str(&span.text);
                    cur.bbox.width = (along + span.bbox.width).max(cur.bbox.width);
                    cur.bbox.height = cur.bbox.height.max(span.bbox.height);
                    let merged_chars = cur_chars + span_chars;
                    if span.char_widths.is_empty() && span_chars > 0 {
                        let per = (span.bbox.width / span_chars as f32).max(0.0);
                        cur.char_widths.extend(std::iter::repeat_n(per, span_chars));
                    } else {
                        cur.char_widths.extend_from_slice(&span.char_widths);
                        cur.char_widths.resize(merged_chars, pad);
                    }
                    current = Some((cur, merged_chars, false));
                    continue;
                }
            }
            out.push(cur);
            current = Some((span, span_chars, span_rtl));
        }
        if let Some((cur, ..)) = current {
            out.push(cur);
        }
        self.spans = out;
    }

    /// This matches the behavior of industry-standard PDF tools.
    fn merge_adjacent_spans(&mut self, has_rtl: bool) {
        if self.spans.is_empty() {
            return;
        }

        // Take ownership of spans to avoid cloning during iteration
        let old_len = self.spans.len();
        let spans = std::mem::take(&mut self.spans);
        // Geometry of every drawn (non-whitespace) glyph run, captured
        // before the fold consumes the list. The decimal-merge branch below
        // needs it: a separator glyph between two digit runs — the comma of
        // a subscript index pair like `P_{1,0}` — is often drawn elsewhere
        // in the content stream, so the fold sees the digits as adjacent
        // and only a geometric test over ALL runs can spot the ink sitting
        // in the gap.
        let ink_boxes: Vec<Rect> = spans
            .iter()
            .filter(|s| !s.text.trim().is_empty())
            .map(|s| s.bbox)
            .collect();
        // Each narrow gap looks at all of them. A page with more than 14,000 such
        // gaps leaves the rest as they are, or its time would grow by the square.
        let mut looks = 200_000_000usize;
        let mut may_look = |count: usize| {
            let may = looks > 0;
            looks = looks.saturating_sub(count);
            may
        };
        // #847 M2: per-line bimodal word-gap thresholds, indexed to `spans`,
        // used below to rescue a narrow word gap the fixed kerning guard
        // suppressed. Computed before the fold consumes the list.
        let line_thresholds = Self::bimodal_line_gap_thresholds(&spans);
        let blanks = ideographs::blanks_before(&spans);
        let mut merged = Vec::with_capacity(old_len);
        // A line is put together from left to right, each run as it is
        // painted, and is put in reading order when all of it is there. The
        // words that a run has in reading order already stay whole.
        let mut shows = rtl_line::Shows::default();
        let mut current_span: Option<TextSpan> = None;
        let mut known = Letters::default();
        let mut last_font = LastFont::default();
        // How far vowel signs that were drawn by themselves fill the place
        // behind the current run.
        let mut filled = f32::MIN;
        // Whether the last run that was joined to the current one is only a blank.
        let mut blank_alone = false;

        for (span_idx, mut span) in spans.into_iter().enumerate() {
            span.blank_before = blanks.get(span_idx).copied().flatten();
            let own = if has_rtl {
                let words = rtl_line::paint(&mut span);
                rtl_line::Shows::of(&span, words)
            } else {
                rtl_line::Shows::default()
            };
            if has_rtl && rtl_line::only_marks(&span.text) {
                // It finds its letter when the whole line is there.
                let end = current_span.as_ref().map_or(0., |s| s.bbox.right());
                if span.bbox.x <= filled.max(end) + 0.1 * span.font_size {
                    filled = filled.max(span.bbox.right());
                }
                merged.push(rtl_line::Run { span, shows: own });
                continue;
            }
            let filled = std::mem::replace(&mut filled, f32::MIN);
            let mut letters = Letters::of(&span);
            if current_span.is_none() {
                // First span — move, no clone needed
                shows = own;
                known = letters;
                current_span = Some(span);
                continue;
            }

            // Take ownership of current to avoid borrow checker issues.
            // Safety: checked is_none() above which continues, so this is always Some.
            let mut current = match current_span.take() {
                Some(s) => s,
                None => {
                    current_span = Some(span);
                    continue;
                }
            };

            // A blank that was shown by itself has a place of its own: it is meant.
            let own_blank = std::mem::replace(&mut blank_alone, span.text.trim().is_empty());
            if !has_rtl
                && !own_blank
                && drop_blanks_over_letters((&mut current, &mut known), (&mut span, &mut letters))
            {
                // The gaps of the line were measured with these blanks, and none beside them
                // looks wide there.
                span.blank_before = Some(false);
            }

            // Spans drawn under different writing modes must never merge,
            // even when their baselines coincide. A horizontal (`wmode=0`)
            // span advances along x; a vertical (`wmode=1`) span advances
            // along y. The text-level merge semantics (same word, same line,
            // gap small enough to glue) all assume a single advance axis,
            // and the bbox-extension at the end of the merge branch grows
            // a horizontal bbox even if the right-hand side was a vertical
            // column. Fold per-span wmode into the line-equality test
            // up-front so all downstream merge variants (same-font,
            // cross-font glue, small-caps, decimal-merge) inherit the
            // gate. Without this, `BT 100 700 Td /F1 12 Tf (A) Tj
            // /F2 12 Tf (B) Tj ET` with F1 horizontal + F2 vertical glues
            // the two glyphs into a single horizontal span and clobbers
            // the wmode metadata for the vertical glyph.
            let wmode_compatible = current.wmode == span.wmode;
            // ±90°-rotated runs (text matrix rotation, not wmode) advance
            // along Y with their line axis on X, so the portrait same-line
            // test below reads PERPENDICULAR geometry for them: two runs
            // from adjacent rotated lines share a baseline-Y and sit a
            // word-gap apart in X, which glued words from different lines
            // of a rotated table into one span ("row" + "row" → "row row",
            //). Runs in a rotated frame never merge here; each
            // stays per-literal and the rotated-frame reading order and
            // word assembly handle them downstream.
            // "Never merge here" per the comment above means exactly that —
            // any non-zero rotation on either side stays per-literal, not
            // just the ±90° (vertical-quadrant) case. A 180°-rotated run
            // previously slipped through this gate (only ±90° was checked),
            // letting two upside-down lines' runs glue together under the
            // portrait same-line test below even though 180° text advances
            // in the opposite X direction.
            let rotation_compatible =
                current.rotation_degrees == 0.0 && span.rotation_degrees == 0.0;
            let y_diff = (span.bbox.y - current.bbox.y).abs();
            let same_line = y_diff < 1.0 && wmode_compatible && rotation_compatible;

            // Gap between end of current span and start of next span
            let current_end_x = current.bbox.x + current.bbox.width;
            let gap = span.bbox.x - current_end_x;
            // Only a guessed width can require this correction. Applying
            // it to the standard built-in widths turns slight overlaps
            // (kerning or rounding) into gaps that grow with the line.
            let font = self.span_fonts[current.sequence].as_ref();
            let reliable_widths =
                font.is_none_or(|f| f.has_explicit_widths() || f.has_builtin_widths());
            let space_gap = corrected_space_gap(
                if filled > current_end_x {
                    span.bbox.x - filled
                } else {
                    gap
                },
                reliable_widths,
                current.bbox.width,
                current.text.is_empty(),
            );

            // Column-boundary gap, font-size-aware. The same 6pt gap is
            // a column gutter at 11pt body text but normal word kerning
            // at a 36pt title; use 0.5em as a floor above the configured
            // absolute threshold.
            let font_size_ref = current.font_size.max(span.font_size);
            let column_threshold = self
                .merging_config
                .column_boundary_threshold_pt
                .max(font_size_ref * 0.5);
            let large_gap_indicates_column = gap > column_threshold;

            // SPLIT BOUNDARY CHECK: Respect boundaries from CamelCase splitting
            // If a span has split_boundary_before=true, it represents a word boundary
            // from a split operation (e.g., "the" + "General" from "theGeneral")
            // These should always be merged WITH a space, never without.
            let has_split_boundary = span.split_boundary_before;

            // Font identity: same base font AND same size AND same styling.
            // A change of resource within a stream still separates runs,
            // even when the font cache shares equivalent dictionaries.
            // Across streams the same alias carries no such information.
            let next_font = self.span_fonts[span.sequence].as_ref();
            let same_face = match (font, next_font) {
                (Some(a), Some(b)) => {
                    a.is(b)
                        && (current.mcid_scope != span.mcid_scope
                            || current.font_name == span.font_name)
                        || old_fonts::are_one(a, b)
                }
                (None, None) => current.font_name == span.font_name,
                _ => false,
            };
            // Fields of a row stand apart by several blanks. An outline that makes some of them
            // bold does not part the run, or the row would be a line of text.
            let fields = current.text.ends_with("  ") || span.text.starts_with("  ");
            let weight = match (current.font_weight, span.font_weight) {
                (first, next) if first == next || span.text.trim().is_empty() => first,
                (_, next) if current.text.trim().is_empty() => next,
                _ => FontWeight::Normal,
            };
            let is_same_font = same_face
                && (current.font_size - span.font_size).abs() < 0.01
                && (current.font_weight == span.font_weight || fields)
                && current.is_italic == span.is_italic;

            // MCID identity: per ISO 32000-1:2008 §14.6, two adjacent
            // Tj operators that sit in different marked-content
            // sequences belong to different *structure elements*.
            // Merging them would silently fuse their identities (the
            // merged span keeps `current.mcid`) and lose the
            // boundary that downstream consumers — structure-tree
            // reading order, tree-scope ActualText suppression,
            // table-cell membership — rely on. Adjacent spans whose
            // MCIDs differ (including one `None` ↔ one `Some(_)`)
            // are kept separate.
            let same_mcid = current.mcid == span.mcid;

            // Cross-font word glue: same-baseline spans in different
            // fonts/weights, tight gap (<0.25em), both sides alphabetic,
            // and one side is a single character. Targets the drop-cap /
            // single-letter-small-caps typography pattern where per-
            // letter emphasis runs would corrupt proper nouns.
            //
            // Issue 484 (pr-136-example.pdf): CJK ideographs satisfy
            // `is_alphabetic()` per Unicode, so a CJK→Latin (or Latin→CJK)
            // transition between adjacent characters in different fonts —
            // the standard mixed-script PDF layout pattern — was triggering
            // cross-font glue and concatenating "神鹰集团" + "Z" into
            // "神鹰集团Z" with no separator. Word-F1 against pdftotext
            // ground truth (which inserts a space at every CJK↔non-CJK
            // boundary) then loses both the trailing CJK token and the
            // leading Latin/digit token. Skip cross-font glue when the
            // boundary crosses CJK / non-CJK scripts.
            //
            // EXCLUDES fullwidth ASCII (U+FF01..FF5E) and CJK Symbols
            // Punctuation (U+3000..303F) — those operator-style glyphs sit
            // inline with adjacent Latin/digit in CJK technical writing
            // (e.g. "60000≤Q＜80000" in issue-336). Treating them as a CJK
            // boundary would split the compound token.
            let is_cjk_char = |c: char| {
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
            let prev_tail_char = current.text.chars().last();
            let curr_head_char = span.text.chars().next();
            let crosses_cjk_boundary = match (prev_tail_char, curr_head_char) {
                (Some(p), Some(c)) => is_cjk_char(p) != is_cjk_char(c),
                _ => false,
            };
            // Drop-caps / single-letter emphasis sit TIGHT against their word
            // (gap ~0, often overlapping). A gap in word-space territory
            // (≥~0.15em) across a font change is a genuine token boundary —
            // typically a word followed by a single-letter math variable in a
            // math-italic run (`solution` → `U`). Gluing those drops the space
            // poppler/PDFium keep. The 0.12em ceiling is the valley between
            // drop-cap kerning (~0) and a word space (≥~0.2em). (Previously
            // 0.25em, which is itself a full word space: the v0.3.75
            // advance-fold made per-glyph advance accurate enough that these
            // ~0.24em gaps — formerly inflated above 0.25em by the advance
            // undershoot — dropped under the ceiling and began gluing.)
            let cross_font_word_glue = !is_same_font
                && same_line
                && gap > -1.0
                && gap < font_size_ref * 0.12
                && !current.text.is_empty()
                && !span.text.is_empty()
                && !crosses_cjk_boundary
                && prev_tail_char.is_some_and(|c| c.is_alphabetic())
                && curr_head_char.is_some_and(|c| c.is_alphabetic())
                && (known.count == 1 || letters.count == 1)
                && old_fonts::code(font) == old_fonts::code(next_font);

            // Small-caps / drop-cap glue: same base font and same
            // weight/italic flags but different font_size, adjacent
            // on the same baseline, both alphabetic. PDFs simulate
            // small-caps by rendering the capital initial at body
            // font size and the remaining letters at a reduced
            // size in the same font, emitted as separate Tj runs
            // with zero gap between them. The strict `is_same_font`
            // gate rejects the merge because of the size mismatch,
            // and the single-character drop-cap glue above doesn't
            // help when both runs are multi-character (an initial
            // run of several full-size capitals followed by a
            // reduced-size remainder). Spec basis: PDF §9.3.1
            // treats font_size as a graphics-state parameter that
            // may change between Tj operators; nothing in §9.4
            // makes such a change a word boundary.
            let small_caps_glue = !is_same_font
                && same_face
                && current.font_weight == span.font_weight
                && current.is_italic == span.is_italic
                && same_line
                && gap.abs() < 1.0
                && !current.text.is_empty()
                && !span.text.is_empty()
                && !crosses_cjk_boundary
                && prev_tail_char.is_some_and(|c| c.is_alphabetic())
                && curr_head_char.is_some_and(|c| c.is_alphabetic());

            // Merge threshold: Use configured values
            // Negative gaps: use severe_overlap_threshold_pt (default -0.5pt)
            // Positive gaps: use a threshold that allows for justified text but
            // avoids merging across clear column boundaries.
            // Same-font spans are merged more aggressively to reconstruct words.
            let merge_threshold_pt = if is_same_font {
                column_threshold.max(3.0)
            } else {
                // Different fonts: only merge if they are effectively overlapping
                // to handle minor kerning/rounding issues, but generally keep separate.
                0.5
            };

            // Normal spaces in a tracked line can exceed the usual
            // column threshold. The residual advances on both sides
            // already establish spacing across this word boundary.
            let tracked = matches!(line_thresholds[span_idx], LineGap::TrackBelow(limit)
                if (limit..current.font_size.min(GUTTER)).contains(&gap));
            let should_merge = (same_line && is_same_font && same_mcid && tracked)
                || (same_line
                    && is_same_font
                    && same_mcid
                    && (self.merging_config.severe_overlap_threshold_pt..merge_threshold_pt)
                        .contains(&gap)
                    && !large_gap_indicates_column)
                || (same_line && has_split_boundary && same_mcid)
                || (cross_font_word_glue && same_mcid)
                || (small_caps_glue && same_mcid);

            // DECIMAL VALUE MERGE: Some forms place integer and decimal parts
            // of dollar amounts in separate fixed-width boxes.
            // e.g., "123456" (integer box) + "72" (cents box) with ~10pt gap.
            // Detect this pattern: both spans are pure digits, the second is
            // exactly 1-2 digits (cents), same line, and there's a meaningful
            // column-boundary-sized gap between them.
            //
            // Issue 484 (pr-136-example.pdf): without a minimum-gap floor this
            // also matches tightly-packed adjacent digit characters from CJK
            // documents that emit each glyph as its own Tj — e.g. the year
            // "2013" rendered as four separate TjL operators with sub-pixel
            // gaps was being mangled into "201.3", losing the year token from
            // word-F1 scoring. Real "$123 _ 45" split-box layouts always have
            // a gap > ~half the font size; tight letter spacing is < 0.1 em.
            // A separator glyph drawn INSIDE the gap is proof the two digit
            // runs are distinct tokens (the comma of a subscript index pair
            // like `P_{1,0}`, drawn out of content-stream order): a genuine
            // split-box amount has nothing between its boxes. The gap band
            // alone cannot make this call — an index pair and a real
            // split-box amount can sit at the same gap-to-font-size ratio.
            // A genuine split-box amount prints its integer and cents at
            // the SAME size; a digit run markedly smaller than its
            // neighbour is super/subscript context (the exponent of a
            // scientific-notation value next to the following value's
            // mantissa), and fusing those fabricates a decimal.
            let decimal_sizes_match = {
                let (a, b) = (current.font_size, span.font_size);
                a > 0.0 && b > 0.0 && (a.min(b) / a.max(b)) >= 0.85
            };
            //
            // The gap also needs an upper ceiling. In scientific and math
            // PDFs, subscript index pairs like `P_{1,0}` draw the two subscript
            // digits in a smaller font (~7pt) spaced ~1.5-1.7x the font size
            // apart; too loose a ceiling lets the rule fire and invent a
            // decimal ("1" + "0" -> "1.0"). Genuine split-box amounts cluster
            // near ~0.8-1.0x the font size, so a 1.3x ceiling separates real
            // integer/cents boxes from widely-spaced subscripts.
            let min_decimal_gap = current.font_size * 0.4;
            let max_decimal_gap = current.font_size * 1.3;
            let decimal_merge = same_line
                && same_mcid
                && decimal_sizes_match
                && gap > min_decimal_gap
                && gap < max_decimal_gap
                && !current.text.is_empty()
                && !span.text.is_empty()
                && known.are_digits
                && letters.are_digits
                && (1..=2).contains(&span.text.len())
                && may_look(ink_boxes.len())
                && !decimal_gap_has_ink(&ink_boxes, &current.bbox, &span.bbox);

            // Snapshot the pre-merge shape for the positional `char_widths`
            // maintenance below: the merged text is `current + [separator] +
            // span`, so each contribution's widths must land at the same
            // position its chars occupy. (Captured before any branch mutates
            // `current.text` / `current.bbox`.)
            let current_chars_before = known.count;
            let bytes_before = current.text.len();
            let span_char_count = letters.count;

            if decimal_merge {
                // Join integer and decimal parts with "."
                log::debug!(
                    "Decimal value merge: '{}' + '{}' -> '{}.{}' (gap={:.1}pt)",
                    current.text,
                    span.text,
                    current.text,
                    span.text,
                    gap
                );
                current.text.push('.');
                current.text.push_str(&span.text);
            } else if cross_font_word_glue || (small_caps_glue && same_mcid) {
                // Mid-word font/weight change: concatenate without any space
                // or space-heuristic — these are same-word character runs.
                //
                // `small_caps_glue` belongs here for the same reason, and
                // reaching the space heuristic instead is what put a space
                // inside a small-capitals caption: it admitted the merge, then
                // the heuristic it fell through to inserted a space anyway, so
                // `TABLE 66.01-11(5)-COORDINATES OF CHROMATICITY` came out as
                // `...-C OORDINATES...`. The predicate already establishes that
                // the two runs share a font, a weight, a slant and a baseline
                // and sit within a point of each other; ISO 32000-1:2008 §9.3.1
                // makes the size a graphics-state parameter that may change
                // between show operators, and nothing in §9.4 makes such a
                // change a word boundary.
                current.text.push_str(&span.text);
            } else if should_merge {
                // PHASE 1 FIX: Check if next span is entirely whitespace-only OR marked as offset_semantic space
                // If either is true, never insert an additional space - just concatenate directly
                // This prevents double-space issue when TJ processor creates space spans
                let next_is_whitespace_only = span.text.chars().all(|c| c.is_whitespace());
                let next_is_offset_semantic_space = span.offset_semantic && next_is_whitespace_only;

                // Merge spans: append text in-place using push_str (O(n) total vs O(n²) with format!)
                if next_is_whitespace_only {
                    // Next span is already space-only: just concatenate without adding more space
                    log::debug!(
                        "Merging with whitespace-only span: '{}' + '{}' (whitespace, offset_semantic={})",
                        current.text,
                        span.text.escape_default(),
                        span.offset_semantic
                    );
                    current.text.push_str(&span.text);
                } else {
                    let tj_offset_triggered_override = has_split_boundary;
                    let font_name = font.map_or(&current.font_name, |f| &f.base_font);
                    let mut space_decision = should_insert_space(
                        &current.text,
                        &span.text,
                        space_gap,
                        current.font_size,
                        font_name,
                        last_font.is_monospace(font_name),
                        font.map(|font| &**font),
                        tj_offset_triggered_override,
                        &self.merging_config,
                        Some(&current.bbox),
                        Some(&span.bbox),
                        current.font_size,
                        span.font_size,
                        current.horizontal_scaling,
                        current.is_invisible,
                    );

                    // #847 M2: narrow-word-gap rescue. The fixed intra-word
                    // kerning guard suppresses genuine word gaps on condensed/
                    // tracked lines with no space glyph (bold headings, running
                    // footers). When this line's own gap distribution is clearly
                    // bimodal and this gap sits in the inter-word cluster, honor
                    // the boundary. Only ever ADDS a space (never removes one),
                    // and ONLY when the suppression came from the purely-
                    // geometric intra-word kerning guard — never the semantic
                    // no-space rules (complex-script/Brahmic, CJK, ligature),
                    // else Bengali/Devanagari syllables shatter into fragments.
                    // RTL is excluded too — the ReversedChars guard below owns
                    // that decision.
                    // Two guards keep the narrow-gap rescue off dense math, whose
                    // sub/superscript gaps are the same ~0.10 em magnitude as a
                    // condensed footer's word gap:
                    //   * same-baseline: never rescue directly across a
                    //     super/subscript baseline shift, and
                    //   * empty-gap: never rescue when another glyph's ink sits
                    //     inside the gap — a subscript drawn between a variable
                    //     and the next symbol (`λᵢ r…`) inflates the `λ`→`r` gap
                    //     though both share the baseline; the ink in the gap marks
                    //     it as not-a-word-boundary. A genuine footer word gap is
                    //     empty. (`λᵢ` must not become `λ i`.)
                    let same_baseline = (current.bbox.y - span.bbox.y).abs()
                        < current.font_size.max(span.font_size).max(1.0) * 0.04;
                    // Split only when the PER-LINE bimodal threshold fires.
                    // A uniform per-pair advance floor (the way pdfminer/
                    // poppler decide word boundaries) would catch a few more
                    // footer instances this adaptive test misses, but a fixed
                    // magnitude cannot tell a 0.10 em condensed word gap from
                    // 0.10 em loose intra-word tracking, so it also splits
                    // real words on loosely-set/scanned lines
                    // (`walking` → `wa lking`) — exactly the over-splitting
                    // pdfminer exhibits. The per-line bimodal only fires when
                    // the intra-word cluster is genuinely tight, so it never
                    // over-splits, at the cost of the handful of footer
                    // instances whose gap distribution is not cleanly bimodal.
                    let least = match line_thresholds[span_idx] {
                        LineGap::SeparateAbove(least)
                            if space_decision.source == SpaceSource::IntraWordKerning
                                && !self.saw_reversed_chars =>
                        {
                            least
                        }
                        // A line whose words are set one by one tells by itself.
                        LineGap::Words(least) if !space_decision.insert_space => least,
                        _ => f32::INFINITY,
                    };
                    if gap > least
                        && same_baseline
                        && may_look(ink_boxes.len())
                        && !gap_has_intervening_glyph(&ink_boxes, &current.bbox, &span.bbox)
                    {
                        space_decision = SpaceDecision::insert(SpaceSource::GeometricGap, 0.9);
                    }

                    if let LineGap::TrackBelow(limit) = line_thresholds[span_idx] {
                        if gap < limit {
                            space_decision.insert_space = false;
                        } else if tracked
                            && !blank_alone
                            && !current.text.ends_with(' ')
                            && !span.text.starts_with(' ')
                        {
                            space_decision = SpaceDecision::insert(SpaceSource::GeometricGap, 0.9);
                        }
                    }

                    // The gaps of a line tell the blanks of Chinese and Japanese text.
                    if let Some(blank) = span.blank_before {
                        space_decision.insert_space = blank;
                    } else if space_decision.insert_space
                        && same_face
                        && same_baseline
                        && !has_split_boundary
                        && reliable_widths
                        && number_continues(&current, &span, space_gap, font.map(|f| &**f))
                    {
                        space_decision.insert_space = false;
                    }

                    // ReversedChars Arabic word-shatter guard (ISO 32000-1
                    // §14.8.2.3.3). On a page that draws RTL glyphs individually
                    // under /ReversedChars, real word boundaries are marked with
                    // explicit space glyphs (preserved above as whitespace-only
                    // spans). A GEOMETRIC space between two cursively-adjacent
                    // Arabic letters is therefore a positioning artifact, not a
                    // word break — suppress it so words stay whole (إسبريسو, not
                    // إس بر يسو). Only fires on ReversedChars pages, so ordinary
                    // geometric-spaced Arabic producers are unaffected.
                    if self.saw_reversed_chars && space_decision.insert_space {
                        use crate::text::rtl_detector::is_arabic_letter;
                        let prev_ar = current
                            .text
                            .chars()
                            .next_back()
                            .is_some_and(|c| is_arabic_letter(c as u32));
                        let next_ar = span
                            .text
                            .chars()
                            .next()
                            .is_some_and(|c| is_arabic_letter(c as u32));
                        if prev_ar && next_ar {
                            space_decision.insert_space = false;
                        }
                    }

                    log::debug!(
                        "Span merge decision: gap={:.2}pt, decision={:?}, source={:?}, confidence={:.2}, offset_semantic={}",
                        gap,
                        space_decision.insert_space,
                        space_decision.source,
                        space_decision.confidence,
                        span.offset_semantic
                    );

                    if space_decision.insert_space {
                        // Space insertion triggered by unified decision
                        // But SKIP if this span is already a TJ-offset space (would create double space)
                        if next_is_offset_semantic_space {
                            log::debug!(
                                "Suppressing space insertion: next span is already TJ-offset space"
                            );
                            current.text.push_str(&span.text);
                        } else {
                            // Prevent double-space edge case
                            let would_create_double_space =
                                current.text.ends_with(' ') && span.text.starts_with(' ');

                            if would_create_double_space {
                                log::debug!(
                                    "Preventing double-space: current ends with space, next starts with space"
                                );
                                current.text.push_str(&span.text);
                            } else {
                                log::trace!("Space via {:?}", space_decision.source);
                                current.text.push(' ');
                                current.text.push_str(&span.text);
                            }
                        }
                    } else {
                        // No space: adjacent characters within same word
                        log::trace!(
                            "No space insertion: decision source={:?}",
                            space_decision.source
                        );
                        current.text.push_str(&span.text);
                    }
                }
            }

            if decimal_merge || should_merge || cross_font_word_glue {
                if has_rtl {
                    // A blank or a point that was put in between is one byte.
                    let at = current.text.len() - span.text.len();
                    shows.join(own, at, at - bytes_before, current_end_x);
                }
                current.rtl_draw_logical |= span.rtl_draw_logical;
                current.rtl_keep_order |= span.rtl_keep_order;
                // Extend bounding box to include both spans
                let new_width = (span.bbox.x + span.bbox.width) - current.bbox.x;
                let new_height = current.bbox.height.max(span.bbox.height);

                current.bbox.width = new_width;
                current.bbox.height = new_height;

                // Keep `char_widths` in POSITIONAL lockstep with the merged
                // text. The downstream width-based splitters
                // `is_column_spanning_decimal` and `char_widths_boundary_split`
                // (document.rs) fire when
                // `char_widths.len() < char_count`, and
                // `TextSpan::to_chars` pairs each glyph's accurate
                // `char_x_offsets` origin with `char_widths[i]` — so every
                // width entry must sit at the same index as its char, not
                // merely make the lengths match. A trailing `resize` after a
                // width-less contribution (e.g. a TJ-offset space span merging
                // FIRST) shifted every later width one slot left, pairing each
                // glyph with its neighbor's advance and opening phantom
                // intra-word gaps that the word-gap clusterer split on
                // (`module` → `m|odu|le`). Maintain the merged
                // vector as `current + [separator] + span`, normalizing each
                // contribution at its own position instead.
                let pad = if current.font_size > 0.0 {
                    current.font_size * 0.25
                } else {
                    1.0
                };
                // 1. Normalize the accumulated widths to the pre-merge char
                //    count. A width-less contribution is split uniformly
                //    across its bbox (matching `to_chars`' uniform fallback);
                //    a partially-populated one keeps the legacy tail-pad.
                if current.char_widths.is_empty() && current_chars_before > 0 {
                    let old_width = (current_end_x - current.bbox.x).max(0.0);
                    current.char_widths.resize(
                        current_chars_before,
                        old_width / current_chars_before as f32,
                    );
                } else if current.char_widths.len() != current_chars_before {
                    current.char_widths.resize(current_chars_before, pad);
                }
                // 2. Inserted separator ('.' or ' ') widths land at the
                //    separator's own position: the real geometric gap the
                //    separator stands in for, with the legacy pad as the
                //    fallback for overlapping/degenerate layouts.
                // A separator is one byte.
                let separator_count = current.text.len() - bytes_before - span.text.len();
                known.join(letters, separator_count);
                let merged_char_count = known.count;
                if separator_count > 0 {
                    let sep_gap = span.bbox.x - current_end_x;
                    let sep_width = if sep_gap.is_finite() && sep_gap > 0.0 {
                        sep_gap / separator_count as f32
                    } else {
                        pad
                    };
                    current
                        .char_widths
                        .resize(current_chars_before + separator_count, sep_width);
                }
                // 3. Append the merged-in span's widths, normalized the same
                //    way at its position.
                if span.char_widths.is_empty() && span_char_count > 0 {
                    let per_char = (span.bbox.width / span_char_count as f32).max(0.0);
                    current
                        .char_widths
                        .extend(std::iter::repeat_n(per_char, span_char_count));
                } else {
                    current.char_widths.extend_from_slice(&span.char_widths);
                    current.char_widths.resize(merged_char_count, pad);
                }
                debug_assert_eq!(
                    current.char_widths.len(),
                    merged_char_count,
                    "char_widths must stay in lockstep with merged text"
                );

                // Preserve the merged-in glyph's TRUE origin for scrambled-RTL
                // producers (e.g. /ReversedChars + per-glyph /ActualText Arabic,
                // ISO 32000-1 §14.8.2.3.3 / §14.9.4). Such producers reposition
                // glyphs out of advance-order, so the appended raw advances collapse
                // the merged span to advance-flow and `to_chars()` loses each glyph's
                // true x — the RTL visual-order sort (`merge_rtl_line_to_visual_span`)
                // then mis-places zero-width marks (القهوة → قالهوة). After the
                // char_widths are in lockstep with the (possibly space-inserted) text,
                // stretch the advance leading into the merged-in span's LAST glyph so
                // `to_chars()` reconstructs it at `span.bbox.x`. Gated to Arabic so
                // Latin/CJK output stays byte-identical.
                let n = current.char_widths.len();
                if n >= 2 && (1..n).contains(&span_char_count) && known.touch_arabic && may_look(n)
                {
                    // Index of the merged-in span's FIRST glyph in the (possibly
                    // space-inserted) merged text, and its target relative x.
                    let first_idx = n - span_char_count;
                    let prefix: f32 = current.char_widths[..first_idx].iter().sum();
                    let want = span.bbox.x - current.bbox.x;
                    let adjust = want - prefix;
                    if adjust.abs() > 0.01 {
                        // Put the gap into the advance leading into that glyph.
                        current.char_widths[first_idx - 1] += adjust;
                    }
                }

                // After a cross-font glue, adopt the longer run's font
                // metadata. The single-letter side was typographic
                // decoration, not semantic emphasis, so the dominant-run
                // style should win.
                if cross_font_word_glue && span_char_count > merged_char_count - span_char_count {
                    self.span_fonts[current.sequence] = self.span_fonts[span.sequence].clone();
                    current.font_name = span.font_name.clone();
                    current.font_weight = span.font_weight;
                    current.is_italic = span.is_italic;
                }

                if is_same_font {
                    current.font_weight = weight;
                }

                log::trace!(
                    "Merged span: appended '{}' (gap={:.1}pt, now {} chars)",
                    span.text,
                    gap,
                    current.text.len()
                );

                // Keep trailing word's Tz and visibility so the next boundary's
                // space width matches the word that precedes it.
                current.horizontal_scaling = span.horizontal_scaling;
                current.is_invisible = span.is_invisible;

                // Put modified current back
                current_span = Some(current);
            } else {
                // Not mergeable: save current and start new span
                if same_line {
                    if span.split_boundary_before {
                        log::trace!(
                            "Not merging spans (split boundary): '{}' | '{}'",
                            current.text,
                            span.text
                        );
                    } else {
                        log::trace!(
                            "Not merging spans (gap={:.1}pt > 3pt): '{}' | '{}'",
                            gap,
                            current.text,
                            span.text
                        );
                    }
                }
                merged.push(rtl_line::Run {
                    span: current,
                    shows: std::mem::replace(&mut shows, own),
                });
                known = letters;
                current_span = Some(span);
            }
        }

        // Don't forget the last span
        if let Some(last) = current_span {
            merged.push(rtl_line::Run { span: last, shows });
        }

        log::debug!(
            "Merged adjacent spans: {} -> {} spans",
            old_len,
            merged.len()
        );

        self.spans = if has_rtl {
            // As far apart as the columns above.
            let floor = self.merging_config.column_boundary_threshold_pt;
            rtl_line::order_lines(merged, |size| floor.max(size * 0.5))
        } else {
            merged.into_iter().map(|run| run.span).collect()
        };
    }

    /// Sort extracted characters by reading order (top-to-bottom, left-to-right).
    ///
    /// This is critical for proper text extraction as PDF content streams are
    /// organized for rendering efficiency, not reading order.
    fn sort_by_reading_order(&mut self) {
        self.chars.sort_by(|a, b| {
            // Handle NaN/Inf values - treat them as at the end
            if !a.bbox.y.is_finite() {
                return if b.bbox.y.is_finite() {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                };
            }
            if !b.bbox.y.is_finite() {
                return std::cmp::Ordering::Less;
            }

            // Sort by Y descending (top first), then by X ascending (left to right)
            // Round Y coordinates to ensure transitivity of the comparison function
            let row = |c: &TextChar| c.bbox.y.round() as i32;
            let rows = if a.bbox.y == b.bbox.y {
                std::cmp::Ordering::Equal
            } else {
                row(b).cmp(&row(a))
            };

            match rows {
                std::cmp::Ordering::Equal => {
                    // Same line: sort by X ascending (left to right)
                    if !a.bbox.x.is_finite() {
                        return if b.bbox.x.is_finite() {
                            std::cmp::Ordering::Greater
                        } else {
                            std::cmp::Ordering::Equal
                        };
                    }
                    if !b.bbox.x.is_finite() {
                        return std::cmp::Ordering::Less;
                    }

                    if a.bbox.x < b.bbox.x {
                        std::cmp::Ordering::Less
                    } else if a.bbox.x > b.bbox.x {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                }
                other => other,
            }
        });
    }

    /// ISSUE 1 FIX: Split fused words created by PDF authoring defects
    ///
    /// Some PDFs encode multiple words as a single TJ string without spacing:
    /// - "theGeneral" instead of "the" + "General"
    /// - "lengthThis" instead of "length" + "This"
    /// - "helporganisationscraft" (partial fusion)
    ///
    /// This post-processor detects word fusions and splits them into separate spans.
    ///
    /// Uses two strategies:
    /// 1. **CamelCase detection** (first priority): Detects lowercase->uppercase transitions
    ///    - Example: "theGeneral" -> ["the", "General"]
    /// 2. **Dictionary-based segmentation** (fallback): Uses Viterbi algorithm with word dictionary
    ///    - Example: "helporganisationscraft" -> ["help", "organisations", "craft"]
    ///
    /// Per ISO 32000-1:2008 Section 9.4.4: "Text strings are as long as possible" - spaces
    /// are positioning artifacts, so word fusions must be detected and reconstructed.
    #[allow(dead_code)]
    fn split_fused_words(&mut self) {
        let mut split_spans = Vec::new();

        for span in &self.spans {
            // DEBUG: Log field values before cloning
            log::debug!(
                "split_fused_words() processing span '{}' (offset_semantic={}, split_boundary_before={})",
                if span.text.len() <= 30 {
                    &span.text
                } else {
                    "[whitespace or long text]"
                },
                span.offset_semantic,
                span.split_boundary_before
            );

            // Try CamelCase split (handles mixed-case fusions)
            let parts = self.split_on_camelcase(&span.text);

            if parts.len() == 1 {
                // No split needed
                let cloned = span.clone();
                log::debug!(
                    "  → No split: cloned offset_semantic={} (text: '{}')",
                    cloned.offset_semantic,
                    if cloned.text.len() <= 30 {
                        &cloned.text
                    } else {
                        "[whitespace or long text]"
                    }
                );
                split_spans.push(cloned);
            } else {
                // Split into multiple spans with proportional bounding boxes
                let total_chars = span.text.len() as f32;
                let mut char_pos = 0;

                for (i, part) in parts.iter().enumerate() {
                    let part_len = part.len() as f32;
                    let part_ratio = part_len / total_chars;

                    // Calculate proportional bounding box
                    let new_width = span.bbox.width * part_ratio;
                    let new_x = span.bbox.x + (span.bbox.width * (char_pos as f32 / total_chars));

                    let mut new_span = span.clone();
                    new_span.text = part.clone();
                    new_span.bbox.x = new_x;
                    new_span.bbox.width = new_width;

                    // Set split_boundary_before flag for all parts except the first
                    // This prevents them from being re-merged during span merging
                    if i > 0 {
                        new_span.split_boundary_before = true;
                    }

                    log::debug!(
                        "  → Split part {}: '{}' offset_semantic={} split_boundary_before={}",
                        i,
                        part,
                        new_span.offset_semantic,
                        new_span.split_boundary_before
                    );
                    split_spans.push(new_span);
                    char_pos += part.len();
                }
            }
        }

        self.spans = split_spans;
    }

    /// Detect CamelCase boundaries and split text into parts
    ///
    /// Splits on lowercase->uppercase transitions:
    /// - "theGeneral" -> ["the", "General"]
    /// - "lengthThis" -> ["length", "This"]
    /// - "helporganisationscraft" -> ["help", "organisations", "craft"]
    #[allow(dead_code)]
    fn split_on_camelcase(&self, text: &str) -> Vec<String> {
        let mut parts = Vec::new();
        let mut current_part = String::new();
        let mut prev_is_lower = false;

        for ch in text.chars() {
            if prev_is_lower && ch.is_uppercase() {
                // CamelCase boundary detected
                if !current_part.is_empty() {
                    parts.push(current_part.clone());
                    current_part.clear();
                }
                current_part.push(ch);
                prev_is_lower = false;
            } else {
                current_part.push(ch);
                prev_is_lower = ch.is_lowercase();
            }
        }

        if !current_part.is_empty() {
            parts.push(current_part);
        }

        // Only return split if we found at least 2 parts with actual boundaries
        if parts.len() > 1 {
            parts
        } else {
            vec![text.to_string()]
        }
    }

    /// Emit the glyphs and spacing of a TJ array.
    fn show_array(&mut self, array: &[TextElement]) -> Result<()> {
        // Whether the letters of the array are spaced by moves, worked out when
        // a move first counts as a space; the font stays through the array.
        let font = self.state_stack.current().font.clone();
        let mut letters: Option<Option<f32>> = None;
        let mut tracking = None;
        let parted = self.parted(array);
        for (idx, element) in array.iter().enumerate() {
            if self.extract_spans && self.glyph_limit == 0 {
                break;
            }
            match element {
                TextElement::String(s) => {
                    self.show_text(s)?;
                }
                TextElement::Offset(offset) => {
                    // Adjust text position by offset (in thousandths of em)
                    let state = self.state_stack.current();
                    let tx = -*offset / 1000.0 * state.font_size * state.horizontal_scaling / 100.0;

                    // HEURISTIC: Insert space character for significant negative offsets
                    //
                    // PDF Spec Reference: ISO 32000-1:2008, Section 9.4.4
                    // The spec defines text positioning but does NOT specify when a positioning
                    // offset represents a word boundary vs. tight kerning.
                    //
                    // In PDFs, spaces are often represented as negative positioning offsets in TJ arrays,
                    // not as explicit space characters. For example:
                    // [(Text1) -200 (Text2)] TJ <- the -200 creates visual spacing
                    //
                    // Geometry-based adaptive threshold (based on font metrics)
                    // Formula: adaptive_threshold = -(average_glyph_width * word_margin_ratio)
                    // This adapts to different font sizes and families.
                    // Fallback: static threshold if font unavailable or adaptive disabled.
                    let threshold = self.calculate_adaptive_tj_threshold();
                    let mut wide = || {
                        *offset < threshold
                            && *offset
                                < threshold
                                    + *tracking.get_or_insert_with(|| self.negative_tracking(array))
                            && letters
                                .get_or_insert_with(|| letter_spacing(array, font.as_deref()))
                                .is_none_or(|bound| *offset < bound)
                    };
                    if parted
                        .as_ref()
                        .map_or_else(&mut wide, |parted| parted.moves[idx])
                    {
                        let text_matrix = state.text_matrix;
                        let ctm = state.ctm;
                        let font_size = state.font_size;

                        // Calculate effective font size (accounting for CTM and text matrix scaling)
                        let combined = ctm.multiply(&text_matrix);
                        let effective_font_size =
                            font_size * (combined.d * combined.d + combined.b * combined.b).sqrt();

                        // Create space character at current position
                        // Apply CTM to get position in user space
                        let text_pos = text_matrix.transform_point(0.0, 0.0);
                        let pos = ctm.transform_point(text_pos.x, text_pos.y);
                        // Calculate rotation from matrix: atan2(b, a)
                        let rotation_degrees = combined.b.atan2(combined.a).to_degrees();

                        let space_char = TextChar {
                            char: ' ',
                            bbox: Rect::new(
                                pos.x,               // X position in user space
                                pos.y,               // Y position in user space
                                tx.abs(),            // Width = the gap being created
                                effective_font_size, // Height = effective font size
                            ),
                            font_size: effective_font_size,
                            origin_x: pos.x,
                            origin_y: pos.y,
                            rotation_degrees,
                            advance_width: tx.abs(),
                        };
                        if self.can_emit(space_char.bbox) {
                            if self.extract_spans && self.chars.len() >= self.glyph_limit {
                                self.discard_glyphs();
                                return Ok(());
                            }
                            self.chars.push(space_char);
                        }
                    }

                    // Route through advance_text_matrix so the
                    // axis swap (H vs V) lives in one place.
                    // Per ISO 32000-1 §9.4.4 a TJ numeric
                    // offset shifts along the active writing
                    // axis: x for WMode 0, y for WMode 1.
                    self.state_stack.current_mut().advance_text_matrix(tx);
                }
            }
        }
        Ok(())
    }

    /// Glyphs advance one by one, whereas the text-run buffer advances once
    /// per string. Preserve both floating point accumulation orders. Every
    /// other part of the graphics state is read-only during these calls.
    fn capture_glyphs(&mut self, show: impl FnOnce(&mut Self) -> Result<()>) {
        if self.glyph_limit == 0 {
            return;
        }
        let state = self.state_stack.current_mut();
        std::mem::swap(&mut state.text_matrix, &mut state.glyph_matrix);
        let result = show(self);
        let state = self.state_stack.current_mut();
        std::mem::swap(&mut state.text_matrix, &mut state.glyph_matrix);
        if result.is_err() || self.chars.capacity() > self.glyph_limit {
            self.discard_glyphs();
        }
    }

    /// Whether the character spacing sets every glyph into a column of its own.
    ///
    /// Beyond an em, digits and signs of one string are the cells of a row.
    /// Letters are so from two ems on: the words of a heading can stand with
    /// their letters more than an em apart. A Chinese, Japanese or Korean label
    /// is one word at any distance, spread over the width of its cell. Beyond
    /// 40 ems, more than half of a page, there are ornaments at both ends of a
    /// line. Taken for cells, they hide where the columns of the page end.
    fn sets_columns<'a>(&self, strings: impl IntoIterator<Item = &'a Vec<u8>>) -> bool {
        let state = self.state_stack.current();
        let apart = state.char_space / state.font_size;
        if !(1.0..40.0).contains(&apart) {
            return false;
        }
        let Some(font) = state.font.as_deref() else {
            return false;
        };
        let mut cells = false;
        for string in strings {
            let glyphs = TextCharIter::new(string, Some(font));
            let text: String = glyphs
                .filter_map(|(code, bytes)| font.text_for_width(code.into(), bytes))
                .collect();
            let mut shown = text.chars().filter(|c| !c.is_whitespace());
            if text.contains(crate::pipeline::converters::is_cjk_char) && shown.clone().count() > 1
            {
                return false;
            }
            cells |= shown.any(|c| match c {
                '\u{e000}'..='\u{f8ff}' | '\u{fffd}' => false,
                c if c.is_alphabetic() => apart >= 2.0,
                c => !c.is_control(),
            });
        }
        cells
    }

    /// Modified by DocTwill: whether the character spacing stands for the blanks of an array.
    ///
    /// Where most gaps of a few words are alike, some producers set them once as the character
    /// spacing, and a move takes it back between two letters of one word. Where nearly every
    /// letter keeps the spacing, or a blank is written too, the letters are only set apart.
    fn writes_blanks_as_spacing(&self, array: &[TextElement]) -> bool {
        /// The narrowest blank between two words, and how exactly it is taken back, in em.
        const NARROW: f32 = 0.15;
        const EXACT: f32 = 0.02;
        /// So many blanks can stand for one gap between two letters of a word.
        const MOST: usize = 3;
        let state = self.state_stack.current();
        let apart = state.char_space / state.font_size;
        let is_back = |offset: f32| (offset / 1000.0 - apart).abs() <= EXACT;
        let could_be = |element: &TextElement| matches!(element, TextElement::Offset(offset) if is_back(*offset));
        if !(NARROW..1.0).contains(&apart) || state.text_wmode != 0 || !array.iter().any(could_be) {
            return false;
        }
        let Some(font) = state.font.as_deref() else {
            return false;
        };
        let (mut blanks, mut joints) = (0, 0);
        let mut moved = None;
        for element in array {
            let string = match element {
                TextElement::String(string) => string,
                TextElement::Offset(offset) => {
                    moved = moved.map(|sum: f32| sum + offset);
                    continue;
                }
            };
            for (code, bytes) in TextCharIter::new(string, Some(font)) {
                let text = font.text_for_width(code.into(), bytes);
                if text.is_some_and(|text| text.starts_with(char::is_whitespace)) {
                    return false;
                }
                match moved {
                    Some(offset) if is_back(offset) => joints += 1,
                    Some(offset) if apart - offset / 1000.0 >= NARROW => blanks += 1,
                    _ => {}
                }
                moved = Some(0.0);
            }
        }
        blanks > 0 && blanks <= MOST * joints
    }

    /// Show strings whose character spacing sets columns.
    ///
    /// Some producers write a row of a table like this: a spacing of several
    /// ems parts the values of one digit, and moves in the array take it back
    /// between the letters of a word. The spacing moves the pen after each
    /// glyph like a number of -1000 Tc / Tfs in an array (ISO 32000-1, 9.4.4).
    /// Written as such, it parts cells like any other move. The word spacing
    /// goes with it: it can take the character spacing back after a blank.
    fn show_columns(&mut self, array: &[TextElement]) -> Result<()> {
        self.flush_tj_span_buffer()?;
        let state = self.state_stack.current();
        let (chars, words) = (state.char_space, state.word_space);
        let size = state.font_size;
        let font = state.font.clone();
        let (mut moves, mut rest) = (Vec::new(), 0.);
        for element in array {
            let s = match element {
                TextElement::String(s) => s,
                TextElement::Offset(offset) => {
                    rest += offset;
                    continue;
                }
            };
            let mut from = 0;
            for (code, bytes) in TextCharIter::new(s, font.as_deref()) {
                let to = s.len().min(from + bytes);
                let blank = bytes == 1 && code == 32;
                let step = -1000. * (chars + if blank { words } else { 0. }) / size;
                moves.push(TextElement::Offset(std::mem::replace(&mut rest, step)));
                moves.push(TextElement::String(s[from..to].to_vec()));
                from = to;
            }
        }
        let state = self.state_stack.current_mut();
        (state.char_space, state.word_space) = (0., 0.);
        let shown = if self.extract_spans {
            self.capture_glyphs(|this| {
                this.show_array(&moves)?;
                this.advance_position_for_offset(rest)
            });
            self.process_tj_array(&moves)
        } else {
            self.show_array(&moves)
        };
        let state = self.state_stack.current_mut();
        (state.char_space, state.word_space) = (chars, words);
        shown?;
        self.advance_position_for_offset(rest)
    }

    fn discard_glyphs(&mut self) {
        if self.glyph_limit != 0 {
            self.glyph_limit = 0;
            self.chars = Vec::new();
        }
    }

    /// Modified by DocTwill: some programs turn the page upside down and set the letters
    /// upright again by a negative size and a negative scale, or by a negative size alone
    /// where the page has half a turn. While a text operator works, both are positive here
    /// and text space counts the other way, which paints the same letters at the same places
    /// (ISO 32000-1, 9.4.4): every rule that measures by the size of the letters needs the
    /// one that they have on the page.
    fn execute_operator(&mut self, op: Operator) -> Result<()> {
        if self.state_stack.current().font.is_none() {
            self.stand_in(&op)?;
        }
        let state = self.state_stack.current();
        if state.font_size >= 0.0 || state.horizontal_scaling == 0.0 {
            return self.carry_out(op);
        }
        let is_mirrored = state.horizontal_scaling < 0.0;
        let along = |x: f32| if is_mirrored { x } else { -x };
        let op = match op {
            Operator::Tm { a, b, c, d, e, f } => {
                let (a, b, c, d) = (along(a), along(b), -c, -d);
                Operator::Tm { a, b, c, d, e, f }
            }
            Operator::Td { tx, ty } => Operator::Td {
                tx: along(tx),
                ty: -ty,
            },
            Operator::TD { tx, ty } => Operator::TD {
                tx: along(tx),
                ty: -ty,
            },
            Operator::DoubleQuote {
                word_space,
                char_space,
                text,
            } => Operator::DoubleQuote {
                word_space: -word_space,
                char_space: -char_space,
                text,
            },
            Operator::TStar
            | Operator::Tj { .. }
            | Operator::TJ { .. }
            | Operator::Quote { .. } => op,
            _ => return self.carry_out(op),
        };
        self.state_stack.current_mut().turn_text_space(is_mirrored);
        let done = self.carry_out(op);
        self.state_stack.current_mut().turn_text_space(is_mirrored);
        done
    }

    /// Added by DocTwill: a font without letters takes the place of one that is not there, if the
    /// codes of a string are the numbers of its glyphs.
    fn stand_in(&mut self, op: &Operator) -> Result<()> {
        let numbers = lost_font::numbers(lost_font::strings(op).into_iter());
        let name = self.state_stack.current().font_name.clone();
        let (true, Some(name), Some(doc)) = (numbers, name, self.document) else {
            return Ok(());
        };
        self.flush_tj_span_buffer()?;
        let characters = self.lost_codes.unwrap_or(false);
        if let Ok(font) = lost_font::stand_in(&name, characters, doc) {
            let font = Arc::new(font);
            self.state_stack.current_mut().font = Some(Arc::clone(&font).into());
            self.fonts.insert(name, font);
        }
        Ok(())
    }

    fn carry_out(&mut self, op: Operator) -> Result<()> {
        match op {
            // Text state operators
            Operator::Tf { font, size } => {
                // Names belong to a resource dictionary (§7.8.3). Even at
                // the same size and under the same name, Tf in a form may
                // replace the inherited font and its decoding tables.
                let selected = self.fonts.get(&font).or_else(|| {
                    self.font_fallbacks += 1;
                    self.parent_fonts
                        .iter()
                        .rev()
                        .find_map(|outer| outer.get(&font))
                });
                self.set_font(selected, font, size)?;
            }

            // Text positioning operators
            Operator::Tm { a, b, c, d, e, f } => {
                // Optimization: batch character-by-character Tm+Tj patterns.
                // Many PDFs position each character with individual Tm+Tj operators.
                // If the new Tm is on the same line with the same transform,
                // keep accumulating into the existing buffer instead of flushing
                // (avoids creating thousands of 1-char TextSpans per page).
                // When merge_tm_tj_runs is false, every Tm always starts a fresh span.
                //
                // #518: glyph-jitter tolerance. Microsoft Word emits each
                // glyph in its own `BT Tm Tj ET` block with ±2.5–5pt
                // sinusoidal baseline jitter for broken-image placeholder
                // text. ISO 32000-1 §9.4 leaves logical reading order to
                // the extractor, so a baseline delta far smaller than the
                // line's own height is the SAME visual line — only a
                // delta on the order of the font size is a real line
                // break (body leading ≳ 1.0× font size). The previous
                // `f.round() as i32 ==` check tolerated only ±0.5pt
                // split jittered glyphs into separate Y-banded spans that
                // the reading-order sort then scrambled. Tolerance is
                // scale-relative (0.5× the text-space glyph height, ≥0.5pt
                // floor) so it is correct at any font size and still
                // splits genuine line breaks.
                //
                // The `f`/`e` tests below only mean "same line" and "forward"
                // while the run advances along +x; under a rotated matrix the
                // two axes swap. The added conjunct re-checks both along the
                // run's own writing axis (ISO 32000-1 §9.4.4).
                let cur_font_size = self.state_stack.current().font_size;
                // A run is contiguous glyphs, so the new origin must not skip
                // an em of empty space past the run's own advance. `Td`, `TD`
                // and `T*` all end the run outright; without a bound here `Tm`
                // alone accepted an arbitrary forward jump, so two show
                // operations positioned in different columns were glued into
                // one span carrying no separator and a width spanning the void
                // between them. ISO 32000-1:2008 §9.4.2, Table 108 gives `Tm`
                // and `Td` the same effect on the text and text-line matrices,
                // so a displacement that ends a run for one must end it for the
                // other: continuity is a property of the resulting pen
                // position, not of the operator that moved the pen.
                //
                // The bound is a column gap, not a word space. A producer can
                // leave an intra-word repositioning seam WIDER than the same
                // font's declared space advance, so no word-space constant
                // separates a seam from a space; only the source-order
                // evidence the span merger reads (a space glyph occupies a
                // character position, a seam is pure repositioning) tells them
                // apart. Everything narrower is therefore left to the merger,
                // and this rule speaks only to gaps wide enough that the line
                // grouping would already call them a column boundary — the
                // same `max(3 x font size, 30 pt)` it uses, so the two levels
                // cannot disagree about what separates text.
                // A new text matrix can place a separate tick immediately
                // beside a label. The drawing reader rejoins touching pieces.
                let is_continuation = self.merging_config.merge_tm_tj_runs
                    && !self.inside_placed_pdf
                    && match self.tj_span_buffer {
                        Some(ref mut buffer)
                            if !buffer.is_empty()
                                && !buffer.deferred_rtl_tj
                                && a == buffer.start_matrix.a
                                && b == buffer.start_matrix.b
                                && c == buffer.start_matrix.c
                                && d == buffer.start_matrix.d =>
                        {
                            let upright_ok = (f - buffer.start_matrix.f).abs()
                                <= ((cur_font_size * buffer.start_matrix.d).abs() * 0.5).max(0.5)
                                && e >= buffer.start_matrix.e;
                            buffer.under_pen = None;
                            if upright_ok {
                                let start = buffer.start_matrix;
                                let along = start.a * (e - start.e) + start.b * (f - start.f);
                                let along = along / (start.a * start.a + start.b * start.b);
                                buffer.under_pen = buffer.begins_at(along, cur_font_size);
                                match Self::run_continuation_along(
                                    buffer.start_matrix,
                                    buffer.wmode,
                                    e,
                                    f,
                                    cur_font_size,
                                    buffer.accumulated_width,
                                ) {
                                    // Same line, same transform, forward along the
                                    // run → carry the visual extent forward.
                                    Some(along) => {
                                        if buffer.unicode.chars().next_back().is_some_and(|c| {
                                            crate::text::rtl_detector::is_rtl_text(c as u32)
                                        }) {
                                            let at = buffer.unicode.len();
                                            match buffer.origins.last_mut() {
                                                Some((prev, x)) if *prev == at => *x = along,
                                                _ => buffer.origins.push((at, along)),
                                            }
                                        }
                                        // Here `along` lies in the units of the matrix: the
                                        // call sets `pen_offset` to what parts it from the
                                        // pen in text space. The other two ways to go on
                                        // return text space, and their offset is 0.
                                        Self::note_word_space(buffer, along);
                                        buffer.accumulated_width = along;
                                        true
                                    }
                                    None => false,
                                }
                            } else if b.abs() > 1e-4 || a < 0.0 {
                                let trailing_space = buffer
                                    .unicode
                                    .chars()
                                    .next_back()
                                    .is_some_and(char::is_whitespace);
                                match Self::rotated_glyph_continuation(
                                    buffer.start_matrix,
                                    buffer.wmode,
                                    e,
                                    f,
                                    cur_font_size,
                                    buffer.accumulated_width,
                                    trailing_space,
                                ) {
                                    Some(along) => {
                                        buffer.accumulated_width = along;
                                        buffer.pen_offset = 0.0;
                                        true
                                    }
                                    None => false,
                                }
                            } else {
                                false
                            }
                        }
                        _ => false,
                    };

                if !is_continuation {
                    self.flush_tj_span_buffer()?;
                }

                let state = self.state_stack.current_mut();
                state.text_matrix = Matrix { a, b, c, d, e, f };
                state.text_line_matrix = state.text_matrix;
                state.glyph_matrix = state.text_matrix;
            }
            Operator::Td { tx, ty } => {
                // Per ISO 32000-1:2008 §9.4.2, Table 108:
                // Tlm_new = T(tx,ty) × Tlm_old
                // The translation is in text-line space, so it must be
                // pre-multiplied to be scaled by the existing Tlm transform.
                let state = self.state_stack.current();
                let new_tlm = Matrix::translation(tx, ty).multiply(&state.text_line_matrix);
                let cur_font_size = state.font_size;
                let cur_char_space = state.char_space;
                let cur_word_space = state.word_space;
                let cur_h_scale = state.horizontal_scaling;
                let cur_rise = if cur_font_size > 0.0 {
                    state.text_rise / cur_font_size
                } else {
                    0.0
                };
                let cur_color = state.fill_color_rgb;
                let cur_render = state.render_mode;
                let cur_mcid = self.current_mcid;
                let is_continuation = if self.merging_config.merge_tm_tj_runs
                    && !self.inside_placed_pdf
                    && ty.abs() <= 1e-4
                    && cur_font_size > 0.0
                {
                    match self.tj_span_buffer {
                        Some(ref mut buffer)
                            if !buffer.is_empty()
                                && !buffer.deferred_rtl_tj
                                && buffer.wmode == 0
                                && !buffer.replacement
                                && buffer.mcid == cur_mcid
                                && buffer.fill_color_rgb == cur_color
                                && buffer.render_mode == cur_render
                                && buffer.char_space == cur_char_space
                                && buffer.word_space == cur_word_space
                                && buffer.horizontal_scaling == cur_h_scale
                                && buffer.text_rise == cur_rise
                                && new_tlm.a == buffer.start_matrix.a
                                && new_tlm.b == buffer.start_matrix.b
                                && new_tlm.c == buffer.start_matrix.c
                                && new_tlm.d == buffer.start_matrix.d
                                && !buffer.unicode.chars().next_back().is_some_and(|c| {
                                    crate::text::rtl_detector::is_rtl_text(c as u32)
                                }) =>
                        {
                            match Self::td_intra_word_continuation(
                                buffer.start_matrix,
                                new_tlm.e,
                                new_tlm.f,
                                cur_font_size,
                                buffer.accumulated_width,
                            ) {
                                Some(along) => {
                                    let gap = along - buffer.accumulated_width;
                                    if let Some(last_w) = buffer.char_widths.last_mut() {
                                        *last_w = (*last_w + gap).max(0.0);
                                    }
                                    buffer.accumulated_width = along;
                                    buffer.pen_offset = 0.0;
                                    true
                                }
                                None => false,
                            }
                        }
                        Some(ref mut buffer)
                            if !buffer.is_empty()
                                && buffer.deferred_rtl_tj
                                && buffer.wmode == 0
                                && !buffer.replacement
                                && !buffer.mirrored
                                && buffer.mcid == cur_mcid
                                && buffer.fill_color_rgb == cur_color
                                && buffer.render_mode == cur_render
                                && buffer.char_space == cur_char_space
                                && buffer.word_space == cur_word_space
                                && buffer.horizontal_scaling == cur_h_scale
                                && buffer.text_rise == cur_rise
                                && (buffer.font_size - cur_font_size).abs() <= 1e-3
                                && new_tlm.a == buffer.start_matrix.a
                                && new_tlm.b == buffer.start_matrix.b
                                && new_tlm.c == buffer.start_matrix.c
                                && new_tlm.d == buffer.start_matrix.d
                                && buffer
                                    .cached_font
                                    .as_ref()
                                    .zip(state.font.as_ref())
                                    .is_some_and(|(a, b)| a.is(b)) =>
                        {
                            // Ghostscript `pdfwrite` splits long visual-order RTL
                            // lines mid-word across `TJ` + touching `tx 0 Td` + `TJ`.
                            // Keep them in one buffer before UAX #9 reordering.
                            match Self::td_intra_word_continuation(
                                buffer.start_matrix,
                                new_tlm.e,
                                new_tlm.f,
                                cur_font_size,
                                buffer.accumulated_width,
                            ) {
                                Some(along)
                                    if (along - buffer.accumulated_width).abs()
                                        <= cur_font_size * 0.12 =>
                                {
                                    let gap = along - buffer.accumulated_width;
                                    if let Some(last_w) = buffer.char_widths.last_mut() {
                                        *last_w = (*last_w + gap).max(0.0);
                                    }
                                    buffer.accumulated_width = along;
                                    buffer.pen_offset = 0.0;
                                    true
                                }
                                _ => false,
                            }
                        }
                        _ => false,
                    }
                } else {
                    false
                };
                if !is_continuation {
                    // Flush Tj buffer before changing text position
                    self.flush_tj_span_buffer()?;
                }
                let state = self.state_stack.current_mut();
                state.text_line_matrix = new_tlm;
                state.text_matrix = state.text_line_matrix;
                state.glyph_matrix = state.text_matrix;
            }
            Operator::TD { tx, ty } => {
                // Flush Tj buffer before changing text position
                self.flush_tj_span_buffer()?;

                // TD is like Td but also sets leading
                let state = self.state_stack.current_mut();
                state.leading = -ty;
                // Per ISO 32000-1:2008 §9.4.2: Tlm_new = T(tx,ty) × Tlm_old
                let tm = Matrix::translation(tx, ty);
                state.text_line_matrix = tm.multiply(&state.text_line_matrix);
                state.text_matrix = state.text_line_matrix;
                state.glyph_matrix = state.text_matrix;
            }
            Operator::TStar => {
                // Flush Tj buffer before moving to next line
                self.flush_tj_span_buffer()?;

                // Move to start of next line (using leading)
                let leading = self.state_stack.current().leading;
                let state = self.state_stack.current_mut();
                // Per ISO 32000-1:2008 §9.4.2: Tlm_new = T(0,-TL) × Tlm_old
                let tm = Matrix::translation(0.0, -leading);
                state.text_line_matrix = tm.multiply(&state.text_line_matrix);
                state.text_matrix = state.text_line_matrix;
                state.glyph_matrix = state.text_matrix;
            }

            // Text showing operators
            Operator::Tj { text } => {
                // A replacement also follows the preceding array's
                // advance (§9.4.4). Close the older run before either
                // the normal string or its replacement can append to it.
                if self
                    .tj_span_buffer
                    .as_ref()
                    .is_some_and(|b| b.deferred_rtl_tj)
                {
                    self.flush_tj_span_buffer()?;
                }
                // Note: We do NOT skip /Artifact content here.
                // Many PDFs incorrectly mark page content as artifacts.
                // For tagged PDFs, the structure tree already excludes artifacts
                // via MCID mapping, so no filtering is needed at extractor level.

                // ActualText override
                // Per PDF Spec ISO 32000-1:2008, Section 14.9.4:
                // ActualText provides replacement text for the marked-content
                // SEQUENCE — emitted ONCE, no matter how many Tj operators
                // sit inside. The peek/mark pair below handles both first-Tj
                // (emit replacement) and subsequent-Tj (suppress entirely,
                // advance only) cases.
                let (current_at, already_emitted) = self.peek_current_actual_text();
                let current_at =
                    current_at.or_else(|| self.rtl_replacement(std::iter::once(text.as_slice())));
                if let Some(actual_text) = current_at {
                    if already_emitted {
                        // Subsequent show-text inside the same MC scope:
                        // glyphs are already covered by the one replacement
                        // that fired on the first Tj. Advance positioning so
                        // any later, OUTER-scope show-text lands correctly,
                        // but emit nothing.
                        self.capture_glyphs(|this| {
                            this.advance_position_for_string(&text)?;
                            this.stretch_replacement();
                            Ok(())
                        });
                        let w = self.advance_position_for_string(&text)?;
                        if let Some(ref mut buffer) = self.tj_span_buffer {
                            buffer.accumulated_width += w;
                        }
                        if !self.extract_spans {
                            self.stretch_replacement();
                        }
                    } else if self.unprinted_hyphen(&actual_text, std::iter::once(&text[..])) {
                        self.flush_tj_span_buffer()?;
                        self.capture_glyphs(|this| {
                            this.advance_position_for_string(&text).map(drop)
                        });
                        self.advance_position_for_string(&text)?;
                    } else if !self.extract_spans {
                        self.mark_actual_text_emitted();
                        self.show_replacement(&actual_text, |this| {
                            this.advance_position_for_string(&text).map(drop)
                        })?;
                    } else {
                        log::debug!(
                            "Tj operator: emitting MC-scope ActualText '{}'",
                            actual_text
                        );
                        self.mark_actual_text_emitted();
                        if self.extract_spans {
                            // Use ActualText in span mode — push pre-decoded
                            // Unicode directly into the buffer, bypassing
                            // font character mapping.
                            if self.tj_span_buffer.is_none() {
                                self.tj_span_buffer = Some(TjBuffer::new(
                                    self.state_stack.current(),
                                    self.current_mcid,
                                ));
                            }
                            if let Some(ref mut buffer) = self.tj_span_buffer {
                                buffer.append_replacement(&actual_text);
                            }
                        }
                        self.capture_glyphs(|this| {
                            this.show_replacement(&actual_text, |this| {
                                this.advance_position_for_string(&text).map(drop)
                            })
                        });
                        // Advance position for the original text (to maintain layout)
                        let w = self.advance_position_for_string(&text)?;
                        if let Some(ref mut buffer) = self.tj_span_buffer {
                            buffer.accumulated_width += w;
                        }
                    }
                } else if self.sets_columns([&text]) {
                    self.show_columns(&[TextElement::String(text)])?;
                } else {
                    // No ActualText - use standard text extraction
                    if self.extract_spans {
                        // NEW: Buffer consecutive Tj operators into single spans
                        // Per PDF Spec ISO 32000-1:2008, Section 9.4.4 NOTE 6:
                        // "text strings are as long as possible"

                        self.end_run_painted_again(&text)?;
                        if self.tj_span_buffer.is_none() {
                            self.tj_span_buffer =
                                Some(TjBuffer::new(self.state_stack.current(), self.current_mcid));
                        }

                        // Merged single-pass: Unicode decode + width + position advance
                        self.capture_glyphs(|this| this.show_text(&text));
                        self.append_and_advance(&text)?;
                    } else {
                        self.show_text(&text)?;
                    }
                }
            }
            Operator::TJ { mut array } => {
                // Modified by DocTwill: a move is a thousandth of the size that Tf sets.
                let font = self.state_stack.current().font.as_deref();
                let scale = font.map_or(1.0, |font| font.letter_scale());
                if scale != 1.0 {
                    for element in &mut array {
                        if let TextElement::Offset(offset) = element {
                            *offset /= scale;
                        }
                    }
                }
                // Note: We do NOT skip /Artifact content here.
                // Many PDFs incorrectly mark page content as artifacts.
                // For tagged PDFs, the structure tree already excludes artifacts
                // via MCID mapping, so no filtering is needed at extractor level.

                // ActualText override
                // Per PDF Spec ISO 32000-1:2008, Section 14.9.4:
                // The MC-scope `/ActualText` replaces the ENTIRE sequence
                // exactly once — see the Tj path above for the per-scope
                // peek/mark protocol that handles both first and
                // subsequent show-text operators inside the same scope.
                let (current_at, already_emitted) = self.peek_current_actual_text();
                let current_at = current_at.or_else(|| {
                    self.rtl_replacement(array.iter().filter_map(|part| match part {
                        TextElement::String(bytes) => Some(bytes.as_slice()),
                        _ => None,
                    }))
                });
                if let Some(actual_text) = current_at {
                    if self
                        .tj_span_buffer
                        .as_ref()
                        .is_some_and(|b| b.deferred_rtl_tj)
                    {
                        self.flush_tj_span_buffer()?;
                    }
                    // ISO 32000-1 §§9.4.3 and 14.9.4. A move before the
                    // first glyph positions that glyph. It is not part of
                    // the width shared by the replacement's characters.
                    // Empty strings do not put ink on the page.
                    let mut array = array.as_slice();
                    if !already_emitted {
                        if let Some(first) = array
                            .iter()
                            .position(|e| matches!(e, TextElement::String(s) if !s.is_empty()))
                        {
                            for e in &array[..first] {
                                if let TextElement::Offset(offset) = e {
                                    self.capture_glyphs(|this| {
                                        this.advance_position_for_offset(*offset)
                                    });
                                    self.advance_position_for_offset(*offset)?;
                                }
                            }
                            array = &array[first..];
                        }
                    }
                    let draw = |this: &mut Self| -> Result<()> {
                        for element in array.iter() {
                            match element {
                                TextElement::String(s) => {
                                    let w = this.advance_position_for_string(s)?;
                                    if let Some(ref mut buffer) = this.tj_span_buffer {
                                        buffer.accumulated_width += w;
                                    }
                                }
                                TextElement::Offset(offset) => {
                                    let state = this.state_stack.current();
                                    let w = if state.text_wmode == 0 {
                                        -offset / 1000.0
                                            * state.font_size
                                            * state.horizontal_scaling
                                            / 100.0
                                    } else {
                                        -offset / 1000.0 * state.font_size
                                    };
                                    this.advance_position_for_offset(*offset)?;
                                    if let Some(ref mut buffer) = this.tj_span_buffer {
                                        buffer.accumulated_width += w;
                                    }
                                }
                            }
                        }
                        Ok(())
                    };
                    // The same way for the pen of the glyphs, which has no buffer.
                    let glyphs = |this: &mut Self| -> Result<()> {
                        for element in array.iter() {
                            match element {
                                TextElement::String(s) => {
                                    this.advance_position_for_string(s)?;
                                }
                                TextElement::Offset(offset) => {
                                    this.advance_position_for_offset(*offset)?;
                                }
                            }
                        }
                        Ok(())
                    };
                    let shown = array.iter().filter_map(|part| match part {
                        TextElement::String(bytes) => Some(bytes.as_slice()),
                        TextElement::Offset(_) => None,
                    });
                    if already_emitted {
                        self.capture_glyphs(|this| {
                            glyphs(this)?;
                            this.stretch_replacement();
                            Ok(())
                        });
                        draw(self)?;
                        if !self.extract_spans {
                            self.stretch_replacement();
                        }
                    } else if self.unprinted_hyphen(&actual_text, shown) {
                        self.flush_tj_span_buffer()?;
                        self.capture_glyphs(glyphs);
                        draw(self)?;
                    } else {
                        log::debug!(
                            "TJ operator: emitting MC-scope ActualText '{}' (replacing {} elements)",
                            actual_text,
                            array.len()
                        );
                        self.mark_actual_text_emitted();
                        if self.extract_spans {
                            if self.tj_span_buffer.is_none() {
                                self.tj_span_buffer = Some(TjBuffer::new(
                                    self.state_stack.current(),
                                    self.current_mcid,
                                ));
                            }
                            if let Some(ref mut buffer) = self.tj_span_buffer {
                                buffer.append_replacement(&actual_text);
                            }
                            self.capture_glyphs(|this| this.show_replacement(&actual_text, glyphs));
                            draw(self)?;
                        } else {
                            self.show_replacement(&actual_text, draw)?;
                        }
                    }
                } else if self.writes_blanks_as_spacing(&array)
                    || self.sets_columns(array.iter().filter_map(|e| match e {
                        TextElement::String(s) => Some(s),
                        TextElement::Offset(_) => None,
                    }))
                {
                    self.show_columns(&array)?;
                } else {
                    // No ActualText - use standard TJ array processing
                    if self.extract_spans {
                        // NEW: Use buffered TJ array processing for span extraction
                        // Per PDF Spec ISO 32000-1:2008, Section 9.4.4 NOTE 6:
                        // "text strings are as long as possible"
                        // This creates one span per logical text unit instead of fragmenting
                        self.capture_glyphs(|this| this.show_array(&array));
                        // The strings shown before the array end here. A `Tm`
                        // behind it would let their run go on past the array,
                        // whose own text then stood behind the whole line.
                        if !array.is_empty()
                            && self
                                .tj_span_buffer
                                .as_ref()
                                .is_some_and(|b| !b.deferred_rtl_tj)
                        {
                            self.flush_tj_span_buffer()?;
                        }
                        self.process_tj_array(&array)?;
                    } else {
                        self.show_array(&array)?;
                    }
                }
            }
            Operator::Quote { text } => {
                // ' operator: Move to next line (T*) and show text (Tj)
                // Flush any pending span buffer before line break
                self.flush_tj_span_buffer()?;

                let leading = self.state_stack.current().leading;
                {
                    let state = self.state_stack.current_mut();
                    // Per ISO 32000-1:2008 §9.4.2: Tlm_new = T(0,-TL) × Tlm_old
                    let tm = Matrix::translation(0.0, -leading);
                    state.text_line_matrix = tm.multiply(&state.text_line_matrix);
                    state.text_matrix = state.text_line_matrix;
                    state.glyph_matrix = state.text_matrix;
                }

                if self.sets_columns([&text]) {
                    self.show_columns(&[TextElement::String(text)])?;
                } else if self.extract_spans {
                    if self.tj_span_buffer.is_none() {
                        self.tj_span_buffer =
                            Some(TjBuffer::new(self.state_stack.current(), self.current_mcid));
                    }
                    self.capture_glyphs(|this| this.show_text(&text));
                    self.append_and_advance(&text)?;
                } else {
                    self.show_text(&text)?;
                }
            }
            Operator::DoubleQuote {
                word_space,
                char_space,
                text,
            } => {
                // " operator: Set spacing, move to next line (T*), and show text (Tj)
                // Flush any pending span buffer before line break
                self.flush_tj_span_buffer()?;

                {
                    let state = self.state_stack.current_mut();
                    state.word_space = word_space;
                    state.char_space = char_space;
                    let leading = state.leading;
                    // Per ISO 32000-1:2008 §9.4.2: Tlm_new = T(0,-TL) × Tlm_old
                    let tm = Matrix::translation(0.0, -leading);
                    state.text_line_matrix = tm.multiply(&state.text_line_matrix);
                    state.text_matrix = state.text_line_matrix;
                    state.glyph_matrix = state.text_matrix;
                }

                if self.sets_columns([&text]) {
                    self.show_columns(&[TextElement::String(text)])?;
                } else if self.extract_spans {
                    if self.tj_span_buffer.is_none() {
                        self.tj_span_buffer =
                            Some(TjBuffer::new(self.state_stack.current(), self.current_mcid));
                    }
                    self.capture_glyphs(|this| this.show_text(&text));
                    self.append_and_advance(&text)?;
                } else {
                    self.show_text(&text)?;
                }
            }

            // Text state parameters
            Operator::Tc { char_space } => {
                self.state_stack.current_mut().char_space = char_space;
            }
            Operator::Tw { word_space } => {
                self.state_stack.current_mut().word_space = word_space;
            }
            Operator::Tz { scale } => {
                self.state_stack.current_mut().horizontal_scaling = scale;
            }
            Operator::TL { leading } => {
                self.state_stack.current_mut().leading = leading;
            }
            Operator::Ts { rise } => {
                // An index and the exponent behind it are two runs.
                if self.state_stack.current().text_rise != rise {
                    self.flush_tj_span_buffer()?;
                }
                self.state_stack.current_mut().text_rise = rise;
            }
            Operator::Tr { render } => {
                if self.state_stack.current().render_mode != render {
                    self.flush_tj_span_buffer()?;
                }
                self.state_stack.current_mut().render_mode = render;
            }
            // Modified by DocTwill: the edges of the letters make them bold, or fill a sign or leave it empty.
            Operator::SetLineWidth { width } => {
                let state = self.state_stack.current();
                if matches!(state.render_mode, 1 | 2 | 5 | 6) && state.line_width != width {
                    self.flush_tj_span_buffer()?;
                }
                self.state_stack.current_mut().line_width = width;
            }
            Operator::SetExtGState { dict_name } => {
                if let Some((fill, stroke, font)) = self.look(&dict_name) {
                    let previous = self.state_stack.current();
                    if fill.is_some_and(|a| (a == 0.) != (previous.fill_alpha == 0.))
                        || stroke.is_some_and(|a| (a == 0.) != (previous.stroke_alpha == 0.))
                    {
                        self.flush_tj_span_buffer()?;
                    }
                    let state = self.state_stack.current_mut();
                    if let Some(alpha) = fill {
                        state.fill_alpha = alpha;
                    }
                    if let Some(alpha) = stroke {
                        state.stroke_alpha = alpha;
                    }
                    if let Some((font, size)) = font {
                        let font = self.font_of_state(font);
                        self.set_font(font, dict_name, size)?;
                    }
                }
            }
            Operator::Rectangle {
                x,
                y,
                width,
                height,
            } => {
                let ctm = self.state_stack.current().ctm;
                let points = [
                    ctm.transform_point(x, y),
                    ctm.transform_point(x + width, y),
                    ctm.transform_point(x, y + height),
                    ctm.transform_point(x + width, y + height),
                ];
                let x0 = points.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
                let x1 = points.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
                let y0 = points.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
                let y1 = points.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
                let rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
                self.pending_clip = Some(self.pending_clip.map_or(rect, |r| r.union(&rect)));
            }
            Operator::MoveTo { .. }
            | Operator::LineTo { .. }
            | Operator::CurveTo { .. }
            | Operator::CurveToV { .. }
            | Operator::CurveToY { .. } => self.complex_path = true,
            Operator::ClipNonZero | Operator::ClipEvenOdd => {
                if let Some(rect) = self.pending_clip.take().filter(|_| !self.complex_path) {
                    let clip = &mut self.state_stack.current_mut().text_clip;
                    *clip = Some(clip.map_or(rect, |prev| {
                        prev.intersection(&rect)
                            .unwrap_or(Rect::new(0., 0., 0., 0.))
                    }));
                }
                self.complex_path = false;
            }
            Operator::EndPath
            | Operator::Stroke
            | Operator::Fill
            | Operator::FillEvenOdd
            | Operator::CloseAndStroke
            | Operator::CloseFillStroke
            | Operator::FillStroke
            | Operator::FillStrokeEvenOdd
            | Operator::CloseFillStrokeEvenOdd => {
                self.complex_path = false;
                self.pending_clip = None;
            }

            // Graphics state operators
            Operator::SaveState => {
                // Flush the Tj span buffer before pushing graphics state.
                // q/Q wraps a graphics-state block; restoring after Q can
                // re-set the CTM to an earlier value, leaving the
                // captured user_pos inside the buffer out of sync with
                // the active CTM. Flush so each q/Q block emits its
                // own clean cluster.
                self.flush_tj_span_buffer()?;
                self.state_stack.save();
            }
            Operator::RestoreState => {
                self.flush_tj_span_buffer()?;
                self.state_stack.restore();
                // Re-evaluate ink exclusion for the restored color space
                if !self.excluded_inks.is_empty() {
                    let cs = self.state_stack.current().fill_color_space.clone();
                    self.inside_excluded_ink = self.is_excluded_ink_color_space(&cs);
                }
            }
            Operator::Cm { a, b, c, d, e, f } => {
                // Flush the Tj span buffer before changing the CTM.
                // The buffer captured `user_pos_x`/`user_pos_y` and
                // `user_h_scale` from the CTM in effect when it was
                // created (TjBuffer::new at the first Tj after BT).
                // Non-conforming PDFs can issue cm operators inside
                // a text object — typically when figure / chart text
                // runs alternate `cm` for position with text
                // operators in the same BT/ET block. Without a
                // flush, subsequent Tj chars get a position derived
                // from the new CTM while the buffer still reports
                // the stale `user_pos`, dropping the cluster off
                // the page in the worst case. Flushing here emits
                // the current cluster at its captured position and
                // the next Tj creates a fresh buffer under the new
                // CTM. Spec basis: §9.4 lists cm as general
                // graphics state, not formally allowed inside
                // BT/ET, but conforming readers must process it.
                self.flush_tj_span_buffer()?;
                let state = self.state_stack.current_mut();
                let new_ctm = Matrix { a, b, c, d, e, f };
                // PDF spec ISO 32000-1:2008 §8.3.4: cm concatenates as M_cm × CTM
                state.ctm = new_ctm.multiply(&state.ctm);
            }

            // Color operators
            Operator::SetFillRgb { r, g, b } => {
                // rg operator implicitly sets DeviceRGB — a process color.
                self.inside_excluded_ink = false;
                self.state_stack.current_mut().fill_color_rgb = (r, g, b);
            }
            Operator::SetStrokeRgb { r, g, b } => {
                self.state_stack.current_mut().stroke_color_rgb = (r, g, b);
            }
            Operator::SetFillGray { gray } => {
                // g operator implicitly sets DeviceGray — a process color,
                // so clear any active ink exclusion.
                self.inside_excluded_ink = false;
                self.state_stack.current_mut().fill_color_rgb = (gray, gray, gray);
            }
            Operator::SetStrokeGray { gray } => {
                self.state_stack.current_mut().stroke_color_rgb = (gray, gray, gray);
            }
            Operator::SetFillCmyk { c, m, y, k } => {
                // k operator implicitly sets DeviceCMYK — a process color.
                self.inside_excluded_ink = false;
                let state = self.state_stack.current_mut();
                state.fill_color_cmyk = Some((c, m, y, k));
                state.fill_color_rgb = cmyk_to_rgb(c, m, y, k);
            }
            Operator::SetStrokeCmyk { c, m, y, k } => {
                let state = self.state_stack.current_mut();
                state.stroke_color_cmyk = Some((c, m, y, k));
                state.stroke_color_rgb = cmyk_to_rgb(c, m, y, k);
            }

            // Color space operators
            Operator::SetFillColorSpace { name } => {
                // Check for excluded ink before mutating state (needs &self)
                let ink_excluded = self.is_excluded_ink_color_space(&name);
                self.inside_excluded_ink = ink_excluded;
                if ink_excluded {
                    log::debug!(
                        "Fill color space {:?} matches excluded ink, suppressing text",
                        name
                    );
                }

                let state = self.state_stack.current_mut();
                state.fill_color_space = name.clone();
                // Reset color when changing color space
                state.fill_color_rgb = (0.0, 0.0, 0.0);
                state.fill_color_cmyk = None;
            }
            Operator::SetStrokeColorSpace { name } => {
                let state = self.state_stack.current_mut();
                state.stroke_color_space = name.clone();
                // Reset color when changing color space
                state.stroke_color_rgb = (0.0, 0.0, 0.0);
                state.stroke_color_cmyk = None;
            }
            Operator::SetFillColor { components } => {
                // Set fill color using components in current fill color space
                let state = self.state_stack.current_mut();
                match state.fill_color_space.as_str() {
                    "DeviceGray" | "CalGray" if components.len() == 1 => {
                        let gray = components[0];
                        state.fill_color_rgb = (gray, gray, gray);
                    }
                    "DeviceRGB" | "CalRGB" if components.len() == 3 => {
                        state.fill_color_rgb = (components[0], components[1], components[2]);
                    }
                    "Lab" if components.len() == 3 => {
                        // CIE L*a*b* color space
                        // For now, treat as RGB (proper conversion requires whitepoint)
                        // L* is lightness (0-100), a* and b* are color opponents
                        // Simplified conversion: normalize and treat as RGB
                        let l = components[0] / 100.0;
                        state.fill_color_rgb = (l, l, l); // Simplified grayscale approximation
                        log::debug!(
                            "Lab color space simplified to grayscale (full conversion not yet implemented)"
                        );
                    }
                    "DeviceCMYK" if components.len() == 4 => {
                        state.fill_color_cmyk =
                            Some((components[0], components[1], components[2], components[3]));
                        state.fill_color_rgb =
                            cmyk_to_rgb(components[0], components[1], components[2], components[3]);
                    }
                    "ICCBased" => {
                        // ICC profile-based color space
                        // For now, assume RGB and use components directly
                        if components.len() == 3 {
                            state.fill_color_rgb = (components[0], components[1], components[2]);
                        } else if components.len() == 1 {
                            let gray = components[0];
                            state.fill_color_rgb = (gray, gray, gray);
                        } else if components.len() == 4 {
                            // Treat as CMYK
                            state.fill_color_cmyk =
                                Some((components[0], components[1], components[2], components[3]));
                            state.fill_color_rgb = cmyk_to_rgb(
                                components[0],
                                components[1],
                                components[2],
                                components[3],
                            );
                        }
                        log::debug!(
                            "ICCBased color space using simplified conversion (ICC profile not processed)"
                        );
                    }
                    "Separation" if components.len() == 1 => {
                        // Separation color space (spot color)
                        // Component is tint value (0.0 = no ink, 1.0 = full ink)
                        // For now, treat as grayscale
                        let tint = components[0];
                        let gray = 1.0 - tint; // Inverted (0 tint = white, 1 tint = black)
                        state.fill_color_rgb = (gray, gray, gray);
                        log::debug!("Separation color space simplified to grayscale");
                    }
                    "DeviceN" if !components.is_empty() => {
                        // DeviceN color space (multiple colorants)
                        // For now, use simplified conversion
                        if components.len() == 4 {
                            state.fill_color_cmyk =
                                Some((components[0], components[1], components[2], components[3]));
                            state.fill_color_rgb = cmyk_to_rgb(
                                components[0],
                                components[1],
                                components[2],
                                components[3],
                            );
                        } else {
                            // Use first component as grayscale
                            let gray = 1.0 - components[0];
                            state.fill_color_rgb = (gray, gray, gray);
                        }
                        log::debug!("DeviceN color space using simplified conversion");
                    }
                    _ => {
                        // Named color space reference (e.g. "Cs1") or unknown —
                        // fall back by component count to avoid warn spam.
                        match components.len() {
                            1 => {
                                let gray = components[0];
                                state.fill_color_rgb = (gray, gray, gray);
                            }
                            3 => {
                                state.fill_color_rgb =
                                    (components[0], components[1], components[2]);
                            }
                            4 => {
                                state.fill_color_cmyk = Some((
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                ));
                                state.fill_color_rgb = cmyk_to_rgb(
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                );
                            }
                            _ => {}
                        }
                        log::debug!(
                            "Unknown fill color space {:?} with {} components; \
                             applied component-count fallback",
                            state.fill_color_space,
                            components.len()
                        );
                    }
                }
            }
            Operator::SetStrokeColor { components } => {
                // Set stroke color using components in current stroke color space
                let state = self.state_stack.current_mut();
                match state.stroke_color_space.as_str() {
                    "DeviceGray" | "CalGray" if components.len() == 1 => {
                        let gray = components[0];
                        state.stroke_color_rgb = (gray, gray, gray);
                    }
                    "DeviceRGB" | "CalRGB" if components.len() == 3 => {
                        state.stroke_color_rgb = (components[0], components[1], components[2]);
                    }
                    "Lab" if components.len() == 3 => {
                        let l = components[0] / 100.0;
                        state.stroke_color_rgb = (l, l, l);
                        log::debug!("Lab stroke color space simplified to grayscale");
                    }
                    "DeviceCMYK" if components.len() == 4 => {
                        state.stroke_color_cmyk =
                            Some((components[0], components[1], components[2], components[3]));
                        state.stroke_color_rgb =
                            cmyk_to_rgb(components[0], components[1], components[2], components[3]);
                    }
                    "ICCBased" => {
                        if components.len() == 3 {
                            state.stroke_color_rgb = (components[0], components[1], components[2]);
                        } else if components.len() == 1 {
                            let gray = components[0];
                            state.stroke_color_rgb = (gray, gray, gray);
                        } else if components.len() == 4 {
                            state.stroke_color_cmyk =
                                Some((components[0], components[1], components[2], components[3]));
                            state.stroke_color_rgb = cmyk_to_rgb(
                                components[0],
                                components[1],
                                components[2],
                                components[3],
                            );
                        }
                        log::debug!("ICCBased stroke color using simplified conversion");
                    }
                    "Separation" if components.len() == 1 => {
                        let tint = components[0];
                        let gray = 1.0 - tint;
                        state.stroke_color_rgb = (gray, gray, gray);
                        log::debug!("Separation stroke color simplified to grayscale");
                    }
                    "DeviceN" if !components.is_empty() => {
                        if components.len() == 4 {
                            state.stroke_color_cmyk =
                                Some((components[0], components[1], components[2], components[3]));
                            state.stroke_color_rgb = cmyk_to_rgb(
                                components[0],
                                components[1],
                                components[2],
                                components[3],
                            );
                        } else {
                            let gray = 1.0 - components[0];
                            state.stroke_color_rgb = (gray, gray, gray);
                        }
                        log::debug!("DeviceN stroke color using simplified conversion");
                    }
                    _ => {
                        match components.len() {
                            1 => {
                                let gray = components[0];
                                state.stroke_color_rgb = (gray, gray, gray);
                            }
                            3 => {
                                state.stroke_color_rgb =
                                    (components[0], components[1], components[2]);
                            }
                            4 => {
                                state.stroke_color_cmyk = Some((
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                ));
                                state.stroke_color_rgb = cmyk_to_rgb(
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                );
                            }
                            _ => {}
                        }
                        log::debug!(
                            "Unknown stroke color space {:?} with {} components; \
                             applied component-count fallback",
                            state.stroke_color_space,
                            components.len()
                        );
                    }
                }
            }
            Operator::SetFillColorN { components, name } => {
                // Like SetFillColor, but also supports pattern color spaces
                if name.is_some() {
                    // Pattern color space - for now, just log and ignore
                    log::debug!("Pattern fill color not yet supported: {:?}", name);
                } else {
                    // Same logic as SetFillColor - supports all color spaces
                    let state = self.state_stack.current_mut();
                    match state.fill_color_space.as_str() {
                        "DeviceGray" | "CalGray" if components.len() == 1 => {
                            let gray = components[0];
                            state.fill_color_rgb = (gray, gray, gray);
                        }
                        "DeviceRGB" | "CalRGB" if components.len() == 3 => {
                            state.fill_color_rgb = (components[0], components[1], components[2]);
                        }
                        "Lab" if components.len() == 3 => {
                            let l = components[0] / 100.0;
                            state.fill_color_rgb = (l, l, l);
                        }
                        "DeviceCMYK" if components.len() == 4 => {
                            state.fill_color_cmyk =
                                Some((components[0], components[1], components[2], components[3]));
                            state.fill_color_rgb = cmyk_to_rgb(
                                components[0],
                                components[1],
                                components[2],
                                components[3],
                            );
                        }
                        "ICCBased" => {
                            if components.len() == 3 {
                                state.fill_color_rgb =
                                    (components[0], components[1], components[2]);
                            } else if components.len() == 1 {
                                let gray = components[0];
                                state.fill_color_rgb = (gray, gray, gray);
                            } else if components.len() == 4 {
                                state.fill_color_cmyk = Some((
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                ));
                                state.fill_color_rgb = cmyk_to_rgb(
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                );
                            }
                        }
                        "Separation" if components.len() == 1 => {
                            let tint = components[0];
                            let gray = 1.0 - tint;
                            state.fill_color_rgb = (gray, gray, gray);
                        }
                        "DeviceN" if !components.is_empty() => {
                            if components.len() == 4 {
                                state.fill_color_cmyk = Some((
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                ));
                                state.fill_color_rgb = cmyk_to_rgb(
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                );
                            } else {
                                let gray = 1.0 - components[0];
                                state.fill_color_rgb = (gray, gray, gray);
                            }
                        }
                        _ => {
                            match components.len() {
                                1 => {
                                    let gray = components[0];
                                    state.fill_color_rgb = (gray, gray, gray);
                                }
                                3 => {
                                    state.fill_color_rgb =
                                        (components[0], components[1], components[2]);
                                }
                                4 => {
                                    state.fill_color_cmyk = Some((
                                        components[0],
                                        components[1],
                                        components[2],
                                        components[3],
                                    ));
                                    state.fill_color_rgb = cmyk_to_rgb(
                                        components[0],
                                        components[1],
                                        components[2],
                                        components[3],
                                    );
                                }
                                _ => {}
                            }
                            log::debug!(
                                "Unknown fill color space {:?} with {} components; \
                                 applied component-count fallback",
                                state.fill_color_space,
                                components.len()
                            );
                        }
                    }
                }
            }
            Operator::SetStrokeColorN { components, name } => {
                // Like SetStrokeColor, but also supports pattern color spaces
                if name.is_some() {
                    // Pattern color space - for now, just log and ignore
                    log::debug!("Pattern stroke color not yet supported: {:?}", name);
                } else {
                    // Same logic as SetStrokeColor - supports all color spaces
                    let state = self.state_stack.current_mut();
                    match state.stroke_color_space.as_str() {
                        "DeviceGray" | "CalGray" if components.len() == 1 => {
                            let gray = components[0];
                            state.stroke_color_rgb = (gray, gray, gray);
                        }
                        "DeviceRGB" | "CalRGB" if components.len() == 3 => {
                            state.stroke_color_rgb = (components[0], components[1], components[2]);
                        }
                        "Lab" if components.len() == 3 => {
                            let l = components[0] / 100.0;
                            state.stroke_color_rgb = (l, l, l);
                        }
                        "DeviceCMYK" if components.len() == 4 => {
                            state.stroke_color_cmyk =
                                Some((components[0], components[1], components[2], components[3]));
                            state.stroke_color_rgb = cmyk_to_rgb(
                                components[0],
                                components[1],
                                components[2],
                                components[3],
                            );
                        }
                        "ICCBased" => {
                            if components.len() == 3 {
                                state.stroke_color_rgb =
                                    (components[0], components[1], components[2]);
                            } else if components.len() == 1 {
                                let gray = components[0];
                                state.stroke_color_rgb = (gray, gray, gray);
                            } else if components.len() == 4 {
                                state.stroke_color_cmyk = Some((
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                ));
                                state.stroke_color_rgb = cmyk_to_rgb(
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                );
                            }
                        }
                        "Separation" if components.len() == 1 => {
                            let tint = components[0];
                            let gray = 1.0 - tint;
                            state.stroke_color_rgb = (gray, gray, gray);
                        }
                        "DeviceN" if !components.is_empty() => {
                            if components.len() == 4 {
                                state.stroke_color_cmyk = Some((
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                ));
                                state.stroke_color_rgb = cmyk_to_rgb(
                                    components[0],
                                    components[1],
                                    components[2],
                                    components[3],
                                );
                            } else {
                                let gray = 1.0 - components[0];
                                state.stroke_color_rgb = (gray, gray, gray);
                            }
                        }
                        _ => {
                            match components.len() {
                                1 => {
                                    let gray = components[0];
                                    state.stroke_color_rgb = (gray, gray, gray);
                                }
                                3 => {
                                    state.stroke_color_rgb =
                                        (components[0], components[1], components[2]);
                                }
                                4 => {
                                    state.stroke_color_cmyk = Some((
                                        components[0],
                                        components[1],
                                        components[2],
                                        components[3],
                                    ));
                                    state.stroke_color_rgb = cmyk_to_rgb(
                                        components[0],
                                        components[1],
                                        components[2],
                                        components[3],
                                    );
                                }
                                _ => {}
                            }
                            log::debug!(
                                "Unknown stroke color space {:?} with {} components; \
                                 applied component-count fallback",
                                state.stroke_color_space,
                                components.len()
                            );
                        }
                    }
                }
            }

            // Line style operators
            Operator::SetLineCap { cap_style } => {
                self.state_stack.current_mut().line_cap = cap_style;
            }
            Operator::SetLineJoin { join_style } => {
                self.state_stack.current_mut().line_join = join_style;
            }
            Operator::SetMiterLimit { limit } => {
                self.state_stack.current_mut().miter_limit = limit;
            }
            Operator::SetRenderingIntent { intent } => {
                self.state_stack.current_mut().rendering_intent = intent.clone();
            }
            Operator::SetFlatness { tolerance } => {
                self.state_stack.current_mut().flatness = tolerance;
            }
            Operator::PaintShading { name } => {
                // Shading operator - paint gradient/shading pattern
                // PDF Spec: ISO 32000-1:2008, Section 8.7.4.3
                //
                // Shading patterns define smooth color gradients and can be:
                // Type 1: Function-based shading
                // Type 2: Axial shading (linear gradient)
                // Type 3: Radial shading (circular gradient)
                // Type 4-7: Mesh-based shadings (Gouraud, Coons patch, tensor-product)
                //
                // For text extraction, shading patterns don't affect text content.
                // Full implementation would require rendering the gradient for visual output.
                log::debug!(
                    "Shading pattern '{}' referenced (gradients not rendered in text extraction)",
                    name
                );
            }
            Operator::InlineImage { dict, data } => {
                // Inline image operator - embedded image in content stream
                // PDF Spec: ISO 32000-1:2008, Section 8.9.7 - Inline Images
                //
                // Inline images are small images embedded directly in the content stream
                // using the BI...ID...EI sequence, rather than referenced as XObjects.
                //
                // For text extraction, inline images don't contribute to text content.
                // They would be rendered for visual output or extracted separately
                // for image extraction functionality.
                //
                // Common dictionary keys (abbreviated):
                // - W: Width, H: Height
                // - CS: ColorSpace (DeviceRGB, DeviceGray, etc.)
                // - BPC: BitsPerComponent
                // - F: Filter (FlateDecode, DCTDecode, etc.)
                let width = dict
                    .get("W")
                    .and_then(|obj| match obj {
                        Object::Integer(i) => Some(*i),
                        _ => None,
                    })
                    .unwrap_or(0);
                let height = dict
                    .get("H")
                    .and_then(|obj| match obj {
                        Object::Integer(i) => Some(*i),
                        _ => None,
                    })
                    .unwrap_or(0);
                log::debug!(
                    "Inline image encountered: {}x{} pixels, {} bytes of data (not rendered in text extraction)",
                    width,
                    height,
                    data.len()
                );
            }

            // Text object operators (BT/ET)
            // PDF Spec ISO 32000-1:2008, Section 9.4.1:
            // "At the beginning of a text object, Tm and Tlm shall be
            // initialized to the identity matrix."
            Operator::BeginText => {
                let state = self.state_stack.current_mut();
                state.text_matrix = Matrix::identity();
                state.text_line_matrix = Matrix::identity();
                state.glyph_matrix = state.text_matrix;
            }
            Operator::EndText => {
                // Flush any pending text buffer at end of text object
                self.flush_tj_span_buffer()?;
            }

            // Marked content operators - for tagged PDF structure
            // PDF Spec: ISO 32000-1:2008, Section 14.6 - Marked Content
            // These operators define logical structure and accessibility metadata.
            // Per PDF Spec Section 14.6, we track artifact status to filter out
            // non-text content (headers, footers, watermarks, resource paths).
            Operator::BeginMarkedContent { tag } => {
                // Flush the Tj span buffer at the marked-content boundary
                // (ISO 32000-1:2008 §14.6). Without this, consecutive Tj
                // operators that straddle a BMC/BDC/EMC boundary get
                // glued into a single span whose `mcid` reflects only
                // the FIRST Tj — fusing two structurally-distinct
                // elements and breaking every downstream consumer that
                // relies on MCID identity (structure-tree reading
                // order, tree-scope ActualText suppression,
                // table-cell membership).
                self.flush_tj_span_buffer()?;
                if self.marked_content_stack.len() >= OPEN_MARKS {
                    self.deeper_marks += 1;
                    return Ok(());
                }
                if tag == "ReversedChars" {
                    self.saw_reversed_chars = true;
                }
                // BMC doesn't have properties, but the tag can indicate artifacts
                let is_artifact = tag == "Artifact";
                self.open_sequence(MarkedContentContext {
                    tag: tag.clone(),
                    is_artifact,
                    artifact_type: None, // No artifact classification; None for backward compatibility
                    actual_text: None,   // BMC doesn't have ActualText
                    actual_text_emitted: false,
                    replaced: None,
                    expansion: None,          // BMC doesn't have expansion
                    is_excluded_layer: false, // BMC cannot carry OCG properties
                    own_mcid: None,           // BMC carries no MCID
                    inside: Inside::default(),
                });

                if is_artifact {
                    log::debug!("Entered /Artifact marked content (BMC, no subtype)");
                }
            }

            Operator::BeginMarkedContentDict { tag, properties } => {
                // See `BeginMarkedContent` for the rationale; same
                // reasoning applies to BDC.
                self.flush_tj_span_buffer()?;
                if self.marked_content_stack.len() >= OPEN_MARKS {
                    self.deeper_marks += 1;
                    return Ok(());
                }
                // BDC can have properties including MCID, artifact indicators, ActualText, and expansion
                // Properties can be an inline dictionary or a name referencing /Properties resource
                let mut actual_text = None;
                let mut artifact_type = None;
                let mut expansion = None;
                let mut own_mcid: Option<u32> = None;

                let mut is_excluded_layer = false;

                if let Some(props_dict) = self.resolve_bdc_properties(&properties) {
                    if let Some(mcid_obj) = props_dict.get("MCID") {
                        if let Some(mcid) = mcid_obj.as_integer() {
                            own_mcid = Some(mcid as u32);
                            self.current_mcid = Some(mcid as u32);
                            log::debug!("Entered marked content with MCID: {}", mcid);
                        }
                    }

                    if let Some(actual_text_obj) = props_dict.get("ActualText") {
                        if let Some(text_bytes) = actual_text_obj.as_string() {
                            let text = Self::decode_pdf_text_string(text_bytes);
                            actual_text = Some(one_soft_hyphen(text));
                            log::debug!("Marked content has ActualText: {:?}", actual_text);
                            // Record that this MCID's in-stream
                            // /ActualText is the authoritative
                            // replacement (MC-scope wins over any
                            // ancestor's struct-tree-scope
                            // /ActualText).
                            if let Some(mcid) = self.current_mcid {
                                self.mc_actualtext_mcids.insert(mcid);
                            }
                        }
                    }

                    if let Some(expansion_obj) = props_dict.get("E") {
                        if let Some(text_bytes) = expansion_obj.as_string() {
                            expansion = Some(Self::decode_pdf_text_string(text_bytes));
                            log::debug!("Marked content has expansion /E: {:?}", expansion);
                        }
                    }

                    if tag == "Artifact" {
                        artifact_type = Self::parse_artifact_type(&props_dict);
                    }

                    // OCG / OCMD (Optional Content) filtering.
                    // Per ISO 32000-1:2008 Section 8.11.2:
                    //  - Direct OCG: << /Type /OCG /Name /LayerName >>
                    //  - OCMD:       << /Type /OCMD /OCGs [refs...] /P /policy >>
                    // Evaluate even when `excluded_layers` is empty because an
                    // OCMD with `/P /AllOff`, `/P /AnyOff`, or `/VE [/Not ...]`
                    // hides content when its referenced OCGs are ON.
                    if tag == "OC" {
                        is_excluded_layer = self.check_ocg_excluded(&props_dict);
                    }
                }

                // Check if this is an artifact (per PDF Spec Section 14.6)
                let is_artifact = tag == "Artifact";
                self.open_sequence(MarkedContentContext {
                    tag: tag.clone(),
                    is_artifact,
                    artifact_type: artifact_type.clone(),
                    actual_text,
                    actual_text_emitted: false,
                    replaced: None,
                    expansion,
                    is_excluded_layer,
                    own_mcid,
                    inside: Inside::default(),
                });

                if is_artifact {
                    if let Some(ref atype) = artifact_type {
                        log::debug!("Entered /Artifact marked content: {:?}", atype);
                    } else {
                        log::debug!("Entered /Artifact marked content (no type specified)");
                    }
                }
            }

            Operator::EndMarkedContent => {
                // Flush the Tj span buffer at the marked-content
                // boundary; see `BeginMarkedContent` for the
                // rationale.
                self.flush_tj_span_buffer()?;
                // EMC ends the current marked content sequence.
                // Pop the stack THEN restore `current_mcid` from the
                // nearest enclosing BDC that carried `/MCID` — per
                // ISO 32000-1:2008 §14.6, marked-content sequences
                // nest, and a `Tj` issued after an inner EMC must
                // attribute to its enclosing scope. Blanking
                // `current_mcid` here would orphan that `Tj`'s span
                // (MAJOR-1 regression #...).
                if self.deeper_marks > 0 {
                    self.deeper_marks -= 1;
                    return Ok(());
                }
                if !self.marked_content_stack.is_empty() {
                    self.marked_content_stack.pop();
                    self.update_artifact_state();
                    self.update_layer_state();
                }
                let restored = self.inside().mcid;
                if let Some(prev) = self.current_mcid {
                    log::debug!(
                        "Exited marked content with MCID: {} -> restoring to {:?}",
                        prev,
                        restored
                    );
                }
                self.current_mcid = restored;
            }

            // XObject operator - Process Form XObjects for text extraction
            Operator::Do { name } => {
                // Flush the Tj span buffer before invoking a Form XObject.
                // `process_xobject` applies the form's /Matrix to the CTM
                // (§8.10.1) and may execute cm/Tm operators inside the
                // form's content stream. The buffer's captured user_pos
                // would no longer correspond to the CTM in effect when
                // the form's text is emitted, so subsequent Tj chars
                // would be stitched into the wrong cluster.
                self.flush_tj_span_buffer()?;

                // Process Form XObjects to extract text from reusable content.
                // Form XObjects can contain text that is not duplicated in the main stream.
                // We track processed XObjects to avoid infinite loops and duplicates.
                if let Err(e) = self.process_xobject(&name) {
                    // Log error but continue processing - don't fail the entire extraction
                    log::warn!("Failed to process XObject '{}': {}", name, e);
                }
            }

            // Other operators we don't need for text extraction
            _ => {
                // Ignore path, image, and other operators
            }
        }

        Ok(())
    }

    /// Maximum XObject recursion depth. Text content in PDFs is rarely nested
    /// more than 2-3 levels. Deep nesting typically indicates complex vector
    /// graphics (charts, plots) with no text content.
    const MAX_XOBJECT_DEPTH: u32 = 10;

    /// Resolve XObject name to ObjectRef using cached mapping.
    fn resolve_xobject_ref(&mut self, name: &str) -> Result<Option<ObjectRef>> {
        if self.names.is_none() {
            let (Some(resources), Some(doc)) = (&self.resources, self.document) else {
                return Ok(None);
            };
            self.names = Some(Names::of(resources, doc)?);
        }
        Ok(self.names.as_ref().and_then(|names| names.get(name)))
    }

    /// Take the resources of a form or of what draws it, and give the others.
    fn set_scope(&mut self, scope: FormScope) -> FormScope {
        FormScope {
            resources: std::mem::replace(&mut self.resources, scope.resources),
            fonts: std::mem::replace(&mut self.fonts, scope.fonts),
            names: std::mem::replace(&mut self.names, scope.names),
        }
    }

    /// Whether a second reading of the page would find the same. It decodes a
    /// form again or takes its runs from the store, which holds only forms
    /// that give back in full what they gave when they were decoded.
    pub(crate) fn can_reuse_spans(&self) -> bool {
        !self.form_failed
    }

    /// Modified by DocTwill: whether the page may draw one more form, with
    /// content of this size. A form costs the same whether it is decoded or
    /// taken from the store, so a page ends at the same form in whichever
    /// order the pages are read.
    fn may_draw(&mut self, bytes: usize) -> bool {
        let work = self.form_work.saturating_add(FORM_WORK + bytes);
        if self.forms_drawn >= FORMS && work > ANY_PAGE {
            let page = match self.mcid_scope_stack.first() {
                Some(crate::structure::McidScope::Page(page)) => Some(*page as usize),
                _ => None,
            };
            let allowed = |doc: &crate::document::PdfDocument| doc.form_work(page?);
            if work > self.document.and_then(allowed).unwrap_or(0) {
                self.forms_left_out = true;
                if let (Some(doc), Some(page)) = (self.document, page) {
                    doc.leave_out_forms(page);
                }
                return false;
            }
        }
        self.forms_drawn += 1;
        self.form_work = work;
        true
    }

    fn process_xobject(&mut self, name: &str) -> Result<()> {
        // A form saves and restores the caller's graphics state. An
        // invocation in a hidden layer cannot consume a later visible one.
        if self.inside_excluded_layer || self.forms_left_out {
            return Ok(());
        }
        if self.xobject_depth >= Self::MAX_XOBJECT_DEPTH {
            return Ok(());
        }

        // Resolve name → ObjectRef using cached mapping (avoids expensive
        // repeated resolution of resources/XObject dict chain)
        let xobject_ref = match self.resolve_xobject_ref(name)? {
            Some(r) => r,
            None => return Ok(()),
        };

        // Get document reference for loading objects.
        let doc = match self.document {
            Some(d) => d,
            None => return Ok(()),
        };

        if doc
            .xobject_text_free_cache
            .lock()
            .unwrap()
            .contains(&xobject_ref)
        {
            return Ok(());
        }

        // Quick Subtype check: skip Image XObjects without loading the full object.
        // Image XObjects can be megabytes of compressed pixel data — loading them
        // just to discover Subtype=Image is a major bottleneck (10-15ms per image).
        if !doc.is_form_xobject(xobject_ref) {
            return Ok(());
        }

        // Build a CTM-aware deduplication key.
        //
        // Using just `xobject_ref` as the key incorrectly blocked re-processing
        // the same Form XObject when it was invoked a second time on the same page
        // with a different CTM (e.g., same header/footer XObject stamped at two
        // different Y positions, or the nougat_005 pattern where each page's
        // content stream sets a different `cm` translation before calling `Do`).
        //
        // The CTM is encoded as 6 millipoint-rounded i64 values so it can be
        // stored in a HashSet without floating-point equality hazards.
        // Infinite-recursion cycles are still prevented because a truly recursive
        // call re-enters with the *same* XObject ref AND the same CTM at that
        // nesting depth; the depth limiter (MAX_XOBJECT_DEPTH) provides a
        // second backstop.
        let ctm_key = form_place(&self.state_stack.current().ctm);
        let state = self.state_stack.current();
        let inherited = InheritedFont {
            font: state
                .font
                .as_ref()
                .map(|f| FontKey(Arc::downgrade(f.shared()))),
            size: state.font_size.to_bits(),
        };
        let drawing = self.inside_placed_pdf.then(|| DrawingState {
            clip: state
                .text_clip
                .map(|r| [r.x, r.y, r.width, r.height].map(f32::to_bits)),
            render: state.render_mode,
            clear_fill: state.fill_alpha == 0.,
            clear_stroke: state.stroke_alpha == 0.,
            excluded_ink: self.inside_excluded_ink,
        });
        if !self
            .processed_xobjects
            .insert((xobject_ref, ctm_key, inherited.clone(), drawing))
        {
            return Ok(());
        }

        // Even with its own /Resources a form can show text before Tf.
        // Reuse a placement only for the same inherited font and size.
        let spans_cache_key = (xobject_ref, ctm_key);
        let has_filters = !self.excluded_layers.is_empty() || !self.excluded_inks.is_empty();
        // A form can inherit page-local metadata (§14.6). Its parent's
        // ActualText also changes state when the first glyph is drawn,
        // which a replay of stored spans cannot reproduce.
        let placements_before = self.placements.len();
        let cacheable = self.extract_spans
            && !self.inside_placed_pdf
            && !has_filters
            && !self.is_content_suppressed()
            && self.pending_clip.is_none()
            && !self.complex_path
            && self.inside().actual_text.is_none();
        let mcid = self.current_mcid;
        let artifact = self.current_artifact_type();
        let taken = text_state(self.state_stack.current());
        if cacheable {
            let mut cache = doc.xobject_spans_cache.lock().unwrap();
            if let Some(hit) = cache.get(&spans_cache_key).filter(|hit| {
                hit.inherited == inherited
                    && hit.taken == taken
                    && hit.mcid == mcid
                    && hit.artifact == artifact
            }) {
                if !self.may_draw(hit.bytes) {
                    return Ok(());
                }
                // The cached placement has spans but no character layer.
                self.discard_glyphs();
                for (mut span, font, after) in hit.spans.iter().cloned() {
                    span.sequence = self.span_fonts.len();
                    self.spacing_after
                        .extend(after.map(|after| (span.sequence, after)));
                    self.span_fonts.push(font);
                    self.spans.push(span);
                }
                let substitutions = hit.substitutions.clone();
                drop(cache);
                if let Some(used) = substitutions {
                    for (area, font, encoding) in used.iter() {
                        self.note_substitution(*area, font, encoding);
                    }
                }
                return Ok(());
            }
        }

        // Load the XObject (now known to be Form or unknown — worth the full load)
        let xobject = doc.shared_object(xobject_ref)?;

        // Check if it's a Form XObject (has Subtype /Form)
        let xobject_dict = match xobject.as_dict() {
            Some(d) => d,
            None => {
                log::debug!("XObject '{}' is not a dictionary", name);
                return Ok(());
            }
        };

        // The placement tag can also be inside the form itself.
        if xobject_dict.get("OC").is_some_and(|oc| {
            crate::optional_content::annotation_is_excluded(oc, doc, &self.excluded_layers)
        }) {
            return Ok(());
        }
        let subtype = xobject_dict.get("Subtype").and_then(|s| s.as_name());

        match subtype {
            Some("Form") => {
                // Form XObject - extract text from it
                log::debug!("Processing Form XObject: {}", name);

                // An empty /Resources does not imply a text-free form:
                // Tj can use the inherited font. Check the stream itself.
                // Decode the stream — check cache first to avoid repeated FlateDecode.
                let cached_stream = {
                    doc.xobject_stream_cache
                        .lock()
                        .unwrap()
                        .get(&xobject_ref)
                        .cloned()
                };
                let stream_data = if let Some(cached) = cached_stream {
                    cached.as_ref().clone()
                } else {
                    match doc.decode_stream_with_encryption(&xobject, xobject_ref) {
                        Ok(data) => {
                            // Cache if under 50MB total
                            const MAX_STREAM_CACHE_BYTES: usize = 50 * 1024 * 1024;
                            let current = doc
                                .xobject_stream_cache_bytes
                                .load(std::sync::atomic::Ordering::Relaxed);
                            if current + data.len() <= MAX_STREAM_CACHE_BYTES {
                                doc.xobject_stream_cache_bytes.store(
                                    current + data.len(),
                                    std::sync::atomic::Ordering::Relaxed,
                                );
                                doc.xobject_stream_cache
                                    .lock()
                                    .unwrap()
                                    .insert(xobject_ref, std::sync::Arc::new(data.clone()));
                            }
                            data
                        }
                        Err(e) => {
                            self.form_failed = true;
                            // It is tried again at each of its places.
                            let tried = match &*xobject {
                                Object::Stream { data, .. } => data.len(),
                                _ => 0,
                            };
                            self.may_draw(tried);
                            log::warn!(
                                "Failed to decode Form XObject '{}' stream: {}, skipping",
                                name,
                                e
                            );
                            return Ok(());
                        }
                    }
                };

                if !crate::document::PdfDocument::may_contain_text(&stream_data) {
                    log::debug!(
                        "Skipping text-free Form XObject '{}' ({} bytes)",
                        name,
                        stream_data.len()
                    );
                    doc.xobject_text_free_cache
                        .lock()
                        .unwrap()
                        .insert(xobject_ref);
                    return Ok(());
                }
                if !self.may_draw(stream_data.len()) {
                    return Ok(());
                }

                // Parse /Matrix from Form XObject dict (default: identity per ISO 32000-1 §8.10.1)
                let form_matrix = if let Some(Object::Array(arr)) = xobject_dict.get("Matrix") {
                    let get_f32 = |i: usize| -> f32 {
                        match arr.get(i) {
                            Some(Object::Real(v)) => *v as f32,
                            Some(Object::Integer(v)) => *v as f32,
                            _ => {
                                if i == 0 || i == 3 {
                                    1.0
                                } else {
                                    0.0
                                }
                            }
                        }
                    };
                    Matrix {
                        a: get_f32(0),
                        b: get_f32(1),
                        c: get_f32(2),
                        d: get_f32(3),
                        e: get_f32(4),
                        f: get_f32(5),
                    }
                } else {
                    Matrix::identity()
                };

                // Parse /BBox (form coordinate space) for the §8.10.1 form clip.
                // A form XObject's painting is clipped to its /BBox; text the form
                // draws outside the BBox is invisible in a conformant renderer and
                // must not be extracted. Stored as [x0,y0,x1,y1]; None disables the
                // clip (defensive — /BBox is required, but malformed dicts exist).
                let form_bbox: Option<[f32; 4]> = match xobject_dict.get("BBox") {
                    Some(Object::Array(arr)) if arr.len() >= 4 => {
                        let f = |i: usize| -> Option<f32> {
                            match arr.get(i) {
                                Some(Object::Real(v)) => Some(*v as f32),
                                Some(Object::Integer(v)) => Some(*v as f32),
                                _ => None,
                            }
                        };
                        match (f(0), f(1), f(2), f(3)) {
                            (Some(a), Some(b), Some(c), Some(d))
                                if a.is_finite()
                                    && b.is_finite()
                                    && c.is_finite()
                                    && d.is_finite() =>
                            {
                                // Normalize so [x0,y0] is the min corner.
                                Some([a.min(c), b.min(d), a.max(c), b.max(d)])
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };

                // Only save/restore fonts+resources when XObject has its own Resources.
                // Avoids expensive HashMap clone for XObjects that inherit page fonts.
                let own_resources = xobject_dict.get("Resources");
                let has_own_resources = own_resources.is_some();

                let fallbacks_before = self.font_fallbacks;
                let mut loaded = true;
                let mut outer = None;

                if let Some(own) = own_resources {
                    let key = Key::of(xobject_ref, own);
                    let known = self.form_scopes.take(key);
                    let new = known.is_none();
                    let inner = known.unwrap_or_else(|| FormScope {
                        resources: doc.resolve_object(own).ok().or_else(|| Some(own.clone())),
                        ..FormScope::default()
                    });
                    let mut caller = self.set_scope(inner);
                    self.parent_fonts.push(std::mem::take(&mut caller.fonts));
                    outer = Some((key, caller));
                    if let (true, Some(resources)) = (new, self.resources.take()) {
                        if let Err(e) = doc.load_fonts(&resources, self) {
                            loaded = false;
                            log::debug!("Failed to load fonts for Form XObject '{}': {}", name, e);
                        }
                        self.resources = Some(resources);
                    }
                }

                // A hit replays only the emitted spans. Store a form only
                // when decoding it has no other effect on the enclosing
                // stream. Marked content and nested forms can update
                // page-wide bookkeeping even with a local q/Q stack.
                let alone = cacheable
                    && loaded
                    && has_own_resources
                    && memchr::memmem::find(&stream_data, b"Do").is_none()
                    && memchr::memmem::find(&stream_data, b"BMC").is_none()
                    && memchr::memmem::find(&stream_data, b"BDC").is_none()
                    && memchr::memmem::find(&stream_data, b"EMC").is_none();
                let offsets_before = self.tj_offset_history.len();
                let fonts_before = self.span_fonts.len();
                let spans_before = self.spans.len();
                let arabic_before = self.arabic_runs.len();
                let reversed_before = self.reversed_chars_runs.len();
                let chars_before = self.chars.len();

                // A form inherits a copy of the caller's state (§8.10.1).
                // Its q/Q stack is local, even for an unbalanced stream.
                let caller = std::mem::take(&mut self.state_stack);
                *self.state_stack.current_mut() = caller.current().clone();

                // Concatenate Form XObject /Matrix with CTM
                let state = self.state_stack.current_mut();
                state.ctm = form_matrix.multiply(&state.ctm);

                // Effective form→page transform used for every span drawn inside
                // the form; the /BBox clip below maps the BBox through this same
                // CTM so the comparison happens in one coordinate space.
                let form_ctm = self.state_stack.current().ctm;

                // Push the Form XObject scope (ISO 32000-1:2008
                // §14.7.4.3). Every MCID emitted inside this form's
                // content stream lives in the form's MCID namespace,
                // *not* the page's. Two distinct forms on the same
                // page that both emit MCID 0 stay distinct because
                // they push different `Form(form_ref)` scopes.
                self.mcid_scope_stack
                    .push(crate::structure::McidScope::Form(xobject_ref));

                self.xobject_depth += 1;
                let outer_notes =
                    std::mem::replace(&mut self.form_substitutions, alone.then(Vec::new));
                let parse_result = self.run_content_stream(&stream_data);
                // Flush even a missing ET in the form's own font, CTM and
                // MCID scope, before clipping and caching the placement.
                let flush_result = self.flush_tj_span_buffer();
                let substitutions = std::mem::replace(&mut self.form_substitutions, outer_notes);
                self.xobject_depth -= 1;
                // Pop the Form XObject scope pushed before the
                // content-stream walk. Cleared regardless of parse
                // success so the parent stream's scope is correctly
                // restored even on errors.
                self.mcid_scope_stack.pop();
                let complete = parse_result.is_ok() && flush_result.is_ok();
                self.form_failed |= !(loaded && complete);
                if let Err(e) = parse_result.and(flush_result) {
                    log::debug!(
                        "Error parsing Form XObject '{}' content stream: {}, partial text may be extracted",
                        name,
                        e
                    );
                }

                // Apply the Form XObject /BBox clip (ISO 32000-1:2008 §8.10.1): a
                // form's marks are clipped to its BBox, so text the form paints
                // OUTSIDE the BBox is invisible in a conformant renderer (pdfium,
                // Acrobat, MuPDF) and must not be extracted. Some producers (e.g.
                // pdfTeX \includegraphics of a figure PDF that retained a full
                // draft-galley page) paint a redundant copy of the article body
                // outside the figure's BBox; without this clip it surfaces as
                // duplicate text overlapping the real page body. Done BEFORE the
                // span cache so cached results are already clipped. Byte-identical
                // on every form whose painted text lies inside its BBox (the
                // conformant majority) — only out-of-BBox marks are dropped.
                if let Some([bx0, by0, bx1, by1]) = form_bbox {
                    let painted_anything =
                        self.spans.len() > spans_before || self.chars.len() > chars_before;
                    if painted_anything && bx1 > bx0 && by1 > by0 {
                        // Map the BBox corners through the form CTM into page space
                        // and take the axis-aligned bound (a superset for rotated
                        // forms — conservative, never over-clips).
                        let c = [
                            form_ctm.transform_point(bx0, by0),
                            form_ctm.transform_point(bx1, by0),
                            form_ctm.transform_point(bx1, by1),
                            form_ctm.transform_point(bx0, by1),
                        ];
                        let min_x = c.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
                        let max_x = c.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
                        let min_y = c.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
                        let max_y = c.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
                        if min_x.is_finite()
                            && max_x.is_finite()
                            && min_y.is_finite()
                            && max_y.is_finite()
                        {
                            // Tolerance so glyphs sitting exactly on the clip edge
                            // are kept (conformant clipping is exact; this only
                            // guards float rounding, far below any real margin).
                            const TOL: f32 = 1.0;
                            let inside_bbox = |b: &crate::geometry::Rect| {
                                let cx = b.x + b.width * 0.5;
                                let cy = b.y + b.height * 0.5;
                                cx >= min_x - TOL
                                    && cx <= max_x + TOL
                                    && cy >= min_y - TOL
                                    && cy <= max_y + TOL
                            };
                            let inside = |s: &TextSpan| {
                                if s.is_slanted() {
                                    inside_bbox(&s.page_bbox())
                                } else {
                                    inside_bbox(&s.bbox)
                                }
                            };
                            let inside_char = |c: &TextChar| inside_bbox(&c.bbox);
                            // Fast path: when every span this form painted is
                            // already inside its /BBox (the conformant majority —
                            // and where this clip is a no-op anyway), skip the
                            // split_off/extend allocation churn entirely. Only the
                            // rare out-of-BBox case (the draft-galley underlay)
                            // pays for the rebuild. Cheap O(form-spans) scan, no
                            // allocation; keeps large form-heavy docs fast.
                            let spans_stray = self.spans[spans_before..].iter().any(|s| !inside(s));
                            // A nested form or a glyph budget failure can
                            // have discarded the speculative character layer.
                            let chars_stray = self
                                .chars
                                .get(chars_before..)
                                .is_some_and(|chars| chars.iter().any(|c| !inside_char(c)));
                            if spans_stray || chars_stray {
                                // Out-of-BBox spans exist. Distinguish a real
                                // figure form (whose stray out-of-BBox text is a
                                // draft-galley underlay safe to drop) from a
                                // full-page content-frame wrapper whose declared
                                // BBox happens to exclude real body text. A
                                // conformant *renderer* clips both, but every text
                                // *extractor* (poppler/pdftotext, the common
                                // reference) keeps a wrapper's body — and that body
                                // may be its only copy. The discriminator is
                                // coverage: a figure occupies a sub-region of the
                                // page; a wrapper covers most of it. Only clip when
                                // the form is figure-sized, so the galley-dedup win
                                // stays while page-wrapper bodies are preserved.
                                let clip_area = (max_x - min_x) * (max_y - min_y);
                                let page_idx = match self.mcid_scope_stack.first() {
                                    Some(crate::structure::McidScope::Page(p)) => *p as usize,
                                    _ => 0,
                                };
                                let page_area = self
                                    .document
                                    .and_then(|d| d.get_page_media_box(page_idx).ok())
                                    .map(|(llx, lly, urx, ury)| ((urx - llx) * (ury - lly)).abs())
                                    .filter(|a| *a > 0.0);
                                // ≥60% of page area ⇒ content-frame wrapper, not a
                                // figure (figures measured ≤27%; wrappers ≥82%).
                                let is_page_wrapper =
                                    page_area.is_some_and(|pa| clip_area >= 0.6 * pa);
                                if !is_page_wrapper || self.inside_placed_pdf {
                                    if spans_stray {
                                        let added = self.spans.split_off(spans_before);
                                        let kept: Vec<TextSpan> =
                                            added.into_iter().filter(|s| inside(s)).collect();
                                        self.spans.extend(kept);
                                    }
                                    if chars_stray {
                                        let added = self.chars.split_off(chars_before);
                                        let kept: Vec<TextChar> =
                                            added.into_iter().filter(inside_char).collect();
                                        self.chars.extend(kept);
                                    }
                                }
                            }
                        }
                    }
                }

                // Modified by DocTwill: store only what a hit gives back in
                // full. TJ statistics also survive a form and can change the
                // caller's next word boundary.
                if substitutions.is_some()
                    && complete
                    && self.pending_clip.is_none()
                    && !self.complex_path
                    && self.tj_offset_history.len() == offsets_before
                    && self.placements.len() == placements_before
                    && self.arabic_runs.len() == arabic_before
                    && self.reversed_chars_runs.len() == reversed_before
                    && self.font_fallbacks == fallbacks_before
                    // Replaying a clipped placement would close holes
                    // in the paint sequence of the enclosing page.
                    && self.span_fonts.len() - fonts_before == self.spans.len() - spans_before
                {
                    // At a hit the placement gets one sequence number per
                    // surviving span. A clipped span leaves a hole in the
                    // original sequence.
                    let spans = self.spans[spans_before..]
                        .iter()
                        .map(|s| {
                            let after = self.spacing_after.get(&s.sequence).copied();
                            (s.clone(), self.span_fonts[s.sequence].clone(), after)
                        })
                        .collect();
                    doc.xobject_spans_cache.lock().unwrap().insert(
                        spans_cache_key,
                        FormSpans {
                            substitutions: substitutions.filter(|v| !v.is_empty()).map(Arc::from),
                            inherited,
                            taken,
                            mcid,
                            artifact,
                            bytes: stream_data.len(),
                            spans,
                        },
                    );
                }

                self.state_stack = caller;
                if let Some((key, mut outer)) = outer {
                    outer.fonts = self.parent_fonts.pop().expect("saved on form entry");
                    let inner = self.set_scope(outer);
                    if loaded {
                        self.form_scopes.keep(key, inner);
                    }
                }
                // Re-evaluate ink exclusion against the restored color space
                // and resources. The XObject may have set an excluded ink that
                // must not persist into the caller's scope.
                if !self.excluded_inks.is_empty() {
                    let cs = self.state_stack.current().fill_color_space.clone();
                    self.inside_excluded_ink = self.is_excluded_ink_color_space(&cs);
                }

                Ok(())
            }
            Some("Image") => {
                // Image XObject - no text to extract
                log::debug!("Skipping Image XObject: {}", name);
                Ok(())
            }
            _ => {
                log::debug!("Unknown XObject subtype for '{}': {:?}", name, subtype);
                Ok(())
            }
        }
    }

    /// Get the current artifact type from the marked content stack.
    fn current_artifact_type(&self) -> Option<ArtifactType> {
        let ctx = self
            .marked_content_stack
            .get(self.inside().artifact_type?)?;
        ctx.artifact_type.clone()
    }

    /// When a run carries strong negative character spacing (`Tc <= -0.15 * Tfs`),
    /// ISO 32000-1 §9.4.4 applies `Tc` after the final glyph too, pulling the pen
    /// backward into the final glyph's ink. Restore that trailing `-Tc * Th` on
    /// the emitted span's bounding box and final `char_width` so adjacent runs
    /// (e.g. small-caps transitions or zero-advance digit runs) do not see a
    /// phantom gap past the final glyph.
    fn restore_trailing_negative_tc(buffer: &mut TjBuffer) {
        if buffer.wmode == 0
            && buffer.font_size > 0.0
            && buffer.char_space <= -0.15 * buffer.font_size
            && buffer
                .unicode
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_whitespace())
        {
            let restore = -buffer.char_space * (buffer.horizontal_scaling / 100.0);
            buffer.accumulated_width += restore;
            if let Some(last_w) = buffer.char_widths.last_mut() {
                *last_w += restore;
            }
        }
    }

    /// Flush accumulated TJ buffer into a single TextSpan.
    ///
    /// This creates one span for the entire buffer content, properly calculating
    /// the total width including character spacing (Tc) and word spacing (Tw).
    fn flush_tj_buffer(&mut self, mut buffer: TjBuffer) -> Result<()> {
        if buffer.is_empty() {
            return Ok(());
        }
        buffer.turn_left();

        // Use accumulated width from advance_position_for_string calls
        // Convert from text space to user space using pre-computed horizontal scale
        let total_width = buffer.text_width() * buffer.user_h_scale;
        let after = buffer.spacing_after();

        // Use pre-computed values from buffer creation (avoids
        // matrix multiply + sqrt + HashMap lookup + transform_point per flush)
        let effective_font_size = buffer.effective_font_size;
        let font_weight = buffer.font_weight;
        let is_italic_span = buffer.is_italic;

        // Move owned strings out of buffer (avoids clone)
        let font_name_span = buffer
            .font_name
            .take()
            .unwrap_or_else(|| "Unknown".to_string());

        let seq = self.span_fonts.len();
        let in_reversed_chars = self.inside().reversed_chars;
        let (text, rtl_draw_logical, still_visual) = buffer.take_text(
            &mut self.arabic_runs,
            &mut self.arabic_proofs,
            seq,
            in_reversed_chars,
        );
        if still_visual {
            self.reversed_chars_runs.insert(seq);
        }
        let span = TextSpan {
            provenance: None,
            text,
            bbox: Rect {
                x: buffer.user_pos_x,
                y: buffer.user_pos_y,
                width: total_width,
                height: effective_font_size,
            },
            font_name: font_name_span,
            font_size: effective_font_size,
            font_weight,
            color: Color::new(
                buffer.fill_color_rgb.0,
                buffer.fill_color_rgb.1,
                buffer.fill_color_rgb.2,
            ),
            mcid: buffer.mcid,
            mcid_scope: Some(self.current_mcid_scope()),
            sequence: self.span_fonts.len(),
            split_boundary_before: false,
            offset_semantic: false,
            char_spacing: buffer.char_space, // Tc - captured from PDF content stream
            word_spacing: buffer.word_space, // Tw - captured from PDF content stream
            horizontal_scaling: buffer.horizontal_scaling, // Tz - captured from PDF content stream
            is_italic: is_italic_span,
            is_monospace: buffer.is_monospace,
            primary_detected: false,
            artifact_type: self.current_artifact_type(),
            char_widths: {
                let mut cw = std::mem::take(&mut buffer.char_widths);
                let h = buffer.user_h_scale;
                for w in &mut cw {
                    *w *= h;
                }
                cw
            },
            char_x_offsets: Vec::new(),
            heading_level: None,
            rotation_degrees: buffer.rotation_degrees,
            wmode: buffer.wmode,
            text_rise: buffer.text_rise,
            rtl_draw_logical,
            rtl_keep_order: buffer.keep_order,
            rtl_painted: buffer.unturned.take(),
            rtl_place: None,
            rtl_glyphs: None,
            blank_before: None,
            mirrored: buffer.mirrored,
            page_rotation_applied: 0,
            is_invisible: buffer.is_invisible,
        };
        self.push_span(span, buffer.cached_font);
        self.keep_spacing(seq, after);
        self.keep_unnamed(seq, buffer.unnamed);
        Ok(())
    }

    /// Note the spacing that follows the last glyph of run `seq`, unless the
    /// run was dropped and its number is still free.
    fn keep_spacing(&mut self, seq: usize, after: Option<f32>) {
        if let Some(after) = after.filter(|_| seq < self.span_fonts.len()) {
            self.spacing_after.insert(seq, after);
        }
    }

    /// Note the code of run `seq`, the last one, if it shows one glyph without
    /// a letter and nothing else.
    fn keep_unnamed(&mut self, seq: usize, code: Option<u32>) {
        let lone = |s: &TextSpan| s.sequence == seq && s.text.trim() == "\u{fffd}";
        if let Some(code) = code.filter(|_| self.spans.last().is_some_and(lone)) {
            self.unnamed.insert(seq, code);
        }
    }

    /// A run consisting solely of missing glyphs advances the pen, but
    /// never reaches layout. Keep it for the diagnostic without moving
    /// later text past spans from a cached form in the paint order.
    fn push_span(&mut self, mut span: TextSpan, font: Option<PageFont>) {
        if span.text.contains('\u{fffd}') && !self.can_paint(span.page_bbox()) {
            // Searchable text in an invisible OCR layer stays searchable.
            // An unassigned code there does not hide any visible letters.
            span.text.retain(|c| c != '\u{fffd}');
            if span.text.is_empty() {
                return;
            }
        }
        if !self.is_content_suppressed()
            && (!self.inside_placed_pdf || self.can_show(span.page_bbox()))
        {
            self.span_fonts.push(font);
            self.spans.push(span);
        } else {
            self.arabic_runs.remove(&span.sequence);
            self.arabic_proofs.remove(&span.sequence);
            self.reversed_chars_runs.remove(&span.sequence);
        }
    }

    /// Calculate total width of TJ buffer using PDF spec formula.
    ///
    /// Process TJ array according to configured word boundary detection mode.
    ///
    /// Per PDF Spec ISO 32000-1:2008 Section 9.4.4,
    /// this method dispatches to either:
    /// - process_tj_array_tiebreaker(): WordBoundaryMode::Tiebreaker (default)
    /// - process_tj_array_primary(): WordBoundaryMode::Primary
    fn process_tj_array(&mut self, array: &[TextElement]) -> Result<()> {
        match self.word_boundary_mode {
            WordBoundaryMode::Tiebreaker => self.process_tj_array_tiebreaker(array),
            WordBoundaryMode::Primary => self.process_tj_array_primary(array),
        }
    }

    /// Process TJ array using tiebreaker mode (backward compatible).
    ///
    /// This is the legacy code path used when
    /// WordBoundaryMode::Tiebreaker is configured.
    ///
    /// Maintains 100% backward compatibility with existing behavior.
    /// Word boundaries are detected only as a tiebreaker when TJ offset
    /// and geometric signals contradict each other.
    ///
    /// Per PDF Spec ISO 32000-1:2008, Section 9.4.4 NOTE 6:
    /// "The performance of text searching (and other text extraction operations) is
    /// significantly better if the text strings are as long as possible."
    ///
    /// This method buffers consecutive strings into a single span, only breaking on:
    /// - Large negative offsets (indicating word boundaries)
    /// - End of TJ array
    fn process_tj_array_tiebreaker(&mut self, array: &[TextElement]) -> Result<()> {
        // Character-level tracking for word boundary detection
        // Collect detailed character information during TJ array processing
        // Per ISO 32000-1:2008 Section 9.4.4, character-level data improves accuracy

        self.tj_character_array.clear();
        self.current_x_position = 0.0;
        // Worked out when a move first counts as a space, as in `show_array`.
        let font = self.state_stack.current().font.clone();
        let mut letters: Option<Option<f32>> = None;
        let mut tracking = None;

        // Copy state data to avoid holding reference while borrowing self mutably
        let font_size = self.state_stack.current().font_size;
        let horizontal_scaling = self.state_stack.current().horizontal_scaling / 100.0;
        let char_space = self.state_stack.current().char_space;
        let word_space = self.state_stack.current().word_space;

        let mut buffer = if self
            .tj_span_buffer
            .as_ref()
            .is_some_and(|b| b.deferred_rtl_tj)
        {
            let state = self.state_stack.current();
            let cur_rise = if state.font_size > 0.0 {
                state.text_rise / state.font_size
            } else {
                0.0
            };
            let matches = self.tj_span_buffer.as_ref().is_some_and(|b| {
                b.wmode == state.text_wmode
                    && b.mcid == self.current_mcid
                    && b.fill_color_rgb == state.fill_color_rgb
                    && b.render_mode == state.render_mode
                    && b.char_space == state.char_space
                    && b.word_space == state.word_space
                    && b.horizontal_scaling == state.horizontal_scaling
                    && b.text_rise == cur_rise
                    && (b.font_size - state.font_size).abs() <= 1e-3
                    && b.cached_font
                        .as_ref()
                        .zip(state.font.as_ref())
                        .is_some_and(|(a, f)| a.is(f))
            });
            if matches {
                let mut prev = self.tj_span_buffer.take().expect("checked above");
                prev.deferred_rtl_tj = false;
                prev
            } else {
                self.flush_tj_span_buffer()?;
                TjBuffer::new(self.state_stack.current(), self.current_mcid)
            }
        } else {
            TjBuffer::new(self.state_stack.current(), self.current_mcid)
        };
        let mut _element_count = 0;
        // Where the runs of this show begin, and the moves that part its words.
        let (first, runs) = (self.span_fonts.len(), self.arabic_runs.len());
        let mut gaps = Vec::new();
        let parted = self.parted(array);
        let start = self.spans.len();
        let mut begun = false;
        let unit = font_size / 1000.0 * horizontal_scaling * buffer.user_h_scale;

        // Modified by DocTwill: a move behind the last string leads to no letter.
        let shown = |element: &TextElement| matches!(element, TextElement::String(text) if !text.is_empty());
        let last_string = array.iter().rposition(shown).unwrap_or(0);

        for (idx, element) in array.iter().enumerate() {
            _element_count += 1;
            match element {
                TextElement::String(s) => {
                    // Collect character-level data before processing buffer
                    // Extract individual characters with their properties
                    if let Some(font) = buffer.cached_font.as_ref() {
                        // Process each byte in the string
                        for &byte in s.iter() {
                            // Normalize character code through encoding.
                            // This ensures word boundary detection works on actual characters,
                            // not raw byte codes from custom encodings
                            let char_code = font
                                .get_encoded_char(byte)
                                .map(|ch| ch as u32)
                                .unwrap_or(byte as u32);

                            let glyph_width = font.get_glyph_width(byte as u16);

                            // Check if this is a ligature character (U+FB00-U+FB04)
                            let is_ligature = Self::is_ligature_code(char_code);

                            // Create CharacterInfo for this character
                            // The tj_offset will be applied when we encounter the next Offset element
                            let char_info = CharacterInfo {
                                code: char_code,
                                glyph_id: None, // Could be enhanced to extract actual GID
                                width: glyph_width,
                                x_position: self.current_x_position,
                                tj_offset: None, // Will be set if next element is Offset
                                font_size,
                                is_ligature,
                                original_ligature: None,
                                protected_from_split: false,
                            };

                            self.tj_character_array.push(char_info);

                            // Update current X position (in text space units)
                            // Per PDF Spec: account for character spacing and scaling
                            let char_advance = glyph_width * horizontal_scaling
                                + char_space
                                + (if byte == 0x20 { word_space } else { 0.0 });
                            self.current_x_position += char_advance;
                        }
                    }

                    // Single-pass: append unicode + compute width + advance position
                    self.append_advance_buffer(&mut buffer, s)?;
                    begun |= !s.is_empty();
                }
                TextElement::Offset(offset) => {
                    // Track TJ offset for statistical analysis
                    // Per ISO 32000-1:2008 Section 9.4.4, collect all TJ values
                    // to detect justified vs normal text through coefficient of variation
                    if self.tj_offset_history.len() < 10000 {
                        // Keep history reasonable size (first 10k offsets per document)
                        // and update the running accumulators.
                        let x = *offset as f64;
                        self.tj_sum += x;
                        self.tj_sum_sq += x * x;
                        self.tj_offset_history.push(*offset);
                        self.tj_stats_len = self.tj_offset_history.len();
                    }

                    // Associate TJ offset with the last character
                    // The offset applies AFTER the previous string, affecting spacing to next string
                    if !self.tj_character_array.is_empty() {
                        let last_idx = self.tj_character_array.len() - 1;
                        self.tj_character_array[last_idx].tj_offset = Some(*offset as i32);
                    }

                    // Modified by DocTwill: a move back to the last letter leaves no word.
                    let way = -*offset / 1000.0 * font_size * horizontal_scaling;
                    if idx < last_string && buffer.drop_covered_blanks(way, true) {
                        self.advance_position_for_offset(*offset)?;
                        self.fold_offset_into_buffer(&mut buffer, *offset, false);
                        continue;
                    }

                    // Check if this offset indicates a word boundary
                    // Per PDF spec: negative offsets increase spacing
                    // Use geometry-based adaptive threshold
                    let threshold = self.calculate_adaptive_tj_threshold();
                    let mut wide = || {
                        *offset < threshold
                            && *offset
                                < threshold
                                    + *tracking.get_or_insert_with(|| self.negative_tracking(array))
                            && letters
                                .get_or_insert_with(|| letter_spacing(array, font.as_deref()))
                                .is_none_or(|bound| *offset < bound)
                    };
                    let mut wide = || {
                        wide()
                            && !moves_for_mark(&array[idx..], font.as_deref(), threshold)
                            && !vowel_signs::back_to_letter(
                                &array[..idx],
                                *offset,
                                1000. * char_space / font_size,
                                font.as_deref(),
                                threshold,
                            )
                            && blank_of_ideographs(&buffer, &array[idx..]).unwrap_or(true)
                    };
                    let blank = parted.as_ref().map(|parted| parted.moves[idx]);
                    // Before the first word of cells the place tells.
                    let again;
                    if blank.map_or_else(&mut wide, |blank| blank || buffer.is_empty()) {
                        // Note: #365 split-word symptoms ("diffe rent", "cha nge",
                        // "equivalen t") are handled at the higher level by the
                        // intra-word kerning guard in `should_insert_space`. An
                        // earlier TJ-side guard here (commit b2c6484) used a
                        // letter-letter + |offset| < space-glyph-width rule, but
                        // that rule misclassified real inter-word gaps in
                        // tightly-justified PDFs (LaTeX academic papers, Docling
                        // output) where producers encode word boundaries as TJ
                        // offsets smaller than a full space glyph. The
                        // span-merge-time guard has more context (full bbox,
                        // WordBoundaryDetector) and avoids that false positive.
                        //
                        // Check if buffer ends with space BEFORE flushing
                        // This prevents double spaces when TJ processor inserts space
                        // AND span merging would insert space at the same boundary.
                        let buffer_ends_with_space = !buffer.unicode.is_empty()
                            && buffer
                                .unicode
                                .chars()
                                .next_back()
                                .map(|c| c.is_whitespace())
                                .unwrap_or(false);

                        // Flush buffer before space
                        gaps.push(idx);
                        self.flush_tj_buffer(buffer)?;

                        // Check if the next element in the TJ array is a string
                        // that starts with whitespace. If so, DON'T insert a space to avoid doubling.
                        // This prevents patterns like "word " + " next" = "word next" (double space)
                        let next_element_starts_with_space = if idx + 1 < array.len() {
                            if let TextElement::String(next_s) = &array[idx + 1] {
                                next_s.first().is_some_and(|&byte| {
                                    byte == 0x20 || byte == 0x09 || byte == 0x0A || byte == 0x0D
                                })
                            } else {
                                false
                            }
                        } else {
                            false
                        };

                        // Only insert space if neither side already has whitespace
                        if !buffer_ends_with_space
                            && !next_element_starts_with_space
                            && blank != Some(false)
                            && (begun || !self.closes_up(*offset))
                        {
                            // Insert space character as separate span
                            self.insert_space_as_span()?;
                        }

                        // Apply the TJ offset to the text matrix BEFORE
                        // creating the new buffer so its `user_pos_x`
                        // captures the actual draw position of the next
                        // string. Otherwise the buffer anchors at the
                        // pre-offset position and every subsequent span
                        // on the line inherits the missing tx.
                        self.advance_position_for_offset(*offset)?;

                        // Start new buffer with current state
                        buffer = TjBuffer::new(self.state_stack.current(), self.current_mcid);
                    } else if *offset > 0.0 && !buffer.is_empty() && {
                        // A large positive TJ offset that pushes the last
                        // glyph's net advance well past negative one em (after
                        // accounting for Tc/Tw already included in `last_w`,
                        // which some PDF writers cancel with a matching positive
                        // TJ offset) is a backward reposition, not kerning or
                        // diacritic placement. Folding it into
                        // `char_widths`/`accumulated_width` would turn the last
                        // glyph's width negative and scramble digit order in
                        // layout. Flush the run intact, move the matrix, and
                        // start a fresh buffer without inserting a space.
                        let state = self.state_stack.current();
                        let em = if state.text_wmode == 0 {
                            (state.font_size * state.horizontal_scaling / 100.0).abs()
                        } else {
                            state.font_size.abs()
                        };
                        let adv = -*offset / 1000.0 * em;
                        let last_w = buffer.char_widths.last().copied().unwrap_or(0.0);
                        // Modified by DocTwill: the letter is painted again.
                        again = (last_w + adv).abs() <= 0.05 * em
                            && last_w > 0.1 * em
                            && buffer.wmode == 0
                            && same_letter_again(&array[..idx], &array[idx + 1..], &buffer);
                        again
                            || last_w + adv < -em
                            || buffer.wmode == 0 && back_over_word(&buffer, -adv, &array[idx + 1..])
                    } {
                        gaps.push(idx);
                        self.flush_tj_buffer(buffer)?;
                        if again {
                            self.painted_again.push(self.span_fonts.len());
                        }
                        self.advance_position_for_offset(*offset)?;
                        buffer = TjBuffer::new(self.state_stack.current(), self.current_mcid);
                    } else if buffer.is_empty() {
                        // Added by DocTwill: a number before the first glyph of
                        // a run moves that glyph (9.4.3), so the run begins there.
                        self.advance_position_for_offset(*offset)?;
                        buffer = TjBuffer::new(self.state_stack.current(), self.current_mcid);
                    } else {
                        // Sub-threshold offset: matrix advances but the
                        // current buffer keeps accumulating, so apply
                        // the offset unconditionally here as well.
                        self.advance_position_for_offset(*offset)?;
                        // Fold the same displacement into the buffer's
                        // advance record. Historically only the text matrix
                        // moved, so these kerning/word-space offsets were
                        // dropped from `char_widths`/`accumulated_width` —
                        // leaving the span's reconstructed per-glyph positions
                        // drifting behind the true render (poppler/PDFium/
                        // pymupdf all fold the offset into the advance). On
                        // justified body text drawn as one continuous buffer,
                        // the many small post-space offsets accumulate into a
                        // multi-point undershoot. Folding keeps
                        // `sum(char_widths) == accumulated_width == matrix
                        // advance` by construction.
                        let last = !array[idx + 1..]
                            .iter()
                            .any(|e| matches!(e, TextElement::String(s) if !s.is_empty()));
                        self.fold_offset_into_buffer(&mut buffer, *offset, last);
                    }
                }
            }
        }

        // Flush remaining buffer — or hold an unbroken visual-order RTL `TJ`
        // buffer briefly in `tj_span_buffer` so a touching same-baseline
        // `tx 0 Td` + `TJ` continuation (Ghostscript mid-word line split) joins
        // before per-buffer UAX #9 reordering runs.
        if !buffer.is_empty() {
            // Defer only runs that `take_text` would immediately reorder (Type0,
            // shaped Presentation Forms, or Hebrew); simple-font base-form Arabic
            // must flush here so `find_joining_forms` below sees `arabic_runs`.
            let immediate_rtl = font.as_deref().is_some_and(|f| f.subtype == "Type0")
                || buffer.unicode.chars().any(|c| {
                    crate::text::bidi::presentation(c)
                        || crate::text::rtl_detector::is_hebrew_letter(c as u32)
                });
            let defer_rtl = gaps.is_empty()
                && self.tj_span_buffer.is_none()
                && self.merging_config.merge_tm_tj_runs
                && !self.inside_placed_pdf
                && buffer.wmode == 0
                && !buffer.replacement
                && !buffer.mirrored
                && buffer.render_mode != 3
                && immediate_rtl
                && buffer.unicode.chars().any(crate::text::bidi::rtl_letter);
            if defer_rtl {
                buffer.deferred_rtl_tj = true;
                self.tj_span_buffer = Some(buffer);
            } else {
                // A move back after the last string is not in the widths.
                if !matches!(array.last(), Some(TextElement::Offset(o)) if *o <= 0.0) {
                    Self::restore_trailing_negative_tc(&mut buffer);
                }
                self.flush_tj_buffer(buffer)?;
            }
        }

        if self.arabic_runs.len() > runs {
            self.find_joining_forms(font.as_deref(), array, &gaps, first);
        }
        if let Some(parted) = parted {
            self.fill_cells(start, &parted, unit);
        }
        Ok(())
    }

    /// Give the first and the last of some new spans the room that belongs to
    /// their cells, so that words without a blank cell between them touch.
    fn fill_cells(&mut self, start: usize, parted: &Parted, unit: f32) {
        let level = |span: &&mut TextSpan| span.rotation_degrees == 0.0 && !span.mirrored;
        let spans = self.spans.get_mut(start..).unwrap_or_default();
        if let Some(first) = spans.first_mut().filter(level) {
            let room = parted.before * unit;
            first.bbox.x -= room;
            first.bbox.width += room;
            first
                .char_widths
                .iter_mut()
                .take(1)
                .for_each(|width| *width += room);
        }
        if let Some(last) = spans.last_mut().filter(level) {
            let room = parted.after * unit;
            last.bbox.width += room;
            last.char_widths
                .iter_mut()
                .rev()
                .take(1)
                .for_each(|width| *width += room);
        }
    }

    /// Look for joined forms in all words of a TJ array.
    ///
    /// Numbers can stand between all letters of it, as LibreOffice writes a
    /// line in a substitute font. Then no single string holds the evidence.
    fn find_joining_forms(
        &mut self,
        font: Option<&FontInfo>,
        array: &[TextElement],
        gaps: &[usize],
        first: usize,
    ) {
        let Some(font) = font.filter(|f| TjBuffer::codes_tell_forms(f)) else {
            return;
        };
        let mut words = Vec::with_capacity(gaps.len() + 1);
        let mut start = 0;
        for &end in gaps.iter().chain([&array.len()]) {
            let mut word = Vec::new();
            for element in &array[start..end] {
                if let TextElement::String(s) = element {
                    word.extend_from_slice(s);
                }
            }
            words.push(word);
            start = end + 1;
        }
        let words: Vec<_> = words.iter().map(Vec::as_slice).collect();
        if TjBuffer::joining_forms(&words, font.get_byte_to_char_table()) {
            let mut runs = first..self.span_fonts.len();
            if let Some(run) = runs.find(|i| self.arabic_runs.contains_key(i)) {
                self.arabic_runs.insert(run, true);
            }
        }
    }

    /// Process TJ array using primary detection mode.
    ///
    /// This implementation:
    /// 1. Creates BoundaryContext from graphics state
    /// 2. Calls WordBoundaryDetector to detect boundaries in tj_character_array
    /// 3. Apply ligature expansion decisions
    /// 4. Partitions characters into clusters at boundary positions
    /// 5. Converts each cluster to a TextSpan with proper bounding boxes
    /// 6. Marks spans with primary_detected flag
    fn process_tj_array_primary(&mut self, array: &[TextElement]) -> Result<()> {
        // Primary detection mode implementation

        // Step 1: If no characters collected, fall back to tiebreaker behavior
        if self.tj_character_array.is_empty() {
            return self.process_tj_array_tiebreaker(array);
        }

        // Mark pattern contexts BEFORE boundary detection
        // This protects email and URL patterns from being split at word boundaries
        let pattern_config = crate::extractors::PatternPreservationConfig::default();
        crate::extractors::PatternDetector::mark_pattern_contexts(
            &mut self.tj_character_array,
            &pattern_config,
        )?;

        // Step 2: Create BoundaryContext from current graphics state
        let context = self.create_boundary_context();

        // Step 3: Create WordBoundaryDetector and detect boundaries
        // OPTIMIZATION: Detect document script profile to skip unnecessary detectors (Issue #1 fix)
        let script = DocumentScript::detect_from_characters(&self.tj_character_array);
        let detector = WordBoundaryDetector::new().with_document_script(script);
        let boundaries = detector.detect_word_boundaries(&self.tj_character_array, &context);

        // Step 4: If no boundaries detected, process entire array as single span
        if boundaries.is_empty() {
            // All characters form a single word
            return self.process_tj_array_tiebreaker(array);
        }

        // Step 3.5: Apply ligature expansion decisions
        // This intelligently splits ligatures at word boundaries
        self.apply_ligature_decisions()?;

        // Step 5: Partition characters into clusters at boundary positions
        let clusters =
            self.partition_characters_by_boundaries(&self.tj_character_array, boundaries);

        // Step 6: Convert each cluster to a TextSpan
        for cluster in clusters {
            if !cluster.is_empty() {
                self.cluster_to_span(&cluster)?;
            }
        }

        Ok(())
    }

    /// Create BoundaryContext from current graphics state.
    ///
    /// Per ISO 32000-1:2008 Section 9.3, extracts text state parameters
    /// used by WordBoundaryDetector to make boundary decisions.
    fn create_boundary_context(&self) -> BoundaryContext {
        let state = self.state_stack.current();
        BoundaryContext {
            font_size: state.font_size,
            horizontal_scaling: state.horizontal_scaling,
            word_spacing: state.word_space,
            char_spacing: state.char_space,
        }
    }

    /// Partition character array into clusters at boundary positions.
    ///
    /// # Arguments
    /// * `characters` - Full character array from TJ processing
    /// * `boundaries` - Boundary indices (positions where word boundaries occur)
    ///
    /// # Returns
    /// Vector of character clusters, where boundaries separate clusters
    fn partition_characters_by_boundaries(
        &self,
        characters: &[CharacterInfo],
        boundaries: Vec<usize>,
    ) -> Vec<Vec<CharacterInfo>> {
        if boundaries.is_empty() {
            return vec![characters.to_vec()];
        }

        let mut clusters = Vec::new();
        let mut prev = 0;

        for boundary_idx in boundaries {
            if boundary_idx > prev {
                clusters.push(characters[prev..boundary_idx].to_vec());
            }
            prev = boundary_idx;
        }

        // Add remaining characters after last boundary
        if prev < characters.len() {
            clusters.push(characters[prev..].to_vec());
        }

        clusters
    }

    /// Convert a character cluster to a TextSpan.
    ///
    /// Calculates bounding box from character positions and creates
    /// a single TextSpan marked with primary_detected flag.
    ///
    /// # Arguments
    /// * `cluster` - Character cluster from partitioning
    fn cluster_to_span(&mut self, cluster: &[CharacterInfo]) -> Result<()> {
        if cluster.is_empty() {
            return Ok(());
        }

        // Snapshot the current MCID scope before borrowing graphics
        // state so the borrow checker doesn't reject the
        // `current_mcid_scope()` call at span construction time.
        let mcid_scope = self.current_mcid_scope();
        let state = self.state_stack.current();

        // Step 1: Calculate bounding box from character positions in text space
        // X position: from first character to end of last character
        let text_min_x = cluster[0].x_position;
        // Safety: caller checks cluster.is_empty() above and returns early
        let last = cluster.last().expect("cluster verified non-empty above");
        let text_max_x = last.x_position + last.width;
        let text_width = (text_max_x - text_min_x).max(0.0);

        // Height from font size
        let height = cluster[0].font_size.abs() * state.text_matrix.d.abs().max(1.0);

        // Step 2: Apply CTM to convert from text space to user space
        // Per PDF Spec ISO 32000-1:2008 Section 9.4.4
        let text_matrix = state.text_matrix;
        let ctm = state.ctm;
        let text_pos = text_matrix.transform_point(text_min_x, 0.0);
        let user_pos = ctm.transform_point(text_pos.x, text_pos.y);

        // Transform the width as well (accounting for matrix scaling)
        let user_width = text_width * text_matrix.a.abs() * ctm.a.abs();

        // Step 3: Create bounding box rectangle in user space
        let bbox = Rect {
            x: user_pos.x,
            y: user_pos.y,
            width: user_width.max(text_width), // Use larger of the two for safety
            height,
        };

        // Step 3: Convert characters to Unicode string
        // Use same decoding as existing code
        let mut unicode_text = String::new();
        let mut clusters = Vec::new();
        if let Some(font) = &state.font {
            for char_info in cluster {
                if let Some(decoded) = font.char_to_unicode(char_info.code) {
                    let start = unicode_text.len();
                    unicode_text.push_str(&decoded);
                    if decoded.chars().nth(1).is_some() {
                        clusters.push(start..unicode_text.len());
                    }
                } else {
                    unicode_text.push('\u{fffd}');
                }
            }
        }

        let rtl_draw_logical = unicode_text
            .chars()
            .filter(|&c| crate::text::bidi::rtl_letter(c))
            .nth(1)
            .is_some();
        if rtl_draw_logical
            && state.render_mode != 3
            && unicode_text.chars().any(|c| {
                crate::text::rtl_detector::is_hebrew_letter(c as u32)
                    || crate::text::bidi::presentation(c)
            })
        {
            let mut origins = Vec::new();
            for ci in cluster {
                if let Some(c) = state
                    .font
                    .as_ref()
                    .and_then(|f| f.char_to_unicode(ci.code))
                    .and_then(|v| v.chars().next())
                {
                    origins.push((c, ci.x_position));
                }
            }
            if crate::text::bidi::visual_order(&origins) {
                unicode_text = crate::text::bidi::logical_run(&unicode_text, &clusters);
            }
        }

        // Step 4: Determine font weight
        let font_weight = weight_of(state, cluster[0].font_size);

        // Determine if italic
        let is_italic = state
            .font
            .as_ref()
            .map(|font| font.is_italic())
            .unwrap_or(false);

        // Step 5: Create TextSpan with primary_detected flag
        let span = TextSpan {
            provenance: None,
            text: unicode_text,
            bbox,
            font_name: state
                .font_name
                .clone()
                .unwrap_or_else(|| "Unknown".to_string()),
            font_size: cluster[0].font_size,
            font_weight,
            color: Color::new(
                state.fill_color_rgb.0,
                state.fill_color_rgb.1,
                state.fill_color_rgb.2,
            ),
            mcid: self.current_mcid,
            mcid_scope: Some(mcid_scope),
            sequence: self.span_fonts.len(),
            split_boundary_before: false,
            offset_semantic: false,
            char_spacing: state.char_space,
            word_spacing: state.word_space,
            horizontal_scaling: state.horizontal_scaling,
            is_italic,
            is_monospace: false,
            primary_detected: true,
            artifact_type: None,
            char_widths: vec![],
            char_x_offsets: Vec::new(),
            heading_level: None,
            rotation_degrees: run_rotation(&glyph_matrix(state), &state.ctm),
            wmode: state.text_wmode,
            text_rise: if state.font_size > 0.0 {
                state.text_rise / state.font_size
            } else {
                0.0
            },
            rtl_draw_logical,
            rtl_keep_order: rtl_draw_logical && state.render_mode == 3,
            rtl_painted: None,
            rtl_place: None,
            rtl_glyphs: None,
            blank_before: None,
            mirrored: run_is_mirrored(&state.ctm.multiply(&glyph_matrix(state))),
            page_rotation_applied: 0,
            is_invisible: state.render_mode == 3
                || state
                    .font
                    .as_ref()
                    .is_some_and(|f| f.base_font.to_ascii_uppercase().contains("GLYPHLESS")),
        };

        self.push_span(span, state.font.clone());

        Ok(())
    }

    /// Check if a character code is a ligature (U+FB00-U+FB04).
    ///
    /// Standard ligatures supported:
    /// - U+FB00: ff (LATIN SMALL LIGATURE FF)
    /// - U+FB01: fi (LATIN SMALL LIGATURE FI)
    /// - U+FB02: fl (LATIN SMALL LIGATURE FL)
    /// - U+FB03: ffi (LATIN SMALL LIGATURE FFI)
    /// - U+FB04: ffl (LATIN SMALL LIGATURE FFL)
    fn is_ligature_code(code: u32) -> bool {
        matches!(code, 0xFB00..=0xFB04)
    }

    /// Apply ligature expansion decisions after word boundary detection.
    ///
    /// This method processes the character array after boundary detection,
    /// making intelligent decisions about whether to split ligatures.
    ///
    /// Algorithm:
    /// 1. Iterate through character array
    /// 2. For each ligature character:
    ///    - Get next character (if exists)
    ///    - Call LigatureDecisionMaker::decide()
    ///    - If Split: expand to component characters with proportional widths
    ///    - If Keep: leave as-is
    /// 3. Recalculate x_positions for all following characters after splits
    fn apply_ligature_decisions(&mut self) -> Result<()> {
        use crate::text::ligature_processor::{
            expand_ligature_to_chars, LigatureDecision, LigatureDecisionMaker,
        };

        let context = self.create_boundary_context();
        let mut result = Vec::new();
        let mut i = 0;

        // OPTIMIZATION: Single-pass reconstruction instead of Vec::insert() in loop
        // This fixes O(n²) complexity to O(n) by avoiding repeated insertions
        // Issue #2 fix: Vec::insert was causing 50× slowdown for ligature-heavy PDFs
        while i < self.tj_character_array.len() {
            let char_info = &self.tj_character_array[i];

            // If not a ligature, keep as-is
            if !char_info.is_ligature {
                result.push(char_info.clone());
                i += 1;
                continue;
            }

            // Get next character without cloning (Issue #3 fix: eliminate unnecessary clones)
            let next_char = if i + 1 < self.tj_character_array.len() {
                Some(&self.tj_character_array[i + 1])
            } else {
                None
            };

            // Make decision using references
            let decision = LigatureDecisionMaker::decide(char_info, &context, next_char);

            if decision == LigatureDecision::Split {
                // Get the ligature character from code
                let ligature_char = char::from_u32(char_info.code).unwrap_or('?');
                let original_width = char_info.width;
                let original_x = char_info.x_position;
                let font_size = char_info.font_size;

                // Expand to component characters
                let components = expand_ligature_to_chars(ligature_char, original_width);

                if !components.is_empty() {
                    // Add first component (replacing the ligature)
                    let mut x_offset = 0.0;
                    result.push(CharacterInfo {
                        code: components[0].0 as u32,
                        glyph_id: char_info.glyph_id,
                        width: components[0].1,
                        x_position: original_x,
                        tj_offset: char_info.tj_offset,
                        font_size,
                        is_ligature: false,
                        original_ligature: Some(ligature_char),
                        protected_from_split: char_info.protected_from_split,
                    });
                    x_offset += components[0].1;

                    // Add remaining components (no Vec::insert needed - just push!)
                    for (comp_char, comp_width) in components.iter().skip(1) {
                        result.push(CharacterInfo {
                            code: *comp_char as u32,
                            glyph_id: None,
                            width: *comp_width,
                            x_position: original_x + x_offset,
                            tj_offset: None,
                            font_size,
                            is_ligature: false,
                            original_ligature: Some(ligature_char),
                            protected_from_split: false,
                        });
                        x_offset += comp_width;
                    }
                } else {
                    // If expansion failed, keep original ligature
                    result.push(char_info.clone());
                }
            } else {
                // Keep ligature intact
                result.push(char_info.clone());
            }

            i += 1;
        }

        // OPTIMIZATION: Replace entire array once instead of multiple insertions
        self.tj_character_array = result;
        Ok(())
    }

    /// Advance text position for a string (used in TJ array processing).
    /// Advance the text matrix position by the width of a text string.
    /// Returns the computed width so callers can accumulate it.
    fn advance_position_for_string(&mut self, text: &[u8]) -> Result<f32> {
        let state = self.state_stack.current();
        let font_size = state.font_size;
        let horizontal_scaling = state.horizontal_scaling;
        let char_space = state.char_space;
        let word_space = state.word_space;
        let wmode = state.text_wmode;

        let font = state.font.as_deref();

        // Hoist loop-invariant computations (font cannot change mid-operator).
        // font_matrix_a converts glyph-space widths to text-space units.
        // Standard fonts (Type1/TrueType): font_matrix_a = 0.001.
        // Type3 with identity FontMatrix: font_matrix_a = 1.0 (no /1000 division).
        // Assumes FontMatrix[1] = 0 (no glyph-axis rotation), which holds for all
        // standard fonts and virtually all Type3 fonts encountered in practice.
        let font_matrix_a = font.map(|f| f.letter_unit()).unwrap_or(0.001);
        let fs_factor = font_size * font_matrix_a;
        let hs_factor = horizontal_scaling / 100.0;
        let cs_hs = char_space * hs_factor;
        let ws_hs = word_space * hs_factor;

        let total_width = if let Some(font) = font {
            if font.subtype != "Type0" {
                // Fast path: use precomputed 256-entry width table (simple fonts)
                let width_table = font.get_byte_to_width_table();
                let mut w_sum = 0.0f32;
                for &byte in text {
                    let mut w = width_table[byte as usize] * fs_factor * hs_factor;
                    w += cs_hs;
                    if byte == 0x20 {
                        w += ws_hs;
                    }
                    w_sum += w;
                }
                w_sum
            } else if wmode == 0 {
                // Type0/CID font, horizontal: use TextCharIter so that the byte-width
                // (1 or 2) is determined by the font's encoding / ToUnicode CMap
                // codespace, not hardcoded to 2. Per ISO 32000-1:2008 §9.7.6.2.
                let mut w_sum = 0.0f32;
                for (cid, nbytes) in TextCharIter::new(text, Some(font)) {
                    let mut w = font.width_for_code(cid, nbytes) * fs_factor * hs_factor;
                    w += cs_hs;
                    // Per ISO 32000-1:2008 §9.3.3: Tw applies ONLY to the
                    // single-byte character code 32, never to the byte value 32
                    // inside a multi-byte code. `TextCharIter` yields the raw
                    // code plus its byte width, so gate on a single-byte 32 — a
                    // 2-byte CID #32 (0x0020) in an Identity-H/CJK font must not
                    // take Tw (it would over-advance and mis-position the run).
                    if nbytes == 1 && cid == 32 {
                        w += ws_hs;
                    }
                    w_sum += w;
                }
                w_sum
            } else {
                // Type0/CID font, vertical (WMode 1): per-glyph displacement
                // is `w1y` (from /W2 or /DW2 default), in 1000ths-of-em.
                //
                // Per ISO 32000-1:2008 §9.4.4 the vertical formula is
                //     ty = (w1y * Tfs) + Tc + Tw
                // with NO Th factor. §9.3.4 defines Tz as the horizontal
                // glyph-stretching axis — it does not scale w1y, Tc, or
                // Tw in vertical mode.
                let mut w_sum = 0.0f32;
                for (cid, nbytes) in TextCharIter::new(text, Some(font)) {
                    let w1y = font.vertical_for_code(cid, nbytes).w1y;
                    let mut w = w1y * fs_factor;
                    w += char_space;
                    if nbytes == 1 && cid == 32 {
                        w += word_space;
                    }
                    w_sum += w;
                }
                w_sum
            }
        } else {
            // No font: use default width
            let default_w = 500.0 * fs_factor * hs_factor + cs_hs;
            let space_w = default_w + ws_hs;
            let mut w_sum = 0.0f32;
            for &byte in text {
                w_sum += if byte == 0x20 { space_w } else { default_w };
            }
            w_sum
        };

        // Update text matrix position per ISO 32000-1:2008 §9.4.4. The
        // axis-swap (horizontal vs vertical) is encapsulated in
        // GraphicsState::advance_text_matrix so this site does not branch.
        self.state_stack
            .current_mut()
            .advance_text_matrix(total_width);

        Ok(total_width)
    }

    // Borrow direct dictionaries. In particular the ExtGState dictionary
    // can hold hundreds of entries and be addressed once per mark.
    fn resource<'a>(&self, obj: &'a Object) -> Option<Held<'a>> {
        match (obj, self.document) {
            (Object::Reference(_), None) => None,
            (Object::Reference(_), Some(doc)) => doc.held(obj).ok(),
            _ => Some(Held::Here(obj)),
        }
    }

    /// Modified by DocTwill: the opacity that a graphics state sets, and its font with the size.
    #[allow(clippy::type_complexity)]
    fn look(&self, name: &str) -> Option<(Option<f32>, Option<f32>, Option<(ObjectRef, f32)>)> {
        let resources = self.resource(self.resources.as_ref()?)?;
        let states = self.resource(resources.as_dict()?.get("ExtGState")?)?;
        let state = self.resource(states.as_dict()?.get(name)?)?;
        let alpha = |key: &str| {
            let value = state.as_dict()?.get(key)?;
            value
                .as_real()
                .map(|a| a as f32)
                .or_else(|| value.as_integer().map(|a| a as f32))
        };
        let font = state.as_dict()?.get("Font");
        let font = font.and_then(|font| of_state(&*self.resource(font)?));
        let look = (alpha("ca"), alpha("CA"), font);
        (look.0.is_some() || look.1.is_some() || font.is_some()).then_some(look)
    }

    /// Modified by DocTwill: a page can use the state for each of its lines.
    fn font_of_state(&mut self, id: ObjectRef) -> Option<PageFont> {
        if let Some(known) = self.state_fonts.get(&id) {
            return known.clone();
        }
        let mut loaded = TextExtractor::new();
        let found = self.document?.load_fonts(&listed(id), &mut loaded);
        let found = found.ok().and_then(|()| loaded.fonts.get(""));
        self.state_fonts.insert(id, found.clone());
        found
    }

    /// Modified by DocTwill: the work of `Tf`, which a graphics state can do too.
    fn set_font(&mut self, font: Option<PageFont>, name: String, size: f32) -> Result<()> {
        // The size that the letters have.
        let size = size * font.as_ref().map_or(1.0, |font| font.letter_scale());
        let state = self.state_stack.current();
        let same_font = match (&state.font, &font) {
            (Some(old), Some(new)) => old.is(new),
            (None, None) => true,
            _ => false,
        };
        if !same_font || state.font_name.as_ref() != Some(&name) || state.font_size != size {
            self.flush_tj_span_buffer()?;
            let state = self.state_stack.current_mut();
            state.text_wmode = font.as_ref().map_or(0, |f| f.wmode);
            state.font = font;
            state.font_name = Some(name);
            state.font_size = size;
        }
        Ok(())
    }

    fn can_paint(&self, bounds: Rect) -> bool {
        let state = self.state_stack.current();
        let paints = match state.render_mode {
            3 => false,
            // Letters that only clip are a window for the picture behind them.
            // [`crate::unseen`] has taken out those with nothing behind them.
            7 => true,
            1 | 5 => state.stroke_alpha != 0.,
            2 | 6 => state.fill_alpha != 0. || state.stroke_alpha != 0.,
            _ => state.fill_alpha != 0.,
        };
        paints
            && state.font_size != 0.
            && bounds.height != 0.
            && state
                .text_clip
                .is_none_or(|clip| clip.width > 0. && clip.height > 0. && clip.intersects(&bounds))
    }

    fn check_substitution(&mut self, bytes: &[u8]) {
        let Some(font) = self.state_stack.current().font.as_ref() else {
            return;
        };
        let utf8 =
            !bytes.is_ascii() && font.subtype != "Type0" && simple_utf8(font, bytes).is_some();
        let legacy_cjk = if !utf8 && !bytes.is_ascii() && font.subtype != "Type0" {
            simple_legacy_cjk(font, bytes).map(|(_, _, name)| name)
        } else {
            None
        };
        if !(font.substituted || utf8 || legacy_cjk.is_some()) || self.is_content_suppressed() {
            return;
        }
        let state = self.state_stack.current();
        let origin = state.text_matrix.transform_point(0., 0.);
        let point = state.ctm.transform_point(origin.x, origin.y);
        let em = state.font_size.abs();
        let bounds = Rect::new(point.x, point.y, em, em);
        if !self.can_paint(bounds) {
            return;
        }
        let map = font.to_unicode.as_ref().and_then(|m| m.get());
        let encoding = if utf8 {
            "UTF-8"
        } else if let Some(enc_name) = legacy_cjk {
            enc_name
        } else if bytes.iter().any(|&code| {
            font.uses_substitute(code)
                && map
                    .as_ref()
                    .is_none_or(|m| m.get(&u32::from(code)).is_none())
                && font.char_to_unicode(code.into()).is_some()
        }) {
            "substitute"
        } else {
            return;
        };
        self.note_substitution(bounds, font, encoding);
        if let Some(notes) = &mut self.form_substitutions {
            // A form with many placements must not make the cache grow
            // without bound. Decode it again if it has more to report.
            if notes.len() >= 64 {
                self.form_substitutions = None;
            } else {
                notes.push((bounds, font.clone(), encoding));
            }
        }
    }

    /// A shared form has its own origin, but every page has its own
    /// crop. Check that crop each time the position is used.
    fn note_substitution(&self, bounds: Rect, font: &PageFont, encoding: &str) {
        let (Some(doc), Some(crate::structure::McidScope::Page(page))) =
            (self.document, self.mcid_scope_stack.first())
        else {
            return;
        };
        let page = *page as usize;
        if self.appearance.is_none() {
            if let Ok((x, y, r, t)) = doc.get_page_visible_box(page) {
                if bounds.x + bounds.width < x.min(r)
                    || bounds.x > x.max(r)
                    || bounds.y + bounds.height < y.min(t)
                    || bounds.y > y.max(t)
                {
                    return;
                }
            }
        }
        doc.note_substitute(page, &font.base_font, encoding);
    }

    /// Combined Unicode decode + width calculation in a single pass.
    /// Merges TjBuffer::append and advance_position_for_string for simple fonts,
    /// eliminating one full per-byte iteration per Tj operator.
    fn append_and_advance(&mut self, text: &[u8]) -> Result<()> {
        let text = if text.len() > 32_767 {
            &text[..32_767]
        } else {
            text
        };

        self.check_substitution(text);
        let state = self.state_stack.current();
        let font_size = state.font_size;
        let horizontal_scaling = state.horizontal_scaling;
        let char_space = state.char_space;
        let word_space = state.word_space;
        let wmode = state.text_wmode;

        let font = state.font.as_deref();
        // font_matrix_a converts glyph-space widths to text-space units.
        // Standard fonts (Type1/TrueType): font_matrix_a = 0.001.
        // Type3 with identity FontMatrix: font_matrix_a = 1.0 (no /1000 division).
        // Assumes FontMatrix[1] = 0 (no glyph-axis rotation), which holds for all
        // standard fonts and virtually all Type3 fonts encountered in practice.
        let font_matrix_a = font.map(|f| f.letter_unit()).unwrap_or(0.001);
        let fs_factor = font_size * font_matrix_a;
        let hs_factor = horizontal_scaling / 100.0;
        let cs_hs = char_space * hs_factor;
        let ws_hs = word_space * hs_factor;
        // Safety: tj_span_buffer is always initialized via begin_text_object()
        let buffer = self
            .tj_span_buffer
            .as_mut()
            .expect("tj_span_buffer initialized in begin_text_object");
        buffer.drop_covered_blanks(0.0, false);
        buffer.close_move();
        let (pending, at, index) = (
            buffer.pending_space.take(),
            buffer.unicode.len(),
            buffer.char_widths.len(),
        );
        buffer.last_shown = (buffer.accumulated_width + buffer.pen_offset, at);

        let total_width = if let Some(font) = font {
            if font.subtype != "Type0" {
                buffer.append_simple(font, text, (fs_factor, hs_factor), cs_hs, ws_hs)
            } else if wmode == 0 {
                // Type0/CID font, horizontal: unified iterator handles 1- or
                // 2-byte codes per ToUnicode codespace.
                buffer.append(text)?;
                let mut w_sum = 0.0f32;
                for (char_code, nbytes) in TextCharIter::new(text, Some(font)) {
                    let mut w = font.width_for_code(char_code, nbytes) * fs_factor * hs_factor;
                    w += cs_hs;
                    // Per ISO 32000-1:2008 §9.3.3: Tw applies only to the
                    // single-byte character code 32 — a 2-byte CID 32 inside
                    // an Identity-H/CJK font must not take Tw.
                    if nbytes == 1 && char_code == 32 {
                        w += ws_hs;
                    }
                    w_sum += w;
                    buffer.char_widths.push(w);
                }
                w_sum
            } else {
                // Type0/CID font, vertical (WMode 1): per-glyph displacement
                // is `w1y` (from /W2 or /DW2), in 1000ths-of-em.
                //
                // Per ISO 32000-1:2008 §9.4.4: `ty = (w1y * Tfs) + Tc + Tw`,
                // with no Th (Tz only stretches glyphs along the horizontal
                // axis per §9.3.4).
                buffer.append(text)?;
                let mut w_sum = 0.0f32;
                for (char_code, nbytes) in TextCharIter::new(text, Some(font)) {
                    let w1y = font.vertical_for_code(char_code, nbytes).w1y;
                    let mut w = w1y * fs_factor;
                    w += char_space;
                    // Per ISO 32000-1:2008 §9.3.3: Tw applies only to the
                    // single-byte character code 32.
                    if nbytes == 1 && char_code == 32 {
                        w += word_space;
                    }
                    w_sum += w;
                    buffer.char_widths.push(w);
                }
                w_sum
            }
        } else {
            // No font: decode as ASCII + use default widths
            buffer.append(text)?;
            let default_w = 500.0 * fs_factor * hs_factor + cs_hs;
            let space_w = default_w + ws_hs;
            let mut w_sum = 0.0f32;
            for &byte in text {
                let w = if byte == 0x20 { space_w } else { default_w };
                w_sum += w;
                buffer.char_widths.push(w);
            }
            w_sum
        };

        Self::place_word_space(buffer, pending, at, index);
        buffer.accumulated_width += total_width;
        buffer.note_letter_end((at, index), char_space);

        // Update text matrix position per ISO 32000-1:2008 §9.4.4. The
        // axis-swap (H vs V) is encapsulated in advance_text_matrix.
        self.state_stack
            .current_mut()
            .advance_text_matrix(total_width);

        Ok(())
    }

    /// Combined Unicode decode + width + position advance for a local buffer.
    /// Same as append_and_advance but works on an explicit buffer parameter
    /// instead of self.tj_span_buffer. Used by TJ array processing.
    fn append_advance_buffer(&mut self, buffer: &mut TjBuffer, text: &[u8]) -> Result<()> {
        let text = if text.len() > 32_767 {
            &text[..32_767]
        } else {
            text
        };

        self.check_substitution(text);
        let state = self.state_stack.current();
        let font_size = state.font_size;
        let horizontal_scaling = state.horizontal_scaling;
        let char_space = state.char_space;
        let word_space = state.word_space;
        let wmode = state.text_wmode;

        let font = state.font.as_deref();
        // font_matrix_a converts glyph-space widths to text-space units.
        // Standard fonts (Type1/TrueType): font_matrix_a = 0.001.
        // Type3 with identity FontMatrix: font_matrix_a = 1.0 (no /1000 division).
        // Assumes FontMatrix[1] = 0 (no glyph-axis rotation), which holds for all
        // standard fonts and virtually all Type3 fonts encountered in practice.
        let font_matrix_a = font.map(|f| f.letter_unit()).unwrap_or(0.001);
        let fs_factor = font_size * font_matrix_a;
        let hs_factor = horizontal_scaling / 100.0;
        let cs_hs = char_space * hs_factor;
        let ws_hs = word_space * hs_factor;

        buffer.drop_covered_blanks(0.0, true);
        buffer.close_move();
        let (pending, at, index) = (
            buffer.pending_space.take(),
            buffer.unicode.len(),
            buffer.char_widths.len(),
        );
        let total_width = if let Some(font) = font {
            if font.subtype != "Type0" {
                buffer.append_simple(font, text, (fs_factor, hs_factor), cs_hs, ws_hs)
            } else if wmode == 0 {
                buffer.append(text)?;
                // Width calculation: use TextCharIter so byte-width respects the
                // CMap codespace (1 or 2 bytes per character). Fixes CJK fonts
                // whose encoding name doesn't match the well-known Identity-H/EUC/…
                // keyword patterns but whose ToUnicode CMap declares a 2-byte
                // codespace range (§9.7.5).
                let mut w_sum = 0.0f32;
                for (cid, nbytes) in TextCharIter::new(text, Some(font)) {
                    let mut w = font.width_for_code(cid, nbytes) * fs_factor * hs_factor;
                    w += cs_hs;
                    if nbytes == 1 && cid == 32 {
                        w += ws_hs;
                    }
                    w_sum += w;
                    buffer.char_widths.push(w);
                }
                w_sum
            } else {
                // Type0/CID font, vertical mode: per-glyph displacement is
                // /W2 `w1y` (or /DW2 default), in 1000ths-of-em. The
                // vertical formula `ty = (w1y * Tfs) + Tc + Tw` (§9.4.4)
                // does NOT apply Th — Tz only scales glyphs horizontally
                // (§9.3.4).
                buffer.append(text)?;
                let mut w_sum = 0.0f32;
                for (cid, nbytes) in TextCharIter::new(text, Some(font)) {
                    let w1y = font.vertical_for_code(cid, nbytes).w1y;
                    let mut w = w1y * fs_factor;
                    w += char_space;
                    if nbytes == 1 && cid == 32 {
                        w += word_space;
                    }
                    w_sum += w;
                    buffer.char_widths.push(w);
                }
                w_sum
            }
        } else {
            buffer.append(text)?;
            let default_w = 500.0 * fs_factor * hs_factor + cs_hs;
            let space_w = default_w + ws_hs;
            let mut w_sum = 0.0f32;
            for &byte in text {
                let w = if byte == 0x20 { space_w } else { default_w };
                w_sum += w;
                buffer.char_widths.push(w);
            }
            w_sum
        };

        Self::place_word_space(buffer, pending, at, index);
        buffer.accumulated_width += total_width;
        buffer.note_letter_end((at, index), char_space);

        self.state_stack
            .current_mut()
            .advance_text_matrix(total_width);

        Ok(())
    }

    /// Whether a move ends right behind a text of the same line. Letters that
    /// touch are not parted, however the pen gets there.
    fn closes_up(&self, offset: f32) -> bool {
        let state = self.state_stack.current();
        if state.text_wmode != 0 {
            return false;
        }
        let along = -offset / 1000.0 * state.font_size * state.horizontal_scaling / 100.0;
        let on_page = |x: f32| {
            let pen = state.text_matrix.transform_point(x, 0.0);
            state.ctm.transform_point(pen.x, pen.y)
        };
        let (pen, em) = (on_page(along), on_page(along + state.font_size));
        let size = (em.x - pen.x).hypot(em.y - pen.y);
        let near = |a: f32, b: f32| (a - b).abs() < 0.1 * size;
        self.spans.iter().rev().take(16).any(|span| {
            let last = &span.bbox;
            near(last.y, pen.y) && near(last.x + last.width, pen.x) && !span.text.ends_with(' ')
        })
    }

    /// Insert a space character as a separate span.
    fn insert_space_as_span(&mut self) -> Result<()> {
        let mcid_scope = self.current_mcid_scope();
        let state = self.state_stack.current();
        let font_size = state.font_size;
        let text_matrix = state.text_matrix;
        let ctm = state.ctm;
        let combined = ctm.multiply(&text_matrix);
        let effective_font_size =
            font_size * (combined.d * combined.d + combined.b * combined.b).sqrt();
        let word_space = state.word_space;
        let horizontal_scaling = state.horizontal_scaling;
        let wmode = state.text_wmode;

        // Calculate space displacement along the active writing axis. In
        // horizontal mode this is the glyph width (250/1000 em ≈ quarter
        // em) plus Tw, scaled by Th. In vertical mode Tz does not apply
        // (§9.3.4) and we use the same magnitude as a writing-axis step
        // — the synthetic gap a TJ offset stands in for.
        //
        // NOTE: the displacement is expressed against the raw `Tf` size,
        // not the `Tm`-scaled effective size, so for print-era producers
        // that set `/F 1 Tf` with the size in `Tm` this span is narrower
        // in device space than a quarter em. That geometry is load-bearing
        // for the downstream column/line heuristics, which were tuned
        // against it — widening it reorders text on real documents — so
        // the lockstep fix below keeps a `char_widths` entry
        // consistent with this bbox rather than rescaling both.
        let space_advance = if wmode == 0 {
            (250.0 * font_size / 1000.0 + word_space) * horizontal_scaling / 100.0
        } else {
            250.0 * font_size / 1000.0 + word_space
        };

        // Apply CTM to get position in user space
        // Per PDF Spec ISO 32000-1:2008 Section 9.4.4
        let text_pos = text_matrix.transform_point(0.0, 0.0);
        let user_pos = ctm.transform_point(text_pos.x, text_pos.y);

        log::trace!(
            "Inserting space span from TJ offset (offset_semantic=true) at position ({:.2}, {:.2})",
            user_pos.x,
            user_pos.y
        );

        let font_name_space = state
            .font_name
            .clone()
            .unwrap_or_else(|| "Unknown".to_string());
        let is_italic_space = state
            .font
            .as_ref()
            .map(|font| font.is_italic())
            .unwrap_or(false);
        // Bbox geometry follows the writing axis: a horizontal gap is
        // wide and font-tall; a vertical gap is glyph-em-wide and tall
        // along the writing direction. Downstream layout heuristics
        // (column detection, line breaking) read width vs height to
        // decide orientation, so labeling the synthetic-space geometry
        // correctly keeps them honest.
        let (space_width, space_height) = if wmode == 0 {
            (space_advance, effective_font_size)
        } else {
            (effective_font_size, space_advance.abs())
        };
        let span = TextSpan {
            provenance: None,
            text: " ".to_string(),
            bbox: Rect {
                x: user_pos.x,
                y: user_pos.y,
                width: space_width,
                height: space_height,
            },
            font_name: font_name_space,
            font_size: effective_font_size,
            font_weight: FontWeight::Normal,
            color: Color::new(
                state.fill_color_rgb.0,
                state.fill_color_rgb.1,
                state.fill_color_rgb.2,
            ),
            mcid: self.current_mcid,
            mcid_scope: Some(mcid_scope),
            sequence: self.span_fonts.len(),
            split_boundary_before: false,
            offset_semantic: true,
            char_spacing: state.char_space, // Tc - captured from PDF content stream
            word_spacing: state.word_space, // Tw - captured from PDF content stream
            horizontal_scaling: state.horizontal_scaling, // Tz - captured from PDF content stream
            is_italic: is_italic_space,
            is_monospace: false,
            primary_detected: false,
            artifact_type: self.current_artifact_type(),
            // One synthetic space char ⇒ one width entry, so the span-merge
            // lockstep (`char_widths.len() == text.chars().count()`) holds
            // from birth regardless of merge order. The width is
            // the bbox extent along x, consistent with `to_chars` geometry.
            char_widths: vec![space_width],
            char_x_offsets: Vec::new(),
            heading_level: None,
            rotation_degrees: run_rotation(&glyph_matrix(state), &state.ctm),
            wmode: state.text_wmode,
            text_rise: if state.font_size > 0.0 {
                state.text_rise / state.font_size
            } else {
                0.0
            },
            rtl_draw_logical: false,
            rtl_keep_order: false,
            rtl_painted: None,
            rtl_place: None,
            rtl_glyphs: None,
            blank_before: None,
            mirrored: run_is_mirrored(&state.ctm.multiply(&glyph_matrix(state))),
            page_rotation_applied: 0,
            is_invisible: state.render_mode == 3,
        };
        log::trace!(
            "PUSH space span with offset_semantic={}",
            span.offset_semantic
        );

        self.push_span(span, state.font.clone());

        // Do NOT advance the text matrix here. The caller drives the
        // matrix forward by the *actual* TJ offset via
        // `advance_position_for_offset` immediately after; advancing
        // by `space_width` on top of that would double-count the gap
        // and capture the wrong `user_pos_x` when the next buffer is
        // created, producing spans whose bbox.x sits ~one synthetic
        // space-width to the right of the character actually drawn.

        Ok(())
    }

    /// Advance text position for a TJ offset value.
    ///
    /// Per ISO 32000-1:2008 §9.4.4 a number element in a TJ array shifts
    /// the position along the **active** writing axis:
    ///   horizontal: tx = -offset / 1000 * font_size * Th
    ///   vertical:   ty = -offset / 1000 * font_size     (NO Th)
    /// Th (Tz) is the horizontal glyph-stretching axis (§9.3.4) and does
    /// not apply in vertical mode. The matrix-side axis-swap lives in
    /// `advance_text_matrix`.
    fn advance_position_for_offset(&mut self, offset: f32) -> Result<()> {
        let state = self.state_stack.current();
        let font_size = state.font_size;
        let horizontal_scaling = state.horizontal_scaling;
        let wmode = state.text_wmode;

        let tx = if wmode == 0 {
            -offset / 1000.0 * font_size * horizontal_scaling / 100.0
        } else {
            -offset / 1000.0 * font_size
        };

        self.state_stack.current_mut().advance_text_matrix(tx);

        Ok(())
    }

    /// Fold a sub-threshold TJ offset into the active buffer's advance record
    /// so its `char_widths`/`accumulated_width` track the text-matrix position.
    ///
    /// The displacement is computed identically to `advance_position_for_offset`
    /// (text space, before the `user_h_scale` applied at flush) so it lands in
    /// the same units as the per-glyph advances pushed during string append.
    /// The offset conventionally belongs to the *preceding* glyph (it adjusts
    /// spacing after it), so it is added to the last recorded advance.
    ///
    /// Behind the `last` string of an array a move back places no glyph of the
    /// run. It takes back the spacing (`Tc`, `Tw`) that follows the last glyph,
    /// never the glyph's own width (9.4.3, 9.4.4): Ghostscript ends an array
    /// with the whole width of its last glyph, `[(s)-20(n)556]TJ`, and sets the
    /// next letter, of another font, by a matrix of its own right behind it. A
    /// glyph without a Unicode value (U+FFFD) is no letter: it is left out of
    /// the text later, and its place is then the gap between two words.
    fn fold_offset_into_buffer(&self, buffer: &mut TjBuffer, offset: f32, last: bool) {
        let blank = buffer.unicode.ends_with(' ');
        let alone = buffer.char_widths.len() == 1;
        let Some(width) = buffer.char_widths.last_mut() else {
            return;
        };
        if alone {
            buffer.first_width.get_or_insert(*width);
        }
        let state = self.state_stack.current();
        let mut adv = if state.text_wmode == 0 {
            -offset / 1000.0 * state.font_size * state.horizontal_scaling / 100.0
        } else {
            -offset / 1000.0 * state.font_size
        };
        if last && adv < 0.0 && state.text_wmode == 0 && !buffer.unicode.ends_with('\u{fffd}') {
            let word = if blank { state.word_space } else { 0.0 };
            let spacing = (state.char_space + word) * state.horizontal_scaling / 100.0;
            adv = adv.max(-spacing.max(0.0));
        }
        *width += adv;
        buffer.accumulated_width += adv;
    }

    /// Whether `(e, f)` continues `start`'s run along that run's writing axis.
    ///
    /// ISO 32000-1:2008 §9.4.4 places the writing direction along the matrix's
    /// `(a, b)` row, so the displacement resolves into a component along it
    /// (the advance) and one perpendicular (the line offset). For any `b = 0,
    /// a > 0` matrix the along test equals the caller's raw `e` test and the
    /// perpendicular test is implied by the raw `f` band (`hypot(c, d) >=
    /// |d|`, equal only when unskewed), so ANDing it in cannot change upright
    /// output.
    ///
    /// WMode 1 is exempt: vertical text advances along `(c, d)` instead, the
    /// branch [`GraphicsState::advance_text_matrix`] already makes, and reading
    /// its advance as a perpendicular offset splits a column glyph by glyph.
    /// The run's new accumulated width when `(e, f)` continues the run that
    /// started at `start`, or `None` when it ends the run.
    ///
    /// One frame-correct test in place of three raw-matrix ones. `e` and `f`
    /// are the text matrix's translation components, so comparing them
    /// directly assumes the run advances along `+x` and separates along `y` —
    /// true only for an upright matrix. Under a quarter turn the two axes are
    /// exchanged, and per ISO 32000-1:2008 §9.4.4 the glyph displacement lies
    /// along the text matrix's `(a, b)` row whichever way it points. Projecting
    /// the displacement onto that row and its perpendicular asks the same three
    /// questions in the run's own frame:
    ///
    /// * is the new origin on the run's line (perpendicular within tolerance),
    /// * does it lie forward along the run rather than behind it,
    /// * and is it close enough to the run's end to be the next glyph?
    ///
    /// The raw-matrix form got the right answer for upright text and, for a
    /// quarter turn, an accidental one: the perpendicular tolerance collapsed
    /// to its 0.5 pt floor, so consecutive glyphs of a rotated run each became
    /// their own span. Ten glyphs that batch into one span upright produced ten
    /// spans rotated.
    ///
    /// Vertical writing mode keeps the raw comparison. §9.7.4.3 gives it a
    /// different axis convention, which the `(a, b)` row does not describe.
    fn run_continuation_along(
        start: Matrix,
        wmode: u8,
        e: f32,
        f: f32,
        font_size: f32,
        accumulated: f32,
    ) -> Option<f32> {
        if wmode != 0 {
            let on_line = (f - start.f).abs() <= ((font_size * start.d).abs() * 0.5).max(0.5);
            return (on_line && e >= start.e).then_some(e - start.e);
        }
        // Unit vector along the writing direction. A degenerate (zero-scale)
        // matrix has no direction to speak of; fall back to +x so such runs
        // behave exactly as they did before this test existed.
        let axis = (start.a * start.a + start.b * start.b).sqrt();
        let (ux, uy) = if axis > 0.0 {
            (start.a / axis, start.b / axis)
        } else {
            (1.0, 0.0)
        };
        let (dx, dy) = (e - start.e, f - start.f);
        let along = ux * dx + uy * dy;
        let perp = -uy * dx + ux * dy;
        // Perpendicular scale; `hypot(c, d) >= |d|`, so an upright (`b == 0`)
        // run keeps at least the raw `f` band.
        let line_scale = (start.c * start.c + start.d * start.d).sqrt();
        let tolerance = ((font_size * line_scale).abs() * 0.5).max(0.5);
        if perp.abs() > tolerance || along < 0.0 {
            return None;
        }
        // The run is contiguous glyphs, so the new origin must not skip a
        // separating gap past the run's own advance. `max(3 x font size,
        // 30 pt)` is the column-gap threshold the line grouping already uses
        // to decide that two pieces of text belong to different columns; a
        // displacement that wide is the same judgement made one level earlier,
        // so the two agree by construction rather than by coincidence.
        let limit = ((font_size * 3.0).max(30.0) * axis.max(1e-6)).abs();
        (along - accumulated <= limit).then_some(along)
    }

    /// Strict intra-word continuation for rotated (`b != 0` or `a < 0`) `Tm`
    /// runs drawn glyph-by-glyph (e.g. LibreOffice Calc / Matplotlib / Cairo
    /// rotated chart axis titles).
    ///
    /// Requires the next glyph to sit strictly on the same baseline (never
    /// absorbing lowered subscripts drawn out of order), advance monotonically
    /// forward with an intra-word gap (`<= 0.22 * em`, never merging distinct
    /// words across a space), and never continue past trailing whitespace.
    /// Returns the new `accumulated_width` in text space.
    fn rotated_glyph_continuation(
        start: Matrix,
        wmode: u8,
        e: f32,
        f: f32,
        font_size: f32,
        accumulated: f32,
        trailing_space: bool,
    ) -> Option<f32> {
        if wmode != 0 || trailing_space || font_size <= 0.0 {
            return None;
        }
        let axis = start.a.hypot(start.b);
        if axis <= 1e-6 {
            return None;
        }
        let (ux, uy) = (start.a / axis, start.b / axis);
        let (dx, dy) = (e - start.e, f - start.f);
        let along = (ux * dx + uy * dy) / axis;
        let perp = -uy * dx + ux * dy;
        let line_scale = start.c.hypot(start.d);
        let perp_tol = (0.05 * font_size * line_scale).max(0.5);
        if perp.abs() > perp_tol || along <= 0.0 {
            return None;
        }
        let gap = along - accumulated;
        (gap >= -0.25 * font_size && gap <= 0.22 * font_size).then_some(along)
    }

    /// Strict intra-word continuation for same-baseline `tx 0 Td` moves used by
    /// glyph-by-glyph producers (ArcGIS, Illustrator, Cairo) that position each
    /// character with `Td` under `/F 1 Tf` + scaled `Tm` (upright, tilted, or
    /// quarter-turned). Keeps kerning/glyph-advance steps (`[-0.25..+0.14] em`)
    /// inside one span while flushing on word-space moves (`>= 0.19 em`).
    fn td_intra_word_continuation(
        start: Matrix,
        e: f32,
        f: f32,
        font_size: f32,
        accumulated: f32,
    ) -> Option<f32> {
        if font_size <= 0.0 {
            return None;
        }
        let axis = start.a.hypot(start.b);
        if axis <= 1e-6 {
            return None;
        }
        let (ux, uy) = (start.a / axis, start.b / axis);
        let (dx, dy) = (e - start.e, f - start.f);
        let along = (ux * dx + uy * dy) / axis;
        let perp = -uy * dx + ux * dy;
        let line_scale = start.c.hypot(start.d);
        let perp_tol = (0.05 * font_size * line_scale).max(0.5);
        if !along.is_finite() || perp.abs() > perp_tol || along <= 0.0 {
            return None;
        }
        let gap = along - accumulated;
        (gap >= -0.25 * font_size && gap <= 0.14 * font_size).then_some(along)
    }

    /// Note a word space where a `Tm` that continues the run at `along` (text
    /// space) moves the pen on by as much as one.
    ///
    /// Scanners, OCR programs and report writers place each word with a text
    /// matrix of its own and draw no space glyph (ISO 32000-1, 9.4.2): the
    /// move is the only space the page has. A gap that `Td` or a `TJ` offset
    /// leaves reaches [`should_insert_space`] between two runs, which takes
    /// `WORD_MARGIN` of the font's own space for a word space; here the run
    /// goes on, so the same gap becomes a space inside it, before the next
    /// string shown. The run stays one run, as the layout has always seen it.
    /// No space follows a whitespace, a replacement text, a right-to-left
    /// letter (its places are kept in `origins` for reordering), a letter of
    /// a script written without spaces between its words or an opening
    /// bracket, and none is noted in vertical writing, whose run advances
    /// along another axis. Text written with spaces sets none inside its
    /// brackets, so a gap there holds what another face paints into it.
    fn note_word_space(buffer: &mut TjBuffer, along: f32) {
        if buffer.wmode != 0 {
            return;
        }
        // `along` lies in the space the text matrix maps into and the widths
        // in text space (ISO 32000-1, 9.4.4): a matrix that scales text by 12,
        // or by 1/400 as a scanner's text layer does, parts the two units.
        let start = buffer.start_matrix;
        let axis = (start.a * start.a + start.b * start.b).sqrt();
        let pen = if axis > 0.0 { along / axis } else { along };
        // From the end of the last glyph, before any move already noted.
        let gap = pen - (buffer.accumulated_width + buffer.pen_offset - buffer.moved);
        (buffer.pending_space, buffer.moved) = (None, gap);
        // The caller sets the width to `along`, as it always has.
        buffer.pen_offset = pen - along;
        let space = buffer
            .cached_font
            .as_ref()
            .map_or(250.0, |font| font.get_space_glyph_width());
        // The merger's word space, at the size the page shows the font, in
        // the text space of the run's widths.
        let word = WORD_MARGIN * space / 1000.0 * buffer.effective_font_size / buffer.user_h_scale;
        let spaced = buffer.unicode.chars().next_back().is_some_and(|c| {
            !c.is_whitespace()
                && !matches!(c, '(' | '[' | '{')
                && !crate::text::rtl_detector::is_rtl_text(c as u32)
                && !written_without_spaces(c)
        }) && Self::spaced_letter(buffer.unicode.chars().rev());
        if spaced && !buffer.replacement && word.is_finite() && word > 0.0 && gap >= word {
            buffer.pending_space = Some(gap);
        }
    }

    /// Whether the nearest letter or digit of `chars` uses spaces between its
    /// words: marks, signs and invisible characters beside a letter of a
    /// script written without spaces belong to it.
    fn spaced_letter(mut chars: impl Iterator<Item = char>) -> bool {
        chars
            .find(|c| c.is_alphanumeric() || c.is_whitespace())
            .is_none_or(|c| {
                c.is_whitespace()
                    || !(written_without_spaces(c)
                        || crate::text::rtl_detector::is_rtl_text(c as u32))
            })
    }

    /// Write the space noted before the string just shown, which begins at
    /// byte `at` of the text and at `index` of the widths, unless that string
    /// begins with whitespace, a closing bracket or a letter of a script
    /// written without spaces, or its first letter is one: a word space parts
    /// two letters that both use spaces. The space takes the gap as its width, so the widths again add
    /// up to the run's advance, and the places kept in bytes move on with the
    /// text.
    fn place_word_space(buffer: &mut TjBuffer, gap: Option<f32>, at: usize, index: usize) {
        let Some(gap) = gap else {
            return;
        };
        let Some(next) = buffer.unicode.get(at..).and_then(|s| s.chars().next()) else {
            return;
        };
        if next.is_whitespace()
            || matches!(next, ')' | ']' | '}')
            || written_without_spaces(next)
            || crate::text::rtl_detector::is_rtl_text(next as u32)
            || !Self::spaced_letter(buffer.unicode[at..].chars())
            || index > buffer.char_widths.len()
        {
            return;
        }
        buffer.unicode.insert(at, ' ');
        buffer.char_widths.insert(index, gap);
        for range in &mut buffer.clusters {
            if range.start >= at {
                range.start += 1;
            }
            if range.end > at {
                range.end += 1;
            }
        }
        for (place, _) in &mut buffer.origins {
            if *place >= at {
                *place += 1;
            }
        }
    }

    /// Modified by DocTwill: end the run where `text` begins with the letter
    /// that stands under the pen. The same letter at its own place is no next
    /// letter: the text is painted again.
    fn end_run_painted_again(&mut self, text: &[u8]) -> Result<()> {
        let Some(buffer) = self.tj_span_buffer.as_mut() else {
            return Ok(());
        };
        let Some((letter, width)) = buffer.under_pen.take() else {
            return Ok(());
        };
        let font = self.state_stack.current().font.as_deref();
        let first = font.and_then(|font| {
            let (code, _) = TextCharIter::new(text, Some(font)).next()?;
            font.char_to_unicode(code as u32)
        });
        if first.is_some_and(|first| first.starts_with(letter)) {
            // The step back does not belong to the run that ends here.
            buffer.accumulated_width = width;
            (buffer.pen_offset, buffer.pending_space, buffer.moved) = (0.0, None, 0.0);
            self.flush_tj_span_buffer()?;
            self.painted_again.push(self.span_fonts.len());
        }
        Ok(())
    }

    /// Flush accumulated Tj span buffer into a single TextSpan.
    ///
    /// This is similar to flush_tj_buffer but works with the tj_span_buffer field
    /// which accumulates consecutive Tj operators.
    fn flush_tj_span_buffer(&mut self) -> Result<()> {
        if let Some(mut buffer) = self.tj_span_buffer.take() {
            if buffer.deferred_rtl_tj {
                if !buffer.is_empty() {
                    Self::restore_trailing_negative_tc(&mut buffer);
                    self.flush_tj_buffer(buffer)?;
                }
                return Ok(());
            }
            if !buffer.is_empty() {
                Self::restore_trailing_negative_tc(&mut buffer);
                buffer.turn_left();
                // Use accumulated width from advance_position_for_string calls
                // Convert from text space to user space using pre-computed horizontal scale
                let total_width = buffer.text_width() * buffer.user_h_scale;
                let after = buffer.spacing_after();

                // Use pre-computed values from buffer creation (avoids
                // matrix multiply + sqrt + HashMap lookup per flush)
                let effective_font_size = buffer.effective_font_size;
                let font_weight = buffer.font_weight;
                let is_italic_buf = buffer.is_italic;

                // Move owned strings out of buffer (avoids clone)
                let mut font_name_buf = buffer
                    .font_name
                    .take()
                    .unwrap_or_else(|| "Unknown".to_string());

                // An inline /ActualText ligature can occupy its own font
                // subset. If the pen has advanced along this text line
                // (§9.4.4), let the usual run merger see the common face.
                // Independently positioned labels start at their own line
                // matrix and must keep their own layout. Do this only after
                // the glyph has advanced by its own subset's metrics.
                if buffer.char_widths.is_empty()
                    && buffer.wmode == 0
                    && buffer.rotation_degrees == 0.0
                    && buffer.start_matrix != self.state_stack.current().text_line_matrix
                    && starts_with_agl_ligature(&buffer.unicode)
                {
                    if let Some(prev) = self.spans.last().filter(|prev| {
                        prev.font_name != font_name_buf
                            && prev.bbox.y == buffer.user_pos_y
                            && prev.font_size == effective_font_size
                            && prev.font_weight == font_weight
                            && prev.is_italic == is_italic_buf
                            && prev.wmode == buffer.wmode
                            && prev.rotation_degrees == buffer.rotation_degrees
                            && prev.mcid == buffer.mcid
                            && prev.mcid_scope == Some(self.current_mcid_scope())
                            && self.span_fonts[prev.sequence]
                                .as_ref()
                                .zip(buffer.cached_font.as_ref())
                                .is_some_and(|(left, right)| {
                                    left.base_font != right.base_font
                                        && Self::strip_subset(&left.base_font)
                                            == Self::strip_subset(&right.base_font)
                                })
                    }) {
                        // The merger compares the fonts themselves, so the
                        // ligature takes the font of its line with the name.
                        font_name_buf.clone_from(&prev.font_name);
                        buffer.cached_font = self.span_fonts[prev.sequence].clone();
                    }
                }

                let seq = self.span_fonts.len();
                let in_reversed_chars = self.inside().reversed_chars;
                let (text, rtl_draw_logical, still_visual) = buffer.take_text(
                    &mut self.arabic_runs,
                    &mut self.arabic_proofs,
                    seq,
                    in_reversed_chars,
                );
                if still_visual {
                    self.reversed_chars_runs.insert(seq);
                }
                let span = TextSpan {
                    provenance: None,
                    text,
                    bbox: Rect {
                        x: buffer.user_pos_x,
                        y: buffer.user_pos_y,
                        width: total_width,
                        height: effective_font_size,
                    },
                    font_name: font_name_buf,
                    font_size: effective_font_size,
                    font_weight,
                    color: Color::new(
                        buffer.fill_color_rgb.0,
                        buffer.fill_color_rgb.1,
                        buffer.fill_color_rgb.2,
                    ),
                    mcid: buffer.mcid,
                    mcid_scope: Some(self.current_mcid_scope()),
                    sequence: self.span_fonts.len(),
                    split_boundary_before: false,
                    offset_semantic: false,
                    char_spacing: 0.0, // Tc - per ISO 32000-1:2008 Section 9.3.1
                    word_spacing: 0.0, // Tw - per ISO 32000-1:2008 Section 9.3.1
                    horizontal_scaling: buffer.horizontal_scaling, // Tz - per ISO 32000-1:2008 Section 9.3.1
                    is_italic: is_italic_buf,
                    is_monospace: buffer.is_monospace,
                    primary_detected: false,
                    artifact_type: self.current_artifact_type(),
                    char_widths: {
                        let mut cw = std::mem::take(&mut buffer.char_widths);
                        let h = buffer.user_h_scale;
                        for w in &mut cw {
                            *w *= h;
                        }
                        cw
                    },
                    char_x_offsets: Vec::new(),
                    heading_level: None,
                    rotation_degrees: buffer.rotation_degrees,
                    wmode: buffer.wmode,
                    text_rise: buffer.text_rise,
                    rtl_draw_logical,
                    rtl_keep_order: buffer.keep_order,
                    rtl_painted: buffer.unturned.take(),
                    rtl_place: None,
                    rtl_glyphs: None,
                    blank_before: None,
                    mirrored: buffer.mirrored,
                    page_rotation_applied: 0,
                    is_invisible: buffer.is_invisible,
                };
                log::trace!(
                    "FLUSH_TJ_SPAN_BUFFER creating span: text='{}', offset_semantic={} (space-only spans marked as offset_semantic)",
                    if span.text.chars().all(|c| c.is_whitespace()) {
                        "<space-only>"
                    } else {
                        crate::utils::safe_prefix(&span.text, 20)
                    },
                    span.offset_semantic
                );

                self.push_span(span, buffer.cached_font);
                self.keep_spacing(seq, after);
                self.keep_unnamed(seq, buffer.unnamed);
            }
        }
        Ok(())
    }

    fn show_text(&mut self, text: &[u8]) -> Result<()> {
        // PDF spec Section 7.3.4.2: implementation limit of 32,767 bytes per string.
        let text = if text.len() > 32_767 {
            log::warn!(
                "String exceeds PDF spec limit: {} bytes (max 32,767), truncating",
                text.len()
            );
            &text[..32_767]
        } else {
            text
        };

        // Get current state values
        let state = self.state_stack.current();
        let font_size = state.font_size;
        let horizontal_scaling = state.horizontal_scaling;
        let char_space = state.char_space;
        let word_space = state.word_space;
        let ctm = state.ctm;
        let wmode = state.text_wmode;

        // Advancing the matrix mutates the state inside the glyph loop.
        let selected = state.font.clone();
        let font = selected.as_deref();

        for (char_code, nbytes) in TextCharIter::new(text, font) {
            // Get current text matrix (may be updated by previous characters in this string)
            let state = self.state_stack.current();
            let text_matrix = state.text_matrix;

            // Get Unicode string using font mapping
            let known = font.and_then(|font| font.glyph_text(char_code as u32, nbytes));
            let mut ascii = [0; 4];
            let unicode_string: &str = match (&known, font) {
                (Some(text), _) => text,
                // Only a CID or a declared replacement character is a
                // blank glyph for layout. An unassigned simple-font byte
                // still advances but supplies no additional position.
                (None, Some(font)) if font.subtype == "Type0" => "\u{fffd}",
                (None, Some(_)) => "",
                (None, None) if char_code < 256 && (char_code as u8).is_ascii() => {
                    (char_code as u8 as char).encode_utf8(&mut ascii)
                }
                (None, None) => "?",
            };

            // Calculate character position in user space
            let text_pos = text_matrix.transform_point(0.0, 0.0);
            let pos = ctm.transform_point(text_pos.x, text_pos.y);

            // Calculate effective font size
            let combined_char = ctm.multiply(&text_matrix);
            let effective_font_size = font_size
                * (combined_char.d * combined_char.d + combined_char.b * combined_char.b).sqrt();

            // Calculate character dimensions using accurate glyph width
            let glyph_width_font_units = if let Some(font) = font {
                font.width_for_code(char_code, nbytes)
            } else {
                500.0 // Default 0.5em
            };

            // font_matrix_a converts glyph-space widths to text-space units.
            // Standard fonts (Type1/TrueType): font_matrix_a = 0.001.
            // Type3 with identity FontMatrix: font_matrix_a = 1.0 (no /1000 division).
            // Assumes FontMatrix[1] = 0 (no glyph-axis rotation), which holds for all
            // standard fonts and virtually all Type3 fonts encountered in practice.
            let font_matrix_a = font.map(|f| f.letter_unit()).unwrap_or(0.001);
            let fs_factor = font_size * font_matrix_a;
            let hs_factor = horizontal_scaling / 100.0;
            let glyph_width_user_space = glyph_width_font_units * fs_factor * hs_factor;

            // Advance along the active writing axis per ISO 32000-1 §9.4.4:
            //   horizontal: tx = (w0 * Tfs + Tc + Tw) * Th
            //   vertical:   ty = w1y * Tfs + Tc + Tw    (NO Th — Tz is a
            //               glyph-stretching factor on the X axis only;
            //               see §9.3.4).
            // Word spacing applies only to the SINGLE-BYTE code 32
            // (ISO 32000-1 §9.3.3), never to a multi-byte code whose value
            // happens to be 32.
            let ws_applies = char_code == 32 && nbytes == 1;
            let tx = if wmode == 0 {
                glyph_width_user_space
                    + char_space * hs_factor
                    + if ws_applies {
                        word_space * hs_factor
                    } else {
                        0.0
                    }
            } else {
                let w1y = font
                    .map(|f| f.get_vertical_metrics(char_code).w1y)
                    .unwrap_or(crate::fonts::VerticalMetrics::SPEC_DEFAULT.w1y);
                w1y * fs_factor + char_space + if ws_applies { word_space } else { 0.0 }
            };
            if ws_applies
                && wmode == 0
                && unicode_string == " "
                && is_collapsed_tw_space(
                    word_space * hs_factor,
                    glyph_width_user_space,
                    tx,
                    font_size * hs_factor.abs(),
                )
            {
                self.state_stack.current_mut().advance_text_matrix(tx);
                continue;
            }

            // For TextChar, we use the device-space width
            let glyph_width_device_space = glyph_width_user_space * combined_char.a.abs();
            let height_device_space = effective_font_size;
            let rotation_degrees = combined_char.b.atan2(combined_char.a).to_degrees();

            // Process each character in the expanded string (ligatures)
            let mut char_count = unicode_string.chars().count();
            // Guard against malformed fonts
            if char_count > 8 {
                char_count = 1;
            }
            let char_width_device = if char_count > 0 {
                glyph_width_device_space / char_count as f32
            } else {
                glyph_width_device_space
            };
            for (char_index, unicode_char) in unicode_string.chars().take(char_count).enumerate() {
                let should_skip = unicode_char == '\0'
                    || (unicode_char.is_control()
                        && unicode_char != '\t'
                        && unicode_char != '\n'
                        && unicode_char != '\r');

                if !should_skip {
                    let x_offset_device = char_index as f32 * char_width_device;

                    let char_origin_x = pos.x + x_offset_device;
                    let char_origin_y = pos.y;

                    let text_char = TextChar {
                        char: unicode_char,
                        bbox: Rect::new(
                            char_origin_x,
                            char_origin_y,
                            char_width_device,
                            height_device_space,
                        ),
                        font_size: effective_font_size,
                        origin_x: char_origin_x,
                        origin_y: char_origin_y,
                        rotation_degrees,
                        advance_width: char_width_device,
                    };

                    if self.can_emit(text_char.bbox) {
                        if self.extract_spans && self.chars.len() >= self.glyph_limit {
                            self.discard_glyphs();
                            return Ok(());
                        }
                        self.chars.push(text_char);
                    }
                }
            }

            // Update text matrix per ISO 32000-1:2008 §9.4.4. The axis swap
            // (x for WMode 0, y for WMode 1) is encapsulated in
            // advance_text_matrix so this site does not branch.
            self.state_stack.current_mut().advance_text_matrix(tx);
        }

        Ok(())
    }

    /// Get the number of extracted characters.
    pub fn char_count(&self) -> usize {
        self.chars.len()
    }

    /// Clear all extracted characters.
    pub fn clear(&mut self) {
        self.chars.clear();
    }
}

impl<'doc> Default for TextExtractor<'doc> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod combined_tests {
    use super::*;

    #[test]
    fn standard_advances_without_widths_preserve_kerned_words() {
        for (font, advance) in [
            ("Times-Roman", 2167),
            ("Helvetica", 2279),
            ("Courier", 2400),
        ] {
            for size in [6., 12., 24.] {
                let x = 40. + advance as f32 * size / 1000. - 0.05;
                let text = format!("BT /F {size} Tf 40 700 Td (Book) Tj ET BT /F {size} Tf {x} 700 Td (keeper) Tj ET");
                let pdf = crate::document::tree_tests::from_objects(&[
                    "<</Type/Catalog/Pages 2 0 R>>".into(),
                    "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
                    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>".into(),
                    format!("<</Length {}>>\nstream\n{text}\nendstream", text.len()),
                    format!("<</Type/Font/Subtype/Type1/BaseFont/{font}/Encoding/WinAnsiEncoding>>"),
                ]);
                let spans = pdf.extract_spans(0).unwrap();
                assert_eq!(
                    spans.iter().map(|s| s.text.as_str()).collect::<String>(),
                    "Bookkeeper",
                    "{font} {size}"
                );
            }
        }
    }

    #[test]
    fn negative_tracking_cancels_a_move_inside_a_word() {
        for (size, spacing) in [(8, -1), (16, -2), (32, -4)] {
            for (array, want) in [
                ("[(A short sto) -130 (ry)]", "A short story"),
                ("[(A short) -450 (story)]", "A short story"),
                ("[(short) -130 (story)]", "short story"),
                // Letter by letter, but for two that need no move.
                ("[(1) -130 (23) -130 (4) -130 (5)]", "12345"),
                ("[(1) -130 (23) -450 (4) -130 (5)]", "123 45"),
            ] {
                let stream = format!("BT /F {size} Tf {spacing} Tc 85 Tz 20 500 Td {array} TJ ET");
                let mut extractor = TextExtractor::new();
                extractor.collect_glyphs(65536);
                let spans = extractor.extract_text_spans(stream.as_bytes()).unwrap();
                let chars = extractor.take_glyphs().unwrap();
                assert_eq!(
                    chars.iter().map(|c| c.char).collect::<String>(),
                    want,
                    "{stream}"
                );
                assert_eq!(
                    spans.iter().map(|s| s.text.as_str()).collect::<String>(),
                    want,
                    "{stream}"
                );
            }
        }
    }

    #[test]
    fn mixed_text_operators_advance_in_show_order() {
        let pdf = |ops: &str| {
            let text = format!("BT /F 12 Tf 40 700 Td {ops} ET");
            crate::document::tree_tests::from_objects(&[
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>".into(),
                format!("<</Length {}>>\nstream\n{text}\nendstream",text.len()),
                "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".into(),
            ])
        };
        for ops in [
            "(Morning ) Tj [(at the )] TJ (harbour) Tj",
            "(Morn) Tj [(ing ) (at )] TJ [(the )] TJ (har) Tj (bour) Tj",
            "(Morn) Tj [(ing )] TJ (at ) Tj [(the )] TJ (harbour) Tj",
            "(Morning ) Tj [] TJ (at the harbour) Tj",
            "(Morning ) Tj 0.03 Tc [(at) 6 ( the )] TJ 0 Tc (harbour) Tj",
            "(Morning ) Tj [(at the )] TJ 1 0 0 1 40 655 Tm (harbour) Tj",
            "(Morn) Tj 1 0 0 1 67.336 700 Tm [(i) (ng )] TJ 1 0 0 1 86.68 700 Tm (at the ) Tj \
             1 0 0 1 120.04 700 Tm [(har) (bour)] TJ",
            "(Morn) Tj 1 0 0 rg [(ing )] TJ 0 g 1 0 0 1 86.68 700 Tm (at the harbour) Tj",
        ] {
            let page = pdf(ops);
            let mut spans = page.extract_spans(0).unwrap();
            let chars = page.extract_chars(0).unwrap();
            let drawn = chars.iter().map(|c| c.char).collect::<String>();
            let shown = spans.iter().map(|s| s.text.as_str()).collect::<String>();
            assert_eq!(drawn, "Morning at the harbour", "{ops}");
            assert_eq!(shown, drawn, "{ops}");
            spans.sort_by_key(|span| span.sequence);
            let painted = spans.iter().map(|s| s.text.as_str()).collect::<String>();
            assert_eq!(painted, drawn, "in the order of painting: {ops}");
        }
    }

    #[test]
    fn only_overlaid_blanks_leave_a_tagged_word_intact() {
        let blank = |x: u32, marker: &str| {
            format!("/Artifact <</Type /Layout>> BDC BT /F 10 Tf {x} 700 Td ({marker}) Tj ET EMC ")
        };
        let read = |before: &str, between: &str, next: u32| {
            let stream = format!(
                "{before}/P <</MCID 2>> BDC BT /F 10 Tf 40 700 Td (Rain) Tj ET EMC \
                 {between}/P <</MCID {next}>> BDC BT /F 10 Tf 60 700 Td (bow) Tj ET EMC"
            );
            TextExtractor::new()
                .extract_text_spans(stream.as_bytes())
                .unwrap()
        };
        let spans = read(&blank(48, " "), "", 2);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "Rainbow");
        assert_eq!(spans[0].mcid, Some(2));
        assert_eq!(spans[0].char_widths.len(), 7);
        for separate in [
            read(&blank(48, " "), "", 3),
            read(&blank(58, " "), "", 2),
            read(&blank(48, "x"), "", 2),
            read("", &blank(48, " "), 2),
        ] {
            assert!(separate.iter().all(|s| s.text != "Rainbow"));
        }
    }

    #[test]
    fn large_equal_size_rows_leave_room_for_raised_and_lowered_letters() {
        let mut reader = TextExtractor::new();
        let run = |x, y, size| TextSpan {
            text: "a".into(),
            font_size: size,
            bbox: Rect::new(x, y, 6., 10.),
            ..TextSpan::default()
        };
        reader.spans = (0..1024).map(|i| run(i as f32 * 12., 20., 12.)).collect();
        reader.spans.push(run(6., 16., 8.));
        reader.spans.push(run(30., 23., 8.));
        reader.spans.push(run(54., 23., 12.));
        reader.snap_superscript_baselines();
        assert_eq!(reader.spans[1024].bbox.y, 20.);
        assert_eq!(reader.spans[1025].bbox.y, 20.);
        assert_eq!(reader.spans[1026].bbox.y, 23.);
    }

    fn glyph_run(x: f32, y: f32, width: f32, size: f32, text: &str) -> TextSpan {
        TextSpan {
            text: text.into(),
            font_size: size,
            bbox: Rect::new(x, y, width, size),
            ..TextSpan::default()
        }
    }

    fn snapped_runs(spans: Vec<TextSpan>) -> Vec<(f32, f32, String)> {
        let mut reader = TextExtractor::new();
        reader.spans = spans;
        reader.snap_superscript_baselines();
        let runs = reader.spans.into_iter();
        runs.map(|s| (s.bbox.x, s.bbox.y, s.text)).collect()
    }

    fn snapped(spans: Vec<TextSpan>) -> Vec<f32> {
        snapped_runs(spans).iter().map(|run| run.1).collect()
    }

    #[test]
    fn a_raised_line_goes_on_behind_its_index() {
        // The formula of a line of text, set higher than the line.
        let mut runs = vec![
            glyph_run(100., 200., 100., 10., "the angle, if "),
            glyph_run(201., 204., 3.8, 7.6, "0"),
            glyph_run(207., 204., 4.4, 7.6, "<"),
            glyph_run(214., 204., 5.3, 7.6, "θ"),
            glyph_run(219.5, 202., 1.7, 4.5, "i"),
            glyph_run(225., 204., 4.4, 7.6, "≤"),
            glyph_run(232.7, 204., 7.6, 7.6, "75"),
            glyph_run(243., 200., 30., 10., ", then"),
        ];
        assert_eq!(snapped(runs.clone()), [200.; 8]);
        // A lowered line stays as it is: its accents belong to other letters.
        let lowered = vec![
            glyph_run(200., 200., 5., 10., "c"),
            glyph_run(205., 198., 2.5, 7., "i"),
            glyph_run(207.5, 196.8, 5., 5., "αβ"),
            glyph_run(212.8, 198., 6., 7., ",σ"),
        ];
        assert_eq!(snapped(lowered), [200., 200., 200., 198.]);
        // Running text on the height of a formula is no part of it.
        runs[5] = glyph_run(225., 204., 90., 7.6, "words that go on for long");
        assert_eq!(snapped(runs)[5], 204.);
    }

    #[test]
    fn bases_found_by_size_and_place_are_the_bases_a_scan_by_height_finds() {
        // One run far away whose place is not a number makes the extractor
        // scan the bases by height. Without it, the bases are found by size
        // class and place. Both must put every run on the same line.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        let sizes = [
            0.004f32, 4.5, 6., 7.5, 8., 9., 10., 12., 14., 16., 18., 24., 300.,
        ];
        let texts = ["a", "b", "2", "17", "x", "ab", " ", "iv", "n)", "45"];
        let mut moved = 0;
        for page in 0..60 {
            let mut runs = Vec::new();
            let mut y = 700.;
            for _ in 0..25 {
                y -= [2., 3.5, 6., 7., 9., 12.][next(6)];
                let size = sizes[next(sizes.len())];
                let mut x = 30. + next(40) as f32;
                for _ in 0..3 + next(30) {
                    let width = size * (0.2 + next(9) as f32 / 10.);
                    runs.push(glyph_run(x, y, width, size, texts[next(texts.len())]));
                    if next(3) == 0 {
                        // A script beside the run: raised or lowered, by a
                        // share of its em, touching its end or not quite.
                        let small = sizes[next(sizes.len())];
                        let shift = [-0.5, -0.45, -0.3, -0.06, 0., 0.2, 0.35, 0.5][next(8)] * size;
                        let gap = [0., 0., 0.01, -0.2, 0.5][next(5)] * size;
                        let text = texts[next(texts.len())];
                        runs.push(glyph_run(
                            x + width + gap,
                            y + shift,
                            small * 0.5,
                            small,
                            text,
                        ));
                    }
                    x += width + [0., 0., 0.5, 3.][next(4)];
                }
            }
            // A run halfway between two bases, left of all the others: the
            // lower base wins, also when the search meets the upper one first.
            runs.push(glyph_run(-500., 104., 40., 12., "Upper"));
            runs.push(glyph_run(-2000., 104., 400., 12., "words"));
            runs.push(glyph_run(-500., 100., 40., 12., "Base"));
            runs.push(glyph_run(-460., 102., 4., 8., "2"));
            let found = snapped_runs(runs.clone());
            let mut scanned = runs.clone();
            scanned.push(glyph_run(f32::NAN, -1e6, 0., 1., "z"));
            let scanned = snapped_runs(scanned);
            assert_eq!(found[..], scanned[..found.len()], "page {page}");
            assert_eq!(found[found.len() - 1], (-460., 100., "2".to_string()));
            // What stands where it was drawn has not moved.
            let place = |x: f32, y: f32| (x.to_bits(), y.to_bits());
            let still: HashSet<_> = found.iter().map(|r| place(r.0, r.1)).collect();
            moved += runs
                .iter()
                .filter(|r| !still.contains(&place(r.bbox.x, r.bbox.y)))
                .count();
        }
        assert!(moved > 300, "{moved}");
    }

    #[test]
    fn a_font_after_another_is_asked_for_by_its_own_name() {
        let mut last = LastFont::default();
        let names = [
            "",
            "Courier",
            "ABCDEF+CMTT10",
            "Times",
            "Times",
            "Menlo-Bold",
            "",
            "Courier",
        ];
        for name in names {
            assert_eq!(last.is_monospace(name), is_monospace_font(name), "{name}");
        }
    }

    /// The runs that are not drawn twice, found by comparing each with all that were kept before it.
    fn runs_drawn_once(runs: Vec<TextSpan>) -> Vec<TextSpan> {
        let bar = |run: &TextSpan| {
            let width = run.bbox.width / run.text.chars().count().max(1) as f32;
            (width.max(0.1) * TextExtractor::DEDUP_OVERLAP_RATIO)
                .min(TextExtractor::DEDUP_OVERLAP_CAP_PT)
        };
        let cell = |b: &Rect| {
            [b.x + b.width * 0.5, b.y + b.height * 0.5].map(|at| (at / 16.0).floor() as i32)
        };
        let mut kept: Vec<TextSpan> = Vec::new();
        for run in runs {
            let copy = |other: &TextSpan| {
                let (a, b) = (&run.bbox, &other.bbox);
                let [x, y] = [cell(a), cell(b)];
                let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
                let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
                let both = width * height;
                let same = run.text.trim().eq_ignore_ascii_case(other.text.trim());
                same && run.text.trim().chars().count() >= 2
                    && x.iter().zip(y).all(|(x, y)| x.abs_diff(y) <= 1)
                    && width > 0.0
                    && height > 0.0
                    && both / (a.width * a.height + b.width * b.height - both) >= 0.7
            };
            if !kept.iter().any(copy) {
                kept.push(run);
            }
        }
        let mut once: Vec<TextSpan> = Vec::new();
        for run in kept {
            let near = |other: &TextSpan, bar: f32| (run.bbox.x - other.bbox.x).abs() < bar;
            let row = |run: &TextSpan| run.bbox.y.round() as i32;
            let beside = |other: &&TextSpan| {
                other.text == run.text && row(other) == row(&run) && near(other, bar(&run))
            };
            let wide = if run.text.len() >= 5 { 5.0 } else { bar(&run) };
            let mut same = once.iter().filter(|other| other.text == run.text).take(32);
            let over = |other: &TextSpan| (run.bbox.y - other.bbox.y).abs() < 2.0;
            if once.last().filter(beside).is_none()
                && !same.any(|other| over(other) && near(other, wide))
            {
                once.push(run);
            }
        }
        once
    }

    #[test]
    fn runs_drawn_twice_are_found_however_often_a_text_comes() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        let (mut dropped, mut many) = (0, 0);
        for page in 0..300 {
            let texts = ["l", "ll", "Word", "WORD", "word ", "Table", "é", "éa"];
            let texts = &texts[..1 + next(texts.len())];
            let wide = 1 + next(12);
            let mut runs = Vec::new();
            for _ in 0..next(250) {
                let text = texts[next(texts.len())];
                let shift = [0., 0., 0.4, 1., 1.6, 3., 5.][next(7)];
                let (x, y) = (next(wide) as f32 * 15. + shift, next(12) as f32 * 11.);
                let width = [2.5, 14., 40.][next(3)];
                runs.push(glyph_run(x, y + shift / 2., width, 10., text));
            }
            let mut extractor = TextExtractor::new();
            extractor.spans = runs.clone();
            extractor.deduplicate_overlapping_spans(&[]);
            let found: Vec<_> = (extractor.spans.iter())
                .map(|run| (&run.text, run.bbox))
                .collect();
            let expected = runs_drawn_once(runs.clone());
            let expected: Vec<_> = expected.iter().map(|run| (&run.text, run.bbox)).collect();
            assert_eq!(found, expected, "page {page}");
            dropped += runs.len() - found.len();
            many += usize::from(found.len() > texts.len() * Copies::FEW);
        }
        assert!(dropped > 5_000 && many > 20, "{dropped} {many}");
    }

    #[test]
    fn lines_apart_from_all_others_are_left_out_of_the_search_for_scripts() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        let (mut moved, mut left, mut empty) = (0, 0, 0);
        for page in 0..400 {
            let mut runs = Vec::new();
            let mut y = 700.;
            for _ in 0..1 + next(12) {
                y -= [4., 6., 9., 11., 12., 14., 20., 30.][next(8)];
                let size = [6., 8., 9., 10., 10., 12.][next(6)];
                let mut x = 30.;
                for _ in 0..1 + next(8) {
                    runs.push(glyph_run(x, y, size, size, ["a", "2", "word"][next(3)]));
                    x += size + [0., 0., 3.][next(3)];
                    if next(12) == 0 {
                        let shift = [-0.5, -0.45, -0.2, 0.2, 0.35, 0.5, 0.7][next(7)] * size;
                        let small = size * [0.6, 0.7, 0.9, 1.][next(4)];
                        runs.push(glyph_run(x, y + shift, small * 0.5, small, "2"));
                        x += small * 0.5;
                    }
                }
            }
            // A place that is no number makes the extractor try every run.
            let found = snapped_runs(runs.clone());
            let mut tried = runs.clone();
            tried.push(glyph_run(f32::NAN, -1e6, 0., 1., "z"));
            let tried = snapped_runs(tried);
            assert_eq!(found[..], tried[..found.len()], "page {page}");
            moved += (runs.iter().zip(&tried))
                .filter(|(run, new)| run.bbox.y != new.1)
                .count();
            let places: Vec<_> = (runs.iter())
                .map(|run| (run.bbox.x, run.bbox.y, run.bbox.width, run.font_size))
                .collect();
            let mut by_order: Vec<usize> = (0..runs.len()).collect();
            by_order.sort_by(|&a, &b| places[a].1.total_cmp(&places[b].1));
            let near = Levels::of(&places, &by_order).unwrap().near;
            left += usize::from(near.contains(&false));
            empty += usize::from(!near.contains(&true));
        }
        assert!(
            moved > 100 && left > 200 && empty > 40,
            "{moved} {left} {empty}"
        );
    }

    #[test]
    fn one_large_title_leaves_each_run_of_a_long_line_a_short_search() {
        // The window of the scan by height reaches as far as the page's
        // largest em: one title of 20 pt made each of 200,000 glyphs of a
        // line look at all the others, for hours. The search by size and
        // place looks at the few runs near each.
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut runs: Vec<_> = (0..200_000)
                .map(|i| glyph_run(i as f32 * 3., 100., 3., 6., "a"))
                .collect();
            runs.push(glyph_run(0., 700., 200., 20., "Title"));
            runs.push(glyph_run(3003., 102., 2., 4., "2"));
            let _ = done.send(snapped(runs)[200_001]);
        });
        let raised = result.recv_timeout(std::time::Duration::from_secs(60));
        assert_eq!(raised, Ok(100.));
    }

    #[test]
    fn capturing_positions_preserves_both_readings() {
        for stream in [
            &b"BT /F1 9.13 Tf 93 Tz 0.12 Tc 42 772 Td (A) Tj [(C) -310 (DEF) 57 (g)] TJ (end) Tj ET"[..],
            b"BT 3 8 Td (x) Tj q 2 0 0 1 0 0 cm (y) Tj Q (z) Tj 12 TL (p) ' 4 3 (q) \" ET",
            b"BT 0 1 -1 0 80 110 Tm (abc) Tj 5 2 Td (AB) Tj 7 -3 TD (xy) Tj T* (Z) Tj ET",
            b"BT (a) Tj (b) Tj ET BT (a) Tj (b) Tj ET",
            // A replacement has the letters of the text and the place of the
            // glyphs, over all that its sequence shows on the line.
            b"BT 9 0 0 9 40 700 Tm /Span <</ActualText (alt)>> BDC (abc) Tj EMC (end) Tj ET",
            b"BT 9 0 0 9 40 700 Tm (A) Tj /Span <</ActualText (fine)>> BDC (ab) Tj [-90 (c) 40 (d)] TJ (e) Tj EMC (end) Tj ET",
            b"BT 9 0 0 9 40 700 Tm /Span <</ActualText (fi)>> BDC [120 () -40 (\\256) 15] TJ EMC [(nd)] TJ ET",
            b"BT 9 0 0 9 40 700 Tm /P <</ActualText (outer)>> BDC (ab) Tj /Span <</ActualText (in)>> BDC (cd) Tj 0 -2 Td (ef) Tj EMC (gh) Tj EMC (i) Tj ET",
            b"BT 9 0 0 9 40 700 Tm /Span <</ActualText ()>> BDC (abc) Tj EMC (end) Tj ET",
        ] {
            let mut both = TextExtractor::new();
            both.collect_glyphs(65536);
            let spans = both.extract_text_spans(stream).unwrap();
            let original = TextExtractor::new().extract_text_spans(stream).unwrap();
            assert_eq!(format!("{spans:?}"), format!("{original:?}"));
            let chars = both.take_glyphs().unwrap();
            assert!(!chars.is_empty());
            assert_eq!(chars, TextExtractor::new().extract_owned(stream).unwrap());
        }
    }

    #[test]
    fn incomplete_capture_never_replaces_the_character_reading() {
        for (letters, stream) in [
            (1, &b"BT [(abc) -210 (xyz)] TJ ET"[..]),
            (
                1,
                b"/Span << /ActualText (alt) >> BDC BT (abc) Tj (d) Tj ET EMC",
            ),
        ] {
            let mut both = TextExtractor::new();
            both.collect_glyphs(letters * std::mem::size_of::<TextChar>());
            assert!(!both.extract_text_spans(stream).unwrap().is_empty());
            assert!(both.take_glyphs().is_none());
        }
    }
}
