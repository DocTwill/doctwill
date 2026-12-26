// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Font dictionary parsing.
//!
//! This module handles parsing of PDF font dictionaries and encoding information.
//! Fonts in PDF can have various encodings, and the ToUnicode CMap provides the
//! most accurate character-to-Unicode mapping.

use crate::cache::NumberMap;
use crate::document::PdfDocument;
use crate::error::{Error, Result};
use crate::fonts::cmap::LazyCMap;
use crate::fonts::TrueTypeCMap;
use crate::layout::text_block::FontWeight;
use crate::object::{Object, ObjectRef};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

/// What the name of a font says about its glyphs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NamedGlyphs {
    /// It has none: text recognition puts such a font under a scan.
    pub(crate) none: bool,
    pub(crate) monospace: bool,
    /// They are the signs of this font of Office.
    pub(crate) signs: Option<super::symbol_fonts::Font>,
    /// They may be the letters of this code, which is older than Unicode.
    pub(crate) old: Option<super::old_codes::Code>,
    /// They may be the letters of such a code that is not known here.
    pub(crate) other: bool,
}

const MONOSPACE_NAMES: [&str; 17] = [
    "COURIER",
    "CONSOLAS",
    "MONO",
    "FIXED",
    "FIRACODE",
    "FIRA CODE",
    "SOURCECODE",
    "SOURCE CODE",
    "INCONSOLATA",
    "MENLO",
    "JETBRAINS",
    "CASCADIA",
    "NIMBUSMON",
    "MONACO",
    "LUCIDA CONSOLE",
    "LUCIDACONSOLE",
    "COUSINE",
];

/// Name-derived Standard-14 classification of a font, resolved once and
/// memoized (see [`FontInfo::std14_memo`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Std14Flags {
    /// Font is one of the Times family.
    pub is_times: bool,
    /// Font is one of the Courier (monospace) family.
    pub is_courier: bool,
    /// Font name carries a Bold marker.
    pub is_bold: bool,
    /// Font name carries a BoldItalic marker.
    pub is_bold_italic: bool,
    /// Font is one of the Helvetica family.
    pub is_helvetica: bool,
    /// Font name carries an Italic marker.
    pub is_italic: bool,
}

/// Whether an unembedded Type0 Identity-H CIDFontType2 font without `/ToUnicode`
/// is proven by its `/W` glyph widths to follow the OpenType `post` Table Format
/// 1.0 standard 258-glyph Macintosh TrueType order (used by Windows/Mac core
/// TrueType fonts such as Times New Roman, Arial, Courier New, Georgia, Verdana).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StandardTrueTypeGids {
    None,
    AsciiOnly,
    Post258,
}

/// OpenType `post` Table Format 1.0 standard 258 Macintosh TrueType glyph names
/// (indices 0..=257), used by unembedded Windows/Mac core TrueType CIDFonts.
const OPENTYPE_POST_STANDARD_GLYPHS: [&str; 258] = [
    ".notdef",
    ".null",
    "nonmarkingreturn",
    "space",
    "exclam",
    "quotedbl",
    "numbersign",
    "dollar",
    "percent",
    "ampersand",
    "quotesingle",
    "parenleft",
    "parenright",
    "asterisk",
    "plus",
    "comma",
    "hyphen",
    "period",
    "slash",
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "colon",
    "semicolon",
    "less",
    "equal",
    "greater",
    "question",
    "at",
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "bracketleft",
    "backslash",
    "bracketright",
    "asciicircum",
    "underscore",
    "grave",
    "a",
    "b",
    "c",
    "d",
    "e",
    "f",
    "g",
    "h",
    "i",
    "j",
    "k",
    "l",
    "m",
    "n",
    "o",
    "p",
    "q",
    "r",
    "s",
    "t",
    "u",
    "v",
    "w",
    "x",
    "y",
    "z",
    "braceleft",
    "bar",
    "braceright",
    "asciitilde",
    "Adieresis",
    "Aring",
    "Ccedilla",
    "Eacute",
    "Ntilde",
    "Odieresis",
    "Udieresis",
    "aacute",
    "agrave",
    "acircumflex",
    "adieresis",
    "atilde",
    "aring",
    "ccedilla",
    "eacute",
    "egrave",
    "ecircumflex",
    "edieresis",
    "iacute",
    "igrave",
    "icircumflex",
    "idieresis",
    "ntilde",
    "oacute",
    "ograve",
    "ocircumflex",
    "odieresis",
    "otilde",
    "uacute",
    "ugrave",
    "ucircumflex",
    "udieresis",
    "dagger",
    "degree",
    "cent",
    "sterling",
    "section",
    "bullet",
    "paragraph",
    "germandbls",
    "registered",
    "copyright",
    "trademark",
    "acute",
    "dieresis",
    "notequal",
    "AE",
    "Oslash",
    "infinity",
    "plusminus",
    "lessequal",
    "greaterequal",
    "yen",
    "mu",
    "partialdiff",
    "summation",
    "product",
    "pi",
    "integral",
    "ordfeminine",
    "ordmasculine",
    "Omega",
    "ae",
    "oslash",
    "questiondown",
    "exclamdown",
    "logicalnot",
    "radical",
    "florin",
    "approxequal",
    "Delta",
    "guillemotleft",
    "guillemotright",
    "ellipsis",
    "nonbreakingspace",
    "Agrave",
    "Atilde",
    "Otilde",
    "OE",
    "oe",
    "endash",
    "emdash",
    "quotedblleft",
    "quotedblright",
    "quoteleft",
    "quoteright",
    "divide",
    "lozenge",
    "ydieresis",
    "Ydieresis",
    "fraction",
    "currency",
    "guilsinglleft",
    "guilsinglright",
    "fi",
    "fl",
    "daggerdbl",
    "periodcentered",
    "quotesinglbase",
    "quotedblbase",
    "perthousand",
    "Acircumflex",
    "Ecircumflex",
    "Aacute",
    "Edieresis",
    "Egrave",
    "Iacute",
    "Icircumflex",
    "Idieresis",
    "Igrave",
    "Oacute",
    "Ocircumflex",
    "apple",
    "Ograve",
    "Uacute",
    "Ucircumflex",
    "Ugrave",
    "dotlessi",
    "circumflex",
    "tilde",
    "macron",
    "breve",
    "dotaccent",
    "ring",
    "cedilla",
    "hungarumlaut",
    "ogonek",
    "caron",
    "Lslash",
    "lslash",
    "Scaron",
    "scaron",
    "Zcaron",
    "zcaron",
    "brokenbar",
    "Eth",
    "eth",
    "Yacute",
    "yacute",
    "Thorn",
    "thorn",
    "minus",
    "multiply",
    "onesuperior",
    "twosuperior",
    "threesuperior",
    "onehalf",
    "onequarter",
    "threequarters",
    "franc",
    "Gbreve",
    "gbreve",
    "Idotaccent",
    "Scedilla",
    "scedilla",
    "Cacute",
    "cacute",
    "Ccaron",
    "ccaron",
    "dcroat",
];

/// True when a `/ToUnicode` stream contains no `bfchar`/`bfrange` mappings and
/// instead embeds Adobe's predefined `Identity-H`/`Identity-V` CID CMap
/// (`begincidrange <0000> <FFFF> 0` or equivalent identity ranges).
///
/// Paired with an explicit Unicode-keyed `/CIDToGIDMap` stream, this declares
/// that 2-byte character codes are already Unicode code points (PDFBox-4322).
fn is_identity_tounicode_stream(data: &[u8]) -> bool {
    if memchr::memmem::find(data, b"beginbfchar").is_some()
        || memchr::memmem::find(data, b"beginbfrange").is_some()
        || memchr::memmem::find(data, b"begincidrange").is_none()
    {
        return false;
    }
    let Some(pos) = memchr::memmem::find(data, b"/CMapName") else {
        return false;
    };
    let rest = crate::lexer::skip_ws(&data[pos + b"/CMapName".len()..]);
    let is_id_name = rest
        .strip_prefix(b"/Identity-H")
        .or_else(|| rest.strip_prefix(b"/Identity-V"))
        .is_some_and(|tail| {
            tail.first()
                .is_none_or(|b| b.is_ascii_whitespace() || *b == b'/')
        });
    if !is_id_name {
        return false;
    }
    super::cid_encoding::EncodingMap::parse(data).is_some_and(|m| {
        m.cid_for_width(0x0041, 2) == Some(0x0041) && m.cid_for_width(0x007A, 2) == Some(0x007A)
    })
}

fn detect_standard_truetype_gids(font: &FontInfo, has_font_program: bool) -> StandardTrueTypeGids {
    if font.subtype != "Type0"
        || font.cid_font_type.as_deref() != Some("CIDFontType2")
        || font.to_unicode.is_some()
        || has_font_program
        || font.embedded_font_data.is_some()
        || !matches!(font.encoding, Encoding::Identity)
        || !matches!(font.cid_to_gid_map, None | Some(CIDToGIDMap::Identity))
    {
        return StandardTrueTypeGids::None;
    }
    if font
        .cid_system_info
        .as_ref()
        .is_some_and(|info| !info.ordering.is_empty() && info.ordering != "Identity")
    {
        return StandardTrueTypeGids::None;
    }
    // Reject subsetted fonts (6 uppercase ASCII letters + '+'): their GIDs may
    // be arbitrarily renumbered by the subsetter.
    if font
        .base_font
        .split_once('+')
        .is_some_and(|(p, _)| p.len() == 6 && p.bytes().all(|b| b.is_ascii_uppercase()))
    {
        return StandardTrueTypeGids::None;
    }
    let Some(widths) = font.cid_widths.as_ref() else {
        return StandardTrueTypeGids::None;
    };
    let w = |gid: u16| widths.get(&gid).copied().filter(|v| v.is_finite());
    // GID 1 (.null) must be 0 if present, and GID 3 (space) must be positive.
    if w(1).is_some_and(|v| v != 0.0) || !w(3).is_some_and(|v| v > 0.0) {
        return StandardTrueTypeGids::None;
    }

    let proportional_ok = (|| -> bool {
        let Some(n) = w(81).filter(|&v| v > 0.0) else {
            return false;
        };
        let digits: Vec<f32> = (19..=28).filter_map(w).filter(|&v| v > 0.0).collect();
        if digits.len() < 8 {
            return false;
        }
        let d0 = digits[0];
        if digits.iter().any(|&v| (v - d0).abs() > 1.5) {
            return false;
        }
        let narrow: Vec<f32> = [15, 17, 76, 79].into_iter().filter_map(w).collect();
        if narrow.len() < 3 || narrow.iter().any(|&v| v <= 0.0 || v > 0.75 * n) {
            return false;
        }
        let wide: Vec<f32> = [48, 58, 80].into_iter().filter_map(w).collect();
        if wide.len() < 2 || wide.iter().any(|&v| v < 1.25 * n) {
            return false;
        }
        true
    })();

    let mono_ok = !proportional_ok
        && w(1) == Some(0.0)
        && (font.flags.is_some_and(|f| (f & 1) != 0)
            || font.base_font.contains("Courier")
            || font.base_font.contains("Mono")
            || font.base_font.contains("Consolas")
            || font.base_font.contains("Fixed"))
        && {
            let ascii: Vec<f32> = (3..=97).filter_map(w).collect();
            ascii.len() >= 80
                && (300.0..=800.0).contains(&ascii[0])
                && ascii.iter().all(|&v| (v - ascii[0]).abs() <= 1.5)
        };

    if !proportional_ok && !mono_ok {
        return StandardTrueTypeGids::None;
    }

    // Verify OpenType post 258 accented Latin slots match their base letters'
    // widths before enabling GIDs 98..=257.
    const ACCENT_PAIRS: [(u16, u16); 10] = [
        (98, 36),  // Adieresis / A
        (100, 38), // Ccedilla / C
        (101, 40), // Eacute / E
        (105, 68), // aacute / a
        (106, 68), // agrave / a
        (112, 72), // eacute / e
        (113, 72), // egrave / e
        (116, 76), // iacute / i
        (121, 82), // oacute / o
        (126, 88), // uacute / u
    ];
    let mut checked = 0usize;
    let mut matched = 0usize;
    for (acc, base) in ACCENT_PAIRS {
        if let (Some(wa), Some(wb)) = (w(acc), w(base)) {
            if wb > 0.0 {
                checked += 1;
                if (wa - wb).abs() <= 0.15 * wb {
                    matched += 1;
                }
            }
        }
    }
    if checked >= 3 && matched == checked {
        StandardTrueTypeGids::Post258
    } else {
        StandardTrueTypeGids::AsciiOnly
    }
}

/// Font information extracted from a PDF font dictionary.
#[derive(Debug, Clone)]
pub struct FontInfo {
    /// Base font name (e.g., "Times-Roman", "Helvetica-Bold")
    pub base_font: String,
    /// Font subtype (e.g., "Type1", "TrueType", "Type0")
    pub subtype: String,
    /// Encoding information
    pub encoding: Encoding,
    /// ToUnicode CMap (character code to Unicode mapping)
    /// Lazily parsed on first character lookup for improved performance
    pub to_unicode: Option<LazyCMap>,
    /// Separate from an Identity encoding, which only supplies CIDs.
    unicode_identity: bool,
    invalid_source_map: bool,
    /// An inherited encoding may get its source lengths from ToUnicode.
    /// It cannot get CIDs or advances from that map.
    pub(crate) inherited_space: Option<Arc<super::cid_encoding::EncodingMap>>,
    /// The selected byte encoding is a substitute for a missing one.
    pub(crate) substituted: bool,
    /// Text slots identified in a TeX Type 3 bitmap font.
    pub(super) tex_slots: Option<HashMap<u8, String>>,
    /// Width-proven OpenType `post` Format 1.0 GID mapping for unembedded
    /// Type0 Identity-H CIDFontType2 fonts without `/ToUnicode`.
    standard_tt_gids: StandardTrueTypeGids,
    pub(super) blank_procedures: Vec<u8>,
    /// The forms of the glyphs of a Type 3 font that only numbers them.
    pub(super) drawn_glyphs: HashMap<u8, super::glyph_likeness::Form>,
    /// The order of the glyphs, if they prove one. It is looked for when a code
    /// has no text by any other way.
    pub(super) glyph_order: std::sync::OnceLock<Option<super::glyph_order::GlyphOrder>>,
    /// The signs of a Type 3 font that names its glyphs by their characters.
    signs_by_name: std::sync::OnceLock<HashMap<u8, String>>,
    /// Whether these are the signs of formulas.
    is_of_formulas: bool,
    /// The letters that the font tells, by their pictures.
    pub(super) pictures: std::sync::OnceLock<Option<super::letter_pictures::Pictures>>,
    /// Whether the name is that of a font of signs.
    pub(super) is_pictures: bool,
    /// The steps that the document has left to look at the forms of glyphs.
    pub(super) glyph_steps: super::Allowance,
    pub(super) type1_low_slots: u32,
    pub(crate) code_to_cid: Option<Arc<super::cid_encoding::EncodingMap>>,
    /// Font weight from FontDescriptor (400 = normal, 700 = bold)
    pub font_weight: Option<i32>,
    /// Font descriptor flags (bit field)
    /// Bit 1: FixedPitch, Bit 2: Serif, Bit 3: Symbolic, Bit 4: Script,
    /// Bit 6: Nonsymbolic, Bit 7: Italic
    /// PDF Spec: ISO 32000-1:2008, Table 5.20
    pub flags: Option<i32>,
    /// Ascent above the baseline (fraction of em, from FontDescriptor /Ascent).
    /// Converted from PDF's 1/1000-em units to a fraction of em (raw value ÷ 1000).
    /// Defaults to 0.95 when the font descriptor is absent (matching Poppler's fallback).
    pub ascent: f32,
    /// Descent below the baseline (fraction of em, from FontDescriptor /Descent).
    /// Converted from PDF's 1/1000-em units to a fraction of em; always ≤ 0.
    /// Defaults to -0.35 when the font descriptor is absent (matching Poppler's fallback).
    pub descent: f32,
    /// Embedded TrueType font data (from FontFile2 stream)
    /// Shared via Arc to avoid expensive cloning
    pub embedded_font_data: Option<Arc<Vec<u8>>>,
    /// Lazily-extracted TrueType cmap table (GID to Unicode mappings).
    /// Used as fallback when ToUnicode CMap is missing.
    /// Initialized on first access via `truetype_cmap()` accessor to avoid
    /// the 10-25ms per-font extraction cost when ToUnicode resolves all chars.
    pub truetype_cmap: Arc<std::sync::OnceLock<Option<TrueTypeCMap>>>,
    /// What the embedded program tells about the weight of the letters. The
    /// fonts that share a program share this too.
    pub(crate) program_weight: Arc<std::sync::OnceLock<super::weight::Told>>,
    /// Lazily-extracted embedded TrueType/CFF `post`-table glyph names,
    /// indexed by GID. `None` element = no name for that GID (post format 3,
    /// or the glyph name table is absent). Use it after the Unicode cmap.
    pub embedded_glyph_names: std::sync::OnceLock<Option<Vec<Option<String>>>>,
    /// Whether this font has an embedded TrueType font (FontFile2).
    /// Controls whether lazy truetype_cmap extraction is attempted.
    pub is_truetype_font: bool,
    /// CID to GID mapping (Type0 fonts only, Phase 3)
    /// Converts Character IDs in the PDF to Glyph IDs in the embedded font
    /// Used to look up Unicode values via the TrueType cmap table
    /// Phase 3: Enables CFF/OpenType support via CIDToGIDMap parsing
    pub cid_to_gid_map: Option<CIDToGIDMap>,
    /// CIDFont character collection info (Type0 fonts only)
    /// Identifies the character set (e.g., Adobe-Japan1, Adobe-GB1)
    pub cid_system_info: Option<CIDSystemInfo>,
    /// CIDFont subtype ("CIDFontType0" for CFF, "CIDFontType2" for TrueType)
    pub cid_font_type: Option<String>,
    /// `FontMatrix[a]` element — scales glyph-space widths to text-space units.
    /// Standard Type1/TrueType: 0.001 (widths in 1/1000 em).
    /// Type3 with `FontMatrix [1 0 0 1 0 0]`: 1.0 (widths already in text-space units).
    /// `advance_in_text_space = width × font_matrix_a × font_size`
    pub font_matrix_a: f32,
    /// Whether the matrix of a bitmap font turns its glyphs over.
    pub(crate) turns_over: bool,
    /// Character widths in 1000ths of em (PDF units)
    /// For simple fonts (Type1, TrueType): array indexed by (char_code - first_char)
    /// PDF Spec: ISO 32000-1:2008, Section 9.7.4
    pub widths: Option<Vec<f32>>,
    /// First character code covered by widths array
    /// Used to map character codes to width array indices
    pub first_char: Option<u32>,
    /// Last character code covered by widths array
    pub last_char: Option<u32>,
    /// Default width for characters not in widths array (in 1000ths of em)
    /// Typical values: 500-600 for proportional fonts, 600 for monospace
    pub default_width: f32,
    /// CID to width mapping for Type0 (CIDFont) fonts
    /// Per PDF Spec ISO 32000-1:2008, Section 9.7.4.3
    /// Widths in 1000ths of em. Uses HashMap for sparse CID distributions.
    pub cid_widths: Option<NumberMap<u16, f32>>,
    /// Default width for CIDs not in cid_widths (Type0 fonts only)
    /// Per PDF Spec: default is 1000 if /DW not specified
    pub cid_default_width: f32,
    /// Whether /DW was explicitly present in the CIDFont dictionary.
    /// Used by has_explicit_widths() and get_glyph_width() to distinguish
    /// a spec-default 1000 from an authored 1000 (F14/F15 fix).
    pub has_explicit_dw: bool,
    /// Spellings of compound glyphs (e.g. f_f → "ff") and font-specific signs.
    /// Stores mappings from character code to multi-char strings
    pub multi_char_map: HashMap<u8, String>,
    /// CFF byte_code → glyph_id mapping for embedded CFF subset fonts.
    /// Allows direct glyph rendering without Unicode cmap.
    pub cff_gid_map: Option<HashMap<u8, u16>>,
    /// Those of its bytes that the encoding of the file does not name, and only the program
    /// has a glyph for.
    pub(super) program_codes: std::collections::BTreeSet<u8>,
    /// CID → GID mapping read from a **CID-keyed** CFF's charset.
    ///
    /// ISO 32000-1:2008 §9.7.4.2 (`docs/spec/pdf.md`:18641-18644): when the
    /// embedded CFF's Top DICT uses CIDFont operators, "the CIDs shall be used
    /// to determine the GID value for the glyph procedure using the charset
    /// table in the CFF program" — and the NOTE at :18646 warns the two "may
    /// differ". `None` means the font is not CID-keyed, in which case the same
    /// clause (:18649-18650) says the CIDs are the GIDs.
    pub cff_cid_to_gid: Option<HashMap<u16, u16>>,
    /// Pre-computed byte→char lookup for simple (non-Type0) fonts.
    /// Index by byte value (0-255). '\0' means "use full char_to_unicode fallback".
    /// Built lazily on first text decode. Avoids per-byte HashMap lookups.
    pub byte_to_char_table: std::sync::OnceLock<[char; 256]>,
    /// Per-font memo of `char_to_unicode`. Type0/CID fonts have no
    /// `byte_to_char_table`, so without this each glyph re-runs the decode
    /// cascade. `Arc<Mutex<…>>` keeps `FontInfo: Clone` (clones share the memo).
    pub type0_unicode_memo:
        std::sync::Arc<std::sync::Mutex<NumberMap<(u32, usize), Option<String>>>>,
    /// Modified by DocTwill: the same without a lock, for [`Self::glyph_text`].
    pub(crate) known_texts: std::sync::Arc<super::known_texts::KnownTexts>,
    /// Pre-computed byte→width lookup for simple (non-Type0) fonts.
    /// Index by byte value (0-255). Built lazily on first advance_position call.
    /// Eliminates per-byte bounds check and subtraction in get_glyph_width.
    pub byte_to_width_table: std::sync::OnceLock<[f32; 256]>,
    /// Memo of [`FontInfo::get_font_weight`]. The name-based fallback lowercases
    /// `base_font` and runs a dozen substring searches; text extraction asks for
    /// the weight once per glyph, where the answer is loop-invariant.
    pub weight_memo: std::sync::OnceLock<FontWeight>,
    /// Memo of [`FontInfo::is_italic`] — same per-glyph hot path as `weight_memo`.
    pub italic_memo: std::sync::OnceLock<bool>,
    /// What the name says about the glyphs, for each run of text.
    pub(crate) glyphs_memo: std::sync::OnceLock<NamedGlyphs>,
    /// Memo of the Standard-14 name classification. `get_standard_font_width`
    /// is called per glyph and otherwise re-strips the subset prefix and
    /// re-scans a 15-name table every time.
    pub std14_memo: std::sync::OnceLock<Option<Std14Flags>>,
    /// See [`FontInfo::usual_blank`].
    blank_memo: std::sync::OnceLock<Option<f32>>,
    /// What its glyphs show of their text, for [`Self::ink`].
    pub(crate) known_ink: std::sync::Arc<super::ink::KnownInk>,
    pub(super) letter_scale_memo: std::sync::OnceLock<f32>,
    pub(super) letter_codes_memo: std::sync::OnceLock<bool>,
    /// Raw `/Differences` glyph names retained by character code (simple fonts).
    /// Populated alongside the `Encoding::Custom` map during `parse_encoding`,
    /// but unlike the Custom map (which stores the *resolved* char) this keeps the
    /// authoritative glyph *name* the writer assigned via the encoding dictionary's
    /// `/Differences` array (ISO 32000-1 §9.6.6.1, Table 114).
    pub diff_glyph_names: HashMap<u8, String>,
    /// Writing mode resolved from this font's encoding and (when available)
    /// from the embedded CMap stream's `/WMode` directive.
    ///
    /// - `0` (default): horizontal writing — glyph advance along x-axis.
    /// - `1`: vertical writing (tategaki) — glyph advance along y-axis with
    ///   per-CID vertical-origin offset applied per glyph.
    ///
    /// Resolution rules (highest precedence first):
    /// 1. The embedded CMap stream's `/WMode` directive when one is parsed
    ///    (via `LazyCMap::wmode()` on the encoding's CMap).
    /// 2. Predefined PDF CMap name ending in `-V` (Identity-V, UniJIS-UTF16-V,
    ///    UniGB-UTF16-V, UniCNS-UTF16-V, UniKS-UTF16-V) or the bare legacy
    ///    `V`. The original encoding name is retained even when the
    ///    `Encoding` enum collapses `Identity-H`/`Identity-V` into
    ///    `Encoding::Identity`.
    /// 3. Otherwise `0`.
    pub wmode: u8,
    /// Per-CID vertical-writing metrics parsed from the CIDFont's `/W2`
    /// array (ISO 32000-1 §9.7.4.3). `None` for horizontal-only fonts so
    /// they pay no allocation/hash-lookup cost.
    pub cid_vertical_metrics: Option<HashMap<u16, VerticalMetrics>>,
    /// Default vertical metrics for CIDs not covered by `cid_vertical_metrics`.
    /// Parsed from `/DW2` (defaults to [`VerticalMetrics::SPEC_DEFAULT`] when
    /// `/DW2` is absent). Held by value because the struct is `Copy`.
    pub cid_default_vertical_metrics: VerticalMetrics,
    /// `Some(collection)` when this is a Type0 CIDFont referencing one of
    /// Adobe's predefined CJK base names (`Ryumin-Light`, `GothicBBB-Medium`,
    /// `STSong-Light`, `MHei-Medium`, `HYSMyeongJo-Medium`, …), has no
    /// embedded font program (no `/FontFile{,2,3}` key on either the Type0
    /// wrapper's or the CIDFont descendant's descriptor), AND uses an
    /// Identity charcode→CID `/Encoding` (Identity-H/V or an
    /// Adobe-collection identity CMap stream). ISO 32000-2 §9.7.5.2 requires
    /// a conforming reader to supply glyphs for these character collections;
    /// the renderer consults this field to route the paint through a bundled
    /// covering font (see [`super::predefined_cidfont`]) and convert each CID
    /// through the appropriate [`super::cid_mappings`] table to a Unicode
    /// code point. The collection follows the descendant's `/CIDSystemInfo`
    /// Ordering when it names a known collection, falling back to the
    /// name-derived collection for Identity/unknown orderings.
    ///
    /// `None` for every other font, including:
    /// - Type0 fonts whose CIDFont declares an embedded program — even when
    ///   that program fails to load/decode, substitution would mask the
    ///   decode defect; the failure is logged instead;
    /// - Type0 fonts with a non-Identity predefined CMap (`90ms-RKSJ-H`,
    ///   `GBK-EUC-H`, …) whose charcodes are raw legacy multi-byte values,
    ///   not CIDs — unsupported until a charcode→CID CMap pass is wired;
    /// - Type0 fonts whose base name is not in the predefined registry (we
    ///   cannot safely guess a substitution);
    /// - Simple Type1 / TrueType fonts.
    pub cjk_substitution: Option<super::predefined_cidfont::CharacterCollection>,
}

/// Font encoding types.
#[derive(Debug, Clone)]
pub enum Encoding {
    /// Standard PDF encoding (WinAnsiEncoding, MacRomanEncoding, etc.)
    Standard(String),
    /// Custom encoding with explicit character mappings
    Custom(HashMap<u8, char>),
    /// Identity encoding (typically used for CID fonts)
    Identity,
}

/// CID to GID mapping for Type 2 CIDFonts (TrueType-based)
/// Per PDF Spec ISO 32000-1:2008, Section 9.7.4.2
///
/// This mapping converts Character IDs (CIDs) in the PDF document to Glyph IDs (GIDs)
/// in the embedded TrueType font, which can then be mapped to Unicode via the cmap table.
#[derive(Debug, Clone)]
pub enum CIDToGIDMap {
    /// Identity mapping: CID == GID (default, most common)
    /// Used when each character ID directly corresponds to a glyph ID
    Identity,

    /// Explicit mapping: CID → GID via uint16 stream
    /// Stream format: GID at bytes [2*CID, 2*CID+1], big-endian
    /// Used for non-standard glyph ID assignments
    Explicit(Vec<u16>),
}

impl CIDToGIDMap {
    /// Convert a Character ID (CID) to a Glyph ID (GID) using this mapping.
    ///
    /// Per PDF Spec ISO 32000-1:2008, Section 9.7.4.2:
    /// - Identity mapping: CID == GID (most common, default)
    /// - Explicit mapping: Use uint16 array lookup
    ///
    /// # Arguments
    ///
    /// * `cid` - The Character ID from the PDF document
    ///
    /// # Returns
    ///
    /// The corresponding Glyph ID in the embedded font
    pub fn get_gid(&self, cid: u16) -> u16 {
        match self {
            CIDToGIDMap::Identity => cid,
            CIDToGIDMap::Explicit(gid_array) => {
                if (cid as usize) < gid_array.len() {
                    gid_array[cid as usize]
                } else {
                    // Out of range - fall back to identity mapping
                    cid
                }
            }
        }
    }
}

/// CIDFont character collection identifier
/// Per PDF Spec ISO 32000-1:2008, Section 9.7.4.2
///
/// Identifies which character encoding the CIDFont uses, such as:
/// - Adobe-Japan1: Japanese text
/// - Adobe-GB1: Simplified Chinese
/// - Adobe-CNS1: Traditional Chinese
/// - Adobe-Korea1: Korean
#[derive(Debug, Clone)]
pub struct CIDSystemInfo {
    /// Registry name (typically "Adobe")
    pub registry: String,

    /// Ordering string (e.g., "Japan1", "GB1", "CNS1", "Korea1")
    pub ordering: String,

    /// Supplement number (version of the character collection)
    pub supplement: i32,
}

/// Per-CID vertical-writing metrics from a CIDFont's `/W2` array.
///
/// Per ISO 32000-1:2008 §9.7.4.3 and the Adobe CMap & CIDFont Files
/// Specification §9.7. In vertical writing mode the glyph advances along the
/// y-axis (not the x-axis) and is shifted from its default horizontal origin
/// to a vertical origin so that the glyph stacks correctly within a column.
///
/// All values are in 1000ths-of-em (glyph-space units), matching the
/// convention used throughout PDF font dictionaries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VerticalMetrics {
    /// `w1y`: vertical displacement (advance) of the glyph along the y-axis.
    ///
    /// Typically negative (around `-1000` for a full-em CJK glyph) because PDF
    /// user space has y increasing upward, while vertical text advances
    /// downward. The text matrix is translated by `w1y * font_size / 1000`
    /// after the glyph is painted.
    pub w1y: f32,

    /// `v_x`: x-component of the vector from the default (horizontal) origin
    /// to the vertical origin, in 1000ths-of-em.
    ///
    /// Spec default `500` (half-em) places the vertical origin at the glyph's
    /// horizontal center, which is correct for monospaced full-width CJK
    /// glyphs.
    pub v_x: f32,

    /// `v_y`: y-component of the vertical-origin offset, in 1000ths-of-em.
    ///
    /// Spec default `880` places the vertical origin near the top of the em.
    pub v_y: f32,
}

impl VerticalMetrics {
    /// Spec default per ISO 32000-1 §9.7.4.3: vertical origin at
    /// `(500, 880)` and glyph displacement `-1000` (one full em downward).
    pub const SPEC_DEFAULT: VerticalMetrics = VerticalMetrics {
        w1y: -1000.0,
        v_x: 500.0,
        v_y: 880.0,
    };
}

/// Decide writing mode from a predefined PDF CMap name.
///
/// Per ISO 32000-1 §9.7.5.2 (Table 118) and the Adobe CMap & CIDFont Files
/// Specification, predefined CMap names whose suffix is `-V` (e.g.
/// `Identity-V`, `UniJIS-UTF16-V`, `UniGB-UTF16-V`, `UniCNS-UTF16-V`,
/// `UniKS-UTF16-V`, `GBK-EUC-V`, `90ms-RKSJ-V`, …) and the bare legacy `V`
/// declare vertical writing (`/WMode 1`). Every other name implies
/// horizontal writing (`/WMode 0`).
///
/// This function is the canonical name-to-wmode decision used by both
/// `FontInfo::resolve_encoding_writing_mode` and the encoding-name fallback
/// inside `FontInfo::from_dict`.
pub(crate) fn wmode_from_predefined_cmap_name(name: &str) -> u8 {
    if name == "V" || name.ends_with("-V") {
        1
    } else {
        0
    }
}

// Standard symbolic faces keep their built-in encoding under a Latin
// encoding name (§9.6.6). Subset and style suffixes are independent of
// the name. Do not match a word elsewhere inside an unrelated name.
fn symbol_face(name: &str) -> Option<&str> {
    let face = name.rsplit('+').next()?;
    let family = match face.split_once([',', '-']) {
        Some((
            family,
            "Bold" | "Italic" | "BoldItalic" | "Regular" | "Oblique" | "BoldOblique",
        )) => family,
        Some(_) => return None,
        None => face,
    };
    matches!(family, "Symbol" | "SymbolMT" | "ZapfDingbats").then_some(family)
}

fn tex_slot(name: &str) -> Option<u8> {
    let byte = name.strip_prefix('a')?.parse::<u8>().ok()?;
    (name == format!("a{byte}")).then_some(byte)
}

// With no named encoding, dvips can label a bitmap slot by its
// quotient (A, B, ...) and remainder (0..9, A..Z) in base 36.
// Require OT1 widths or proof from the bitmaps themselves below.
fn dvips_slot(name: &str) -> Option<u8> {
    let &[group @ b'A'..=b'H', digit] = name.as_bytes() else {
        return None;
    };
    let remainder = match digit {
        b'0'..=b'9' => digit - b'0',
        b'A'..=b'Z' => digit - b'A' + 10,
        _ => return None,
    };
    ((group - b'A') * 36).checked_add(remainder)
}

// A conservative test for the document's font cache. Indirect names
// cannot be ruled out until the full encoding has been read.
pub(crate) fn may_have_tex_slots(differences: &[Object]) -> bool {
    differences.iter().any(|item| {
        item.as_reference().is_some()
            || item.as_name().is_some_and(|name| {
                super::shown_glyphs::is_numbered(name) || dvips_slot(name) == Some(b'a')
            })
    })
}

// pdfTeX and dvips store bitmap procedures under /a<decimal text slot>.
// Other producers also number shapes. Use only procedures actually
// present in CharProcs. A shared Differences array can name 256 slots
// even when the font contains only a few shapes.
fn tex_text_slots(
    doc: &PdfDocument,
    dict: &HashMap<String, Object>,
    names: &HashMap<u8, String>,
    widths: Option<&[f32]>,
    first: Option<u32>,
) -> Option<HashMap<u8, String>> {
    let procedures = dict.get("CharProcs")?;
    let resolved = procedures
        .as_reference()
        .and_then(|id| doc.load_object(id).ok());
    let procedures = resolved.as_ref().unwrap_or(procedures).as_dict()?;
    if procedures.len() > 256 {
        return None;
    }
    // The required text alphabet includes 'a'. Select one convention
    // for the whole font, never a mixture of names chosen per glyph.
    let dvips = dvips_slot(names.get(&b'a')?) == Some(b'a');
    let mut slots = [false; 256];
    for (name, proc) in procedures {
        let byte = if dvips {
            dvips_slot(name)
        } else {
            tex_slot(name)
        }?;
        if names.get(&byte) != Some(name)
            || !matches!(proc, Object::Reference(_) | Object::Stream { .. })
        {
            return None;
        }
        slots[usize::from(byte)] = true;
    }
    // TeX spaces by displacement. Reject running ordinals and require
    // the text alphabet and both punctuation slots that distinguish a
    // prose font from the extension, symbol and math italic encodings.
    let has = |c: &u8| slots[usize::from(*c)];
    if slots[32] || !b"aeinorst".iter().all(has) {
        return None;
    }
    let advances = slots
        .iter()
        .enumerate()
        .filter(|(_, used)| **used)
        .filter_map(|(slot, _)| widths?.get(slot.checked_sub(first? as usize)?));
    let proportional = advances
        .clone()
        .next()
        .is_some_and(|w| advances.into_iter().any(|other| other != w));
    // T1 assigns its ligatures at 27..31. OT1 uses 11..15 except in
    // typewriter fonts, which put unrelated signs in those slots.
    let ot1 = proportional && !slots[27..32].contains(&true) && !slots[128..].contains(&true);
    let mut text = HashMap::new();
    if slots[128..].contains(&true) || (slots[11] && slots[12] && slots[13]) {
        super::tex::extend(doc, dict, &slots, names, procedures, dvips, &mut text);
    }
    // Modified by DocTwill: so does a letter with an accent, told by its width. The name in
    // the foot of a slide has no full stop.
    if !b",.".iter().all(has) && !text.keys().any(|slot| *slot > 127) {
        return None;
    }
    // Two-letter names can also be ordinary glyph names. They only
    // establish text slots in combination with the OT1 advances.
    if dvips && text.is_empty() {
        return None;
    }
    for &byte in names.keys().filter(|&&b| slots[usize::from(b)]) {
        let value = match byte {
            b'\'' => "’".to_owned(),
            96 => "‘".to_owned(),
            11..=15 if ot1 => ["ff", "fi", "fl", "ffi", "ffl"][usize::from(byte - 11)].to_owned(),
            c if c.is_ascii_alphanumeric() || b"!#%&()*+,-./:;=?@[]".contains(&c) => {
                char::from(c).to_string()
            }
            _ => continue,
        };
        text.insert(byte, value);
    }
    Some(text)
}

/// Whether a Type 3 font turns its glyphs over. Bitmap fonts use pixel
/// units. For smaller outline units require a vertical reflection on
/// the font's own axes, with comparable scales in both directions.
fn turns_over(doc: &PdfDocument, font_dict: &HashMap<String, Object>) -> bool {
    let resolve = |object: &Object| match object.as_reference() {
        Some(id) => doc.load_object(id).ok(),
        None => Some(object.clone()),
    };
    let number = |object: &Object| {
        let object = resolve(object)?;
        let whole = object.as_integer().map(|number| number as f64);
        object.as_real().or(whole)
    };
    let matrix = font_dict.get("FontMatrix").and_then(resolve);
    let numbers = matrix.as_ref().and_then(|matrix| {
        let numbers = matrix.as_array()?.iter().take(4);
        numbers.map(number).collect::<Option<Vec<f64>>>()
    });
    let Some(&[a, b, c, d]) = numbers.as_deref() else {
        return false;
    };
    let upright_axes = a > 0. && b == 0. && c == 0. && (0.5..=2.).contains(&(-d / a));
    a * d < b * c && (a.abs() >= 0.01 || upright_axes)
}

fn defined_simple_encoding(name: &str) -> bool {
    matches!(
        name,
        "WinAnsiEncoding"
            | "MacRomanEncoding"
            | "MacExpertEncoding"
            | "StandardEncoding"
            | "PDFDocEncoding"
    )
}

impl FontInfo {
    /// Get the embedded sfnt cmap on first access, including an OpenType
    /// program whose glyphs are selected through a CID-keyed CFF charset.
    pub fn truetype_cmap(&self) -> Option<&TrueTypeCMap> {
        self.truetype_cmap
            .get_or_init(|| {
                let font_data = self.embedded_font_data.as_ref()?;
                // An OpenType cmap also indexes CFF outlines. It may be
                // reversed after the CFF charset supplied the actual GID.
                // A wrapped raw CFF program has no cmap to reverse.
                if !self.is_truetype_font
                    && (self.cff_cid_to_gid.is_none()
                        || ttf_parser::RawFace::parse(font_data, 0)
                            .ok()
                            .and_then(|face| face.table(ttf_parser::Tag::from_bytes(b"cmap")))
                            .is_none())
                {
                    return None;
                }
                if font_data.is_empty() {
                    return None;
                }
                match TrueTypeCMap::from_font_data(font_data) {
                    Ok(cmap) if !cmap.is_empty() => {
                        log::info!(
                            "Lazy-extracted TrueType cmap for font '{}': {} mappings",
                            self.base_font,
                            cmap.len()
                        );
                        Some(cmap)
                    }
                    Ok(_) => None,
                    Err(e) => {
                        log::warn!(
                            "Font '{}': TrueType cmap extraction failed: {}",
                            self.base_font,
                            e
                        );
                        None
                    }
                }
            })
            .as_ref()
    }

    /// Whether this program has an accessible TrueType cmap.
    pub fn has_truetype_cmap(&self) -> bool {
        self.truetype_cmap().is_some()
    }

    /// The most authoritative Unicode-mapping resource this font offers, as a
    /// [`MappingProvenance`](crate::fonts::MappingProvenance).
    ///
    /// This is a **fact** derived from the font's structure — which mapping
    /// resources exist — not a decode of any particular character code. It
    /// mirrors the ISO 32000-1 §9.10.2 priority order and covers every font
    /// type, so it is complete where a font-type-specific structural check is
    /// not.
    ///
    /// [`Fallback`](crate::fonts::MappingProvenance::Fallback) is the important
    /// value: it means the font carries **no** mapping resource — no usable
    /// `/ToUnicode`, no predefined CID→Unicode collection, no embedded `cmap`,
    /// and no simple-font encoding — so any Unicode extracted for its glyphs is
    /// a fabricated echo, not read from the file (§9.10.2: "there is no way to
    /// determine what the character code represents"). Callers compose their own
    /// policy from this (route to OCR, flag the page, keep the raw echo).
    pub fn best_mapping_provenance(&self) -> crate::fonts::MappingProvenance {
        use crate::fonts::MappingProvenance as P;
        // 1. A present, non-empty /ToUnicode CMap is authoritative (§9.10.2).
        if self
            .to_unicode
            .as_ref()
            .and_then(|c| c.get())
            .is_some_and(|m| !m.is_empty())
        {
            return P::ToUnicode;
        }
        // 2. A predefined CID→Unicode collection: a Type0 font whose descendant
        //    uses a known, non-Identity ordering (Adobe-GB1/CNS1/Japan1/Korea1).
        if self.subtype == "Type0" {
            if let Some(info) = &self.cid_system_info {
                if info.ordering != "Identity" && !info.ordering.is_empty() {
                    return P::PredefinedCMap;
                }
            }
        }
        // 3. The embedded program's own cmap (recoverable byte-as-GID / Identity
        //    subsets that kept a usable cmap).
        if self.has_truetype_cmap() {
            return P::EmbeddedCmap;
        }
        // 4. A simple font resolves through its /Encoding → glyph name → AGL, and
        //    symbolic Symbol/ZapfDingbats through their built-in encodings.
        if self.subtype != "Type0" {
            return P::EncodingName;
        }
        // 5. A Type0 font with none of the above severs every path to Unicode.
        P::Fallback
    }

    /// Look up the embedded font program's `post`-table glyph name for the
    /// given GID.
    ///
    /// Lazily parses the embedded TrueType/OpenType font (via `ttf-parser`)
    /// on first access, then caches a `Vec<Option<String>>` indexed by GID
    /// for O(1) subsequent lookups. The parsed font's `Face::glyph_name`
    /// abstracts over TrueType `post` Format 2 names and CFF `charset` SIDs,
    /// so this works for both TrueType (FontFile2) and CFF / Type1C
    /// (FontFile3) subset fonts.
    ///
    /// Returns `None` when:
    /// - the font has no embedded program (`embedded_font_data == None`),
    /// - the font program is empty or fails to parse,
    /// - the `post` table is Format 3 (no names) or the GID is out of range,
    /// - the parsed name is `.notdef` (which AGL doesn't map and isn't
    ///   useful as text anyway).
    ///
    /// Used by §9.10.2 Priority 3c in `decode_char_to_unicode`.
    pub(crate) fn embedded_glyph_name(&self, gid: u16) -> Option<&str> {
        let names = self
            .embedded_glyph_names
            .get_or_init(|| {
                let font_data = self.embedded_font_data.as_ref()?;
                if font_data.is_empty() {
                    return None;
                }
                let face = match ttf_parser::Face::parse(font_data, 0) {
                    Ok(f) => f,
                    Err(e) => {
                        log::debug!(
                            "Font '{}': ttf-parser Face::parse failed for glyph-name extraction: {:?}",
                            self.base_font,
                            e
                        );
                        return None;
                    },
                };
                let names = super::program_names::glyph_names(&face).into_iter();
                let names = names.map(|name| {
                    name.filter(|s| !s.is_empty() && *s != ".notdef")
                        .map(str::to_owned)
                });
                let out: Vec<Option<String>> = names.collect();
                if out.iter().all(Option::is_none) {
                    log::debug!(
                        "Font '{}': embedded program has no usable glyph names (post Format 3 or stripped)",
                        self.base_font
                    );
                    return None;
                }
                log::info!(
                    "Font '{}': cached {} embedded glyph names (post/charset) for §9.10.2 Priority 3c fallback",
                    self.base_font,
                    out.iter().filter(|n| n.is_some()).count(),
                );
                Some(out)
            })
            .as_ref()?;
        names.get(gid as usize).and_then(|n| n.as_deref())
    }

    /// Parse font information from a font dictionary object.
    ///
    /// # Arguments
    ///
    /// * `dict` - The font dictionary object (should be a Dictionary or Stream)
    /// * `doc` - The PDF document (needed to load referenced objects)
    ///
    /// # Returns
    ///
    /// A FontInfo struct containing the parsed font information.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The object is not a dictionary
    /// - Required font dictionary entries are missing or invalid
    /// - Referenced objects cannot be loaded
    pub fn from_dict(dict: &Object, doc: &PdfDocument) -> Result<Self> {
        let font_dict = dict.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "Font object is not a dictionary".to_string(),
        })?;

        // Extract BaseFont (required on Type1/TrueType/Type0; Type3 omits
        // /BaseFont per ISO 32000-1 §9.6.5 Table 112 and may name its face in
        // /FontDescriptor /FontName).
        let mut base_font = font_dict
            .get("BaseFont")
            .and_then(|obj| obj.as_name())
            .unwrap_or("Unknown")
            .to_string();

        // Extract Subtype (required)
        let subtype = font_dict
            .get("Subtype")
            .and_then(|obj| obj.as_name())
            .unwrap_or("Unknown")
            .to_string();

        // A damaged dictionary can name a standard simple face but label
        // it Type0. Without either required composite entry (§9.7.6) there
        // is no CID interpretation. Keep a true composite font untouched.
        let simple_face = subtype == "Type0"
            && !font_dict.contains_key("Encoding")
            && !font_dict.contains_key("DescendantFonts")
            && !font_dict.contains_key("FontDescriptor")
            && !base_font.contains('+')
            && standard_font_metrics(&base_font).is_some();
        let subtype = if simple_face {
            "Type1".to_owned()
        } else {
            subtype
        };
        // Log Type 3 fonts - may require special glyph name mapping
        if subtype == "Type3" {
            let msg = format!(
                "Font '{}' is Type 3 - may require special glyph name mapping",
                base_font
            );
            log::warn!("{}", msg);
            // push into the structured warning
            // sink. PDF Spec §9.6.4 "Type 3 Fonts" describes the
            // user-defined CharProcs glyph-program model; the
            // standard glyph name registry doesn't apply, so
            // extraction may fall back to glyph-name heuristics.
            // Straight to THIS document's sink. The free-function sink is
            // keyed by thread, not by document, so two documents parsed in
            // sequence on one thread take each other's warnings. `from_dict`
            // already holds `doc`, so no signature has to change — and it must
            // not, because this is a `pub fn` and the crate ships bindings for
            // fourteen languages.
            doc.push_structured_warning(crate::extractors::warnings::Warning {
                category: crate::extractors::warnings::WarningCategory::Type3Font,
                page: None,
                message: msg,
                spec_section: Some("9.6.4"),
            });
        }

        // Parse FontMatrix [a] for Type 3 fonts.
        // Standard Type 1 FontMatrix is [0.001 0 0 0.001 0 0], so widths are in 1/1000 em.
        // Type 3 fonts can use an identity FontMatrix [1 0 0 1 0 0], meaning widths are
        // in text-space units directly (no 1/1000 scaling needed).
        let font_matrix_a = if subtype == "Type3" {
            font_dict
                .get("FontMatrix")
                .and_then(|obj| obj.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| {
                    v.as_real()
                        .map(|r| r as f32)
                        .or_else(|| v.as_integer().map(|i| i as f32))
                })
                // A degenerate FontMatrix[0] — zero, near-zero, or non-finite —
                // is a malformed horizontal scale (ISO 32000-1 §9.2.4 / §9.6.5)
                // and would make the `default_width * 0.001 / font_matrix_a`
                // rescale below divide by ~0 → inf/NaN, and the
                // `font_size * font_matrix_a` advance collapse to 0. Reject it
                // and fall back to the standard 0.001 (Type 1) scale.
                .filter(|a| a.is_finite() && a.abs() > 1e-6)
                .unwrap_or(0.001)
        } else {
            0.001
        };

        let turns_over = subtype == "Type3" && turns_over(doc, font_dict);

        let (mut program_ref, mut cff_ref) = (None, None);
        // Parse FontDescriptor FIRST to get font flags (needed for encoding decision)
        // PDF Spec: ISO 32000-1:2008, Section 9.6.2 - Font Descriptor
        let (
            font_weight,
            flags,
            mut embedded_font_data,
            is_truetype_font,
            raw_ascent,
            raw_descent,
            mut has_font_program,
        ) = if let Some(descriptor_obj) = font_dict.get("FontDescriptor").and_then(|obj| {
            if let Some(descriptor_ref) = obj.as_reference() {
                doc.load_object(descriptor_ref).ok()
            } else {
                Some(obj.clone())
            }
        }) {
            if let Some(descriptor_dict) = descriptor_obj.as_dict() {
                if base_font == "Unknown" {
                    if let Some(fn_name) = descriptor_dict.get("FontName").and_then(|o| o.as_name())
                    {
                        if !fn_name.is_empty() {
                            base_font = fn_name.to_string();
                        }
                    }
                }
                let weight = descriptor_dict
                    .get("FontWeight")
                    .and_then(|weight_obj| weight_obj.as_integer())
                    .map(|w| w as i32);

                let descriptor_flags = descriptor_dict
                    .get("Flags")
                    .and_then(|flags_obj| flags_obj.as_integer())
                    .map(|f| f as i32);

                let ascent_value = descriptor_dict.get("Ascent").and_then(|obj| {
                    obj.as_real()
                        .map(|r| r as f32)
                        .or_else(|| obj.as_integer().map(|i| i as f32))
                });

                let descent_value = descriptor_dict.get("Descent").and_then(|obj| {
                    obj.as_real()
                        .map(|r| r as f32)
                        .or_else(|| obj.as_integer().map(|i| i as f32))
                });

                // Load embedded font data from FontFile2 (TrueType), FontFile (Type 1), or FontFile3 (CFF/OpenType)
                // IMPORTANT: Track whether font is TrueType or CFF - only TrueType fonts have cmaps!
                //
                // Key presence is recorded separately from extraction
                // success: a present-but-undecodable font program means
                // the document intended to be self-contained, which
                // downstream gates (CJK predefined-CIDFont substitution)
                // must distinguish from "no program at all".
                let has_font_program = descriptor_dict.contains_key("FontFile2")
                    || descriptor_dict.contains_key("FontFile3")
                    || descriptor_dict.contains_key("FontFile");
                let (embedded_font, is_truetype_font) =
                    if let Some(ff2_obj) = descriptor_dict.get("FontFile2") {
                        log::info!("Font '{}' has FontFile2 entry (TrueType)", base_font);
                        program_ref = ff2_obj.as_reference();
                        let font_data = ff2_obj
                            .as_reference()
                            .and_then(|ff2_ref| {
                                doc.load_object(ff2_ref)
                                    .inspect_err(|e| {
                                        log::warn!(
                                            "Font '{}': failed to load FontFile2 object {}: {}",
                                            base_font,
                                            ff2_ref,
                                            e
                                        )
                                    })
                                    .ok()
                                    .map(|obj| (obj, ff2_ref))
                            })
                            .and_then(|(ff2_stream, ff2_ref)| {
                                doc.font_program(&ff2_stream, ff2_ref, false)
                                    .inspect_err(|e| {
                                        log::warn!(
                                            "Font '{}': failed to decode FontFile2 stream {}: {}",
                                            base_font,
                                            ff2_ref,
                                            e
                                        )
                                    })
                                    .ok()
                            })
                            .inspect(|data| {
                                log::info!(
                                    "Font '{}' loaded embedded TrueType font ({} bytes)",
                                    base_font,
                                    data.len()
                                );
                            });
                        (font_data, true) // TrueType - can have cmaps
                    } else if let Some(ff3_obj) = descriptor_dict.get("FontFile3") {
                        log::info!(
                            "Font '{}' has FontFile3 entry (CFF/OpenType - no TrueType cmap)",
                            base_font
                        );
                        cff_ref = ff3_obj.as_reference();
                        let font_data = ff3_obj
                            .as_reference()
                            .and_then(|ff3_ref| {
                                doc.load_object(ff3_ref)
                                    .inspect_err(|e| {
                                        log::warn!(
                                            "Font '{}': failed to load FontFile3 object {}: {}",
                                            base_font,
                                            ff3_ref,
                                            e
                                        )
                                    })
                                    .ok()
                                    .map(|obj| (obj, ff3_ref))
                            })
                            .and_then(|(ff3_stream, ff3_ref)| {
                                doc.font_program(&ff3_stream, ff3_ref, true)
                                    .inspect_err(|e| {
                                        log::warn!(
                                            "Font '{}': failed to decode FontFile3 stream {}: {}",
                                            base_font,
                                            ff3_ref,
                                            e
                                        )
                                    })
                                    .ok()
                            })
                            .inspect(|data| {
                                log::info!(
                                    "Font '{}' loaded embedded CFF/OpenType font ({} bytes)",
                                    base_font,
                                    data.len()
                                );
                            });
                        (font_data, false) // CFF - no TrueType cmap
                    } else if let Some(ff_obj) = descriptor_dict.get("FontFile") {
                        log::info!("Font '{}' has FontFile entry (Type 1)", base_font);
                        let font_data = ff_obj
                            .as_reference()
                            .and_then(|ff_ref| {
                                doc.load_object(ff_ref)
                                    .inspect_err(|e| {
                                        log::warn!(
                                            "Font '{}': failed to load FontFile object {}: {}",
                                            base_font,
                                            ff_ref,
                                            e
                                        )
                                    })
                                    .ok()
                                    .map(|obj| (obj, ff_ref))
                            })
                            .and_then(|(ff_stream, ff_ref)| {
                                doc.font_program(&ff_stream, ff_ref, false)
                                    .inspect_err(|e| {
                                        log::warn!(
                                            "Font '{}': failed to decode FontFile stream {}: {}",
                                            base_font,
                                            ff_ref,
                                            e
                                        )
                                    })
                                    .ok()
                            })
                            .inspect(|data| {
                                log::info!(
                                    "Font '{}' loaded embedded Type 1 font ({} bytes)",
                                    base_font,
                                    data.len()
                                );
                            });
                        (font_data, false) // Type 1 - no TrueType cmap
                    } else {
                        log::debug!("Font '{}' has no embedded font data", base_font);
                        (None, false)
                    };

                (
                    weight,
                    descriptor_flags,
                    embedded_font,
                    is_truetype_font,
                    ascent_value,
                    descent_value,
                    has_font_program,
                )
            } else {
                (None, None, None, false, None, None, false)
            }
        } else {
            (None, None, None, false, None, None, false)
        };

        // TrueType cmap extraction is now LAZY — deferred until first access via
        // truetype_cmap() accessor. This saves 10-25ms per font when ToUnicode CMap
        // (Priority 1) resolves all characters, making the cmap unnecessary.
        // The is_truetype_font flag is recorded here for the lazy accessor to use.

        // Helper function to check if font is symbolic (bit 3 set)
        let is_symbolic_font = |flags_opt: Option<i32>| -> bool {
            if let Some(flags_value) = flags_opt {
                const SYMBOLIC_BIT: i32 = 1 << 2; // Bit 3
                (flags_value & SYMBOLIC_BIT) != 0
            } else {
                // Fallback: check font name
                let name_lower = base_font.to_lowercase();
                name_lower.contains("symbol")
                    || name_lower.contains("zapf")
                    || name_lower.contains("dingbat")
            }
        };

        // Parse encoding (now that we have flags)
        // PDF Spec: ISO 32000-1:2008, Section 9.6.6.1
        // "For symbolic fonts, the Encoding entry is ignored"
        //
        // However, many PDF generators (LaTeX, LibreOffice, etc.) incorrectly set the
        // Symbolic flag on non-symbolic fonts. When an explicit /Encoding entry exists,
        // we always parse it — real-world PDF viewers (MuPDF, poppler, pdf.js) do the same.
        // The Symbolic flag only controls behavior when NO /Encoding is present.
        // Pre-parse font program encoding (needed for /Differences base encoding per PDF spec)
        let signs = matches!(subtype.as_str(), "Type1" | "MMType1")
            .then(|| crate::formulas::mathabx(&base_font))
            .flatten();
        let mut program_strings = HashMap::new();
        let mut type1_low_slots = 0;
        let mut inherit_program = !font_dict.contains_key("Encoding");
        let font_program_enc_cache: Option<HashMap<u8, char>> = if let Some(font_data) =
            &embedded_font_data
        {
            if subtype == "Type1" || subtype == "MMType1" {
                super::type1_encoding::with_signs(
                    font_data,
                    &mut program_strings,
                    &mut type1_low_slots,
                    signs,
                )
                .or_else(|| super::cff_encoding::with_signs(font_data, &mut program_strings, signs))
            } else {
                super::cff_encoding::parse_cff_encoding(font_data, &mut program_strings)
            }
        } else {
            None
        };
        // A bare CFF program that lists a custom encoding but no charset names
        // its glyphs only by the ISOAdobe default of the absent entry. Without
        // an encoding and a ToUnicode map in the dictionary, its widths may
        // prove the codes 0x20 to 0x7E ASCII (`cff_ascii`).
        let font_program_enc_cache = match (&embedded_font_data, font_program_enc_cache) {
            (Some(font_data), Some(names))
                if matches!(subtype.as_str(), "Type1" | "MMType1")
                    && !font_dict.contains_key("Encoding")
                    && !font_dict.contains_key("ToUnicode") =>
            {
                let codes = super::cff_encoding::custom_codes_without_charset(font_data);
                let proven = codes.as_ref().and_then(|codes| {
                    let (first, widths) = listed_widths(font_dict, doc);
                    let width = |code: u8| {
                        i64::from(code)
                            .checked_sub(first)
                            .and_then(|i| usize::try_from(i).ok())
                            .and_then(|i| widths.get(i).copied().flatten())
                    };
                    super::cff_ascii::ascii_by_widths(codes, &names, width)
                });
                match proven {
                    Some(ascii) => {
                        program_strings.clear();
                        Some(ascii)
                    }
                    None => Some(names),
                }
            }
            (_, cache) => cache,
        };

        // Writing-mode signal sourced from the encoding object. Resolved
        // here because the `Encoding` enum collapses `Identity-H` and
        // `Identity-V` to the same `Encoding::Identity` variant — we need
        // the original name to recover wmode. Defaults to `0` (horizontal)
        // when no encoding object is present.
        let mut encoding_wmode: u8 = 0;
        let mut code_to_cid = None;
        let mut invalid_source_map = false;
        let mut inherits = false;
        let mut inherited_space = None;
        let simple = matches!(subtype.as_str(), "TrueType" | "Type1" | "MMType1");
        let symbolic = simple && !has_font_program && symbol_face(&base_font).is_some();
        let mut substituted = simple_face;
        let (encoding, mut diff_multi_char_map, diff_glyph_names) = if let Some(enc_obj) =
            font_dict.get("Encoding")
        {
            let mut resolved_enc_obj = if let Some(obj_ref) = enc_obj.as_reference() {
                doc.load_object(obj_ref)?
            } else {
                enc_obj.clone()
            };

            // A composite CMap name does not define the codes of a
            // simple font. Retain valid Differences over an unknown base.
            // An embedded program can still supply its own encoding.
            if simple {
                let dictionary = resolved_enc_obj.as_dict();
                let name = dictionary.and_then(|d| d.get("BaseEncoding"));
                let resolved = name
                    .and_then(Object::as_reference)
                    .and_then(|id| doc.load_object(id).ok());
                let declared = resolved
                    .as_ref()
                    .or(name)
                    .unwrap_or(&resolved_enc_obj)
                    .as_name();
                let undefined = declared.is_some_and(|n| !defined_simple_encoding(n));
                inherit_program = undefined || declared.is_none();
                let substitute_tt =
                    subtype == "TrueType" && !has_font_program && declared.is_none();
                if undefined || symbolic || substitute_tt {
                    let base = if symbolic {
                        "SymbolicBuiltIn"
                    } else if has_font_program {
                        "BuiltIn"
                    } else {
                        substituted = true;
                        if substitute_tt {
                            "WinAnsiEncoding"
                        } else {
                            "StandardEncoding"
                        }
                    };
                    if let Object::Dictionary(dict) = &mut resolved_enc_obj {
                        dict.insert("BaseEncoding".into(), Object::Name(base.into()));
                    } else {
                        resolved_enc_obj = Object::Name(base.into());
                    }
                }
            }

            // Inspect for `-V` predefined name or embedded `/WMode 1 def`
            // before parse_encoding flattens the variant.
            let (_enc_name, wm) = Self::resolve_encoding_writing_mode(&resolved_enc_obj, doc);
            encoding_wmode = wm;
            if subtype == "Type0" && matches!(resolved_enc_obj, Object::Stream { .. }) {
                let bytes = enc_obj.as_reference().and_then(|id| {
                    doc.decode_stream_with_encryption(&resolved_enc_obj, id)
                        .ok()
                });
                code_to_cid = bytes
                    .as_deref()
                    .and_then(super::cid_encoding::EncodingMap::parse)
                    .map(Arc::new);
                if code_to_cid.is_none() {
                    if let Some(data) = bytes.as_deref() {
                        use super::cid_encoding::EncodingMap;
                        invalid_source_map = EncodingMap::malformed_codespace(data);
                        inherits = !invalid_source_map
                            && (EncodingMap::inherits(data)
                                || resolved_enc_obj
                                    .as_dict()
                                    .is_some_and(|d| d.contains_key("UseCMap")));
                    }
                }
            }

            if is_symbolic_font(flags) {
                log::debug!(
                    "Font '{}' is symbolic (Flags={:?}) but has /Encoding — parsing it anyway (common in LaTeX/LibreOffice PDFs)",
                    base_font,
                    flags
                );
            } else {
                log::debug!("Font '{}' using /Encoding entry", base_font);
            }
            // A named PDF encoding replaces the built-in encoding. A dictionary
            // without BaseEncoding inherits it before applying Differences.
            let parsed =
                Self::parse_encoding(&resolved_enc_obj, doc, font_program_enc_cache.as_ref())?;
            // A nonstandard name does not define a byte encoding. When
            // there is a built-in one, the font itself still names the glyph.
            match (&parsed.0, font_program_enc_cache) {
                (Encoding::Standard(name), Some(map))
                    if subtype != "Type0" && !symbolic && !defined_simple_encoding(name) =>
                {
                    (Encoding::Custom(map), HashMap::new(), HashMap::new())
                }
                _ => parsed,
            }
        } else {
            // No /Encoding entry — use font program's built-in encoding if available
            if let Some(prog_enc) = font_program_enc_cache {
                log::info!(
                    "Font '{}' using built-in font program encoding ({} mappings)",
                    base_font,
                    prog_enc.len()
                );
                let mut multi_map: HashMap<u8, String> = HashMap::new();
                for (&code, &ch) in &prog_enc {
                    if is_ligature_char(ch) {
                        if let Some(expanded) = expand_ligature_char(ch) {
                            multi_map.insert(code, expanded.to_string());
                        }
                    }
                }
                (Encoding::Custom(prog_enc), multi_map, HashMap::new())
            } else if subtype == "TrueType" && !has_font_program && !symbolic {
                substituted = true;
                (
                    Encoding::Standard("WinAnsiEncoding".to_owned()),
                    HashMap::new(),
                    HashMap::new(),
                )
            } else if is_symbolic_font(flags) || symbolic {
                log::debug!(
                    "Font '{}' is symbolic with no /Encoding - will use built-in encoding (Symbol/ZapfDingbats)",
                    base_font
                );
                (
                    Encoding::Standard("SymbolicBuiltIn".to_string()),
                    HashMap::new(),
                    HashMap::new(),
                )
            } else {
                log::debug!(
                    "Font '{}' has no /Encoding entry - defaulting to StandardEncoding",
                    base_font
                );
                (
                    Encoding::Standard("StandardEncoding".to_string()),
                    HashMap::new(),
                    HashMap::new(),
                )
            }
        };

        // A single glyph has one width but may name a sequence of
        // letters. Differences replace the entire entry, not its prefix.
        if inherit_program {
            for (byte, text) in program_strings {
                if !diff_glyph_names.contains_key(&byte) {
                    diff_multi_char_map.insert(byte, text);
                }
            }
        }

        // A named sign replaces the spelling of this glyph in the
        // ordinary alphabet. A local Difference overrides the program.
        if let Some(set) = signs {
            for (&code, name) in &diff_glyph_names {
                if let Some(sign) = crate::formulas::plain_sign(set, name) {
                    diff_multi_char_map.insert(code, sign.to_string());
                }
            }
        }

        // Parse ToUnicode CMap if present (Phase 5.1: Lazy Loading)
        // The CMap stream is stored raw and parsed only on first character lookup
        let mut to_unicode_identity_stream = false;
        let to_unicode = if let Some(cmap_ref) = font_dict
            .get("ToUnicode")
            .and_then(|obj| obj.as_reference())
        {
            let stream_opt = match doc.load_object(cmap_ref) {
                Ok(cmap_obj) => {
                    match doc.decode_stream_with_encryption(&cmap_obj, cmap_ref) {
                        Ok(data) => Some(data),
                        Err(e) => {
                            log::warn!(
                                "Font '{}': Failed to decrypt/decode ToUnicode CMap stream {:?}: {}",
                                base_font, cmap_ref, e
                            );
                            None
                        }
                    }
                }
                Err(e) => {
                    log::warn!(
                        "Font '{}': Failed to load ToUnicode CMap object {:?}: {}",
                        base_font,
                        cmap_ref,
                        e
                    );
                    None
                }
            };

            if let Some(stream_bytes) = stream_opt {
                // Store raw bytes for lazy parsing — LazyCMap handles errors on first access.
                // Skipping eager validation avoids parsing every CMap twice.
                log::info!(
                    "ToUnicode CMap stream loaded for font '{}': {} bytes (lazy parsing enabled)",
                    base_font,
                    stream_bytes.len()
                );
                if inherits {
                    inherited_space =
                        super::cid_encoding::EncodingMap::parse(&stream_bytes).map(Arc::new);
                }
                to_unicode_identity_stream = is_identity_tounicode_stream(&stream_bytes);
                Some(LazyCMap::new(stream_bytes))
            } else {
                // Specific error already logged above in the match arms
                None
            }
        } else {
            if subtype == "Type0" {
                let msg = format!("Type0 font '{}' has no ToUnicode entry!", base_font);
                log::warn!("{}", msg);
                // push to the structured sink. PDF
                // Spec §9.10.2 "ToUnicode CMaps" describes the
                // mapping; absent ToUnicode triggers the fallback
                // chain in §9.10.2.
                // Same reasoning as the Type 3 site above: the document is
                // already in scope, so the warning is attributed to it rather
                // than to whichever thread happened to parse it.
                doc.push_structured_warning(crate::extractors::warnings::Warning {
                    category: crate::extractors::warnings::WarningCategory::ToUnicodeMissing,
                    page: None,
                    message: msg,
                    spec_section: Some("9.10.2"),
                });
            }
            None
        };

        // Parse /Widths array for glyph width information
        // PDF Spec: ISO 32000-1:2008, Section 9.7.4 - Font Widths
        //
        // For simple fonts (Type1, TrueType), widths are specified as an array
        // of integers in 1000ths of em, indexed from FirstChar to LastChar.
        //
        // Note: Type0 (CID) fonts use a different /W array format, parsed via parse_descendant_fonts below
        let (widths, first_char, last_char) = if subtype != "Type0" {
            // Try to parse /Widths array
            let widths_opt = font_dict.get("Widths").and_then(|widths_obj| {
                // Handle both direct arrays and references
                let resolved = if let Some(ref_obj) = widths_obj.as_reference() {
                    doc.load_object(ref_obj).ok()?
                } else {
                    widths_obj.clone()
                };

                resolved.as_array().map(|arr| {
                    arr.iter()
                        .filter_map(|obj| {
                            // Widths can be integers or reals
                            obj.as_integer()
                                .map(|i| i as f32)
                                .or_else(|| obj.as_real().map(|r| r as f32))
                        })
                        .collect::<Vec<f32>>()
                })
            });

            let first = font_dict
                .get("FirstChar")
                .and_then(|obj| obj.as_integer())
                .map(|i| i as u32);

            let last = font_dict
                .get("LastChar")
                .and_then(|obj| obj.as_integer())
                .map(|i| i as u32);

            if widths_opt.is_some() {
                log::debug!(
                    "Font '{}': parsed {} widths (FirstChar={:?}, LastChar={:?})",
                    base_font,
                    widths_opt.as_ref().map(|w| w.len()).unwrap_or(0),
                    first,
                    last
                );
            } else {
                log::debug!(
                    "Font '{}': no /Widths array found, will use default width",
                    base_font
                );
            }

            (widths_opt, first, last)
        } else {
            // Type0 fonts use /W and /DW arrays parsed via parse_descendant_fonts
            log::debug!(
                "Font '{}': Type0 font, widths parsed from CIDFont /W array",
                base_font
            );
            (None, None, None)
        };

        // Set default width based on font characteristics
        // PDF Spec: Typical values are 500-600 for proportional fonts, ~600 for monospace
        let default_width = if let Some(flags_val) = flags {
            const FIXED_PITCH_BIT: i32 = 1 << 0; // Bit 1
            if (flags_val & FIXED_PITCH_BIT) != 0 {
                600.0 // Monospace font
            } else {
                500.0 // Proportional font
            }
        } else {
            // No flags, use middle-ground default
            550.0
        };

        // The heuristic above is calibrated for standard fonts where font_matrix_a = 0.001
        // (i.e. glyph-space units are 1/1000 em).  Type3 fonts can use an arbitrary
        // FontMatrix; if font_matrix_a differs from 0.001, rescale so that callers
        // multiplying by font_matrix_a still get the intended em-fraction result.
        let default_width = if subtype == "Type3" && font_matrix_a != 0.001 {
            default_width * 0.001 / font_matrix_a
        } else {
            default_width
        };

        // Phase 3: Parse DescendantFonts for Type0 fonts
        let (
            cid_to_gid_map,
            cid_system_info,
            cid_font_type,
            cid_widths,
            cid_default_width,
            has_explicit_dw,
            descendant_program,
            desc_raw_ascent,
            desc_raw_descent,
            cid_vertical_metrics,
            cid_default_vertical_metrics,
        ) = if subtype == "Type0" {
            match Self::parse_descendant_fonts(font_dict, &base_font, doc) {
                Ok((
                    map,
                    info,
                    ftype,
                    widths,
                    dw,
                    explicit_dw,
                    tt_program,
                    (desc_has_font_program, desc_embedded),
                    d_ascent,
                    d_descent,
                    vmetrics,
                    dvmetrics,
                )) => {
                    log::info!(
                            "Font '{}': Parsed DescendantFonts - CIDFontType={}, CIDSystemInfo={}-{}, widths={}, embedded={}",
                            base_font,
                            ftype.as_ref().unwrap_or(&"Unknown".to_string()),
                            info.as_ref()
                                .map(|s| s.registry.as_str())
                                .unwrap_or("Unknown"),
                            info.as_ref()
                                .map(|s| s.ordering.as_str())
                                .unwrap_or("Unknown"),
                            widths.as_ref().map(|m| m.len()).unwrap_or(0),
                            desc_embedded.is_some()
                        );
                    // Use embedded font data from CIDFont descendant if top-level didn't have it
                    if desc_embedded.is_some() && embedded_font_data.is_none() {
                        embedded_font_data = desc_embedded;
                    }
                    has_font_program |= desc_has_font_program;
                    (
                        map,
                        info,
                        ftype,
                        widths,
                        dw,
                        explicit_dw,
                        tt_program,
                        d_ascent,
                        d_descent,
                        vmetrics,
                        dvmetrics,
                    )
                }
                Err(e) => {
                    log::warn!(
                        "Font '{}': Failed to parse DescendantFonts: {}. Using Identity fallback.",
                        base_font,
                        e
                    );
                    (
                        Some(CIDToGIDMap::Identity),
                        None,
                        None,
                        None,
                        1000.0,
                        false,
                        None,
                        None,
                        None,
                        None,
                        VerticalMetrics::SPEC_DEFAULT,
                    )
                }
            }
        } else {
            (
                None,
                None,
                None,
                None,
                1000.0,
                false,
                None,
                None,
                None,
                None,
                VerticalMetrics::SPEC_DEFAULT,
            )
        };

        // For Type0 fonts the /FontDescriptor lives on the CIDFont descendant (§9.7.4).
        // If the top-level font had no descriptor (the common case), fall back to the
        // descendant's values so CID/CJK glyphs get real metrics instead of the 0.95/-0.35
        // Poppler-compatible default.
        let raw_ascent = raw_ascent.or(desc_raw_ascent);
        let raw_descent = raw_descent.or(desc_raw_descent);

        // The cmap belongs to the embedded program. Subsets with the
        // same family name need not assign the same glyph indices.
        let truetype_cmap_lock = program_ref
            .or(descendant_program)
            .map(|id| doc.program_cmap(id))
            .unwrap_or_default();
        let program_weight = program_ref
            .or(cff_ref)
            .or(descendant_program)
            .map(|id| doc.program_weight(id))
            .unwrap_or_default();

        // Parse CFF GID mapping ONLY for simple (non-Type0) fonts with embedded CFF data.
        // Type0/CID fonts use Identity-H encoding and CIDToGIDMap, not CFF Standard Encoding.
        //
        // §9.6.6: the byte → GID resolution must use the PDF font dictionary's
        // /Encoding as the byte → glyph-name source and the CFF Charset as the
        // glyph-name → GID resolver. Subsetter-emitted custom CFF Encoding
        // tables are frequently sparse (some prepress subsetters emit only
        // `space` and `A`) and would silently drop most content bytes to
        // `.notdef` without this routing.
        // A CID-keyed CFF carries its own CID -> GID table in the charset, and
        // §9.7.4.2 requires it to be used. Only built for Type0, since the
        // clause is about CIDFonts; `None` for everything else means "the CID
        // is the GID", which is the other half of the same clause.
        let cff_cid_to_gid = if subtype == "Type0" {
            embedded_font_data.as_ref().and_then(|data| {
                super::cff_encoding::parse_cff_cid_to_gid(data).inspect(|map| {
                    log::debug!(
                        "Font '{}': CID-keyed CFF, {} CID->GID entries from the charset",
                        base_font,
                        map.len()
                    );
                })
            })
        } else {
            None
        };

        let mut program_codes = std::collections::BTreeSet::new();
        let cff_gid_map = if subtype != "Type0" {
            embedded_font_data.as_ref().and_then(|data| {
                let mut places = super::cff_encoding::parse_cff_gid_mapping_with_pdf_encoding(
                    data,
                    &encoding,
                    &diff_glyph_names,
                );
                // Modified by DocTwill: a list without a base encoding changes the
                // program's own one (table 114). The codes that it does not name keep
                // the glyphs that they have there.
                if let Some(places) = places.as_mut().filter(|_| inherit_program) {
                    let own = super::cff_encoding::parse_cff_gid_mapping(data);
                    for (byte, place) in own.into_iter().flatten() {
                        if !diff_glyph_names.contains_key(&byte) && !places.contains_key(&byte) {
                            places.insert(byte, place);
                            program_codes.insert(byte);
                        }
                    }
                }
                places.inspect(|map| {
                    log::debug!(
                        "Font '{}': parsed CFF GID mapping via PDF /Encoding ({} entries)",
                        base_font,
                        map.len()
                    );
                })
            })
        } else {
            None
        };

        // Normalize ascent/descent from 1000ths-of-em to fraction-of-em.
        // PDF spec says these are in 1/1000 of em (glyph space units).
        // Fall back to standard font metrics for the 14 standard PDF fonts,
        // then to Poppler-compatible defaults (0.95 / -0.35).
        let (default_ascent, default_descent) =
            standard_font_metrics(&base_font).unwrap_or((0.95, -0.35));
        let ascent = raw_ascent.map(|v| v / 1000.0).unwrap_or(default_ascent);
        // PDF Descent should be ≤ 0 (below baseline). Some PDFs store it as a positive
        // magnitude; Poppler normalizes by negating. Mirror that here.
        let descent = raw_descent
            .map(|v| {
                let d = v / 1000.0;
                if d > 0.0 {
                    -d
                } else {
                    d
                }
            })
            .unwrap_or(default_descent);

        // Final writing-mode resolution.
        //
        // Per ISO 32000-1:2008 §9.10.2 the ToUnicode CMap is for
        // extraction-time character → Unicode mapping ONLY. The active
        // writing mode is determined by the /Encoding CMap (§9.7.5):
        // either an embedded `/WMode 1 def` directive or a predefined
        // encoding name whose suffix is `-V`. Consulting the ToUnicode
        // CMap's `/WMode` here would silently flip a horizontal document
        // to vertical whenever a producer left a stale `/WMode 1 def`
        // in the ToUnicode prologue — a real-world tooling failure mode.
        //
        // We still emit a debug log when ToUnicode disagrees with the
        // /Encoding so producer bugs are diagnosable.
        let wmode = encoding_wmode;
        if let Some(tu) = to_unicode.as_ref() {
            let tu_wmode = tu.wmode();
            if tu_wmode != encoding_wmode {
                log::debug!(
                    "Font '{}': ToUnicode CMap declares /WMode {} but /Encoding wmode is {}. \
                     Honoring /Encoding per ISO 32000-1 §9.10.2.",
                    base_font,
                    tu_wmode,
                    encoding_wmode
                );
            }
        }

        // Detect Adobe predefined CIDFont substitution candidates.
        // Conditions (all must hold):
        //   1. Type0 font (the only place predefined CMaps are referenced).
        //   2. No embedded font program — neither the Type0 wrapper's nor the
        //      CIDFont descendant's FontDescriptor carries a `/FontFile{,2,3}`
        //      KEY. Key presence (not extraction success) is what gates here:
        //      a present-but-undecodable program means the document embeds its
        //      own outlines and the decode failure must surface as a warning,
        //      not be masked by a silent sans-serif substitution.
        //   3. The /Encoding resolves to an Identity charcode→CID mapping
        //      (Identity-H/V or an Adobe-collection identity CMap stream).
        //      Non-Identity predefined CMaps (90ms-RKSJ-H, GBK-EUC-H, …) carry
        //      raw legacy multi-byte codes, not CIDs — substituting would
        //      index the CID→Unicode tables with Shift-JIS / EUC values and
        //      paint wrong glyphs. Those CMaps stay unsubstituted until a
        //      charcode→CID CMap pass is wired.
        //   4. The base font name (after subset-prefix + CMap-suffix strip)
        //      matches one of the registered predefined names from
        //      Technical Notes #5078 / #5079 / #5080 / #5093.
        // The character collection comes from the descendant's /CIDSystemInfo
        // Ordering when it names a known collection (it is authoritative for
        // CID semantics per ISO 32000-1 §9.7.3); the name-derived collection
        // is the fallback for Identity/unknown orderings.
        // When all hold, the renderer routes the paint through the bundled
        // covering font; otherwise we leave `cjk_substitution` at `None` and
        // the existing render path runs unchanged.
        let cjk_substitution = if subtype == "Type0"
            && !has_font_program
            && embedded_font_data.is_none()
            && matches!(encoding, Encoding::Identity)
        {
            use super::predefined_cidfont::CharacterCollection;
            let name_collection = super::predefined_cidfont::is_predefined(&base_font);
            let ordering_collection =
                cid_system_info
                    .as_ref()
                    .and_then(|info| match info.ordering.as_str() {
                        "Japan1" => Some(CharacterCollection::AdobeJapan1),
                        "GB1" => Some(CharacterCollection::AdobeGB1),
                        "CNS1" => Some(CharacterCollection::AdobeCNS1),
                        "Korea1" => Some(CharacterCollection::AdobeKorea1),
                        _ => None,
                    });
            let collection = match (name_collection, ordering_collection) {
                (Some(n), Some(o)) if n != o => {
                    log::info!(
                        "Font '{}': base name implies collection {:?} but \
                         /CIDSystemInfo Ordering says {:?}; trusting CIDSystemInfo",
                        base_font,
                        n,
                        o
                    );
                    Some(o)
                }
                (Some(n), _) => Some(n),
                (None, _) => None,
            };
            if let Some(c) = collection {
                log::info!(
                    "Font '{}': flagged for CJK predefined-CIDFont substitution \
                     (collection {:?}); no embedded outlines, base name is an \
                     Adobe predefined CIDFont per ISO 32000-2 §9.7.5.2",
                    base_font,
                    c
                );
            }
            collection
        } else {
            if subtype == "Type0" && super::predefined_cidfont::is_predefined(&base_font).is_some()
            {
                if has_font_program && embedded_font_data.is_none() {
                    log::warn!(
                        "Font '{}': /FontFile{{,2,3}} present but the font program \
                         failed to load/decode (see warnings above); NOT substituting \
                         the bundled CJK fallback — glyphs for this font will not render",
                        base_font
                    );
                } else if !has_font_program && !matches!(encoding, Encoding::Identity) {
                    log::info!(
                        "Font '{}': Adobe predefined CIDFont without embedded outlines, \
                         but /Encoding is a non-Identity CMap — charcodes are not CIDs, \
                         so CJK substitution is skipped",
                        base_font
                    );
                }
            }
            None
        };

        let tex_slots = if subtype == "Type3" {
            tex_text_slots(
                doc,
                font_dict,
                &diff_glyph_names,
                widths.as_deref(),
                first_char,
            )
        } else {
            None
        };
        substituted |= tex_slots.is_some();
        let blank_procedures = if subtype == "Type3" {
            font_dict
                .get("CharProcs")
                .map(|procs| super::blank::empty_procedures(doc, procs, &diff_glyph_names))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let is_unknown = subtype == "Type3" && tex_slots.is_none() && to_unicode.is_none();
        let drawn_glyphs = if is_unknown {
            super::shown_glyphs::drawn_forms(doc, font_dict, &diff_glyph_names, &widths, first_char)
        } else {
            HashMap::new()
        };
        let names = &diff_glyph_names;
        let is_of_formulas = is_unknown
            && super::shown_glyphs::is_of_formulas(doc, font_dict, names, &widths, first_char);
        substituted |= simple
            && !has_font_program
            && !symbolic
            && matches!(&encoding,Encoding::Standard(n) if n=="SymbolicBuiltIn");
        let cid_map_uses_unicode_codes = matches!(
            &cid_to_gid_map,
            Some(CIDToGIDMap::Explicit(gids))
                if gids.len() > 0x20
                    && gids[1..9].iter().all(|&g| g == 0)
                    && gids[0x20..].iter().any(|&g| g != 0)
        );
        let unicode_identity = matches!(
            font_dict.get("ToUnicode").and_then(Object::as_name),
            Some("Identity-H" | "Identity-V")
        ) || (to_unicode_identity_stream && cid_map_uses_unicode_codes);
        let mut info = FontInfo {
            type1_low_slots,
            blank_procedures,
            drawn_glyphs,
            glyph_order: std::sync::OnceLock::new(),
            signs_by_name: std::sync::OnceLock::new(),
            is_of_formulas,
            pictures: std::sync::OnceLock::new(),
            is_pictures: super::glyph_order::is_pictures(&base_font),
            glyph_steps: doc.glyph_steps.clone(),
            tex_slots,
            standard_tt_gids: StandardTrueTypeGids::None,
            substituted,
            base_font,
            subtype,
            encoding,
            to_unicode,
            unicode_identity,
            code_to_cid,
            invalid_source_map,
            inherited_space,
            font_weight,
            flags,
            ascent,
            descent,
            known_ink: Arc::new(super::ink::KnownInk::new(
                (embedded_font_data.as_ref())
                    .is_some_and(|program| doc.is_damaged_program(program)),
            )),
            embedded_font_data,
            truetype_cmap: truetype_cmap_lock,
            program_weight,
            embedded_glyph_names: std::sync::OnceLock::new(),
            is_truetype_font: is_truetype_font || cid_font_type.as_deref() == Some("CIDFontType2"),
            cid_to_gid_map,
            cid_system_info,
            cid_font_type,
            font_matrix_a,
            turns_over,
            widths,
            first_char,
            last_char,
            default_width,
            cid_widths,
            cid_default_width,
            has_explicit_dw,
            cff_gid_map,
            program_codes,
            cff_cid_to_gid,
            multi_char_map: diff_multi_char_map,
            byte_to_char_table: std::sync::OnceLock::new(),
            type0_unicode_memo: Default::default(),
            known_texts: Default::default(),
            byte_to_width_table: std::sync::OnceLock::new(),
            weight_memo: std::sync::OnceLock::new(),
            italic_memo: std::sync::OnceLock::new(),
            glyphs_memo: std::sync::OnceLock::new(),
            std14_memo: std::sync::OnceLock::new(),
            blank_memo: std::sync::OnceLock::new(),
            letter_scale_memo: std::sync::OnceLock::new(),
            letter_codes_memo: std::sync::OnceLock::new(),
            diff_glyph_names,
            wmode,
            cid_vertical_metrics,
            cid_default_vertical_metrics,
            cjk_substitution,
        };
        info.standard_tt_gids = detect_standard_truetype_gids(&info, has_font_program);
        Ok(info)
    }

    /// Parse encoding from an encoding object.
    ///
    /// Phase 3: Parse CIDSystemInfo from CIDFont dictionary
    /// Extracts Registry, Ordering, and Supplement for character collection identification
    /// Per PDF Spec ISO 32000-1:2008, Section 9.7.3
    fn parse_cidsysteminfo(
        cidfont_dict: &HashMap<String, Object>,
        doc: &PdfDocument,
    ) -> Result<CIDSystemInfo> {
        let sysinfo_obj = cidfont_dict
            .get("CIDSystemInfo")
            .ok_or_else(|| Error::ParseError {
                offset: 0,
                reason: "CIDFont missing required /CIDSystemInfo entry".to_string(),
            })?;

        // Resolve reference if needed
        let resolved = if let Some(ref_obj) = sysinfo_obj.as_reference() {
            doc.load_object(ref_obj)?
        } else {
            sysinfo_obj.clone()
        };

        let sysinfo_dict = resolved.as_dict().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: "CIDSystemInfo is not a dictionary".to_string(),
        })?;

        let registry = sysinfo_dict
            .get("Registry")
            .and_then(|obj| obj.as_string())
            .map(|s| String::from_utf8_lossy(s).to_string())
            .unwrap_or_else(|| "Unknown".to_string());

        let ordering = sysinfo_dict
            .get("Ordering")
            .and_then(|obj| obj.as_string())
            .map(|s| String::from_utf8_lossy(s).to_string())
            .unwrap_or_else(|| "Unknown".to_string());

        let supplement = sysinfo_dict
            .get("Supplement")
            .and_then(|obj| obj.as_integer())
            .unwrap_or(0) as i32;

        log::debug!(
            "CIDSystemInfo parsed: Registry={}, Ordering={}, Supplement={}",
            registry,
            ordering,
            supplement
        );

        Ok(CIDSystemInfo {
            registry,
            ordering,
            supplement,
        })
    }

    /// Phase 3: Parse DescendantFonts array for Type0 fonts
    /// Extracts CIDFont dictionary and related information
    /// Per PDF Spec ISO 32000-1:2008, Section 9.7.1
    ///
    /// Returns: (CIDToGIDMap, CIDSystemInfo, CIDFontType, CIDWidths, DefaultWidth,
    ///          has_explicit_dw, program_ref, (has_font_program, EmbeddedFontData),
    ///          raw_ascent, raw_descent, vertical_metrics, dw2)
    ///
    /// The embedded-font element pairs descriptor `/FontFile{,2,3}` key
    /// presence with the extracted bytes so callers can tell "no program"
    /// apart from "program present but failed to load/decode".
    #[allow(clippy::type_complexity)] // tuple grew incrementally; refactor deferred to a follow-up
    fn parse_descendant_fonts(
        font_dict: &HashMap<String, Object>,
        base_font: &str,
        doc: &PdfDocument,
    ) -> Result<(
        Option<CIDToGIDMap>,
        Option<CIDSystemInfo>,
        Option<String>,
        Option<NumberMap<u16, f32>>,
        f32,                                   // cid_default_width
        bool,                                  // has_explicit_dw (F14/F15 fix)
        Option<ObjectRef>,                     // TrueType program of the descendant
        (bool, Option<Arc<Vec<u8>>>),          // (/FontFile{,2,3} key present, extracted data)
        Option<f32>,                           // raw_ascent from descendant FontDescriptor
        Option<f32>,                           // raw_descent from descendant FontDescriptor
        Option<HashMap<u16, VerticalMetrics>>, // /W2 per-CID vertical metrics
        VerticalMetrics,                       // /DW2 default vertical metrics (or spec defaults)
    )> {
        let descendant_obj = font_dict
            .get("DescendantFonts")
            .ok_or_else(|| Error::ParseError {
                offset: 0,
                reason: format!(
                    "Type0 font '{}' missing required /DescendantFonts entry",
                    base_font
                ),
            })?;

        // Resolve reference if needed
        let resolved = if let Some(ref_obj) = descendant_obj.as_reference() {
            doc.load_object(ref_obj)?
        } else {
            descendant_obj.clone()
        };

        let array = resolved.as_array().ok_or_else(|| Error::ParseError {
            offset: 0,
            reason: format!(
                "Type0 font '{}': DescendantFonts is not an array",
                base_font
            ),
        })?;

        if array.is_empty() {
            return Err(Error::ParseError {
                offset: 0,
                reason: format!(
                    "Type0 font '{}': DescendantFonts array is empty - must have at least 1 element",
                    base_font
                ),
            });
        }

        // Use first element (PDF spec: "Usually contains a single element")
        if array.len() > 1 {
            log::warn!(
                "Font '{}': DescendantFonts array has {} elements, using first",
                base_font,
                array.len()
            );
        }

        // accept both indirect
        // references AND direct dictionary objects in DescendantFonts.
        // PDF spec §9.7.6 mandates indirect refs, but Persian / Farsi
        // PDFs from older XeTeX / pdfTeX writers (Nazanin, Yagut,
        // Mitra, Lotus fonts) commonly inline the CIDFont dict
        // directly. Older versions rejected the inline form with
        // "DescendantFonts[0] is not a reference" and fell back to
        // Identity-H, which emits CIDs as Latin-Extended-B garbage
        // instead of mapping through the CIDSystemInfo collection.
        // Accepting the inline form gets the parser past this gate;
        // bundling the official Adobe-Persian-1-UCS2 /
        // Adobe-Arabic-1-UCS2 CMap data is a separate follow-up.
        let cidfont_obj_owned;
        let cidfont_dict = match array[0].as_reference() {
            Some(cidfont_ref) => {
                cidfont_obj_owned = doc.load_object(cidfont_ref)?;
                cidfont_obj_owned
                    .as_dict()
                    .ok_or_else(|| Error::ParseError {
                        offset: 0,
                        reason: format!("Type0 font '{}': CIDFont is not a dictionary", base_font),
                    })?
            }
            None => {
                // Inline-dict path — accept it per §9.7.6 lenient
                // reader posture.
                log::info!(
                    "Type0 font '{}': DescendantFonts[0] is a direct dictionary \
                     (non-conformant per §9.7.6 but recoverable); parsing inline",
                    base_font,
                );
                array[0].as_dict().ok_or_else(|| Error::ParseError {
                    offset: 0,
                    reason: format!(
                        "Type0 font '{}': DescendantFonts[0] is neither a reference \
                         nor a dictionary",
                        base_font
                    ),
                })?
            }
        };

        // Get CIDFont subtype (required: CIDFontType0 or CIDFontType2)
        let cid_font_type = cidfont_dict
            .get("Subtype")
            .and_then(|obj| obj.as_name())
            .ok_or_else(|| Error::ParseError {
                offset: 0,
                reason: format!(
                    "Type0 font '{}': CIDFont missing required /Subtype",
                    base_font
                ),
            })?
            .to_string();

        // Validate subtype
        if cid_font_type != "CIDFontType0" && cid_font_type != "CIDFontType2" {
            return Err(Error::ParseError {
                offset: 0,
                reason: format!(
                    "Type0 font '{}': Invalid CIDFontType '{}' (must be CIDFontType0 or CIDFontType2)",
                    base_font, cid_font_type
                ),
            });
        }

        // Parse CIDSystemInfo (required for all CIDFonts)
        let cid_system_info = match Self::parse_cidsysteminfo(cidfont_dict, doc) {
            Ok(info) => Some(info),
            Err(e) => {
                log::warn!(
                    "Font '{}': Failed to parse CIDSystemInfo: {}. Continuing with None.",
                    base_font,
                    e
                );
                None
            }
        };

        // ISO 32000-1 §9.7.4.2. Omission means Identity. A malformed
        // explicit map cannot establish a glyph, even for a small CID.
        let cid_to_gid_map = if cid_font_type == "CIDFontType2" {
            match cidfont_dict.get("CIDToGIDMap") {
                None => Some(CIDToGIDMap::Identity),
                Some(entry) => (|| {
                    let obj = doc.resolve_object(entry).ok()?;
                    if obj.as_name() == Some("Identity") {
                        return Some(CIDToGIDMap::Identity);
                    }
                    let data = doc
                        .decode_stream_with_encryption(&obj, entry.as_reference()?)
                        .ok()?;
                    // Each complete big-endian pair is independent. A
                    // truncated final GID cannot invalidate earlier CIDs.
                    let (pairs, _) = data.as_chunks::<2>();
                    let gids = pairs
                        .iter()
                        .take(1 << 16)
                        .map(|bytes| u16::from_be_bytes(*bytes))
                        .collect();
                    Some(CIDToGIDMap::Explicit(gids))
                })(),
            }
        } else {
            None
        };

        // Parse /DW (default width for CIDs) - PDF Spec Section 9.7.4.3
        // Default is 1000 if not specified
        let dw_value = cidfont_dict.get("DW").and_then(|obj| {
            // Resolve indirect reference if needed
            let resolved = if let Some(r) = obj.as_reference() {
                doc.load_object(r).ok()
            } else {
                Some(obj.clone())
            };
            resolved.and_then(|o| match &o {
                Object::Integer(i) => Some(*i as f32),
                Object::Real(r) => Some(*r as f32),
                _ => None,
            })
        });
        // F14/F15 fix: track whether /DW was explicitly present in the PDF.
        let has_explicit_dw = dw_value.is_some();
        let cid_default_width = dw_value.unwrap_or(1000.0);

        // Parse /W array (CID widths) - PDF Spec Section 9.7.4.3
        // Resolve /W reference if needed before parsing (common for large arrays)
        let resolved_cidfont_dict = if let Some(w_obj) = cidfont_dict.get("W") {
            if let Some(r) = w_obj.as_reference() {
                match doc.load_object(r) {
                    Ok(resolved) => {
                        let mut dict_clone = cidfont_dict.clone();
                        dict_clone.insert("W".to_string(), resolved);
                        std::borrow::Cow::Owned(dict_clone)
                    }
                    Err(e) => {
                        log::warn!(
                            "Font '{}': Failed to resolve /W reference: {}",
                            base_font,
                            e
                        );
                        std::borrow::Cow::Borrowed(cidfont_dict)
                    }
                }
            } else {
                std::borrow::Cow::Borrowed(cidfont_dict)
            }
        } else {
            std::borrow::Cow::Borrowed(cidfont_dict)
        };
        let cid_widths = Self::parse_cid_widths(doc, &resolved_cidfont_dict, base_font);

        if cid_widths.is_some() {
            log::debug!(
                "Font '{}': Parsed CID widths - {} entries, default width {}",
                base_font,
                cid_widths.as_ref().map(|m| m.len()).unwrap_or(0),
                cid_default_width
            );
        }

        // Parse /W2 (per-CID vertical metrics) and /DW2 (default vertical
        // metrics) — ISO 32000-1 §9.7.4.3. Most fonts ship horizontal-only;
        // when /W2 is absent the per-CID HashMap is never allocated.
        let resolved_for_w2 = if let Some(w2_obj) = cidfont_dict.get("W2") {
            if let Some(r) = w2_obj.as_reference() {
                match doc.load_object(r) {
                    Ok(resolved) => {
                        let mut dict_clone = resolved_cidfont_dict.clone().into_owned();
                        dict_clone.insert("W2".to_string(), resolved);
                        std::borrow::Cow::Owned(dict_clone)
                    }
                    Err(e) => {
                        log::warn!(
                            "Font '{}': Failed to resolve /W2 reference: {}",
                            base_font,
                            e
                        );
                        resolved_cidfont_dict.clone()
                    }
                }
            } else {
                resolved_cidfont_dict.clone()
            }
        } else {
            resolved_cidfont_dict.clone()
        };
        let cid_vertical_metrics =
            Self::parse_cid_vertical_metrics(doc, &resolved_for_w2, base_font);
        let cid_default_vertical_metrics = Self::parse_dw2(&resolved_for_w2);
        if cid_vertical_metrics.is_some() {
            log::debug!(
                "Font '{}': Parsed /W2 vertical metrics - {} entries, /DW2 defaults w1y={} v_x={} v_y={}",
                base_font,
                cid_vertical_metrics.as_ref().map(|m| m.len()).unwrap_or(0),
                cid_default_vertical_metrics.w1y,
                cid_default_vertical_metrics.v_x,
                cid_default_vertical_metrics.v_y,
            );
        }

        // Resolve only the descriptor, preserving the program reference
        // itself as the cache key for both kinds of OpenType outlines.
        let descendant_program = {
            cidfont_dict.get("FontDescriptor").and_then(|obj| {
                let resolved = obj.as_reference().and_then(|id| doc.load_object(id).ok());
                resolved
                    .as_ref()
                    .unwrap_or(obj)
                    .as_dict()?
                    .get(if cid_font_type == "CIDFontType2" {
                        "FontFile2"
                    } else {
                        "FontFile3"
                    })?
                    .as_reference()
            })
        };

        // Extract embedded font data from CIDFont's FontDescriptor.
        // Per PDF spec, embedded font programs for Type0 fonts live on the
        // CIDFont descendant's FontDescriptor, not on the Type0 wrapper.
        let descendant_embedded =
            Self::extract_embedded_font_from_descriptor(cidfont_dict, base_font, doc);

        // Extract ascent/descent from the CIDFont's FontDescriptor (§9.7.4 / Table 117).
        // The Type0 wrapper has no top-level /FontDescriptor, so these values must be
        // read from the descendant.
        let (desc_raw_ascent, desc_raw_descent) =
            Self::read_raw_ascent_descent_from_descriptor(cidfont_dict, doc);

        Ok((
            cid_to_gid_map,
            cid_system_info,
            Some(cid_font_type),
            cid_widths,
            cid_default_width,
            has_explicit_dw,
            descendant_program,
            descendant_embedded,
            desc_raw_ascent,
            desc_raw_descent,
            cid_vertical_metrics,
            cid_default_vertical_metrics,
        ))
    }

    /// Read raw /Ascent and /Descent from a font dictionary's /FontDescriptor.
    /// Returns (raw_ascent, raw_descent) in PDF 1/1000-em units, or None if absent.
    /// Used to pull ascent/descent off a CIDFont descendant (§9.7.4 / Table 117).
    fn read_raw_ascent_descent_from_descriptor(
        font_dict: &HashMap<String, Object>,
        doc: &PdfDocument,
    ) -> (Option<f32>, Option<f32>) {
        let desc_obj = match font_dict.get("FontDescriptor") {
            Some(obj) => obj,
            None => return (None, None),
        };
        let desc = if let Some(r) = desc_obj.as_reference() {
            match doc.load_object(r) {
                Ok(obj) => obj,
                Err(_) => return (None, None),
            }
        } else {
            desc_obj.clone()
        };
        let desc_dict = match desc.as_dict() {
            Some(d) => d,
            None => return (None, None),
        };
        let read_f32 = |key: &str| -> Option<f32> {
            desc_dict.get(key).and_then(|o| {
                o.as_real()
                    .map(|r| r as f32)
                    .or_else(|| o.as_integer().map(|i| i as f32))
            })
        };
        (read_f32("Ascent"), read_f32("Descent"))
    }

    /// Extract embedded font data from a font dictionary's /FontDescriptor.
    /// Checks FontFile2 (TrueType), FontFile3 (CFF/OpenType), and FontFile (Type 1).
    fn extract_embedded_font_from_descriptor(
        font_dict: &HashMap<String, Object>,
        base_font: &str,
        doc: &PdfDocument,
    ) -> (bool, Option<Arc<Vec<u8>>>) {
        let Some(desc_obj) = font_dict.get("FontDescriptor") else {
            return (false, None);
        };
        let desc = if let Some(r) = desc_obj.as_reference() {
            match doc.load_object(r) {
                Ok(obj) => obj,
                Err(_) => return (false, None),
            }
        } else {
            desc_obj.clone()
        };
        let Some(desc_dict) = desc.as_dict() else {
            return (false, None);
        };

        // Try FontFile2 (TrueType), FontFile3 (CFF/OpenType), FontFile (Type 1)
        let font_file_keys = ["FontFile2", "FontFile3", "FontFile"];
        // Key presence ≠ extraction success: callers gating on "the document
        // embeds its own outlines" must see `true` even when every present
        // stream fails to load/decode below.
        let has_font_program = font_file_keys
            .iter()
            .any(|key| desc_dict.contains_key(*key));
        for key in &font_file_keys {
            if let Some(ff_obj) = desc_dict.get(*key) {
                let ff_ref = match ff_obj.as_reference() {
                    Some(r) => r,
                    None => continue,
                };
                let ff_stream = match doc.load_object(ff_ref) {
                    Ok(obj) => obj,
                    Err(e) => {
                        log::warn!(
                            "Font '{}': Failed to load {} {:?}: {}",
                            base_font,
                            key,
                            ff_ref,
                            e
                        );
                        continue;
                    }
                };
                let font_data = match doc.font_program(&ff_stream, ff_ref, *key == "FontFile3") {
                    Ok(data) => data,
                    Err(e) => {
                        log::warn!(
                            "Font '{}': Failed to decode {} stream: {}",
                            base_font,
                            key,
                            e
                        );
                        continue;
                    }
                };
                if !font_data.is_empty() {
                    log::info!(
                        "Font '{}': Extracted embedded font from {} ({} bytes)",
                        base_font,
                        key,
                        font_data.len()
                    );
                    return (has_font_program, Some(font_data));
                }
            }
        }
        (has_font_program, None)
    }
}

/// Whether these are the first bytes of a TrueType or OpenType program.
fn is_sfnt(program: &[u8]) -> bool {
    let starts: [&[u8]; 3] = [&[0, 1, 0, 0], b"true", b"OTTO"];
    starts.iter().any(|start| program.starts_with(start))
}

/// Put the list of the tables of a TrueType or OpenType program in the order of
/// their names. The format asks for this order (OpenType 1.9, "Table Directory"),
/// and a reader that looks for a table by halving the list finds none without it.
/// Some writers leave the tables as they come.
pub(crate) fn sort_tables(program: &mut [u8]) {
    let Some((start, rest)) = program.split_at_mut_checked(12) else {
        return;
    };
    let count = usize::from(u16::from_be_bytes([start[4], start[5]]));
    let Some(list) = rest.get_mut(..16 * count).filter(|_| is_sfnt(start)) else {
        return;
    };
    let (records, _) = list.as_chunks_mut::<16>();
    if !records.is_sorted_by_key(|record| [record[0], record[1], record[2], record[3]]) {
        records.sort_by_key(|record| [record[0], record[1], record[2], record[3]]);
    }
}

/// The most tables of a font program, and the most lists of codes in its `cmap`. Of the
/// 40,000 programs in 10,000 files none has more than 25 and 10.
const MOST_TABLES: u16 = 64;

/// Whether a font program has no more tables than fonts need. They are looked through
/// for each glyph of each font that shares the program, and it can list 65,535.
pub(crate) fn lists_few_tables(program: &[u8]) -> bool {
    let is_few = |at: usize| {
        let count = program.get(at..).and_then(|rest| rest.first_chunk());
        count.is_none_or(|count| u16::from_be_bytes(*count) <= MOST_TABLES)
    };
    let Ok(face) = ttf_parser::RawFace::parse(program, 0) else {
        // The list can also be longer than the program.
        return !is_sfnt(program) || is_few(4);
    };
    let tables = face.table_records;
    let codes = ttf_parser::Tag::from_bytes(b"cmap");
    let mut codes = tables.into_iter().filter(|table| table.tag == codes);
    tables.len() <= MOST_TABLES
        && codes.all(|table| is_few((table.offset as usize).saturating_add(2)))
}

/// Wrap raw CFF font data in a minimal OpenType container so ttf-parser can parse it.
/// Creates an OpenType font with `head` and `CFF ` tables (both required by ttf-parser).
pub(crate) fn wrap_cff_in_opentype(cff_data: &[u8]) -> Vec<u8> {
    let num_tables: u16 = 4; // CFF + head + hhea + maxp
    let search_range: u16 = 32; // largest power of 2 <= numTables*16 = 64 → 32 (2 tables)
    let entry_selector: u16 = 2;
    let range_shift: u16 = (num_tables * 16) - search_range;

    // The em size the CFF's charstrings are actually drawn in.
    //
    // ISO 32000-1:2008 §9.2.2 (`docs/spec/pdf.md`:8459-8461): "The
    // transformation from glyph space to text space shall be defined by the
    // font matrix. For most types of fonts, this matrix shall be predefined to
    // map 1000 units of glyph space to 1 unit of text space." *Most* — a CFF
    // may declare its own `/FontMatrix` (Adobe TN #5176, operator 12 7), and
    // subsetters from a 2048-unit-em workflow routinely emit 1/2048.
    //
    // This head table is ours, fabricated to wrap a bare CFF, and the
    // rasteriser scales every outline by `font_size / units_per_em` read from
    // it. Writing 1000 unconditionally therefore painted a 2048-unit font at
    // 2.048x its intended size. Advances were unaffected — they come from
    // `/Widths` — so the glyphs simply overlapped and smeared, which on one
    // form rendered the whole page about 21 grey levels too dark.
    //
    // Only a plain uniform scale is folded in; anything skewed, rotated or
    // non-uniform keeps the 1000 default, which is also the CFF default.
    let units_per_em: u16 = crate::fonts::cff_encoding::parse_cff_font_matrix_scale(cff_data)
        .map(|sx| (1.0 / sx).round())
        .filter(|u| (16.0..=16384.0).contains(u))
        .map(|u| u as u16)
        .unwrap_or(1000);
    let [upem_hi, upem_lo] = units_per_em.to_be_bytes();

    // Minimal head table (54 bytes) — OpenType spec required fields
    let head_table: [u8; 54] = [
        0x00, 0x01, 0x00, 0x00, // majorVersion=1, minorVersion=0
        0x00, 0x01, 0x00, 0x00, // fontRevision=1.0
        0x00, 0x00, 0x00, 0x00, // checksumAdjustment (0, will be ignored)
        0x5F, 0x0F, 0x3C, 0xF5, // magicNumber
        0x00, 0x0B, // flags (baseline at y=0, lsb at x=0, etc)
        upem_hi, upem_lo, // unitsPerEm, from the CFF's own /FontMatrix
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // created (0)
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // modified (0)
        0xFF, 0x38, // xMin = -200
        0xFF, 0x38, // yMin = -200
        0x03, 0xE8, // xMax = 1000
        0x03, 0xE8, // yMax = 1000
        0x00, 0x00, // macStyle
        0x00, 0x08, // lowestRecPPEM = 8
        0x00, 0x02, // fontDirectionHint
        0x00, 0x01, // indexToLocFormat = 1 (long)
        0x00, 0x00, // glyphDataFormat
    ];

    // Minimal hhea table (36 bytes)
    let hhea_table: [u8; 36] = [
        0x00, 0x01, 0x00, 0x00, // majorVersion=1, minorVersion=0
        0x03, 0x20, // ascender = 800
        0xFF, 0x38, // descender = -200
        0x00, 0x00, // lineGap = 0
        0x04, 0x00, // advanceWidthMax = 1024
        0x00, 0x00, // minLeftSideBearing = 0
        0x00, 0x00, // minRightSideBearing = 0
        0x04, 0x00, // xMaxExtent = 1024
        0x00, 0x01, // caretSlopeRise = 1
        0x00, 0x00, // caretSlopeRun = 0
        0x00, 0x00, // caretOffset = 0
        0x00, 0x00, // reserved
        0x00, 0x00, // reserved
        0x00, 0x00, // reserved
        0x00, 0x00, // reserved
        0x00, 0x00, // metricDataFormat = 0
        0x01, 0x00, // numberOfHMetrics = 256
    ];

    // Minimal maxp table (6 bytes for CFF fonts — version 0.5)
    let maxp_table: [u8; 6] = [
        0x00, 0x00, 0x50, 0x00, // version = 0.5 (CFF)
        0x01, 0x00, // numGlyphs = 256
    ];

    // Layout: offset table (12) + 4 table records (64) = 76 bytes header
    let header_size: u32 = 12 + (num_tables as u32) * 16;
    // Place tables: head, hhea, maxp, CFF (alphabetical by tag within each group)
    let head_offset = (header_size + 3) & !3;
    let head_len = head_table.len() as u32;
    let hhea_offset = ((head_offset + head_len) + 3) & !3;
    let hhea_len = hhea_table.len() as u32;
    let maxp_offset = ((hhea_offset + hhea_len) + 3) & !3;
    let maxp_len = maxp_table.len() as u32;
    let cff_offset = ((maxp_offset + maxp_len) + 3) & !3;
    let cff_len = cff_data.len() as u32;

    fn table_checksum(data: &[u8]) -> u32 {
        let mut sum: u32 = 0;
        for chunk in data.chunks(4) {
            let mut bytes = [0u8; 4];
            bytes[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(bytes));
        }
        sum
    }

    let mut out = Vec::with_capacity((cff_offset + cff_len) as usize);

    // Offset table (12 bytes)
    out.extend_from_slice(b"OTTO");
    out.extend_from_slice(&num_tables.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());

    // Table record: CFF (alphabetical order: CFF before head)
    out.extend_from_slice(b"CFF ");
    out.extend_from_slice(&table_checksum(cff_data).to_be_bytes());
    out.extend_from_slice(&cff_offset.to_be_bytes());
    out.extend_from_slice(&cff_len.to_be_bytes());

    // Table record: head
    out.extend_from_slice(b"head");
    out.extend_from_slice(&table_checksum(&head_table).to_be_bytes());
    out.extend_from_slice(&head_offset.to_be_bytes());
    out.extend_from_slice(&head_len.to_be_bytes());

    // Table record: hhea
    out.extend_from_slice(b"hhea");
    out.extend_from_slice(&table_checksum(&hhea_table).to_be_bytes());
    out.extend_from_slice(&hhea_offset.to_be_bytes());
    out.extend_from_slice(&hhea_len.to_be_bytes());

    // Table record: maxp
    out.extend_from_slice(b"maxp");
    out.extend_from_slice(&table_checksum(&maxp_table).to_be_bytes());
    out.extend_from_slice(&maxp_offset.to_be_bytes());
    out.extend_from_slice(&maxp_len.to_be_bytes());

    // head table data
    while out.len() < head_offset as usize {
        out.push(0);
    }
    out.extend_from_slice(&head_table);

    // hhea table data
    while out.len() < hhea_offset as usize {
        out.push(0);
    }
    out.extend_from_slice(&hhea_table);

    // maxp table data
    while out.len() < maxp_offset as usize {
        out.push(0);
    }
    out.extend_from_slice(&maxp_table);

    // Pad to CFF offset
    while out.len() < cff_offset as usize {
        out.push(0);
    }

    // CFF data
    out.extend_from_slice(cff_data);

    out
}

/// Widths that are read for one font, four for each of the CIDs that there are.
/// A list can be named any number of times.
const METRICS: usize = 4 << 16;

/// A list in /W or /W2, which may be an object of its own.
fn listed<'a>(doc: &PdfDocument, given: &'a Object, left: &mut usize) -> Cow<'a, Object> {
    let id = given.as_reference().filter(|_| *left > 0);
    let Some(Ok(list)) = id.map(|id| doc.load_object(id)) else {
        return Cow::Borrowed(given);
    };
    let count = list.as_array().map_or(1, Vec::len);
    *left = left.saturating_sub(count.max(1));
    Cow::Owned(list)
}

impl FontInfo {
    /// Parse CIDFont /W array for glyph widths.
    ///
    /// Per PDF Spec ISO 32000-1:2008, Section 9.7.4.3, the /W array has two formats:
    /// - `c [w1 w2 ... wn]` - CID c has width w1, c+1 has width w2, etc.
    /// - `cfirst clast w` - CIDs from cfirst to clast all have width w
    ///
    /// These formats can be mixed in a single array.
    ///
    /// # Example /W array
    /// Inspect a Type0 font's `/Encoding` object and resolve the writing
    /// mode it implies, plus the encoding name preserved for diagnostics.
    ///
    /// Returns a pair `(name, wmode)` where:
    /// - `name` is the predefined-CMap name when `/Encoding` is a `/Name`
    ///   atom (`Identity-H`, `Identity-V`, `UniJIS-UTF16-V`, …) or the
    ///   embedded CMap stream's `/CMapName` value when `/Encoding` is a
    ///   stream/dict reference.
    /// - `wmode` is `1` when the resolved name ends in `-V` or equals the
    ///   bare legacy `V`, or when the embedded CMap stream contains a
    ///   `/WMode 1 def` directive. `0` otherwise (including unknown).
    ///
    /// The two signals are surfaced separately so callers can apply the
    /// precedence rules from ISO 32000-1 §9.7.5.4: an embedded CMap stream's
    /// explicit `/WMode` overrides what the name might suggest.
    fn resolve_encoding_writing_mode(enc_obj: &Object, doc: &PdfDocument) -> (Option<String>, u8) {
        // Case 1: /Encoding is a /Name atom — predefined CMap name.
        if let Some(name) = enc_obj.as_name() {
            let wmode = wmode_from_predefined_cmap_name(name);
            return (Some(name.to_string()), wmode);
        }

        // Case 2: /Encoding is a stream/dict — embedded CMap. The dict may
        // expose a /CMapName and the stream body may carry /WMode N def.
        let dict = enc_obj.as_dict();
        let name = dict
            .and_then(|d| d.get("CMapName"))
            .and_then(|n| n.as_name())
            .map(|s| s.to_string());

        // Try to decode the CMap stream and scan for /WMode. We swallow
        // decode errors here — if the stream cannot be decoded, the existing
        // `parse_encoding` path will eventually log it; for wmode detection
        // we silently fall back to the name-based signal.
        let stream_wmode = match enc_obj.decode_stream_data() {
            Ok(bytes) => {
                let content = String::from_utf8_lossy(&bytes);
                crate::fonts::cmap::parse_wmode_directive_public(&content)
            }
            Err(_) => None,
        };
        let _ = doc; // doc reserved for future use (e.g. resolving /UseCMap refs).

        let name_wmode = name
            .as_deref()
            .map(wmode_from_predefined_cmap_name)
            .unwrap_or(0);
        let wmode = stream_wmode.unwrap_or(name_wmode);
        (name, wmode)
    }

    /// Parse `/DW2` from a CIDFont dictionary.
    ///
    /// Per ISO 32000-1 §9.7.4.3 the value is an array of two numbers:
    /// `[v_y_default w1y_default]`. Spec default when `/DW2` is absent is
    /// `[880 -1000]`. The default `v_x` is always `500` (half-em) — the spec
    /// does not provide a way to override it via `/DW2`.
    ///
    /// Returns the parsed defaults, or [`VerticalMetrics::SPEC_DEFAULT`] when
    /// `/DW2` is missing or malformed.
    fn parse_dw2(cidfont_dict: &HashMap<String, Object>) -> VerticalMetrics {
        let Some(dw2_obj) = cidfont_dict.get("DW2") else {
            return VerticalMetrics::SPEC_DEFAULT;
        };
        let Some(arr) = dw2_obj.as_array() else {
            return VerticalMetrics::SPEC_DEFAULT;
        };
        if arr.len() < 2 {
            return VerticalMetrics::SPEC_DEFAULT;
        }
        let v_y = match &arr[0] {
            Object::Integer(i) => *i as f32,
            Object::Real(r) => *r as f32,
            _ => return VerticalMetrics::SPEC_DEFAULT,
        };
        let w1y = match &arr[1] {
            Object::Integer(i) => *i as f32,
            Object::Real(r) => *r as f32,
            _ => return VerticalMetrics::SPEC_DEFAULT,
        };
        VerticalMetrics {
            w1y,
            v_x: 500.0,
            v_y,
        }
    }

    /// Parse `/W2` (per-CID vertical metrics) from a CIDFont dictionary.
    ///
    /// Per ISO 32000-1 §9.7.4.3 the `/W2` array uses two forms, both of which
    /// may be intermixed within a single `/W2`:
    ///
    /// - Form A — explicit per-CID metrics:
    ///   `c [ w1y v_x v_y w1y v_x v_y … ]` — the inner array holds successive
    ///   `(w1y, v_x, v_y)` triples assigned to CIDs `c, c+1, c+2, …`.
    ///
    /// - Form B — range:
    ///   `c_first c_last w1y v_x v_y` — every CID in `c_first..=c_last`
    ///   shares the same `(w1y, v_x, v_y)`.
    ///
    /// Returns `None` when `/W2` is absent or empty, allowing callers to skip
    /// the HashMap allocation entirely on horizontal fonts.
    fn parse_cid_vertical_metrics(
        doc: &PdfDocument,
        cidfont_dict: &HashMap<String, Object>,
        base_font: &str,
    ) -> Option<HashMap<u16, VerticalMetrics>> {
        let w2_obj = cidfont_dict.get("W2")?;
        let w2_array = w2_obj.as_array()?;

        if w2_array.is_empty() {
            return None;
        }

        let mut metrics: HashMap<u16, VerticalMetrics> = HashMap::new();
        let mut left = METRICS;
        let mut i = 0;

        while i < w2_array.len() {
            let cid_start = match &w2_array[i] {
                Object::Integer(c) => *c as u16,
                _ => {
                    log::warn!(
                        "Font '{}': /W2 array element {} is not an integer, skipping",
                        base_font,
                        i
                    );
                    i += 1;
                    continue;
                }
            };
            i += 1;

            if i >= w2_array.len() {
                break;
            }

            match listed(doc, &w2_array[i], &mut left).as_ref() {
                Object::Array(triples) => {
                    // Form A: c [ w1y v_x v_y w1y v_x v_y … ]
                    // Walk the inner array in groups of three. A triple is
                    // atomic: if any of its three elements is non-numeric
                    // we drop the WHOLE triple (advance j+=3, emitted+=1)
                    // so the CID alignment of the rest of the inner array
                    // is preserved. The original implementation advanced
                    // j by 1 on a malformed element, which silently
                    // shifted every subsequent CID by one slot.
                    let mut j = 0;
                    let mut emitted: u32 = 0;
                    let read_num = |obj: &Object| -> Option<f32> {
                        match obj {
                            Object::Integer(v) => Some(*v as f32),
                            Object::Real(v) => Some(*v as f32),
                            _ => None,
                        }
                    };
                    while j + 2 < triples.len() {
                        let triple = (
                            read_num(&triples[j]),
                            read_num(&triples[j + 1]),
                            read_num(&triples[j + 2]),
                        );
                        // Compute CID with overflow detection BEFORE writing.
                        // saturating_add(emitted) would collapse every
                        // overflowing slot onto u16::MAX; instead we stop.
                        let Some(cid) = (cid_start as u32).checked_add(emitted) else {
                            log::warn!(
                                "Font '{}': /W2 Form A starting at CID {} overflowed u32 \
                                 at emitted offset {}; stopping",
                                base_font,
                                cid_start,
                                emitted
                            );
                            break;
                        };
                        if cid > u16::MAX as u32 {
                            log::warn!(
                                "Font '{}': /W2 Form A starting at CID {} would assign \
                                 beyond u16::MAX at emitted offset {}; stopping",
                                base_font,
                                cid_start,
                                emitted
                            );
                            break;
                        }
                        match triple {
                            (Some(w1y), Some(v_x), Some(v_y)) => {
                                metrics.insert(cid as u16, VerticalMetrics { w1y, v_x, v_y });
                            }
                            _ => {
                                log::warn!(
                                    "Font '{}': /W2 Form A triple starting at CID {} (offset \
                                     {}) is malformed; dropping it (keeping CID alignment)",
                                    base_font,
                                    cid_start,
                                    emitted
                                );
                            }
                        }
                        emitted += 1;
                        j += 3;
                    }
                    i += 1;
                }
                Object::Integer(cid_end_int) => {
                    // Form B: c_first c_last w1y v_x v_y
                    let cid_end = *cid_end_int as u16;
                    i += 1;
                    if i + 2 >= w2_array.len() {
                        log::warn!(
                            "Font '{}': /W2 range starting at CID {} truncated",
                            base_font,
                            cid_start
                        );
                        break;
                    }
                    let read = |obj: &Object| -> Option<f32> {
                        match obj {
                            Object::Integer(v) => Some(*v as f32),
                            Object::Real(v) => Some(*v as f32),
                            _ => None,
                        }
                    };
                    let Some(w1y) = read(&w2_array[i]) else {
                        i += 3;
                        continue;
                    };
                    let Some(v_x) = read(&w2_array[i + 1]) else {
                        i += 3;
                        continue;
                    };
                    let Some(v_y) = read(&w2_array[i + 2]) else {
                        i += 3;
                        continue;
                    };
                    i += 3;
                    let metric = VerticalMetrics { w1y, v_x, v_y };
                    for cid in cid_start..=cid_end {
                        metrics.insert(cid, metric);
                    }
                }
                _ => {
                    log::warn!(
                        "Font '{}': /W2 array has unexpected element type after CID {}",
                        base_font,
                        cid_start
                    );
                    i += 1;
                }
            }
        }

        if metrics.is_empty() {
            None
        } else {
            Some(metrics)
        }
    }

    fn parse_cid_widths(
        doc: &PdfDocument,
        cidfont_dict: &HashMap<String, Object>,
        base_font: &str,
    ) -> Option<NumberMap<u16, f32>> {
        let w_obj = cidfont_dict.get("W")?;
        let w_array = w_obj.as_array()?;

        if w_array.is_empty() {
            return None;
        }

        let mut widths: NumberMap<u16, f32> = NumberMap::default();
        let mut left = METRICS;
        let mut i = 0;

        while i < w_array.len() {
            // First element must be a CID (integer)
            let cid_start = match &w_array[i] {
                Object::Integer(c) => *c as u16,
                _ => {
                    log::warn!(
                        "Font '{}': /W array element {} is not an integer, skipping",
                        base_font,
                        i
                    );
                    i += 1;
                    continue;
                }
            };
            i += 1;

            if i >= w_array.len() {
                break;
            }

            // Second element is either:
            // - An array of widths (format: c [w1 w2 ...])
            // - An integer CID end (format: cfirst clast w)
            match listed(doc, &w_array[i], &mut left).as_ref() {
                Object::Array(width_array) => {
                    // Format: c [w1 w2 ... wn]
                    for (j, width_obj) in width_array.iter().enumerate() {
                        let width = match width_obj {
                            Object::Integer(w) => *w as f32,
                            Object::Real(w) => *w as f32,
                            _ => continue,
                        };
                        let cid = cid_start.saturating_add(j as u16);
                        widths.insert(cid, width);
                    }
                    i += 1;
                }
                Object::Integer(cid_end) => {
                    // Format: cfirst clast w
                    let cid_end = *cid_end as u16;
                    i += 1;

                    if i >= w_array.len() {
                        log::warn!(
                            "Font '{}': /W array missing width for CID range {}-{}",
                            base_font,
                            cid_start,
                            cid_end
                        );
                        break;
                    }

                    let width = match &w_array[i] {
                        Object::Integer(w) => *w as f32,
                        Object::Real(w) => *w as f32,
                        _ => {
                            log::warn!(
                                "Font '{}': /W array has invalid width for CID range {}-{}",
                                base_font,
                                cid_start,
                                cid_end
                            );
                            i += 1;
                            continue;
                        }
                    };
                    i += 1;

                    // Apply width to all CIDs in range
                    for cid in cid_start..=cid_end {
                        widths.insert(cid, width);
                    }
                }
                _ => {
                    log::warn!(
                        "Font '{}': /W array has unexpected element type after CID {}",
                        base_font,
                        cid_start
                    );
                    i += 1;
                }
            }
        }

        if widths.is_empty() {
            None
        } else {
            Some(widths)
        }
    }

    /// Vertical advance and origin offset for a CID, in 1000ths-of-em.
    ///
    /// Lookup order:
    /// 1. Per-CID entry from `/W2` (if `cid_vertical_metrics` is populated).
    /// 2. `/DW2` defaults (`cid_default_vertical_metrics`).
    /// 3. Spec defaults from [`VerticalMetrics::SPEC_DEFAULT`] when the font
    ///    is not a CIDFont (e.g. simple Type1/TrueType): callers that
    ///    reach this with a non-Type0 font are degenerate, but returning
    ///    spec defaults is safe.
    ///
    /// This is the vertical counterpart to [`FontInfo::get_glyph_width`] and
    /// is read on the hot path of the renderer / extractor whenever
    /// `self.wmode == 1`.
    #[inline]
    pub fn get_vertical_metrics(&self, cid: u16) -> VerticalMetrics {
        self.vertical_for_code(cid, 0)
    }

    pub(crate) fn vertical_for_code(&self, cid: u16, bytes: usize) -> VerticalMetrics {
        let cid = match &self.code_to_cid {
            Some(m) => m.cid_for_width(cid, bytes).unwrap_or(0),
            None => cid,
        };
        if let Some(map) = &self.cid_vertical_metrics {
            if let Some(&m) = map.get(&cid) {
                return m;
            }
        }
        self.cid_default_vertical_metrics
    }

    /// Handles both named encodings (e.g., /WinAnsiEncoding) and encoding dictionaries
    /// with /Differences arrays that override specific character codes.
    ///
    /// # PDF Spec Reference
    ///
    /// ISO 32000-1:2008, Section 9.6.6.2 - Character Encoding
    ///
    /// A /Differences array has the format:
    ///
    /// Where integers specify starting codes, and names specify glyphs for consecutive codes.
    ///
    /// The third element of the returned tuple is the `diff_glyph_names` side
    /// map: `code → /Differences glyph name` for simple fonts (empty otherwise).
    /// It retains the authoritative glyph *name* (not the resolved char) so the
    /// punctuation-recovery interceptions in `char_to_unicode` can consult it.
    fn parse_encoding(
        enc_obj: &Object,
        doc: &PdfDocument,
        font_program_encoding: Option<&HashMap<u8, char>>,
    ) -> Result<(Encoding, HashMap<u8, String>, HashMap<u8, String>)> {
        let empty_map = HashMap::new();
        // Encoding can be either a name or a dictionary
        if let Some(name) = enc_obj.as_name() {
            // Standard encoding names (no /Differences ⇒ no glyph-name side map)
            match name {
                "WinAnsiEncoding" => Ok((
                    Encoding::Standard("WinAnsiEncoding".to_string()),
                    empty_map,
                    HashMap::new(),
                )),
                "MacRomanEncoding" => Ok((
                    Encoding::Standard("MacRomanEncoding".to_string()),
                    empty_map,
                    HashMap::new(),
                )),
                "MacExpertEncoding" => Ok((
                    Encoding::Standard("MacExpertEncoding".to_string()),
                    empty_map,
                    HashMap::new(),
                )),
                "Identity-H" | "Identity-V" => Ok((Encoding::Identity, empty_map, HashMap::new())),
                _ => Ok((
                    Encoding::Standard(name.to_string()),
                    empty_map,
                    HashMap::new(),
                )),
            }
        } else if let Some(dict) = enc_obj.as_dict() {
            // Check if this is a CMap stream (Type0 font encoding reference)
            // Per PDF Spec §9.7.5.2, Type0 fonts can reference a CMap stream
            // via /Encoding. For known Adobe character collections (Japan1, GB1,
            // CNS1, Korea1), these define charcode→CID identity mappings and we
            // can resolve CIDs via predefined CID-to-Unicode tables.
            // For custom CMaps (e.g., "Prince-ArialMT-H"), we preserve the default
            // behavior since we can't parse arbitrary CMap programs yet.
            if let Some(cmap_name) = dict.get("CMapName").and_then(|n| n.as_name()) {
                // Check for Adobe standard character collection CMaps.
                // These are named like "Adobe-Japan1-2", "Adobe-Korea1-0", etc.
                // For these collections, charcode→CID is identity, and we can
                // resolve CID→Unicode via predefined tables.
                let is_adobe_collection = cmap_name.starts_with("Adobe-")
                    && (cmap_name.contains("Japan")
                        || cmap_name.contains("GB")
                        || cmap_name.contains("CNS")
                        || cmap_name.contains("Korea"));
                if is_adobe_collection {
                    log::debug!(
                        "Encoding is Adobe CMap stream (CMapName={:?}), treating as Identity",
                        cmap_name
                    );
                    return Ok((Encoding::Identity, HashMap::new(), HashMap::new()));
                }
                // For predefined PDF CMaps like "Identity-H", "Identity-V"
                if cmap_name == "Identity-H" || cmap_name == "Identity-V" {
                    return Ok((Encoding::Identity, HashMap::new(), HashMap::new()));
                }
                // Custom CMap streams (e.g., "Prince-ArialMT-H", "OneByteIdentityH")
                log::debug!(
                    "Encoding is custom CMap stream (CMapName={:?}), treating as Standard",
                    cmap_name
                );
                return Ok((
                    Encoding::Standard(cmap_name.to_string()),
                    HashMap::new(),
                    HashMap::new(),
                ));
            }

            // Custom encoding dictionary - parse /Differences array
            let mut multi_char_map: HashMap<u8, String> = HashMap::new();
            // Retain the raw /Differences glyph name per code (see field docs).
            let mut diff_glyph_names: HashMap<u8, String> = HashMap::new();

            // Step 1: Get base encoding (if specified)
            let mut encoding_map: HashMap<u8, char> = if let Some(base_enc_obj) =
                dict.get("BaseEncoding")
            {
                // Resolve indirect reference for /BaseEncoding
                let resolved_base = if let Some(obj_ref) = base_enc_obj.as_reference() {
                    doc.load_object(obj_ref).ok()
                } else {
                    None
                };
                let base_obj = resolved_base.as_ref().unwrap_or(base_enc_obj);

                if base_obj.as_name() == Some("BuiltIn") {
                    font_program_encoding.cloned().unwrap_or_default()
                } else if let Some(base_name) = base_obj.as_name() {
                    // Build initial encoding from base encoding
                    let mut map = HashMap::new();
                    for code in 0u8..=255 {
                        if let Some(unicode_str) = standard_encoding_lookup(base_name, code) {
                            // Convert the first character of the unicode string
                            if let Some(ch) = unicode_str.chars().next() {
                                map.insert(code, ch);
                            }
                        }
                    }
                    map
                } else {
                    HashMap::new()
                }
            } else if let Some(prog_enc) = font_program_encoding {
                // PDF Spec ISO 32000-1:2008, Section 9.6.6.1:
                // "If BaseEncoding is absent and the font has a built-in encoding,
                // the built-in encoding shall be used as the base encoding."
                prog_enc.clone()
            } else {
                // No base encoding specified and no font program - use StandardEncoding as default
                let mut map = HashMap::new();
                for code in 0u8..=255 {
                    if let Some(unicode_str) = standard_encoding_lookup("StandardEncoding", code) {
                        if let Some(ch) = unicode_str.chars().next() {
                            map.insert(code, ch);
                        }
                    }
                }
                map
            };

            // Save the explicitly declared base for a complete array of
            // code aliases. No default base can justify a numeric name.
            let declared = dict
                .contains_key("BaseEncoding")
                .then(|| encoding_map.clone());
            // Step 2: Apply /Differences array if present
            if let Some(differences_obj) = dict.get("Differences") {
                log::info!("Found /Differences array in encoding dictionary");

                // Resolve indirect reference for /Differences itself
                let resolved_diff = if let Some(obj_ref) = differences_obj.as_reference() {
                    doc.load_object(obj_ref).ok()
                } else {
                    None
                };
                let diff_obj = resolved_diff.as_ref().unwrap_or(differences_obj);

                if let Some(diff_array) = diff_obj.as_array() {
                    log::info!("/Differences array has {} items", diff_array.len());
                    let mut current_code: u32 = 0;

                    for item in diff_array {
                        // Resolve indirect references within the array
                        let resolved_item = if let Some(obj_ref) = item.as_reference() {
                            doc.load_object(obj_ref).ok()
                        } else {
                            None
                        };
                        let actual_item = resolved_item.as_ref().unwrap_or(item);

                        match actual_item {
                            Object::Integer(code) => {
                                // New starting code
                                current_code = u32::try_from(*code).unwrap_or(u32::MAX);
                            }
                            Object::Name(glyph_name) => {
                                // A difference replaces its base slot even if the
                                // new name is unknown or denotes several characters.
                                if let Ok(code) = u8::try_from(current_code) {
                                    diff_glyph_names.insert(code, glyph_name.clone());
                                    encoding_map.remove(&code);
                                    multi_char_map.remove(&code);
                                    if let Some(text) = glyph_name_to_unicode_string(glyph_name) {
                                        let mut chars = text.chars();
                                        if let (Some(ch), None) = (chars.next(), chars.next()) {
                                            encoding_map.insert(code, ch);
                                        } else {
                                            multi_char_map.insert(code, text);
                                        }
                                    }
                                }
                                current_code = current_code.saturating_add(1);
                            }
                            _ => {
                                // Invalid item in /Differences array - skip
                                log::warn!(
                                    "Unexpected item in /Differences array: {:?}",
                                    actual_item
                                );
                            }
                        }
                    }

                    // Some writers name every procedure C0 through C255.
                    // The same-number convention (also used by PDF.js) only
                    // indexes the explicitly selected base encoding here.
                    // Never turn a numeric suffix into a Unicode value.
                    if let Some(base) = declared {
                        if diff_glyph_names.len() == 256
                            && diff_glyph_names.iter().all(|(byte, name)| {
                                name.strip_prefix('C').and_then(|n| n.parse::<u8>().ok())
                                    == Some(*byte)
                            })
                        {
                            encoding_map = base;
                            diff_glyph_names.clear();
                        }
                    }
                    log::debug!(
                        "Parsed /Differences array with {} custom mappings",
                        encoding_map.len()
                    );
                } else {
                    log::warn!("/Differences is not an array: {:?}", diff_obj);
                }
            }

            if !encoding_map.is_empty()
                || !multi_char_map.is_empty()
                || !diff_glyph_names.is_empty()
                || font_program_encoding.is_some()
                || dict.contains_key("BaseEncoding")
            {
                Ok((
                    Encoding::Custom(encoding_map),
                    multi_char_map,
                    diff_glyph_names,
                ))
            } else {
                Ok((
                    Encoding::Standard("StandardEncoding".to_string()),
                    HashMap::new(),
                    diff_glyph_names,
                ))
            }
        } else {
            Ok((
                Encoding::Standard("StandardEncoding".to_string()),
                HashMap::new(),
                HashMap::new(),
            ))
        }
    }

    /// Map a character code to a Unicode string.
    ///
    /// Priority:
    /// 1. ToUnicode CMap (most accurate)
    /// 2. Built-in encoding
    /// 3. Symbol font encoding (for Symbol/ZapfDingbats fonts)
    /// 4. Ligature expansion (for ligature characters)
    /// 5. Identity mapping (as fallback)
    ///
    /// # Arguments
    ///
    /// * `char_code` - The character code from the PDF content stream
    ///
    /// # Returns
    ///
    /// The Unicode string for this character, or None if no mapping exists.
    ///
    /// Convert a character code to Unicode string.
    ///
    /// Per PDF Spec ISO 32000-1:2008, Section 9.10.2 "Mapping Character Codes to Unicode Values":
    ///
    /// Priority order (STRICTLY FOLLOWED):
    /// 1. ToUnicode CMap (if present) - highest priority, NO EXCEPTIONS
    /// 2. Predefined encodings for simple fonts with standard glyphs
    /// 3. Font descriptor's symbolic flag + built-in encoding (e.g., Symbol, ZapfDingbats)
    /// 4. Font's /Encoding + /Differences
    ///
    /// IMPORTANT: We do NOT apply heuristics to override ToUnicode. If the PDF has
    /// a buggy ToUnicode CMap, that is a PDF authoring error, not our responsibility
    /// to "fix" by guessing what the author meant.
    /// Get glyph width for a character code.
    ///
    /// Returns width in 1000ths of em (PDF units) per PDF Spec ISO 32000-1:2008, Section 9.7.4.
    /// Must be multiplied by (font_size / 1000) to get actual width in user space units.
    ///
    /// # Arguments
    ///
    /// * `char_code` - Character code from PDF content stream (e.g., byte value from Tj/TJ operator)
    ///
    /// # Returns
    ///
    /// Width in 1000ths of em. Returns `default_width` if the character code is not
    /// in the widths array or if widths are not available for this font.
    pub fn get_glyph_width(&self, char_code: u16) -> f32 {
        self.width_for_code(char_code, 0)
    }

    pub(crate) fn width_for_code(&self, char_code: u16, bytes: usize) -> f32 {
        // For Type0 (CID) fonts, use /W array then fall back to /DW (cid_default_width).
        // F15 fix: when /DW was NOT explicitly set (has_explicit_dw=false) and the char
        // code has no entry in /W, fall through to default_width instead of returning
        // the spec-default 1000.
        // NOTE: ISO 32000-1 §9.7.4 Table 117 specifies the default for a missing /DW
        // as 1000 units. This implementation intentionally deviates from that default
        // because many non-fullwidth CID fonts omit /DW; returning 1000 for their glyphs
        // over-estimates widths and disables the gap-correction heuristic. Purely
        // fullwidth CJK fonts that omit /DW may have glyph widths under-estimated as
        // a consequence — an acceptable trade-off for the common mixed-script case.
        if self.subtype == "Type0" {
            let char_code = match &self.code_to_cid {
                Some(m) => m.cid_for_width(char_code, bytes).unwrap_or(0),
                None => char_code,
            };
            if let Some(cid_widths) = &self.cid_widths {
                if let Some(&width) = cid_widths.get(&char_code) {
                    return width;
                }
            }
            // Only use cid_default_width if /DW was explicitly present in the font dict.
            if self.has_explicit_dw {
                return self.cid_default_width;
            }
            // Fall through to default_width — same path as simple fonts without /Widths.
        }

        // For simple fonts, use the widths array
        if let Some(widths) = &self.widths {
            if let Some(first_char) = self.first_char {
                let index = char_code as i32 - first_char as i32;
                if index >= 0 && (index as usize) < widths.len() {
                    return widths[index as usize];
                }
            }
        }
        // For standard 14 fonts without /Widths, use built-in metrics
        if let Some(w) = self.get_standard_font_width(char_code) {
            return w;
        }
        self.default_width
    }

    /// Look up width from standard 14 font metrics when /Widths array is absent
    /// or the char code falls outside the [FirstChar, LastChar] range.
    fn get_standard_font_width(&self, char_code: u16) -> Option<f32> {
        // If a /Widths array covers this specific char code, trust it — don't override
        // with standard metrics. For chars OUTSIDE the range (including the common case
        // where space U+0020 = 32 is below a FirstChar like 66) we prefer named-font
        // metrics over the generic default_width (500), which is often too wide.
        if let Some(widths) = &self.widths {
            if let Some(first_char) = self.first_char {
                let index = char_code as i32 - first_char as i32;
                if index >= 0 && (index as usize) < widths.len() {
                    return None; // within explicit widths range – use actual width
                }
            }
        }
        // The name classification below is a pure function of `base_font`, but
        // this runs once per glyph — so it is resolved once and memoized.
        let std14 = (*self.std14_memo.get_or_init(|| self.classify_std14()))?;
        let is_bold = std14.is_bold;
        if std14.is_courier {
            return Some(600.0); // Monospace
        }
        let is_times = std14.is_times;
        if char_code > 255 {
            return None;
        }
        let code = char_code as u8;
        match &self.encoding {
            Encoding::Custom(mappings) => {
                if let Some(&ch) = mappings.get(&code) {
                    return self.std14_unicode_width(std14, is_times, is_bold, ch);
                }
                self.std14_width(std14, is_times, is_bold, code)
            }
            Encoding::Standard(name) => {
                // Only the encoding of Adobe has curly quotes in these two places.
                let straight = ["WinAnsiEncoding", "MacRomanEncoding", "PDFDocEncoding"];
                if matches!(code, 39 | 96) && straight.contains(&name.as_str()) {
                    return self.std14_unicode_width(std14, is_times, is_bold, char::from(code));
                }
                if (32..=126).contains(&code) {
                    return self.std14_width(std14, is_times, is_bold, code);
                }
                if let Some(w) = self.winansi_punctuation_width(std14, is_times, is_bold, code) {
                    return Some(w);
                }
                let ch = standard_encoding_lookup(name, code).and_then(|s| s.chars().next())?;
                self.std14_unicode_width(std14, is_times, is_bold, ch)
            }
            Encoding::Identity => self.std14_width(std14, is_times, is_bold, code),
        }
    }

    /// Modified by DocTwill: the width of the straight quote, about half that of a curly one.
    fn straight_quote_width(std14: Std14Flags) -> f32 {
        match (std14.is_times, std14.is_bold, std14.is_italic) {
            (true, true, _) => 278.0,
            (true, false, true) => 214.0,
            (true, false, false) => 180.0,
            (false, true, _) => 238.0,
            (false, false, _) => 191.0,
        }
    }

    /// Adobe Core-14 AFM widths for any Unicode character reachable via
    /// WinAnsiEncoding, MacRomanEncoding, StandardEncoding, PDFDocEncoding,
    /// or `/Encoding /Differences` (ISO 32000-1:2008 §9.6.2.2, Annex D).
    pub(super) fn std14_unicode_width(
        &self,
        std14: Std14Flags,
        is_times: bool,
        is_bold: bool,
        ch: char,
    ) -> Option<f32> {
        match ch {
            '\'' => return Some(Self::straight_quote_width(std14)),
            '`' => return Some(333.0),
            _ if ch.is_ascii() => return self.std14_width(std14, is_times, is_bold, ch as u8),
            _ => {}
        }
        // In Adobe Core-14 AFM, all accented Latin letters share their ASCII
        // base letter's exact width except lowercase accented `i` (`ì í î ï`),
        // which are 278 in all 8 proportional faces (even Helvetica regular
        // where plain `i` is 222).
        let base_ascii = match ch {
            '\u{00A0}' => Some(b' '),
            '\u{00AD}' => Some(b'-'),
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => Some(b'A'),
            'Ç' => Some(b'C'),
            'È' | 'É' | 'Ê' | 'Ë' => Some(b'E'),
            'Ì' | 'Í' | 'Î' | 'Ï' => Some(b'I'),
            'Ñ' => Some(b'N'),
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' => Some(b'O'),
            'Š' => Some(b'S'),
            'Ù' | 'Ú' | 'Û' | 'Ü' => Some(b'U'),
            'Ý' | 'Ÿ' => Some(b'Y'),
            'Ž' => Some(b'Z'),
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => Some(b'a'),
            'ç' => Some(b'c'),
            'è' | 'é' | 'ê' | 'ë' => Some(b'e'),
            'ì' | 'í' | 'î' | 'ï' | 'ı' => return Some(278.0),
            'ñ' => Some(b'n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => Some(b'o'),
            'š' => Some(b's'),
            'ù' | 'ú' | 'û' | 'ü' => Some(b'u'),
            'ý' | 'ÿ' => Some(b'y'),
            'ž' => Some(b'z'),
            _ => None,
        };
        if let Some(ascii) = base_ascii {
            return self.std14_width(std14, is_times, is_bold, ascii);
        }
        // Non-decomposable Adobe Core-14 AFM widths:
        // (Times-Roman, Times-Bold, Times-Italic, Times-BoldItalic, Helvetica, Helvetica-Bold)
        let (t_ro, t_bo, t_it, t_bi, h_reg, h_bo) = match ch {
            '¡' => (333.0, 333.0, 389.0, 389.0, 333.0, 333.0),
            '¢' | '£' | '¤' | '¥' | '§' | '«' | '»' | 'ƒ' | '†' | '‡' | '€' | '–' => {
                (500.0, 500.0, 500.0, 500.0, 556.0, 556.0)
            }
            '¦' => (200.0, 220.0, 275.0, 220.0, 260.0, 280.0),
            '¨' | '¯' | '´' | '¸' | 'ˆ' | 'ˇ' | '˘' | '˙' | '˚' | '˛' | '˜' | '˝' | '‹' | '›' => {
                (333.0, 333.0, 333.0, 333.0, 333.0, 333.0)
            }
            '©' | '®' => (760.0, 747.0, 760.0, 747.0, 737.0, 737.0),
            'ª' => (276.0, 300.0, 276.0, 266.0, 370.0, 370.0),
            '¬' => (564.0, 570.0, 675.0, 606.0, 584.0, 584.0),
            '°' => (400.0, 400.0, 400.0, 400.0, 400.0, 400.0),
            '±' | '×' | '÷' => (564.0, 570.0, 675.0, 570.0, 584.0, 584.0),
            '¹' | '²' | '³' => (300.0, 300.0, 300.0, 300.0, 333.0, 333.0),
            'µ' => (500.0, 556.0, 500.0, 576.0, 556.0, 611.0),
            '¶' => (453.0, 540.0, 523.0, 500.0, 537.0, 556.0),
            '·' => (250.0, 250.0, 250.0, 250.0, 278.0, 278.0),
            'º' => (310.0, 330.0, 310.0, 300.0, 365.0, 365.0),
            '¼' | '½' | '¾' => (750.0, 750.0, 750.0, 750.0, 834.0, 834.0),
            '¿' => (444.0, 500.0, 500.0, 500.0, 611.0, 611.0),
            'Æ' => (889.0, 1000.0, 889.0, 944.0, 1000.0, 1000.0),
            'Ð' => (722.0, 722.0, 722.0, 722.0, 722.0, 722.0),
            'Ø' => (722.0, 778.0, 722.0, 722.0, 778.0, 778.0),
            'Þ' => (556.0, 611.0, 611.0, 611.0, 667.0, 667.0),
            'ß' => (500.0, 556.0, 500.0, 500.0, 611.0, 611.0),
            'æ' => (667.0, 722.0, 667.0, 722.0, 889.0, 889.0),
            'ð' => (500.0, 500.0, 500.0, 500.0, 556.0, 611.0),
            'ø' => (500.0, 500.0, 500.0, 500.0, 611.0, 611.0),
            'þ' => (500.0, 556.0, 500.0, 500.0, 556.0, 611.0),
            'Ł' => (611.0, 667.0, 556.0, 611.0, 556.0, 611.0),
            'ł' => (278.0, 278.0, 278.0, 278.0, 222.0, 278.0),
            'Œ' => (889.0, 1000.0, 944.0, 944.0, 1000.0, 1000.0),
            'œ' => (722.0, 722.0, 667.0, 722.0, 944.0, 944.0),
            '—' | '…' => (1000.0, 1000.0, 889.0, 1000.0, 1000.0, 1000.0),
            '‘' | '’' | '‚' => (333.0, 333.0, 333.0, 333.0, 222.0, 278.0),
            '“' | '”' | '„' => (444.0, 500.0, 556.0, 500.0, 333.0, 500.0),
            '•' => (350.0, 350.0, 350.0, 350.0, 350.0, 350.0),
            '‰' => (1000.0, 1000.0, 1000.0, 1000.0, 1000.0, 1000.0),
            '⁄' => (167.0, 167.0, 167.0, 167.0, 278.0, 278.0),
            '™' => (980.0, 1000.0, 980.0, 1000.0, 1000.0, 1000.0),
            'ﬁ' | 'ﬂ' => (556.0, 556.0, 500.0, 556.0, 500.0, 611.0),
            _ => return None,
        };
        if is_times {
            Some(if std14.is_bold_italic {
                t_bi
            } else if is_bold {
                t_bo
            } else if std14.is_italic {
                t_it
            } else {
                t_ro
            })
        } else if std14.is_helvetica {
            Some(if is_bold { h_bo } else { h_reg })
        } else {
            None
        }
    }

    /// Standard-14 widths for the WinAnsi punctuation above ASCII.
    ///
    /// The per-family tables in [`Self::std14_width`] run from 32 to 126 and
    /// return `None` past that, so an en dash (150) or em dash (151) falls
    /// through to the generic `default_width` of 550/1000 em. Helvetica advances
    /// an em dash by a full em, so a caption reading
    /// `TABLE 66.01-11(5)-COORDINATES` measured 3.648 pt narrower than its ink
    /// — 3.600 from the em dash, 0.048 from the en dash — and the span ended
    /// short of the run beside it.
    ///
    /// ISO 32000-1:2008 §9.6.2.2 (docs/spec/pdf.md:17706) has the reader supply
    /// the metrics when a Standard-14 dictionary omits `/Widths`; §9.4.4
    /// (:17433) then spends them on the text matrix. Annex D.2 gives the code
    /// for each glyph. Values are the Adobe Core-14 AFM advances — the same
    /// argument `5d711c2e` made for completing these tables across ASCII.
    ///
    /// WinAnsiEncoding names these glyphs at these codes. StandardEncoding is
    /// admitted because Annex D.2 leaves 128..=159 unused there, so a byte in
    /// that range against a Standard-14 font is a producer writing CP1252 and
    /// the decoder already reads it that way. MacRomanEncoding *does* define
    /// that range and keeps the previous behaviour, as does any `/Differences`.
    fn winansi_punctuation_width(
        &self,
        std14: Std14Flags,
        is_times: bool,
        is_bold: bool,
        code: u8,
    ) -> Option<f32> {
        // The two encodings put these glyphs at different codes, so which
        // encoding is named decides which codes mean what. Annex D.2 lists
        // both: WinAnsi has the em dash at 151, StandardEncoding at 208.
        let is_italic = std14.is_italic || std14.is_bold_italic;
        let endash = if is_times { 500.0 } else { 556.0 };
        let emdash = if is_times && is_italic && !is_bold {
            889.0
        } else {
            1000.0
        };
        let ellipsis = emdash;
        let quotedbl = match (is_times, is_bold, is_italic) {
            (true, false, true) => 556.0,
            (true, true, true) => 500.0,
            (true, _, _) => 444.0,
            (false, true, _) => 500.0,
            (false, false, _) => 333.0,
        };
        let quotesingle = if is_times {
            333.0
        } else if is_bold {
            278.0
        } else {
            222.0
        };
        let Encoding::Standard(name) = &self.encoding else {
            return None;
        };
        Some(match (name.as_str(), code) {
            // WinAnsiEncoding: the CP1252 punctuation block.
            ("WinAnsiEncoding", 150) => endash,
            ("WinAnsiEncoding", 151) => emdash,
            ("WinAnsiEncoding", 133) => ellipsis,
            ("WinAnsiEncoding", 149) => 350.0,
            ("WinAnsiEncoding", 145 | 146) => quotesingle,
            ("WinAnsiEncoding", 147 | 148) => quotedbl,
            // StandardEncoding places the same glyphs elsewhere entirely.
            ("StandardEncoding", 177) => endash,
            ("StandardEncoding", 208) => emdash,
            ("StandardEncoding", 188) => ellipsis,
            ("StandardEncoding", 183) => 350.0,
            ("StandardEncoding", 170) => quotedbl,
            ("StandardEncoding", 186) => quotedbl,
            _ => return None,
        })
    }

    /// Classify `base_font` against the Standard-14 set (ISO 32000-1 Annex D).
    /// `None` when the font is not one of the width-bearing standard families.
    fn classify_std14(&self) -> Option<Std14Flags> {
        // F13 fix: use exact match against the canonical 14 standard PDF font names
        // after stripping any SUBSET+ prefix (e.g. "ABCDEF+Helvetica" → "Helvetica").
        // `contains` would incorrectly match "HelveticaCorp-Custom" as Helvetica.
        let raw_name = &self.base_font;
        let name: &str = if let Some(idx) = raw_name.find('+') {
            // Strip subset prefix: the part after '+' is the actual font name
            let suffix = &raw_name[idx + 1..];
            if suffix.is_empty() {
                raw_name
            } else {
                suffix
            }
        } else {
            raw_name
        };
        // Canonical Standard-14 font names per ISO 32000-1 Annex D.
        // "Helvetica-Oblique" is the name used by virtually all real-world PDFs;
        // the spec's canonical PostScript name is "HelveticaOblique" (no hyphen).
        // Both are accepted.
        const STANDARD_14: &[&str] = &[
            "Courier",
            "Courier-Bold",
            "Courier-BoldOblique",
            "Courier-Oblique",
            "Helvetica",
            "Helvetica-Bold",
            "Helvetica-BoldOblique",
            "Helvetica-Oblique",
            "HelveticaOblique",
            "Times-Roman",
            "Times-Bold",
            "Times-BoldItalic",
            "Times-Italic",
            "Symbol",
            "ZapfDingbats",
        ];
        if !STANDARD_14.contains(&name) {
            return None;
        }
        let is_times = name.starts_with("Times");
        let is_helvetica = name.starts_with("Helvetica");
        let is_courier = name.starts_with("Courier");

        if !is_times && !is_helvetica && !is_courier {
            return None;
        }

        Some(Std14Flags {
            is_times,
            is_courier,
            is_bold: name.contains("Bold"),
            is_bold_italic: name.contains("BoldItalic"),
            is_helvetica,
            is_italic: name.contains("Italic"),
        })
    }

    /// Standard-14 width tables, keyed off the memoized classification.
    fn std14_width(
        &self,
        std14: Std14Flags,
        is_times: bool,
        is_bold: bool,
        code: u8,
    ) -> Option<f32> {
        // Times-Roman / Times-Bold / Times-BoldItalic standard widths (Adobe AFM metrics)
        if is_times {
            if std14.is_bold_italic {
                // Times-BoldItalic widths (Adobe Core 14 Fonts AFM).
                return Some(match code {
                    32 => 250.0,
                    33 => 389.0,
                    34 => 555.0,
                    35 => 500.0,
                    36 => 500.0,
                    37 => 833.0,
                    38 => 778.0,
                    39 => 333.0,
                    40 => 333.0,
                    41 => 333.0,
                    42 => 500.0,
                    43 => 570.0,
                    44 => 250.0,
                    45 => 333.0,
                    46 => 250.0,
                    47 => 278.0,
                    48..=57 => 500.0,
                    58 => 333.0,
                    59 => 333.0,
                    60 => 570.0,
                    61 => 570.0,
                    62 => 570.0,
                    63 => 500.0,
                    64 => 832.0,
                    65 => 667.0,
                    66 => 667.0,
                    67 => 667.0,
                    68 => 722.0,
                    69 => 667.0,
                    70 => 667.0,
                    71 => 722.0,
                    72 => 778.0,
                    73 => 389.0,
                    74 => 500.0,
                    75 => 667.0,
                    76 => 611.0,
                    77 => 889.0,
                    78 => 722.0,
                    79 => 722.0,
                    80 => 611.0,
                    81 => 722.0,
                    82 => 667.0,
                    83 => 556.0,
                    84 => 611.0,
                    85 => 722.0,
                    86 => 667.0,
                    87 => 889.0,
                    88 => 667.0,
                    89 => 611.0,
                    90 => 611.0,
                    91 => 333.0,
                    92 => 278.0,
                    93 => 333.0,
                    94 => 570.0,
                    95 => 500.0,
                    96 => 333.0, // StandardEncoding: quoteleft, not grave
                    97 => 500.0,
                    98 => 500.0,
                    99 => 444.0,
                    100 => 500.0,
                    101 => 444.0,
                    102 => 333.0,
                    103 => 500.0,
                    104 => 556.0,
                    105 => 278.0,
                    106 => 278.0,
                    107 => 500.0,
                    108 => 278.0,
                    109 => 778.0,
                    110 => 556.0,
                    111 => 500.0,
                    112 => 500.0,
                    113 => 500.0,
                    114 => 389.0,
                    115 => 389.0,
                    116 => 278.0,
                    117 => 556.0,
                    118 => 444.0,
                    119 => 667.0,
                    120 => 500.0,
                    121 => 444.0,
                    122 => 389.0,
                    123 => 348.0,
                    124 => 220.0,
                    125 => 348.0,
                    126 => 570.0,
                    _ => return None,
                });
            }
            if is_bold {
                // Times-Bold widths (Adobe Core 14 Fonts AFM).
                return Some(match code {
                    32 => 250.0,
                    33 => 333.0,
                    34 => 555.0,
                    35 => 500.0,
                    36 => 500.0,
                    37 => 1000.0,
                    38 => 833.0,
                    39 => 333.0,
                    40 => 333.0,
                    41 => 333.0,
                    42 => 500.0,
                    43 => 570.0,
                    44 => 250.0,
                    45 => 333.0,
                    46 => 250.0,
                    47 => 278.0,
                    48..=57 => 500.0,
                    58 => 333.0,
                    59 => 333.0,
                    60 => 570.0,
                    61 => 570.0,
                    62 => 570.0,
                    63 => 500.0,
                    64 => 930.0,
                    65 => 722.0,
                    66 => 667.0,
                    67 => 722.0,
                    68 => 722.0,
                    69 => 667.0,
                    70 => 611.0,
                    71 => 778.0,
                    72 => 778.0,
                    73 => 389.0,
                    74 => 500.0,
                    75 => 778.0,
                    76 => 667.0,
                    77 => 944.0,
                    78 => 722.0,
                    79 => 778.0,
                    80 => 611.0,
                    81 => 778.0,
                    82 => 722.0,
                    83 => 556.0,
                    84 => 667.0,
                    85 => 722.0,
                    86 => 722.0,
                    87 => 1000.0,
                    88 => 722.0,
                    89 => 722.0,
                    90 => 667.0,
                    91 => 333.0,
                    92 => 278.0,
                    93 => 333.0,
                    94 => 581.0,
                    95 => 500.0,
                    96 => 333.0, // StandardEncoding: quoteleft, not grave
                    97 => 500.0,
                    98 => 556.0,
                    99 => 444.0,
                    100 => 556.0,
                    101 => 444.0,
                    102 => 333.0,
                    103 => 500.0,
                    104 => 556.0,
                    105 => 278.0,
                    106 => 333.0,
                    107 => 556.0,
                    108 => 278.0,
                    109 => 833.0,
                    110 => 556.0,
                    111 => 500.0,
                    112 => 556.0,
                    113 => 556.0,
                    114 => 444.0,
                    115 => 389.0,
                    116 => 333.0,
                    117 => 556.0,
                    118 => 500.0,
                    119 => 722.0,
                    120 => 500.0,
                    121 => 500.0,
                    122 => 444.0,
                    123 => 394.0,
                    124 => 220.0,
                    125 => 394.0,
                    126 => 520.0,
                    _ => return None,
                });
            }
            if std14.is_italic {
                // Times-Italic widths (Adobe Core 14 Fonts AFM).
                return Some(match code {
                    32 => 250.0,
                    33 => 333.0,
                    34 => 420.0,
                    35 => 500.0,
                    36 => 500.0,
                    37 => 833.0,
                    38 => 778.0,
                    39 => 333.0,
                    40 => 333.0,
                    41 => 333.0,
                    42 => 500.0,
                    43 => 675.0,
                    44 => 250.0,
                    45 => 333.0,
                    46 => 250.0,
                    47 => 278.0,
                    48..=57 => 500.0,
                    58 => 333.0,
                    59 => 333.0,
                    60 => 675.0,
                    61 => 675.0,
                    62 => 675.0,
                    63 => 500.0,
                    64 => 920.0,
                    65 => 611.0,
                    66 => 611.0,
                    67 => 667.0,
                    68 => 722.0,
                    69 => 611.0,
                    70 => 611.0,
                    71 => 722.0,
                    72 => 722.0,
                    73 => 333.0,
                    74 => 444.0,
                    75 => 667.0,
                    76 => 556.0,
                    77 => 833.0,
                    78 => 667.0,
                    79 => 722.0,
                    80 => 611.0,
                    81 => 722.0,
                    82 => 611.0,
                    83 => 500.0,
                    84 => 556.0,
                    85 => 722.0,
                    86 => 611.0,
                    87 => 833.0,
                    88 => 611.0,
                    89 => 556.0,
                    90 => 556.0,
                    91 => 389.0,
                    92 => 278.0,
                    93 => 389.0,
                    94 => 422.0,
                    95 => 500.0,
                    96 => 333.0, // StandardEncoding: quoteleft, not grave
                    97 => 500.0,
                    98 => 500.0,
                    99 => 444.0,
                    100 => 500.0,
                    101 => 444.0,
                    102 => 278.0,
                    103 => 500.0,
                    104 => 500.0,
                    105 => 278.0,
                    106 => 278.0,
                    107 => 444.0,
                    108 => 278.0,
                    109 => 722.0,
                    110 => 500.0,
                    111 => 500.0,
                    112 => 500.0,
                    113 => 500.0,
                    114 => 389.0,
                    115 => 389.0,
                    116 => 278.0,
                    117 => 500.0,
                    118 => 444.0,
                    119 => 667.0,
                    120 => 444.0,
                    121 => 444.0,
                    122 => 389.0,
                    123 => 400.0,
                    124 => 275.0,
                    125 => 400.0,
                    126 => 541.0,
                    _ => return None,
                });
            }
            return Some(match code {
                32 => 250.0,
                33 => 333.0,
                34 => 408.0,
                35 => 500.0,
                36 => 500.0,
                37 => 833.0,
                38 => 778.0,
                39 => 333.0,
                40 => 333.0,
                41 => 333.0,
                42 => 500.0,
                43 => 564.0,
                44 => 250.0,
                45 => 333.0,
                46 => 250.0,
                47 => 278.0,
                48 => 500.0,
                49 => 500.0,
                50 => 500.0,
                51 => 500.0,
                52 => 500.0,
                53 => 500.0,
                54 => 500.0,
                55 => 500.0,
                56 => 500.0,
                57 => 500.0,
                58 => 278.0,
                59 => 278.0,
                60 => 564.0,
                61 => 564.0,
                62 => 564.0,
                63 => 444.0,
                64 => 921.0,
                65 => 722.0,
                66 => 667.0,
                67 => 667.0,
                68 => 722.0,
                69 => 611.0,
                70 => 556.0,
                71 => 722.0,
                72 => 722.0,
                73 => 333.0,
                74 => 389.0,
                75 => 722.0,
                76 => 611.0,
                77 => 889.0,
                78 => 722.0,
                79 => 722.0,
                80 => 556.0,
                81 => 722.0,
                82 => 667.0,
                83 => 556.0,
                84 => 611.0,
                85 => 722.0,
                86 => 722.0,
                87 => 944.0,
                88 => 722.0,
                89 => 722.0,
                90 => 611.0,
                91 => 333.0,
                92 => 278.0,
                93 => 333.0,
                94 => 469.0,
                95 => 500.0,
                96 => 333.0, // StandardEncoding: quoteleft, not grave
                97 => 444.0,
                98 => 500.0,
                99 => 444.0,
                100 => 500.0,
                101 => 444.0,
                102 => 333.0,
                103 => 500.0,
                104 => 500.0,
                105 => 278.0,
                106 => 278.0,
                107 => 500.0,
                108 => 278.0,
                109 => 778.0,
                110 => 500.0,
                111 => 500.0,
                112 => 500.0,
                113 => 500.0,
                114 => 333.0,
                115 => 389.0,
                116 => 278.0,
                117 => 500.0,
                118 => 500.0,
                119 => 722.0,
                120 => 500.0,
                121 => 500.0,
                122 => 444.0,
                123 => 480.0,
                124 => 200.0,
                125 => 480.0,
                126 => 541.0,
                _ => return None,
            });
        }

        // Helvetica / Helvetica-Bold standard widths (Adobe AFM metrics)
        if std14.is_helvetica {
            if is_bold {
                // Helvetica-Bold / Helvetica-BoldOblique widths (Adobe Core 14 Fonts AFM).
                return Some(match code {
                    32 => 278.0,
                    33 => 333.0,
                    34 => 474.0,
                    35 => 556.0,
                    36 => 556.0,
                    37 => 889.0,
                    38 => 722.0,
                    39 => 278.0, // StandardEncoding: quoteright, not quotesingle
                    40 => 333.0,
                    41 => 333.0,
                    42 => 389.0,
                    43 => 584.0,
                    44 => 278.0,
                    45 => 333.0,
                    46 => 278.0,
                    47 => 278.0,
                    48..=57 => 556.0,
                    58 => 333.0,
                    59 => 333.0,
                    60 => 584.0,
                    61 => 584.0,
                    62 => 584.0,
                    63 => 611.0,
                    64 => 975.0,
                    65 => 722.0,
                    66 => 722.0,
                    67 => 722.0,
                    68 => 722.0,
                    69 => 667.0,
                    70 => 611.0,
                    71 => 778.0,
                    72 => 722.0,
                    73 => 278.0,
                    74 => 556.0,
                    75 => 722.0,
                    76 => 611.0,
                    77 => 833.0,
                    78 => 722.0,
                    79 => 778.0,
                    80 => 667.0,
                    81 => 778.0,
                    82 => 722.0,
                    83 => 667.0,
                    84 => 611.0,
                    85 => 722.0,
                    86 => 667.0,
                    87 => 944.0,
                    88 => 667.0,
                    89 => 667.0,
                    90 => 611.0,
                    91 => 333.0,
                    92 => 278.0,
                    93 => 333.0,
                    94 => 584.0,
                    95 => 556.0,
                    96 => 278.0, // StandardEncoding: quoteleft, not grave
                    97 => 556.0,
                    98 => 611.0,
                    99 => 556.0,
                    100 => 611.0,
                    101 => 556.0,
                    102 => 333.0,
                    103 => 611.0,
                    104 => 611.0,
                    105 => 278.0,
                    106 => 278.0,
                    107 => 556.0,
                    108 => 278.0,
                    109 => 889.0,
                    110 => 611.0,
                    111 => 611.0,
                    112 => 611.0,
                    113 => 611.0,
                    114 => 389.0,
                    115 => 556.0,
                    116 => 333.0,
                    117 => 611.0,
                    118 => 556.0,
                    119 => 778.0,
                    120 => 556.0,
                    121 => 556.0,
                    122 => 500.0,
                    123 => 389.0,
                    124 => 280.0,
                    125 => 389.0,
                    126 => 584.0,
                    _ => return None,
                });
            }
            return Some(match code {
                32 => 278.0,
                33 => 278.0,
                34 => 355.0,
                35 => 556.0,
                36 => 556.0,
                37 => 889.0,
                38 => 667.0,
                39 => 222.0, // StandardEncoding: quoteright, not quotesingle
                40 => 333.0,
                41 => 333.0,
                42 => 389.0,
                43 => 584.0,
                44 => 278.0,
                45 => 333.0,
                46 => 278.0,
                47 => 278.0,
                48..=57 => 556.0, // digits
                58 => 278.0,
                59 => 278.0,
                60 => 584.0,
                61 => 584.0,
                62 => 584.0,
                63 => 556.0,
                64 => 1015.0,
                65 => 667.0,
                66 => 667.0,
                67 => 722.0,
                68 => 722.0,
                69 => 667.0,
                70 => 611.0,
                71 => 778.0,
                72 => 722.0,
                73 => 278.0,
                74 => 500.0,
                75 => 667.0,
                76 => 556.0,
                77 => 833.0,
                78 => 722.0,
                79 => 778.0,
                80 => 667.0,
                81 => 778.0,
                82 => 722.0,
                83 => 667.0,
                84 => 611.0,
                85 => 722.0,
                86 => 667.0,
                87 => 944.0,
                88 => 667.0,
                89 => 667.0,
                90 => 611.0,
                91 => 278.0,
                92 => 278.0,
                93 => 278.0,
                94 => 469.0,
                95 => 556.0,
                96 => 222.0, // StandardEncoding: quoteleft, not grave
                97 => 556.0,
                98 => 556.0,
                99 => 500.0,
                100 => 556.0,
                101 => 556.0,
                102 => 278.0,
                103 => 556.0,
                104 => 556.0,
                105 => 222.0,
                106 => 222.0,
                107 => 500.0,
                108 => 222.0,
                109 => 833.0,
                110 => 556.0,
                111 => 556.0,
                112 => 556.0,
                113 => 556.0,
                114 => 333.0,
                115 => 500.0,
                116 => 278.0,
                117 => 556.0,
                118 => 500.0,
                119 => 722.0,
                120 => 500.0,
                121 => 500.0,
                122 => 500.0, // Adobe AFM: Helvetica z is 500; 444 is the Times value
                123 => 334.0,
                124 => 260.0,
                125 => 334.0,
                126 => 584.0,
                _ => return None,
            });
        }
        None
    }

    /// Get the width of the space glyph (U+0020) in font units.
    ///
    /// Returns the width in 1000ths of em per PDF spec Section 9.7.4.
    /// Used for font-aware spacing threshold calculations.
    ///
    /// Per PDF Spec Section 9.4.4, word spacing should be based on actual font metrics
    /// rather than fixed ratios. This method returns the actual space glyph width,
    /// which is used to compute adaptive TJ offset thresholds that account for
    /// different font sizes and families.
    ///
    /// # Returns
    ///
    /// The width of the space character (code 0x20) in 1000ths of em. When no
    /// real space glyph is defined — a simple font with a near-zero 0x20, or a
    /// CID font with no explicit /W entry for 0x20 — returns the 0.25 em (250)
    /// typographic default rather than the font's (often much wider) /DW.
    pub fn get_space_glyph_width(&self) -> f32 {
        // The space advance feeds the caller's geometric word-gap threshold
        // (threshold = space_width × ratio); a value that is not actually the
        // space glyph's advance skews that threshold and mis-detects word
        // boundaries.
        //
        // Type0 (CID-keyed) fonts under Identity-H/V — the encoding of nearly
        // every embedded subset — map character code 0x20 to CID 32, an
        // arbitrary font-internal glyph, NOT the space. The space glyph, if
        // present, lives at a CID reached through the font's CMap / ToUnicode,
        // never at code 0x20 (ISO 32000-2 §9.7.5.2, §9.10.2). So `cid_widths`
        // keyed by 0x20 is the advance of whatever glyph sits at CID 32 —
        // frequently ~0.5 em+ (TimesNewRomanPSMT reports 563) — and feeding it
        // into the threshold makes it so wide that real justified word gaps
        // fall below it and adjacent words glue together ("All rights reserved"
        // -> "Allrightsreserved", #803). For Identity-encoded Type0 fonts,
        // ignore code 0x20 entirely and use the 0.25 em typographic default.
        if self.subtype == "Type0" {
            if matches!(self.encoding, Encoding::Identity) {
                return 250.0;
            }
            // Non-Identity predefined CMap (e.g. 90ms-RKSJ-H): code 0x20 can map
            // to a real space CID, so an explicit /W entry is meaningful.
            return match self.cid_widths.as_ref().and_then(|w| w.get(&0x20)) {
                Some(&w) if w >= 50.0 => w,
                _ => 250.0,
            };
        }
        // The space of a simple font is the code that its encoding or its
        // ToUnicode map reads as U+0020 (ISO 32000-1, 9.6.6, 9.10.2), which
        // is 0x20 unless the font says otherwise. A subset that its writer
        // numbers anew from 1 (Prince, for one) puts the space at another code
        // and a letter at 0x20; that letter's width, often twice a space's,
        // made justified word gaps fall below the threshold and the words
        // glue. Such a font with no space at all gets the default below.
        let table = self.get_byte_to_char_table();
        let code = if table[0x20] == '\0' || table[0x20].is_whitespace() {
            0x20
        } else {
            match table.iter().position(|&c| c == ' ') {
                Some(code) => code as u16,
                None => return 250.0,
            }
        };
        // Modified by DocTwill: a list of widths that begins behind the blank says
        // nothing about it, and the width for codes without one is that of a letter.
        let listed = self
            .listed_width(code)
            .or_else(|| self.get_standard_font_width(code))
            .or_else(|| *self.blank_memo.get_or_init(|| self.usual_blank()));
        let w = listed.unwrap_or(self.default_width);
        // Many simple subset fonts (notably shaped Arabic from Chrome /
        // browser print) omit a glyph for code 0x20 entirely, so this returns
        // ~0. A zero width collapses the threshold to 0, so *every* inter-glyph
        // kerning gap is read as a word boundary and cursive Arabic words
        // shatter into single letters. Fall back to a typographic
        // default of 0.25 em (250 font units) — the same value
        // `should_insert_space` uses when the font is absent.
        if w < 50.0 {
            250.0
        } else {
            w
        }
    }

    /// The width that a simple font lists for a code.
    fn listed_width(&self, code: u16) -> Option<f32> {
        let at = usize::from(code).checked_sub(self.first_char? as usize)?;
        self.widths.as_ref()?.get(at).copied()
    }

    /// The blank of a font that does not state its width. A typeface makes it half
    /// as wide as its small letters or its digits, and 0.4 as wide as its capitals:
    /// 0.53, 0.50 and 0.41 in the middle of 11,600 fonts that state both. Where all
    /// letters are equally wide, the blank is too.
    fn usual_blank(&self) -> Option<f32> {
        let table = self.get_byte_to_char_table();
        let of = |kind: fn(&char) -> bool, share: f32| {
            let listed = |(code, c)| {
                self.listed_width(code as u16)
                    .filter(|w| kind(c) && *w > 0.0)
            };
            let widths: Vec<f32> = table.iter().enumerate().filter_map(listed).collect();
            let mean = widths.iter().sum::<f32>() / widths.len() as f32;
            let equal = widths.len() > 2 && widths.iter().all(|w| (w - mean).abs() < 1.0);
            let share = if equal { 1.0 } else { share };
            (!widths.is_empty()).then(|| (mean * share).clamp(200.0, 600.0))
        };
        of(char::is_ascii_lowercase, 0.5)
            .or_else(|| of(char::is_ascii_uppercase, 0.4))
            .or_else(|| of(char::is_ascii_digit, 0.5))
    }

    /// Map a Glyph ID (GID) to a standard PostScript glyph name.
    ///
    /// This is used as a fallback for Type0 fonts without ToUnicode CMaps.
    /// For ASCII range GIDs (32-126), maps to standard PostScript glyph names
    /// that can be looked up in the Adobe Glyph List.
    ///
    /// Phase 1.2: Adobe Glyph List Fallback
    ///
    /// # Arguments
    ///
    /// * `gid` - The Glyph ID to map (typically 0x20-0x7E for ASCII)
    ///
    /// # Returns
    ///
    /// The standard glyph name if GID is in the ASCII range, None otherwise
    pub fn gid_to_standard_glyph_name(gid: u16) -> Option<&'static str> {
        // Map GIDs to standard PostScript glyph names across multiple ranges:
        // - ASCII printable range (0x20-0x7E)
        // - Extended Latin / Windows-1252 range (0x80-0xFF)
        // - Latin-1 Supplement range (0xA0-0xFF)
        match gid {
            // Control characters and whitespace (32-33)
            0x20 => Some("space"),
            0x21 => Some("exclam"),
            0x22 => Some("quotedbl"),
            0x23 => Some("numbersign"),
            0x24 => Some("dollar"),
            0x25 => Some("percent"),
            0x26 => Some("ampersand"),
            0x27 => Some("quoteright"),
            0x28 => Some("parenleft"),
            0x29 => Some("parenright"),
            0x2A => Some("asterisk"),
            0x2B => Some("plus"),
            0x2C => Some("comma"),
            0x2D => Some("hyphen"),
            0x2E => Some("period"),
            0x2F => Some("slash"),
            // Digits (48-57)
            0x30 => Some("zero"),
            0x31 => Some("one"),
            0x32 => Some("two"),
            0x33 => Some("three"),
            0x34 => Some("four"),
            0x35 => Some("five"),
            0x36 => Some("six"),
            0x37 => Some("seven"),
            0x38 => Some("eight"),
            0x39 => Some("nine"),
            // Punctuation (58-64)
            0x3A => Some("colon"),
            0x3B => Some("semicolon"),
            0x3C => Some("less"),
            0x3D => Some("equal"),
            0x3E => Some("greater"),
            0x3F => Some("question"),
            0x40 => Some("at"),
            // Uppercase letters (65-90)
            0x41 => Some("A"),
            0x42 => Some("B"),
            0x43 => Some("C"),
            0x44 => Some("D"),
            0x45 => Some("E"),
            0x46 => Some("F"),
            0x47 => Some("G"),
            0x48 => Some("H"),
            0x49 => Some("I"),
            0x4A => Some("J"),
            0x4B => Some("K"),
            0x4C => Some("L"),
            0x4D => Some("M"),
            0x4E => Some("N"),
            0x4F => Some("O"),
            0x50 => Some("P"),
            0x51 => Some("Q"),
            0x52 => Some("R"),
            0x53 => Some("S"),
            0x54 => Some("T"),
            0x55 => Some("U"),
            0x56 => Some("V"),
            0x57 => Some("W"),
            0x58 => Some("X"),
            0x59 => Some("Y"),
            0x5A => Some("Z"),
            // Brackets (91-96)
            0x5B => Some("bracketleft"),
            0x5C => Some("backslash"),
            0x5D => Some("bracketright"),
            0x5E => Some("asciicircum"),
            0x5F => Some("underscore"),
            0x60 => Some("quoteleft"),
            // Lowercase letters (97-122)
            0x61 => Some("a"),
            0x62 => Some("b"),
            0x63 => Some("c"),
            0x64 => Some("d"),
            0x65 => Some("e"),
            0x66 => Some("f"),
            0x67 => Some("g"),
            0x68 => Some("h"),
            0x69 => Some("i"),
            0x6A => Some("j"),
            0x6B => Some("k"),
            0x6C => Some("l"),
            0x6D => Some("m"),
            0x6E => Some("n"),
            0x6F => Some("o"),
            0x70 => Some("p"),
            0x71 => Some("q"),
            0x72 => Some("r"),
            0x73 => Some("s"),
            0x74 => Some("t"),
            0x75 => Some("u"),
            0x76 => Some("v"),
            0x77 => Some("w"),
            0x78 => Some("x"),
            0x79 => Some("y"),
            0x7A => Some("z"),
            // Braces (123-126)
            0x7B => Some("braceleft"),
            0x7C => Some("bar"),
            0x7D => Some("braceright"),
            0x7E => Some("asciitilde"),

            // ==================================================================================
            // Extended Latin / Windows-1252 range (0x80-0xFF)
            // ==================================================================================
            // These mappings cover the extended ASCII characters commonly found in Western
            // European PDFs. When a Type0 font with Identity CMap encounters these GIDs,
            // we map them to their standard PostScript glyph names for AGL lookup.
            //
            // Per PDF Spec ISO 32000-1:2008 Section 9.10.2, when ToUnicode CMap is unavailable,
            // readers may use glyph name lookup as a fallback mechanism.

            // 0x80-0x8F: Windows-1252 extended control characters and symbols
            0x80 => Some("euro"), // U+20AC (Euro sign)
            // 0x81: undefined in Windows-1252
            0x82 => Some("quotesinglbase"), // U+201A (Single low quotation mark)
            0x83 => Some("florin"),         // U+0192 (Latin small letter f with hook)
            0x84 => Some("quotedblbase"),   // U+201E (Double low quotation mark)
            0x85 => Some("ellipsis"),       // U+2026 (Horizontal ellipsis)
            0x86 => Some("dagger"),         // U+2020 (Dagger)
            0x87 => Some("daggerdbl"),      // U+2021 (Double dagger)
            0x88 => Some("circumflex"),     // U+02C6 (Modifier letter circumflex accent)
            0x89 => Some("perthousand"),    // U+2030 (Per mille sign)
            0x8A => Some("Scaron"),         // U+0160 (Latin capital letter S with caron)
            0x8B => Some("guilsinglleft"),  // U+2039 (Single left-pointing angle quotation mark)
            0x8C => Some("OE"),             // U+0152 (Latin capital ligature OE)
            // 0x8D: undefined in Windows-1252
            0x8E => Some("Zcaron"), // U+017D (Latin capital letter Z with caron)
            // 0x8F: undefined in Windows-1252

            // 0x90-0x9F: Windows-1252 smart quotes, dashes, and accents
            // 0x90: undefined in Windows-1252
            0x91 => Some("quoteleft"), // U+2018 (Left single quotation mark)
            0x92 => Some("quoteright"), // U+2019 (Right single quotation mark)
            0x93 => Some("quotedblleft"), // U+201C (Left double quotation mark)
            0x94 => Some("quotedblright"), // U+201D (Right double quotation mark)
            0x95 => Some("bullet"),    // U+2022 (Bullet)
            0x96 => Some("endash"),    // U+2013 (En dash)
            0x97 => Some("emdash"),    // U+2014 (Em dash)
            0x98 => Some("tilde"),     // U+02DC (Small tilde)
            0x99 => Some("trademark"), // U+2122 (Trade mark sign)
            0x9A => Some("scaron"),    // U+0161 (Latin small letter s with caron)
            0x9B => Some("guilsinglright"), // U+203A (Single right-pointing angle quotation mark)
            0x9C => Some("oe"),        // U+0153 (Latin small ligature oe)
            // 0x9D: undefined in Windows-1252
            0x9E => Some("zcaron"), // U+017E (Latin small letter z with caron)
            0x9F => Some("Ydieresis"), // U+0178 (Latin capital letter Y with diaeresis)

            // 0xA0-0xFF: Latin-1 Supplement (ISO 8859-1)
            // Most of these are direct character mappings (À-ÿ)
            // Implement programmatically for common characters and fallback to glyph name generation
            0xA0 => Some("space"),          // U+00A0 (No-break space)
            0xA1 => Some("exclamdown"),     // U+00A1 (Inverted exclamation mark)
            0xA2 => Some("cent"),           // U+00A2 (Cent sign)
            0xA3 => Some("sterling"),       // U+00A3 (Pound sign)
            0xA4 => Some("currency"),       // U+00A4 (Currency sign)
            0xA5 => Some("yen"),            // U+00A5 (Yen sign)
            0xA6 => Some("brokenbar"),      // U+00A6 (Broken bar)
            0xA7 => Some("section"),        // U+00A7 (Section sign)
            0xA8 => Some("dieresis"),       // U+00A8 (Diaeresis)
            0xA9 => Some("copyright"),      // U+00A9 (Copyright sign)
            0xAA => Some("ordfeminine"),    // U+00AA (Feminine ordinal indicator)
            0xAB => Some("guillemotleft"),  // U+00AB (Left-pointing double angle quotation mark)
            0xAC => Some("logicalnot"),     // U+00AC (Not sign)
            0xAD => Some("uni00AD"),        // U+00AD (Soft hyphen)
            0xAE => Some("registered"),     // U+00AE (Registered sign)
            0xAF => Some("macron"),         // U+00AF (Macron)
            0xB0 => Some("degree"),         // U+00B0 (Degree sign)
            0xB1 => Some("plusminus"),      // U+00B1 (Plus-minus sign)
            0xB2 => Some("twosuperior"),    // U+00B2 (Superscript two)
            0xB3 => Some("threesuperior"),  // U+00B3 (Superscript three)
            0xB4 => Some("acute"),          // U+00B4 (Acute accent)
            0xB5 => Some("mu"),             // U+00B5 (Micro sign)
            0xB6 => Some("paragraph"),      // U+00B6 (Pilcrow)
            0xB7 => Some("middot"),         // U+00B7 (Middle dot)
            0xB8 => Some("cedilla"),        // U+00B8 (Cedilla)
            0xB9 => Some("onesuperior"),    // U+00B9 (Superscript one)
            0xBA => Some("ordmasculine"),   // U+00BA (Masculine ordinal indicator)
            0xBB => Some("guillemotright"), // U+00BB (Right-pointing double angle quotation mark)
            0xBC => Some("onequarter"),     // U+00BC (Vulgar fraction one quarter)
            0xBD => Some("onehalf"),        // U+00BD (Vulgar fraction one half)
            0xBE => Some("threequarters"),  // U+00BE (Vulgar fraction three quarters)
            0xBF => Some("questiondown"),   // U+00BF (Inverted question mark)

            // 0xC0-0xFE: Latin-1 Supplement letters (À-þ)
            // These map directly to their Unicode equivalents via standard PostScript names
            // Format: glyph name is the Unicode character itself (e.g., "Agrave" for U+00C0)
            0xC0 => Some("Agrave"), // U+00C0 (Latin capital letter A with grave)
            0xC1 => Some("Aacute"), // U+00C1 (Latin capital letter A with acute)
            0xC2 => Some("Acircumflex"), // U+00C2 (Latin capital letter A with circumflex)
            0xC3 => Some("Atilde"), // U+00C3 (Latin capital letter A with tilde)
            0xC4 => Some("Adieresis"), // U+00C4 (Latin capital letter A with diaeresis)
            0xC5 => Some("Aring"),  // U+00C5 (Latin capital letter A with ring above)
            0xC6 => Some("AE"),     // U+00C6 (Latin capital letter AE)
            0xC7 => Some("Ccedilla"), // U+00C7 (Latin capital letter C with cedilla)
            0xC8 => Some("Egrave"), // U+00C8 (Latin capital letter E with grave)
            0xC9 => Some("Eacute"), // U+00C9 (Latin capital letter E with acute)
            0xCA => Some("Ecircumflex"), // U+00CA (Latin capital letter E with circumflex)
            0xCB => Some("Edieresis"), // U+00CB (Latin capital letter E with diaeresis)
            0xCC => Some("Igrave"), // U+00CC (Latin capital letter I with grave)
            0xCD => Some("Iacute"), // U+00CD (Latin capital letter I with acute)
            0xCE => Some("Icircumflex"), // U+00CE (Latin capital letter I with circumflex)
            0xCF => Some("Idieresis"), // U+00CF (Latin capital letter I with diaeresis)
            0xD0 => Some("Eth"),    // U+00D0 (Latin capital letter Eth)
            0xD1 => Some("Ntilde"), // U+00D1 (Latin capital letter N with tilde)
            0xD2 => Some("Ograve"), // U+00D2 (Latin capital letter O with grave)
            0xD3 => Some("Oacute"), // U+00D3 (Latin capital letter O with acute)
            0xD4 => Some("Ocircumflex"), // U+00D4 (Latin capital letter O with circumflex)
            0xD5 => Some("Otilde"), // U+00D5 (Latin capital letter O with tilde)
            0xD6 => Some("Odieresis"), // U+00D6 (Latin capital letter O with diaeresis)
            0xD7 => Some("multiply"), // U+00D7 (Multiplication sign)
            0xD8 => Some("Oslash"), // U+00D8 (Latin capital letter O with stroke)
            0xD9 => Some("Ugrave"), // U+00D9 (Latin capital letter U with grave)
            0xDA => Some("Uacute"), // U+00DA (Latin capital letter U with acute)
            0xDB => Some("Ucircumflex"), // U+00DB (Latin capital letter U with circumflex)
            0xDC => Some("Udieresis"), // U+00DC (Latin capital letter U with diaeresis)
            0xDD => Some("Yacute"), // U+00DD (Latin capital letter Y with acute)
            0xDE => Some("Thorn"),  // U+00DE (Latin capital letter Thorn)
            0xDF => Some("germandbls"), // U+00DF (Latin small letter sharp s)
            0xE0 => Some("agrave"), // U+00E0 (Latin small letter a with grave)
            0xE1 => Some("aacute"), // U+00E1 (Latin small letter a with acute)
            0xE2 => Some("acircumflex"), // U+00E2 (Latin small letter a with circumflex)
            0xE3 => Some("atilde"), // U+00E3 (Latin small letter a with tilde)
            0xE4 => Some("adieresis"), // U+00E4 (Latin small letter a with diaeresis)
            0xE5 => Some("aring"),  // U+00E5 (Latin small letter a with ring above)
            0xE6 => Some("ae"),     // U+00E6 (Latin small letter ae)
            0xE7 => Some("ccedilla"), // U+00E7 (Latin small letter c with cedilla)
            0xE8 => Some("egrave"), // U+00E8 (Latin small letter e with grave)
            0xE9 => Some("eacute"), // U+00E9 (Latin small letter e with acute)
            0xEA => Some("ecircumflex"), // U+00EA (Latin small letter e with circumflex)
            0xEB => Some("edieresis"), // U+00EB (Latin small letter e with diaeresis)
            0xEC => Some("igrave"), // U+00EC (Latin small letter i with grave)
            0xED => Some("iacute"), // U+00ED (Latin small letter i with acute)
            0xEE => Some("icircumflex"), // U+00EE (Latin small letter i with circumflex)
            0xEF => Some("idieresis"), // U+00EF (Latin small letter i with diaeresis)
            0xF0 => Some("eth"),    // U+00F0 (Latin small letter eth)
            0xF1 => Some("ntilde"), // U+00F1 (Latin small letter n with tilde)
            0xF2 => Some("ograve"), // U+00F2 (Latin small letter o with grave)
            0xF3 => Some("oacute"), // U+00F3 (Latin small letter o with acute)
            0xF4 => Some("ocircumflex"), // U+00F4 (Latin small letter o with circumflex)
            0xF5 => Some("otilde"), // U+00F5 (Latin small letter o with tilde)
            0xF6 => Some("odieresis"), // U+00F6 (Latin small letter o with diaeresis)
            0xF7 => Some("divide"), // U+00F7 (Division sign)
            0xF8 => Some("oslash"), // U+00F8 (Latin small letter o with stroke)
            0xF9 => Some("ugrave"), // U+00F9 (Latin small letter u with grave)
            0xFA => Some("uacute"), // U+00FA (Latin small letter u with acute)
            0xFB => Some("ucircumflex"), // U+00FB (Latin small letter u with circumflex)
            0xFC => Some("udieresis"), // U+00FC (Latin small letter u with diaeresis)
            0xFD => Some("yacute"), // U+00FD (Latin small letter y with acute)
            0xFE => Some("thorn"),  // U+00FE (Latin small letter thorn)
            0xFF => Some("ydieresis"), // U+00FF (Latin small letter y with diaeresis)

            // All other GIDs not in the supported ranges
            _ => None,
        }
    }

    /// Get the pre-computed byte→char lookup table for OneByte (simple) fonts.
    /// Built lazily on first call by running `char_to_unicode` for all 256 byte values.
    /// Returns a 256-element array: non-'\0' = single printable char, '\0' = needs fallback.
    /// Control chars (except tab/newline/cr), multi-char, and \u{FFFD} are stored as '\0'.
    pub fn get_byte_to_char_table(&self) -> &[char; 256] {
        self.byte_to_char_table.get_or_init(|| {
            let mut tbl = ['\0'; 256];
            for i in 0..=255u8 {
                if let Some(s) = self.char_to_unicode(i as u32) {
                    let mut chars = s.chars();
                    if let Some(c) = chars.next() {
                        if chars.next().is_none()
                            && c != '\u{FFFD}'
                            && (c >= '\x20' || c == '\t' || c == '\n' || c == '\r')
                        {
                            tbl[i as usize] = c;
                        }
                        // Multi-char, replacement, or control char: leave as '\0'
                    }
                }
            }
            tbl
        })
    }

    /// Pre-computed byte→width lookup for simple (non-Type0) fonts.
    /// Returns a 256-entry array where index i = glyph width for byte i.
    /// Eliminates per-byte bounds check and subtraction in advance_position.
    #[inline]
    pub fn get_byte_to_width_table(&self) -> &[f32; 256] {
        self.byte_to_width_table.get_or_init(|| {
            let mut tbl = [self.default_width; 256];
            if let Some(widths) = &self.widths {
                if let Some(first_char) = self.first_char {
                    for (idx, &w) in widths.iter().enumerate() {
                        let code = first_char as usize + idx;
                        if code < 256 {
                            tbl[code] = w;
                        }
                    }
                }
            } else {
                // Standard-14 fonts ship without /Widths arrays; per PDF
                // spec (ISO 32000-1 §9.6.2.2) readers must use built-in
                // metrics. get_standard_font_width returns Some(w) for
                // Helvetica/Times/Courier variants and None otherwise,
                // so non-standard fonts retain the default_width fallback.
                for byte_code in 0..256u16 {
                    if let Some(w) = self.get_standard_font_width(byte_code) {
                        tbl[byte_code as usize] = w;
                    }
                }
            }
            tbl
        })
    }

    /// Convert a character code to Unicode string.
    ///
    /// Returns the faithful Unicode mapping per PDF Spec §9.10.2. Ligature
    /// characters (U+FB00–FB06) are preserved here; expansion into component
    /// letters is done by the text pipeline via `LigatureDecisionMaker`, which
    /// inspects surrounding context (neighboring chars, word boundaries) to
    /// decide whether to split — keeping font_dict a pure encoding layer.
    pub fn char_to_unicode(&self, char_code: u32) -> Option<String> {
        self.text_for_width(char_code, 0)
    }

    /// One zero-prefixed code and its single-byte counterpart can name
    /// different glyphs (§9.7.5). Retain the width for the mapping, memo,
    /// advance and missing-glyph check. Zero means no source bytes available.
    pub(crate) fn text_for_width(&self, char_code: u32, width: usize) -> Option<String> {
        if width != 0 {
            if let Some(enc) = self.code_to_cid.as_ref().or(self.inherited_space.as_ref()) {
                if !enc.contains(u16::try_from(char_code).ok()?, width) {
                    return None;
                }
            }
        }
        let key = (char_code, width);
        // Serve from the per-font memo. Read and write are separate lock scopes
        // so the decode in between never holds the lock.
        if let Ok(memo) = self.type0_unicode_memo.lock() {
            if let Some(cached) = memo.get(&key) {
                return cached.clone();
            }
        }
        let result = match self.char_to_unicode_uncached(char_code, width) {
            // A list can also tell that it knows no letter for a glyph.
            Some(none) if none == "\u{fffd}" => self
                .sign_at_place(char_code, width)
                .or_else(|| self.text_by_picture(char_code, width))
                .or(Some(none)),
            Some(text) => Some(text),
            None => self
                .blank_for_width(char_code, width)
                .or_else(|| self.sign_at_place(char_code, width))
                .or_else(|| self.text_by_order(char_code, width))
                .or_else(|| self.text_by_picture(char_code, width)),
        };
        let result = result
            .map(|s| normalize_cjk_radical_forms(&s))
            .map(one_hyphen)
            .map(|s| self.sign_drawn(char_code, width, s));
        let result = self.box_drawn(char_code, width, result);
        if let Ok(mut memo) = self.type0_unicode_memo.lock() {
            memo.insert(key, result.clone());
        }
        result
    }

    /// Modified by DocTwill: [`Self::text_for_width`] without a lock and a
    /// copy, once a code was asked for.
    pub(crate) fn glyph_text(
        &self,
        char_code: u32,
        width: usize,
    ) -> Option<super::known_texts::GlyphText> {
        let ask = || self.text_for_width(char_code, width);
        self.known_texts.text(char_code, width, ask)
    }

    /// Added by DocTwill: the sign that a symbol font draws where the file names only its
    /// code in the font, U+F0B7 for the bullet of Symbol. A font without letters draws none
    /// where the file has a letter either: an "o" of Wingdings is the key of an empty box.
    fn sign_drawn(&self, code: u32, width: usize, text: String) -> String {
        let mut chars = text.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return text;
        };
        if let Some(sign) = super::symbol_fonts::right(c) {
            // Symbol is the only font of signs with letters.
            let font = self.named_glyphs().signs;
            let symbol = font.is_some_and(|font| !font.signs_only());
            let slot = u8::try_from(code).ok();
            let name = slot.and_then(|code| self.diff_glyph_names.get(&code));
            let list = &super::adobe_glyph_list::ADOBE_GLYPH_LIST;
            let named = name.is_some_and(|name| list.get(name.as_str()) == Some(&c));
            return if symbol || named {
                sign.to_string()
            } else {
                text
            };
        }
        if matches!(c, '\u{e000}'..='\u{f8ff}') {
            if let Ok(slot) = u8::try_from(code) {
                let mark = self
                    .diff_glyph_names
                    .get(&slot)
                    .and_then(|name| super::adobe_glyph_list::ADOBE_GLYPH_LIST.get(name.as_str()))
                    .filter(|&&value| crate::text::rtl_detector::is_rtl_diacritic(value as u32));
                if let Some(value) = mark {
                    let advance = self.width_for_code(u16::from(slot), width);
                    if self.has_explicit_widths() && (0.0..80.).contains(&advance) {
                        return value.to_string();
                    }
                }
            }
        }
        let private = super::symbol_fonts::is_code(c);
        // Some tables tell the number of a glyph in place of its character.
        let number = u32::from(c) == code;
        if !private && !number && !matches!(c, '!'..='~' | '\u{a1}'..='\u{3ff}') {
            return text;
        }
        let Some(font) = self.named_glyphs().signs else {
            let letter = if private { self.letter_at(c) } else { None };
            return letter.unwrap_or(text);
        };
        // A point and a cross are also what a font without letters can draw.
        let letter = !private && font.signs_only() && !matches!(c, '·' | '×' | '+');
        if number || letter {
            if let Some(sign) = self.sign_at_place(code, width) {
                return sign;
            }
        }
        let key = if private {
            Some(u32::from(c) - 0xF000)
        } else if font.signs_only() {
            // The letter is the one that an encoding for letters has for the byte.
            let byte = u8::try_from(code).ok().filter(|_| self.subtype != "Type0");
            let letters = ["WinAnsiEncoding", "MacRomanEncoding", "StandardEncoding"];
            let own = |byte: &u8| {
                let of = |name| standard_encoding_lookup(name, *byte);
                letters.into_iter().filter_map(of).any(|own| own == text)
            };
            let key = letter.then_some(u32::from(c));
            byte.filter(own).map(u32::from).or(key)
        } else {
            None
        };
        let sign = key.and_then(|key| font.sign(key));
        sign.map_or(text, String::from)
    }

    /// Added by DocTwill: the sign that a glyph of a composite font is by its place in the
    /// program, for a font of signs with a known order.
    fn sign_at_place(&self, code: u32, width: usize) -> Option<String> {
        let font = self.named_glyphs().signs?;
        if self.cid_font_type.as_deref() != Some("CIDFontType2") {
            return None;
        }
        let program = ttf_parser::RawFace::parse(self.embedded_font_data.as_deref()?, 0).ok()?;
        let sizes = program.table(ttf_parser::Tag::from_bytes(b"maxp"))?;
        let places = u16::from_be_bytes(*sizes.get(4..)?.first_chunk()?);
        let sign = font.sign_at(self.place_of_code(code, width)?, places);
        sign.map(String::from)
    }

    /// Added by DocTwill: the sign of a formula that a glyph of a Type 1 font is by its
    /// name, where the table of the file has a letter, a digit, a control code or a key of
    /// a keyboard for it. No such glyph is one: the table was written from the number of
    /// the glyph in its font, "6" for the stroke of "≠" and "P" for a sum.
    fn sign_by_name(&self, code: u32, text: &str) -> Option<char> {
        let Encoding::Custom(names) = &self.encoding else {
            return None;
        };
        let sign = *names.get(&u8::try_from(code).ok()?)?;
        let mut chars = text.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return None;
        };
        let type1 = matches!(self.subtype.as_str(), "Type1" | "MMType1");
        // An automatically generated table often repeats the ordinary
        // spelling of /p, /one, etc. A different Unicode value still wins.
        if type1 && c == sign {
            let plain = self.multi_char_map.get(&u8::try_from(code).ok()?)?;
            let mut chars = plain.chars();
            let value = chars.next()?;
            return (chars.next().is_none() && crate::formulas::mathabx(&self.base_font).is_some())
                .then_some(value);
        }
        (type1 && c != sign && is_formula_sign(sign) && !can_stand_for(c, sign)).then_some(sign)
    }

    /// Added by DocTwill: the letters that a glyph of a Type 1 font is by its name, as
    /// `ff` and `T_h`, where the table of the file has other text for it: a blank, "k" or
    /// "↵" inside of a word, or only one of its letters. Fonts name no other glyph so.
    fn letters_by_name(&self, code: u32, text: &str) -> Option<String> {
        let Encoding::Custom(names) = &self.encoding else {
            return None;
        };
        if !matches!(self.subtype.as_str(), "Type1" | "MMType1") {
            return None;
        }
        let code = u8::try_from(code).ok()?;
        let letters = match self.multi_char_map.get(&code) {
            Some(letters) => letters.as_str(),
            None => expand_ligature_char(*names.get(&code)?)?,
        };
        // The table can spell them as one sign, as capitals of a small size, or
        // with a mark between them that forbids to join them.
        use unicode_normalization::UnicodeNormalization;
        let shown = text
            .nfkc()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace());
        let same = shown
            .flat_map(char::to_lowercase)
            .eq(letters.chars().flat_map(char::to_lowercase));
        let latin = letters.chars().all(|c| c.is_ascii_alphabetic());
        (latin && !same).then(|| letters.to_owned())
    }

    /// Uncached decode cascade behind [`Self::char_to_unicode`].
    pub(super) fn char_to_unicode_uncached(&self, code: u32, width: usize) -> Option<String> {
        // ISO 32000-1 §9.10.2 orders the evidence per character. A partial
        // map does not invalidate the encoding of the remaining codes.
        if self.unicode_identity {
            return char::from_u32(code)
                .filter(|c| !c.is_control())
                .map(String::from);
        }
        if let Some(cmap) = self.to_unicode.as_ref().and_then(|m| m.get()) {
            if cmap.mixed_widths() && self.code_to_cid.is_none() && self.invalid_source_map {
                // No reliable segmentation after a malformed embedded
                // encoding. Neither the short nor the long entry wins.
                return None;
            }
            if let Some(text) = cmap.get_with_width(code, width) {
                if let Some(sign) = self.sign_by_name(code, &text) {
                    return Some(sign.to_string());
                }
                if let Some(letters) = self.letters_by_name(code, &text) {
                    return Some(letters);
                }
                if matches!(&*text, " " | "\u{a0}") && self.is_accent(code, width) {
                    return Some(String::new());
                }
                if !text.is_empty()
                    && text.chars().all(|c| {
                        matches!(c, '\u{fffd}'..='\u{ffff}') || c.is_control() && !c.is_whitespace()
                    })
                {
                    return Some("\u{fffd}".to_owned());
                }
                return Some(text.into_owned());
            }
        }
        if self.subtype == "Type0" {
            return self.composite_text(code, width);
        }
        let byte = u8::try_from(code).ok()?;
        if let Some(slots) = &self.tex_slots {
            return slots.get(&byte).cloned();
        }
        // An embedded subset may share the name of a standard face but
        // has its own encoding, for instance a TrueType Mac Roman subset.
        if self.embedded_font_data.is_none()
            && self.subtype != "Type3"
            && !self.diff_glyph_names.contains_key(&byte)
        {
            match symbol_face(&self.base_font) {
                Some("Symbol" | "SymbolMT") => {
                    return symbol_encoding_lookup(byte).map(String::from)
                }
                Some("ZapfDingbats") => {
                    return zapf_dingbats_encoding_lookup(byte).map(String::from)
                }
                _ => {}
            }
        }
        if self.subtype == "Type3" {
            // Type 3 CharProcs may have arbitrary names. The TeX-specific
            // aliases used for Type 1 maths fonts have no meaning here.
            if let Some(name) = self.diff_glyph_names.get(&byte) {
                let signs = || {
                    let width = |code: u8| {
                        let place = u32::from(code).checked_sub(self.first_char?)?;
                        self.widths.as_ref()?.get(place as usize).copied()
                    };
                    let names = &self.diff_glyph_names;
                    super::tex::signs_by_name(names, width, self.is_of_formulas)
                };
                return super::character_mapper::glyph_name_to_unicode(name)
                    .or_else(|| self.signs_by_name.get_or_init(signs).get(&byte).cloned());
            }
        }
        match &self.encoding {
            Encoding::Custom(map) => {
                if let Some(text) = self.multi_char_map.get(&byte) {
                    return Some(text.clone());
                }
                if let Some(&ch) = map.get(&byte) {
                    return Some(
                        expand_ligature_char(ch)
                            .map(str::to_owned)
                            .unwrap_or_else(|| ch.to_string()),
                    );
                }
                if self.diff_glyph_names.contains_key(&byte) {
                    return None;
                }
            }
            Encoding::Standard(name) => {
                if name == "SymbolicBuiltIn" && self.substituted {
                    return standard_encoding_lookup("StandardEncoding", byte);
                } else if let Some(s) = standard_encoding_lookup(name, byte) {
                    return Some(s);
                }
            }
            Encoding::Identity => return None,
        }
        // §9.6.6.4: in a symbolic TrueType font the byte selects a glyph
        // through the symbol or Mac cmap. It is never itself a glyph index.
        if let Some(gid) = self
            .truetype_cmap()
            .and_then(|m| m.code_to_gid(byte.into()))
        {
            return self.program_text(gid);
        }
        if self.is_truetype_font {
            let data = self.embedded_font_data.as_deref()?;
            let face = ttf_parser::Face::parse(data, 0).ok()?;
            let gid = face.glyph_index(char::from(byte))?;
            return self.program_text(gid.0);
        }
        if let Some(gid) = self.cff_gid_map.as_ref().and_then(|m| m.get(&byte)) {
            return self.program_text(*gid);
        }
        None
    }

    /// The widths by code of the standard font that a viewer takes for a simple
    /// font without widths and without glyphs of its own.
    pub(crate) fn substitute_widths(&self) -> Option<[f32; 256]> {
        let own = self.widths.is_some() || self.embedded_font_data.is_some();
        if own || matches!(self.subtype.as_str(), "Type0" | "Type3") {
            return None;
        }
        if self.classify_std14().is_some() || symbol_face(&self.base_font).is_some() {
            return None;
        }
        let name = self.base_font.to_ascii_lowercase();
        // Table 121: fixed pitch, serif and symbolic.
        let flag = |bit: i32| self.flags.is_some_and(|flags| flags & bit != 0);
        if flag(4) && !flag(32) {
            return None;
        }
        let is_courier = flag(1) || name.contains("courier");
        let is_times = !is_courier && (flag(2) || name.contains("times"));
        let is_bold = name.contains("bold");
        let is_italic = name.contains("italic") || name.contains("oblique");
        let std14 = Std14Flags {
            is_times,
            is_courier,
            is_bold,
            is_bold_italic: is_bold && is_italic,
            is_helvetica: !is_times && !is_courier,
            is_italic,
        };
        let width = |code: usize| match is_courier {
            true => Some(600.0),
            false => self.std14_width(std14, is_times, is_bold, code as u8),
        };
        Some(std::array::from_fn(|code| {
            width(code).unwrap_or(self.default_width)
        }))
    }

    /// The widths by character, for a predefined CMap that only its name tells.
    /// The widths are given for CIDs, and what the two have in common is the
    /// character that a code and a CID stand for (9.7.5.2).
    pub(crate) fn widths_by_text(&self) -> Option<HashMap<String, f32>> {
        let named = matches!(&self.encoding, Encoding::Standard(name)
            if !matches!(name.as_str(), "Identity-H" | "Identity-V"));
        if !named || self.subtype != "Type0" || self.code_to_cid.is_some() {
            return None;
        }
        let ordering = &self.cid_system_info.as_ref()?.ordering;
        let mut cids: Vec<_> = self.cid_widths.as_ref()?.iter().collect();
        // The letters of common width come before those of half a width.
        cids.sort_unstable_by_key(|(cid, _)| **cid);
        let mut found = HashMap::new();
        for (&cid, &width) in cids {
            if let Some(text) = super::cid_mappings::lookup(ordering, cid) {
                found.entry(text).or_insert(width);
            }
        }
        (!found.is_empty()).then_some(found)
    }

    pub(crate) fn composite_text(&self, code: u32, width: usize) -> Option<String> {
        if let Some(encoding) = &self.code_to_cid {
            return self.cid_text(encoding.cid_for_width(u16::try_from(code).ok()?, width)?);
        }
        match &self.encoding {
            Encoding::Identity => (),
            Encoding::Standard(name) if matches!(name.as_str(), "Identity-H" | "Identity-V") => (),
            Encoding::Standard(name) => {
                // A predefined Unicode CMap names the encoding of its source
                // codes directly. Legacy CMaps have their own byte encodings.
                if name.starts_with("Uni") && (name.contains("-UCS2-") || name.contains("-UTF16-"))
                {
                    return char::from_u32(code)
                        .filter(|ch| !ch.is_control())
                        .map(String::from);
                }
                if name.starts_with("Uni") && name.contains("-UTF8-") {
                    let bytes = code.to_be_bytes();
                    let start = bytes.iter().position(|b| *b != 0)?;
                    let text = std::str::from_utf8(&bytes[start..]).ok()?;
                    return (text.chars().count() == 1).then(|| text.to_owned());
                }
                if name.contains("RKSJ") {
                    return shift_jis_to_unicode(u16::try_from(code).ok()?).map(String::from);
                }
                return decode_cjk_raw_charcode(code, name, &self.cid_system_info);
            }
            Encoding::Custom(_) => return None,
        }
        // Identity-H/V maps code to CID. Both registry and ordering
        // identify the collection (§9.7.3).
        self.cid_text(u16::try_from(code).ok()?)
    }

    /// The glyph of the embedded program that a byte of a simple font selects.
    pub(crate) fn glyph_of(&self, byte: u8) -> Option<u16> {
        match &self.cff_gid_map {
            Some(map) => map.get(&byte).copied(),
            None => self.truetype_cmap()?.code_to_gid(byte.into()),
        }
    }

    pub(crate) fn uses_substitute(&self, byte: u8) -> bool {
        if let Some(slots) = &self.tex_slots {
            return slots.contains_key(&byte);
        }
        self.substituted && !self.diff_glyph_names.contains_key(&byte)
    }

    fn cid_text(&self, cid: u16) -> Option<String> {
        if let Some(info) = &self.cid_system_info {
            if info.registry == "Adobe" {
                if let Some(text) = super::cid_mappings::lookup(&info.ordering, cid) {
                    return Some(text);
                }
            }
        }
        let gid = self.cid_gid(cid)?;
        self.program_text(gid)
            .or_else(|| self.standard_tt_gid_text(gid))
    }

    fn standard_tt_gid_text(&self, gid: u16) -> Option<String> {
        match self.standard_tt_gids {
            StandardTrueTypeGids::None => None,
            StandardTrueTypeGids::AsciiOnly => (3..=97)
                .contains(&gid)
                .then(|| char::from((gid + 29) as u8).to_string()),
            StandardTrueTypeGids::Post258 => {
                if (3..=97).contains(&gid) {
                    return Some(char::from((gid + 29) as u8).to_string());
                }
                let name = *OPENTYPE_POST_STANDARD_GLYPHS.get(usize::from(gid))?;
                match name {
                    ".notdef" | ".null" | "nonmarkingreturn" | "apple" => None,
                    "nonbreakingspace" => Some(" ".to_owned()),
                    _ => super::character_mapper::glyph_name_to_unicode(name),
                }
            }
        }
    }

    pub(super) fn cid_gid(&self, cid: u16) -> Option<u16> {
        match self.cid_font_type.as_deref()? {
            "CIDFontType2" => match self.cid_to_gid_map.as_ref()? {
                CIDToGIDMap::Identity => Some(cid),
                CIDToGIDMap::Explicit(gids) => gids.get(usize::from(cid)).copied(),
            },
            "CIDFontType0" => self.cff_cid_to_gid.as_ref()?.get(&cid).copied(),
            _ => None,
        }
    }

    /// A contextual presentation form in the program can confirm visual
    /// Arabic even when ToUnicode points to the ordinary base letter.
    pub(crate) fn is_contextual_form(&self, code: u32, width: usize) -> bool {
        self.glyph_spelling(code, width)
            .is_some_and(crate::text::bidi::presentation)
    }

    fn glyph_spelling(&self, code: u32, width: usize) -> Option<char> {
        self.embedded_font_data.as_ref()?;
        let gid = self.place_of_code(code, width)?;
        self.truetype_cmap()?.get_unicode(gid)
    }

    /// The glyph of a composite font that a code shows, by its place in the program.
    fn place_of_code(&self, code: u32, width: usize) -> Option<u16> {
        let code = u16::try_from(code).ok()?;
        let cid = match &self.code_to_cid {
            Some(m) => m.cid_for_width(code, width),
            None if matches!(self.encoding, Encoding::Identity) => Some(code),
            None => None,
        };
        self.cid_gid(cid?).filter(|&g| g != 0)
    }

    fn program_text(&self, gid: u16) -> Option<String> {
        if gid == 0 {
            return None; // .notdef
        }
        if let Some(ch) = self.truetype_cmap().and_then(|m| m.get_unicode(gid)) {
            if !ch.is_control()
                && !matches!(ch, '\u{e000}'..='\u{f8ff}' | '\u{fffd}'..='\u{ffff}' | '\u{f0000}'..)
            {
                return Some(ch.to_string());
            }
        }
        super::character_mapper::glyph_name_to_unicode(self.embedded_glyph_name(gid)?)
    }

    /// The weight of the letters, by the first of these that states one:
    /// 1. the name, where it says bold. /FontWeight is often 400 for the only
    ///    face of a family, such as Arial Rounded MT Bold.
    /// 2. /FontWeight of the descriptor (ISO 32000-1:2008, table 122)
    /// 3. its ForceBold flag, bit 19 (table 123)
    /// 4. the name, where it says another weight
    /// 5. the embedded font program
    /// 6. the strokes of its letters
    pub fn get_font_weight(&self) -> FontWeight {
        *self.weight_memo.get_or_init(|| self.compute_font_weight())
    }

    /// Uncached [`Self::get_font_weight`] body. Everything it reads is fixed at
    /// font-load time, so `weight_memo` can hold the answer for the font's life.
    fn compute_font_weight(&self) -> FontWeight {
        const FORCE_BOLD: i32 = 1 << 18; // The lowest bit is number 1.
        let name = super::weight::by_name(&self.base_font);
        let forced = self.flags.is_some_and(|flags| flags & FORCE_BOLD != 0);
        name.filter(FontWeight::is_bold)
            .or(self.font_weight.map(FontWeight::from_pdf_value))
            .or(forced.then_some(FontWeight::Bold))
            .or(name)
            .or_else(|| {
                let program = self.embedded_font_data.as_deref()?;
                match *(self.program_weight).get_or_init(|| super::weight::told(program)) {
                    Ok(weight) => Some(weight),
                    Err(strokes) => super::weight::by_strokes(&self.base_font, strokes?),
                }
            })
            .unwrap_or_default()
    }

    /// Check if this font is bold (convenience method).
    ///
    /// Returns true if font weight is SemiBold (600) or higher.
    pub fn is_bold(&self) -> bool {
        self.get_font_weight().is_bold()
    }

    /// Whether the PDF provides its own width information. Standard fonts
    /// can also supply known advances when this returns false.
    pub fn has_explicit_widths(&self) -> bool {
        // F14 fix: return true only when the font actually has explicit width data.
        // Previously returned true for ALL Type0 fonts, which disabled gap-correction
        // for Type0 fonts with no /W or /DW — exactly the fonts that need correction.
        // Now: true when /Widths is present (simple fonts), or when /W has entries
        // (CID fonts), or when /DW was explicitly set in the CIDFont dictionary.
        self.widths.is_some() || self.cid_widths.is_some() || self.has_explicit_dw
    }

    /// Standard simple fonts use built-in advances when the producer
    /// omits /Widths (§9.6.2.2). These are the same metrics used by
    /// get_byte_to_width_table, not the guessed uniform advance.
    pub(crate) fn has_builtin_widths(&self) -> bool {
        self.subtype != "Type0"
            && self
                .std14_memo
                .get_or_init(|| self.classify_std14())
                .is_some()
    }

    /// Check if this font is likely italic based on the font name.
    ///
    /// This is a heuristic check looking for "Italic" or "Oblique" in the font name.
    pub fn is_italic(&self) -> bool {
        *self.italic_memo.get_or_init(|| {
            let name_lower = self.base_font.to_lowercase();
            name_lower.contains("italic") || name_lower.contains("oblique")
        })
    }

    /// Whether the name is one of a font without glyphs or of a typewriter
    /// font.
    pub(crate) fn named_glyphs(&self) -> NamedGlyphs {
        *self.glyphs_memo.get_or_init(|| {
            let name = self.base_font.to_uppercase();
            let has = |part: &&str| name.contains(part);
            NamedGlyphs {
                none: has(&"GLYPHLESS"),
                monospace: MONOSPACE_NAMES.iter().any(has),
                signs: super::symbol_fonts::Font::in_pdf(&self.base_font),
                old: super::old_codes::Code::in_pdf(&self.base_font),
                other: super::old_codes::is_other(&self.base_font),
            }
        })
    }

    /// Check if this is a symbolic font based on FontDescriptor flags.
    ///
    /// Symbolic fonts (bit 3 set in /Flags) contain glyphs outside the Adobe standard
    /// Latin character set. For symbolic fonts, the PDF spec requires ignoring any
    /// Encoding entry and using direct character code mapping to the font's built-in encoding.
    ///
    /// Common symbolic fonts: Symbol, ZapfDingbats
    ///
    /// PDF Spec: ISO 32000-1:2008, Table 5.20 - Font descriptor flags
    /// Bit 3: Symbolic - Font contains glyphs outside Adobe standard Latin character set
    /// Bit 6: Nonsymbolic - Font uses Adobe standard Latin character set (mutually exclusive with bit 3)
    pub fn is_symbolic(&self) -> bool {
        // Priority 1: Check FontDescriptor /Flags bit 3
        if let Some(flags_value) = self.flags {
            // Bit 3 = 0x04 (1 << 2, since bits are numbered starting at 1 in PDF spec)
            const SYMBOLIC_BIT: i32 = 1 << 2; // Bit 3
            return (flags_value & SYMBOLIC_BIT) != 0;
        }

        // Priority 2: Fallback to font name heuristic
        let name_lower = self.base_font.to_lowercase();
        name_lower.contains("symbol")
            || name_lower.contains("zapf")
            || name_lower.contains("dingbat")
    }

    /// Get character from encoding (custom or standard).
    ///
    /// Custom encoding support
    ///
    /// This method normalizes a raw character code through the font's encoding,
    /// converting it to the actual Unicode character. This ensures word boundary
    /// detection works on real characters, not raw byte codes.
    ///
    /// Per PDF Spec ISO 32000-1:2008, Section 9.6.6:
    /// - Custom encodings with /Differences override standard encodings
    /// - Standard encodings have well-defined mappings
    /// - Identity encoding passes codes through as-is
    ///
    /// # Arguments
    ///
    /// * `code` - The raw byte value from the PDF content stream
    ///
    /// # Returns
    ///
    /// The normalized Unicode character, or None if no mapping exists
    pub fn get_encoded_char(&self, code: u8) -> Option<char> {
        match &self.encoding {
            Encoding::Custom(mappings) => {
                // Custom encoding: use explicit character mappings
                mappings.get(&code).copied()
            }
            Encoding::Standard(_encoding_name) => {
                // Standard encoding: for now, assume ToUnicode CMap handles this
                // If we need explicit standard encoding tables, add them here
                // For basic ASCII range, we can pass through
                if code < 128 {
                    Some(code as char)
                } else {
                    None
                }
            }
            Encoding::Identity => {
                // Identity encoding: code == Unicode (for CID fonts)
                // For single-byte codes, treat as Unicode
                if code < 128 {
                    Some(code as char)
                } else {
                    None
                }
            }
        }
    }
}

/// Map a PDF glyph name to a Unicode character.
///
/// This function implements the Adobe Glyph List (AGL) specification,
/// which defines standard mappings from PostScript glyph names to Unicode.
/// This is essential for parsing /Differences arrays in custom encodings.
///
/// # Arguments
///
/// * `glyph_name` - The PostScript glyph name (e.g., "bullet", "emdash", "Aacute")
///
/// # Returns
///
/// The corresponding Unicode character, or None if the glyph name is not recognized.
///
/// # References
///
/// - Adobe Glyph List Specification: https://github.com/adobe-type-tools/agl-specification
/// - PDF 32000-1:2008, Section 9.6.6.2 (Differences Arrays)
///
/// ```ignore
/// # use pdf_oxide::fonts::font_dict::glyph_name_to_unicode;
/// assert_eq!(glyph_name_to_unicode("bullet"), Some('•'));
/// assert_eq!(glyph_name_to_unicode("emdash"), Some('—'));
/// assert_eq!(glyph_name_to_unicode("A"), Some('A'));
/// assert_eq!(glyph_name_to_unicode("unknown"), None);
/// ```ignore
///
/// Extended glyph names from TeX/math fonts (MSAM, MSBM, Computer Modern, etc.)
/// not present in the standard Adobe Glyph List.
static TEX_MATH_GLYPH_NAMES: phf::Map<&'static str, char> = phf::phf_map! {
    // AMS symbol names (msam), distinct from the single-bar relations.
    // TeX math symbol and extension font names (Computer Modern
    // encodings, The TeXbook, Appendix F). Unicode symbols follow
    // Unicode Technical Report #25. Display and text vary only in size.
    "circlecopyrt" => '©',
    "negationslash" => '̸',
    "angbracketleft" => '⟨',
    "angbracketright" => '⟩',
    "bardbl" => '‖',
    "epsilon1" => 'ϵ',
    "rho1" => 'ϱ',
    "pi1" => 'ϖ',
    "Rfractur" => 'ℜ',
    "Ifractur" => 'ℑ',
    "squaresolid" => '■',
    "lessorequalslant" => '⩽',
    "greaterorequalslant" => '⩾',
    "lessorsimilar" => '≲',
    "greaterorsimilar" => '≳',
    "notexistential" => '∄',
    "owner" => '∋',
    "mapsto" => '↦',
    "vextendsingle" => '|',
    "summationtext" => '∑',
    "summationdisplay" => '∑',
    "producttext" => '∏',
    "productdisplay" => '∏',
    "integraltext" => '∫',
    "integraldisplay" => '∫',
    "uniontext" => '⋃',
    "uniondisplay" => '⋃',
    "intersectiontext" => '⋂',
    "intersectiondisplay" => '⋂',
    "coproducttext" => '∐',
    "coproductdisplay" => '∐',
    "contintegraltext" => '∮',
    "contintegraldisplay" => '∮',
    "logicalandtext" => '⋀',
    "logicalanddisplay" => '⋀',
    "logicalortext" => '⋁',
    "logicalordisplay" => '⋁',
    "circleplustext" => '⨁',
    "circleplusdisplay" => '⨁',
    "circlemultiplytext" => '⨂',
    "circlemultiplydisplay" => '⨂',
    "lessdblequal" => '≦',
    "greaterdblequal" => '≧',
    // AMS math symbols (MSAM10, MSBM10)
    "square" => '\u{25A1}',           // WHITE SQUARE
    "squaredot" => '\u{22A1}',        // SQUARED DOT OPERATOR
    "blacksquare" => '\u{25A0}',      // BLACK SQUARE
    "dblarrowup" => '\u{21C8}',       // UPWARDS PAIRED ARROWS
    "dblarrowdwn" => '\u{21CA}',      // DOWNWARDS PAIRED ARROWS
    "dblarrowleft" => '\u{21C7}',     // LEFTWARDS PAIRED ARROWS
    "dblarrowright" => '\u{21C9}',    // RIGHTWARDS PAIRED ARROWS
    "triangle" => '\u{25B3}',         // WHITE UP-POINTING TRIANGLE
    "triangledown" => '\u{25BD}',     // WHITE DOWN-POINTING TRIANGLE
    "triangleleft" => '\u{25C1}',     // WHITE LEFT-POINTING TRIANGLE
    "triangleright" => '\u{25B7}',    // WHITE RIGHT-POINTING TRIANGLE
    "blacktriangle" => '\u{25B2}',    // BLACK UP-POINTING TRIANGLE
    "blacktriangledown" => '\u{25BC}',// BLACK DOWN-POINTING TRIANGLE
    "blacktriangleleft" => '\u{25C0}',// BLACK LEFT-POINTING TRIANGLE
    "blacktriangleright" => '\u{25B6}',// BLACK RIGHT-POINTING TRIANGLE
    "diamond" => '\u{25C7}',          // WHITE DIAMOND
    "blackdiamond" => '\u{25C6}',     // BLACK DIAMOND
    "circle" => '\u{25CB}',           // WHITE CIRCLE
    "bullet1" => '\u{2219}',          // BULLET OPERATOR
    "star" => '\u{22C6}',             // STAR OPERATOR
    "bigstar" => '\u{2605}',          // BLACK STAR
    "checkmark" => '\u{2713}',        // CHECK MARK
    "maltese" => '\u{2720}',          // MALTESE CROSS
    // TeX arrows
    "arrowleft" => '\u{2190}',        // LEFTWARDS ARROW
    "arrowright" => '\u{2192}',       // RIGHTWARDS ARROW
    "arrowup" => '\u{2191}',          // UPWARDS ARROW
    "arrowdown" => '\u{2193}',        // DOWNWARDS ARROW
    "arrowboth" => '\u{2194}',        // LEFT RIGHT ARROW
    "arrowdblup" => '\u{21D1}',       // UPWARDS DOUBLE ARROW
    "arrowdbldown" => '\u{21D3}',     // DOWNWARDS DOUBLE ARROW
    "arrowdblleft" => '\u{21D0}',     // LEFTWARDS DOUBLE ARROW
    "arrowdblright" => '\u{21D2}',    // RIGHTWARDS DOUBLE ARROW
    "arrowdblboth" => '\u{21D4}',     // LEFT RIGHT DOUBLE ARROW
    // TeX math operators
    "langle" => '\u{27E8}',           // MATHEMATICAL LEFT ANGLE BRACKET
    "rangle" => '\u{27E9}',           // MATHEMATICAL RIGHT ANGLE BRACKET
    "lfloor" => '\u{230A}',           // LEFT FLOOR
    "rfloor" => '\u{230B}',           // RIGHT FLOOR
    "lceil" => '\u{2308}',            // LEFT CEILING
    "rceil" => '\u{2309}',            // RIGHT CEILING
    "emptyset" => '\u{2205}',         // EMPTY SET
    "infty" => '\u{221E}',            // INFINITY (alias)
    "nabla" => '\u{2207}',            // NABLA
    "partial" => '\u{2202}',          // PARTIAL DIFFERENTIAL
    "forall" => '\u{2200}',           // FOR ALL
    "exists" => '\u{2203}',           // THERE EXISTS
    "neg" => '\u{00AC}',              // NOT SIGN
    "backslash" => '\u{005C}',        // REVERSE SOLIDUS
    "prime" => '\u{2032}',            // PRIME
    "natural" => '\u{266E}',          // MUSIC NATURAL SIGN
    "flat" => '\u{266D}',             // MUSIC FLAT SIGN
    "sharp" => '\u{266F}',            // MUSIC SHARP SIGN
    // Signs, relations and arrows of the same fonts, and of those that keep
    // their names (stmary, wasy, Fourier, TX and PX), as unicode-math has them.
    "anticlockwise" => '\u{21BA}', // \circlearrowleft
    "approxorequal" => '\u{224A}', // \approxeq
    "archleftdown" => '\u{21B6}', // \curvearrowleft
    "archrightdown" => '\u{21B7}', // \curvearrowright
    "arrowbothv" => '\u{2195}', // \updownarrow
    "arrowdblbothv" => '\u{21D5}', // \Updownarrow
    "arrowleftbothalf" => '\u{21BD}', // \leftharpoondown
    "arrowlefttophalf" => '\u{21BC}', // \leftharpoonup
    "arrownortheast" => '\u{2197}', // \nearrow
    "arrownorthwest" => '\u{2196}', // \nwarrow
    "arrowparrleftright" => '\u{21C6}', // \leftrightarrows
    "arrowparrrightleft" => '\u{21C4}', // \rightleftarrows
    "arrowrightbothalf" => '\u{21C1}', // \rightharpoondown
    "arrowrighttophalf" => '\u{21C0}', // \rightharpoonup
    "arrowsoutheast" => '\u{2198}', // \searrow
    "arrowsouthwest" => '\u{2199}', // \swarrow
    "arrowtailleft" => '\u{21A2}', // \leftarrowtail
    "arrowtailright" => '\u{21A3}', // \rightarrowtail
    "arrowtripleleft" => '\u{21DA}', // \Lleftarrow
    "arrowtripleright" => '\u{21DB}', // \Rrightarrow
    "barshort" => '\u{2223}', // \shortmid
    "beth" => '\u{2136}', // \beth
    "between" => '\u{226C}', // \between
    "bigtriangledown" => '\u{25BD}', // \bigtriangledown
    "bot" => '\u{22A5}', // \bot
    "Box" => '\u{25A1}', // \square
    "boxdot" => '\u{22A1}', // \boxdot
    "bracketdoubleleft" => '\u{27E6}', // \llbracket
    "bracketdoubleright" => '\u{27E7}', // \rrbracket
    "ceilingleft" => '\u{2308}', // \lceil
    "ceilingright" => '\u{2309}', // \rceil
    "check" => '\u{2713}', // \checkmark
    "circleasterisk" => '\u{229B}', // \circledast
    "circledivide" => '\u{2298}', // \oslash
    "circledot" => '\u{2299}', // \odot
    "circledotdisplay" => '\u{2A00}', // \bigodot
    "circledottext" => '\u{2A00}', // \bigodot
    "circleequal" => '\u{2257}', // \circeq
    "circleminus" => '\u{2296}', // \ominus
    "circleR" => '\u{00AE}', // \circledR
    "circlering" => '\u{229A}', // \circledcirc
    "circleS" => '\u{24C8}', // \circledS
    "clockwise" => '\u{21BB}', // \circlearrowright
    "colonequal" => '\u{2254}', // \coloneqq
    "complement" => '\u{2201}', // \complement
    "coproduct" => '\u{2A3F}', // \amalg
    "curlyleft" => '\u{21AB}', // \looparrowleft
    "curlyright" => '\u{21AC}', // \looparrowright
    "curvearrowleft" => '\u{21B6}', // \curvearrowleft
    "curvearrowright" => '\u{21B7}', // \curvearrowright
    "daleth" => '\u{2138}', // \daleth
    "dblarrowheadleft" => '\u{219E}', // \twoheadleftarrow
    "dblarrowheadright" => '\u{21A0}', // \twoheadrightarrow
    "dblbracketleft" => '\u{27E6}', // \llbracket
    "dblbracketright" => '\u{27E7}', // \rrbracket
    "defines" => '\u{225C}', // \triangleq
    "Diamond" => '\u{25C7}', // \Diamond
    "diamondmath" => '\u{22C4}', // \diamond
    "diamondsolid" => '\u{29EB}', // \blacklozenge
    "difference" => '\u{224F}', // \bumpeq
    "Digamma" => '\u{03DC}', // \Digamma
    "digamma" => '\u{03DD}', // \digamma
    "dispiiint" => '\u{222D}', // \iiint
    "dispiint" => '\u{222C}', // \iint
    "dividemultiply" => '\u{22C7}', // \divideontimes
    "doteq" => '\u{2250}', // \doteq
    "dotplus" => '\u{2214}', // \dotplus
    "downfall" => '\u{22CE}', // \curlyvee
    "downslope" => '\u{2572}', // \diagdown
    "emptysetstress" => '\u{2205}', // \emptyset
    "epsiloninv" => '\u{03F6}', // \backepsilon
    "equalcolon" => '\u{2255}', // \eqqcolon
    "equaldotleftright" => '\u{2252}', // \fallingdotseq
    "equaldotrightleft" => '\u{2253}', // \risingdotseq
    "equalorfollows" => '\u{22DF}', // \curlyeqsucc
    "equalorgreater" => '\u{2A96}', // \eqslantgtr
    "equalorless" => '\u{2A95}', // \eqslantless
    "equalorprecedes" => '\u{22DE}', // \curlyeqprec
    "equalorsimilar" => '\u{2242}', // \eqsim
    "equalsdots" => '\u{2251}', // \doteqdot
    "equivasymptotic" => '\u{224D}', // \asymp
    "Finv" => '\u{2132}', // \Finv
    "floorleft" => '\u{230A}', // \lfloor
    "floorright" => '\u{230B}', // \rfloor
    "follownotdbleqv" => '\u{2ABA}', // \succnapprox
    "follownotslnteql" => '\u{2AB6}', // \succneqq
    "followornoteqvlnt" => '\u{22E9}', // \succnsim
    "follows" => '\u{227B}', // \succ
    "followsequal" => '\u{2AB0}', // \succeq
    "followsorcurly" => '\u{227D}', // \succcurlyeq
    "followsorsimilar" => '\u{227F}', // \succsim
    "forces" => '\u{22A9}', // \Vdash
    "forcesbar" => '\u{22AA}', // \Vvdash
    "fork" => '\u{22D4}', // \pitchfork
    "frown" => '\u{2322}', // \frown
    "geomequivalent" => '\u{224E}', // \Bumpeq
    "geqslant" => '\u{2A7E}', // \geqslant
    "Gmir" => '\u{2141}', // \Game
    "greaterdbleqlless" => '\u{2A8C}', // \gtreqqless
    "greaterdot" => '\u{22D7}', // \gtrdot
    "greaterlessequal" => '\u{22DB}', // \gtreqless
    "greatermuch" => '\u{226B}', // \gg
    "greaternotdblequal" => '\u{2A8A}', // \gnapprox
    "greaternotequal" => '\u{2A88}', // \gneq
    "greaterorapproxeql" => '\u{2A86}', // \gtrapprox
    "greaterornotdbleql" => '\u{2269}', // \gneqq
    "greaterornotequal" => '\u{2269}', // \gvertneqq
    "greaterornotsimilar" => '\u{22E7}', // \gnsim
    "harpoondownleft" => '\u{21C3}', // \downharpoonleft
    "harpoondownright" => '\u{21C2}', // \downharpoonright
    "harpoonleftdown" => '\u{21BD}', // \leftharpoondown
    "harpoonleftup" => '\u{21BC}', // \leftharpoonup
    "harpoonrightdown" => '\u{21C1}', // \rightharpoondown
    "harpoonrightup" => '\u{21C0}', // \rightharpoonup
    "harpoonupleft" => '\u{21BF}', // \upharpoonleft
    "harpoonupright" => '\u{21BE}', // \upharpoonright
    "hslash" => '\u{210F}', // \hslash
    "hugetriangledown" => '\u{25BD}', // \bigtriangledown
    "iiint" => '\u{222D}', // \iiint
    "iint" => '\u{222C}', // \iint
    "integerdivide" => '\u{2216}', // \smallsetminus
    "integraldisplaydouble" => '\u{222C}', // \iint
    "integraldisplaytriple" => '\u{222D}', // \iiint
    "integraltextdouble" => '\u{222C}', // \iint
    "integraltexttriple" => '\u{222D}', // \iiint
    "intercal" => '\u{22BA}', // \intercal
    "intersectiondbl" => '\u{22D2}', // \Cap
    "intersectionsq" => '\u{2293}', // \sqcap
    "intersectionsqdisplay" => '\u{2A05}', // \bigsqcap
    "intersectionsqtext" => '\u{2A05}', // \bigsqcap
    "kappa1" => '\u{03F0}', // \varkappa
    "latticetop" => '\u{22A4}', // \top
    "leadsto" => '\u{21DD}', // \rightsquigarrow
    "leftleftarrows" => '\u{21C7}', // \leftleftarrows
    "leqslant" => '\u{2A7D}', // \leqslant
    "lessdbleqlgreater" => '\u{2A8B}', // \lesseqqgtr
    "lessdot" => '\u{22D6}', // \lessdot
    "lessequalgreater" => '\u{22DA}', // \lesseqgtr
    "lessmuch" => '\u{226A}', // \ll
    "lessnotdblequal" => '\u{2A89}', // \lnapprox
    "lessnotequal" => '\u{2A87}', // \lneq
    "lessorapproxeql" => '\u{2A85}', // \lessapprox
    "lessornotdbleql" => '\u{2268}', // \lneqq
    "lessornotequal" => '\u{2268}', // \lvertneqq
    "lessornotsimilar" => '\u{22E6}', // \lnsim
    "lhd" => '\u{22B2}', // \vartriangleleft
    "llbracket" => '\u{27E6}', // \llbracket
    "lscript" => '\u{2113}', // \ell
    "maltesecross" => '\u{2720}', // \maltese
    "measuredangle" => '\u{2221}', // \measuredangle
    "multicloseleft" => '\u{22C9}', // \ltimes
    "multicloseright" => '\u{22CA}', // \rtimes
    "multimap" => '\u{22B8}', // \multimap
    "multiopenleft" => '\u{22CB}', // \leftthreetimes
    "multiopenright" => '\u{22CC}', // \rightthreetimes
    "nand" => '\u{22BC}', // \barwedge
    "nelement" => '\u{2209}', // \notin
    "nequal" => '\u{2260}', // \neq
    "neswline" => '\u{2571}', // \diagup
    "nexists" => '\u{2204}', // \nexists
    "notapproxequal" => '\u{2247}', // \ncong
    "notarrowboth" => '\u{21AE}', // \nleftrightarrow
    "notarrowleft" => '\u{219A}', // \nleftarrow
    "notarrowright" => '\u{219B}', // \nrightarrow
    "notbar" => '\u{2224}', // \nmid
    "notdblarrowboth" => '\u{21CE}', // \nLeftrightarrow
    "notdblarrowleft" => '\u{21CD}', // \nLeftarrow
    "notdblarrowright" => '\u{21CF}', // \nRightarrow
    "notexists" => '\u{2204}', // \nexists
    "notfollows" => '\u{2281}', // \nsucc
    "notfollowsoreql" => '\u{22E1}', // \nsucceq
    "notforces" => '\u{22AE}', // \nVdash
    "notforcesextra" => '\u{22AF}', // \nVDash
    "notgreaterdblequal" => '\u{2271}', // \ngeqq
    "notgreaterequal" => '\u{2271}', // \ngeq
    "notgreaterorslnteql" => '\u{2271}', // \ngeqslant
    "notlessdblequal" => '\u{2270}', // \nleqq
    "notlessequal" => '\u{2270}', // \nleq
    "notlessorslnteql" => '\u{2270}', // \nleqslant
    "notprecedesoreql" => '\u{22E0}', // \npreceq
    "notsatisfies" => '\u{22AD}', // \nvDash
    "notshortbar" => '\u{2224}', // \nshortmid
    "notshortparallel" => '\u{2226}', // \nshortparallel
    "notsimequal" => '\u{2247}', // \ncong
    "notsimilar" => '\u{2241}', // \nsim
    "notsubseteql" => '\u{2288}', // \nsubseteq
    "notsubsetordbleql" => '\u{2288}', // \nsubseteqq
    "notsubsetoreql" => '\u{228A}', // \varsubsetneq
    "notsuperseteql" => '\u{2289}', // \nsupseteq
    "notsupersetordbleql" => '\u{2289}', // \nsupseteqq
    "notsupersetoreql" => '\u{228B}', // \varsupsetneq
    "nottriangeqlleft" => '\u{22EC}', // \ntrianglelefteq
    "nottriangeqlright" => '\u{22ED}', // \ntrianglerighteq
    "nottriangleleft" => '\u{22EA}', // \ntriangleleft
    "nottriangleright" => '\u{22EB}', // \ntriangleright
    "notturnstile" => '\u{22AC}', // \nvdash
    "notvDash" => '\u{22AD}', // \nvDash
    "nsimilar" => '\u{2241}', // \nsim
    "nwseline" => '\u{2572}', // \diagdown
    "Omegainv" => '\u{2127}', // \mho
    "orunderscore" => '\u{22BB}', // \veebar
    "parallelshort" => '\u{2225}', // \shortparallel
    "perpcorrespond" => '\u{2A5E}', // \doublebarwedge
    "planckover2pi" => '\u{210F}', // \hslash
    "planckover2pi1" => '\u{210F}', // \hbar
    "precedenotdbleqv" => '\u{2AB9}', // \precnapprox
    "precedenotslnteql" => '\u{2AB5}', // \precneqq
    "precedeornoteqvlnt" => '\u{22E8}', // \precnsim
    "precedesequal" => '\u{2AAF}', // \preceq
    "precedesorcurly" => '\u{227C}', // \preccurlyeq
    "precedesorsimilar" => '\u{227E}', // \precsim
    "primereverse" => '\u{2035}', // \backprime
    "revasymptequal" => '\u{22CD}', // \backsimeq
    "revsimilar" => '\u{223D}', // \backsim
    "rhd" => '\u{22B3}', // \vartriangleright
    "rightanglene" => '\u{231D}', // \urcorner
    "rightanglenw" => '\u{231C}', // \ulcorner
    "rightanglese" => '\u{231F}', // \lrcorner
    "rightanglesw" => '\u{231E}', // \llcorner
    "rightrightarrows" => '\u{21C9}', // \rightrightarrows
    "ringinequal" => '\u{2256}', // \eqcirc
    "rrbracket" => '\u{27E7}', // \rrbracket
    "satisfies" => '\u{22A8}', // \vDash
    "shiftleft" => '\u{21B0}', // \Lsh
    "shiftright" => '\u{21B1}', // \Rsh
    "simequal" => '\u{2245}', // \cong
    "similarequal" => '\u{2243}', // \simeq
    "smallsetminus" => '\u{2216}', // \smallsetminus
    "smile" => '\u{2323}', // \smile
    "sphericalangle" => '\u{2222}', // \sphericalangle
    "sqsubset" => '\u{228F}', // \sqsubset
    "sqsupset" => '\u{2290}', // \sqsupset
    "squareimage" => '\u{228F}', // \sqsubset
    "squareminus" => '\u{229F}', // \boxminus
    "squaremultiply" => '\u{22A0}', // \boxtimes
    "squareoriginal" => '\u{2290}', // \sqsupset
    "squareplus" => '\u{229E}', // \boxplus
    "squaresmallsolid" => '\u{25AA}', // \centerdot
    "squiggleleftright" => '\u{21AD}', // \leftrightsquigarrow
    "squiggleright" => '\u{21DD}', // \rightsquigarrow
    "subsetdbl" => '\u{22D0}', // \Subset
    "subsetdblequal" => '\u{2AC5}', // \subseteqq
    "subsetneqq" => '\u{2ACB}', // \subsetneqq
    "subsetnoteql" => '\u{228A}', // \subsetneq
    "subsetsqequal" => '\u{2291}', // \sqsubseteq
    "supersetdbl" => '\u{22D1}', // \Supset
    "supersetdblequal" => '\u{2AC6}', // \supseteqq
    "supersetnoteql" => '\u{228B}', // \supsetneq
    "supersetsqequal" => '\u{2292}', // \sqsupseteq
    "triangledownsld" => '\u{25BE}', // \blacktriangledown
    "triangleinv" => '\u{25BD}', // \triangledown
    "triangleleftequal" => '\u{22B4}', // \trianglelefteq
    "triangleleftsld" => '\u{25C0}', // \blacktriangleleft
    "trianglerightequal" => '\u{22B5}', // \trianglerighteq
    "trianglerightsld" => '\u{25B6}', // \blacktriangleright
    "trianglesolid" => '\u{25B4}', // \blacktriangle
    "turnstileleft" => '\u{22A2}', // \vdash
    "turnstileright" => '\u{22A3}', // \dashv
    "uniondbl" => '\u{22D3}', // \Cup
    "unionmulti" => '\u{228E}', // \uplus
    "unionmultidisplay" => '\u{2A04}', // \biguplus
    "unionmultitext" => '\u{2A04}', // \biguplus
    "unionsq" => '\u{2294}', // \sqcup
    "unionsqdisplay" => '\u{2A06}', // \bigsqcup
    "unionsqtext" => '\u{2A06}', // \bigsqcup
    "unlhd" => '\u{22B4}', // \trianglelefteq
    "unrhd" => '\u{22B5}', // \trianglerighteq
    "uprise" => '\u{22CF}', // \curlywedge
    "upslope" => '\u{2571}', // \diagup
    "vDash" => '\u{22A8}', // \vDash
    "wreathproduct" => '\u{2240}', // \wr
};

/// Convert a Shift-JIS encoded byte sequence (1 or 2 bytes) to a Unicode character.
/// Uses the encoding_rs crate for correct, complete Shift-JIS decoding.
fn shift_jis_to_unicode(code: u16) -> Option<char> {
    let bytes = if code <= 0xFF {
        vec![code as u8]
    } else {
        vec![(code >> 8) as u8, (code & 0xFF) as u8]
    };
    let (decoded, _, had_errors) = encoding_rs::SHIFT_JIS.decode(&bytes);
    if had_errors {
        return None;
    }
    let mut chars = decoded.chars();
    let c = chars.next()?;
    // Ensure only one character was produced
    if chars.next().is_some() {
        return None;
    }
    Some(c)
}

/// Normalize CJK radical "presentation" codepoints to their canonical unified
/// ideograph: CJK Radicals Supplement (U+2E80–2EFF) and Kangxi Radicals
/// (U+2F00–2FDF). These blocks hold the radical glyphs used in dictionaries and
/// are never part of running text — but a font cmap that maps a glyph shared
/// between a radical and its ideograph to the *radical* codepoint (and a
/// GID→Unicode reverse lookup that then prefers it) surfaces e.g. 欠→⽋, 立→⽴.
/// NFKC carries each radical to its ideograph; only chars inside the two radical
/// blocks are touched, so legitimate text (incl. fullwidth forms) is unchanged.
/// Fast-path returns the input untouched when it contains no radical-block char.
fn normalize_cjk_radical_forms(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    fn is_radical(c: char) -> bool {
        // CJK Radicals Supplement (U+2E80–2EFF) + Kangxi Radicals (U+2F00–2FDF),
        // which are contiguous, so a single range covers both blocks.
        matches!(c as u32, 0x2E80..=0x2FDF)
    }
    if !s.chars().any(is_radical) {
        return s.to_string();
    }
    s.chars()
        .flat_map(|c| {
            if is_radical(c) {
                // NFKC-decompose just this radical glyph to its ideograph.
                Box::new(c.nfkc()) as Box<dyn Iterator<Item = char>>
            } else {
                Box::new(std::iter::once(c)) as Box<dyn Iterator<Item = char>>
            }
        })
        .collect()
}

/// Added by DocTwill: a glyph is one sign, also where the file names it by all kinds
/// of hyphen: `<41> <002D 00AD 2010 2011>`, as the printing system of a Mac writes it.
fn one_hyphen(text: String) -> String {
    let kinds: Vec<char> = text.chars().take(5).collect();
    let hyphen = |c: &char| matches!(c, '-' | '\u{ad}' | '\u{2010}' | '\u{2011}');
    let once = (1..kinds.len()).all(|n| !kinds[..n].contains(&kinds[n]));
    if kinds.len() > 1 && once && kinds.iter().all(hyphen) {
        "-".into()
    } else {
        text
    }
}

pub(super) fn program_name(
    chars: &mut HashMap<u8, char>,
    strings: &mut HashMap<u8, String>,
    byte: u8,
    name: &str,
    signs: Option<&str>,
) {
    chars.remove(&byte);
    strings.remove(&byte);
    if let Some(sign) = signs.and_then(|set| crate::formulas::plain_sign(set, name)) {
        strings.insert(byte, sign.to_string());
    }
    if let Some(text) = glyph_name_to_unicode_string(name) {
        let mut letters = text.chars();
        match (letters.next(), letters.next()) {
            (Some(c), None) => {
                chars.insert(byte, c);
            }
            (Some(_), Some(_)) => {
                strings.insert(byte, text);
            }
            _ => {}
        }
    }
}

/// Whether a character is a sign that only formulas have.
fn is_formula_sign(c: char) -> bool {
    matches!(
        c,
        '\u{338}' | '×' | '′'..='‴' | '‖' | '←'..='⋿' | '⌈'..='⌋' | '⌢' | '⌣' | '⟂'..='⧿' | '⨀'..='⫿'
    )
}

/// Whether a file can mean this sign by the other character: another sign, or
/// the letter or mark of a keyboard that looks like it.
fn can_stand_for(c: char, sign: char) -> bool {
    match c {
        // The keys of a Mac, which has them at the numbers below 32.
        '⇠'..='⇪' | '⌃' | '⌘' | '⌤'..='⌦' | '⌫' | '⎋' => false,
        'Δ' => sign == '∆',
        'Σ' => sign == '∑',
        'Π' => sign == '∏',
        'Ø' | 'ø' => sign == '∅',
        'x' | 'X' => sign == '×',
        'o' => sign == '∘',
        'v' => sign == '∨',
        '-' => sign == '−',
        '*' => sign == '∗',
        '|' => matches!(sign, '∣' | '‖' | '∥'),
        '~' => sign == '∼',
        '/' => sign == '∕',
        '\\' => sign == '∖',
        '<' => sign == '⟨',
        '>' => sign == '⟩',
        '.' => sign == '⋅',
        '\'' => sign == '′',
        '"' => sign == '″',
        _ => {
            let mark = matches!(c, '\u{300}'..='\u{36f}' | '\u{591}'..='\u{5bd}' | '\u{20d0}'..='\u{20ff}');
            let unknown =
                matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{fff0}'..='\u{ffff}') || c >= '\u{f0000}';
            !(c.is_ascii() || c.is_control() || c.is_whitespace() || c.is_alphanumeric())
                && !mark
                && !unknown
        }
    }
}

pub(crate) fn glyph_name_to_unicode_string(glyph_name: &str) -> Option<String> {
    // The TeX T1 (Cork) encoding distinguishes the uppercase SS ligature
    // from the lowercase sharp s, whose AGL name starts with a lowercase g.
    if glyph_name == "Germandbls" {
        return Some("SS".to_owned());
    }
    super::character_mapper::glyph_name_to_unicode(glyph_name)
        .or_else(|| TEX_MATH_GLYPH_NAMES.get(glyph_name).map(char::to_string))
        .or_else(|| {
            // The four TeX extension-font sizes change only the dimensions
            // of delimiters and radicals. A partial construction (top,
            // bottom or extender) is not a complete character.
            let stem = ["big", "Big", "bigg", "Bigg"]
                .iter()
                .find_map(|suffix| glyph_name.strip_suffix(suffix))?;
            match stem {
                "parenleft" | "parenright" | "bracketleft" | "bracketright" | "braceleft"
                | "braceright" | "radical" | "slash" | "backslash" | "floorleft" | "floorright"
                | "ceilingleft" | "ceilingright" | "angbracketleft" | "angbracketright"
                | "dblbracketleft" | "dblbracketright" => {
                    super::character_mapper::glyph_name_to_unicode(stem)
                        .or_else(|| TEX_MATH_GLYPH_NAMES.get(stem).map(char::to_string))
                }
                _ => None,
            }
        })
}

/// Check if a character is a ligature.
///
/// This function identifies Unicode ligature characters (U+FB00 to U+FB06)
/// that are commonly used in PDFs for typographic ligatures.
///
/// # Arguments
///
/// * `c` - The character to check
///
/// # Returns
///
/// `true` if the character is a ligature, `false` otherwise.
///
/// ```ignore
/// # use pdf_oxide::fonts::font_dict::is_ligature_char;
/// assert_eq!(is_ligature_char('ﬁ'), true); // U+FB01
/// assert_eq!(is_ligature_char('ﬂ'), true); // U+FB02
/// assert_eq!(is_ligature_char('A'), false);
/// ```ignore
fn is_ligature_char(c: char) -> bool {
    matches!(
        c,
        'ﬀ' |  // ff  - U+FB00
        'ﬁ' |  // fi  - U+FB01
        'ﬂ' |  // fl  - U+FB02
        'ﬃ' |  // ffi - U+FB03
        'ﬄ' |  // ffl - U+FB04
        'ﬅ' |  // st (long s + t) - U+FB05
        'ﬆ' // st - U+FB06
    )
}

/// Expand a ligature character to its ASCII equivalent.
///
/// This function handles the Unicode ligature characters (U+FB00 to U+FB06)
/// and expands them to their multi-character ASCII equivalents.
///
/// # Arguments
///
/// * `c` - The character to potentially expand
///
/// # Returns
///
/// The expanded string if `c` is a ligature, None otherwise.
///
/// ```ignore
/// # use pdf_oxide::fonts::font_dict::expand_ligature_char;
/// assert_eq!(expand_ligature_char('ﬁ'), Some("fi"));
/// assert_eq!(expand_ligature_char('ﬂ'), Some("fl"));
/// assert_eq!(expand_ligature_char('A'), None);
/// ```ignore
pub(super) fn expand_ligature_char(c: char) -> Option<&'static str> {
    match c {
        'ﬀ' => Some("ff"),  // U+FB00
        'ﬁ' => Some("fi"),  // U+FB01
        'ﬂ' => Some("fl"),  // U+FB02
        'ﬃ' => Some("ffi"), // U+FB03
        'ﬄ' => Some("ffl"), // U+FB04
        'ﬅ' => Some("st"),  // U+FB05 (long s + t)
        'ﬆ' => Some("st"),  // U+FB06
        _ => None,
    }
}

/// Expand a Unicode ligature character code to its ASCII equivalent.
///
/// This function handles the Unicode ligature character codes (U+FB00 to U+FB04)
/// and expands them to their multi-character ASCII equivalents.
///
/// This is the u16 character code variant, used in the character mapping priority chain
/// where character codes come as u16 values directly from the PDF.
///
/// # Arguments
///
/// * `char_code` - The character code (as u16) to potentially expand
///
/// # Returns
///
/// The expanded string if `char_code` is a ligature, None otherwise.
///
/// # Examples
/// Look up a character in the Adobe Symbol font encoding.
///
/// This function implements the Symbol font encoding table as defined in
/// PDF Specification Appendix D.4 (ISO 32000-1:2008, pages 996-997).
///
/// Symbol font is used extensively in mathematical and scientific documents
/// for Greek letters, mathematical operators, and special symbols.
///
/// # Arguments
///
/// * `code` - The character code (0-255)
///
/// # Returns
///
/// The corresponding Unicode character, or None if not in the encoding.
///
/// # References
///
/// - PDF 32000-1:2008, Appendix D.4 - Symbol Encoding
///
/// ```ignore
/// # use pdf_oxide::fonts::font_dict::symbol_encoding_lookup;
/// assert_eq!(symbol_encoding_lookup(0x72), Some('ρ')); // rho
/// assert_eq!(symbol_encoding_lookup(0x61), Some('α')); // alpha
/// assert_eq!(symbol_encoding_lookup(0xF2), Some('∫')); // integral
/// ```ignore
fn symbol_encoding_lookup(code: u8) -> Option<char> {
    match code {
        // Greek lowercase letters
        0x61 => Some('α'), // alpha
        0x62 => Some('β'), // beta
        0x63 => Some('χ'), // chi
        0x64 => Some('δ'), // delta
        0x65 => Some('ε'), // epsilon
        0x66 => Some('φ'), // phi
        0x67 => Some('γ'), // gamma
        0x68 => Some('η'), // eta
        0x69 => Some('ι'), // iota
        0x6A => Some('ϕ'), // phi1 (variant)
        0x6B => Some('κ'), // kappa
        0x6C => Some('λ'), // lambda
        0x6D => Some('μ'), // mu
        0x6E => Some('ν'), // nu
        0x6F => Some('ο'), // omicron
        0x70 => Some('π'), // pi
        0x71 => Some('θ'), // theta
        0x72 => Some('ρ'), // rho ← THE IMPORTANT ONE for Pearson's ρ!
        0x73 => Some('σ'), // sigma
        0x74 => Some('τ'), // tau
        0x75 => Some('υ'), // upsilon
        0x76 => Some('ϖ'), // omega1 (variant pi)
        0x77 => Some('ω'), // omega
        0x78 => Some('ξ'), // xi
        0x79 => Some('ψ'), // psi
        0x7A => Some('ζ'), // zeta

        // Greek uppercase letters
        0x41 => Some('Α'), // Alpha
        0x42 => Some('Β'), // Beta
        0x43 => Some('Χ'), // Chi
        0x44 => Some('Δ'), // Delta
        0x45 => Some('Ε'), // Epsilon
        0x46 => Some('Φ'), // Phi
        0x47 => Some('Γ'), // Gamma
        0x48 => Some('Η'), // Eta
        0x49 => Some('Ι'), // Iota
        0x4B => Some('Κ'), // Kappa
        0x4C => Some('Λ'), // Lambda
        0x4D => Some('Μ'), // Mu
        0x4E => Some('Ν'), // Nu
        0x4F => Some('Ο'), // Omicron
        0x50 => Some('Π'), // Pi
        0x51 => Some('Θ'), // Theta
        0x52 => Some('Ρ'), // Rho
        0x53 => Some('Σ'), // Sigma
        0x54 => Some('Τ'), // Tau
        0x55 => Some('Υ'), // Upsilon
        0x57 => Some('Ω'), // Omega
        0x58 => Some('Ξ'), // Xi
        0x59 => Some('Ψ'), // Psi
        0x5A => Some('Ζ'), // Zeta

        // Mathematical operators
        0xB1 => Some('±'), // plusminus
        0xB4 => Some('÷'), // divide
        0xB5 => Some('∞'), // infinity
        0xB6 => Some('∂'), // partialdiff
        0xB7 => Some('•'), // bullet
        0xB9 => Some('≠'), // notequal
        0xBA => Some('≡'), // equivalence
        0xBB => Some('≈'), // approxequal
        0xBC => Some('…'), // ellipsis
        0xBE => Some('⊥'), // perpendicular
        0xBF => Some('⊙'), // circleplus

        0xD0 => Some('°'), // degree
        0xD1 => Some('∇'), // gradient (nabla)
        0xD2 => Some('¬'), // logicalnot
        0xD3 => Some('∧'), // logicaland
        0xD4 => Some('∨'), // logicalor
        0xD5 => Some('∏'), // product ← Product symbol!
        0xD6 => Some('√'), // radical ← Square root!
        0xD7 => Some('⋅'), // dotmath
        0xD8 => Some('⊕'), // circleplus
        0xD9 => Some('⊗'), // circletimes

        0xDA => Some('∈'), // element
        0xDB => Some('∉'), // notelement
        0xDC => Some('∠'), // angle
        0xDD => Some('∇'), // gradient
        0xDE => Some('®'), // registered
        0xDF => Some('©'), // copyright
        0xE0 => Some('™'), // trademark

        0xE1 => Some('∑'), // summation ← Summation symbol!
        0xE2 => Some('⊂'), // propersubset
        0xE3 => Some('⊃'), // propersuperset
        0xE4 => Some('⊆'), // reflexsubset
        0xE5 => Some('⊇'), // reflexsuperset
        0xE6 => Some('∪'), // union
        0xE7 => Some('∩'), // intersection
        0xE8 => Some('∀'), // universal
        0xE9 => Some('∃'), // existential
        0xEA => Some('¬'), // logicalnot

        0xF1 => Some('〈'), // angleleft
        0xF2 => Some('∫'),  // integral ← Integral symbol!
        0xF3 => Some('⌠'),  // integraltp
        0xF4 => Some('⌡'),  // integralbt
        0xF5 => Some('⊓'),  // square intersection
        0xF6 => Some('⊔'),  // square union
        0xF7 => Some('〉'), // angleright

        // Basic punctuation and symbols (overlap with ASCII)
        0x20 => Some(' '), // space
        0x21 => Some('!'), // exclam
        0x22 => Some('∀'), // universal (sometimes mapped here)
        0x23 => Some('#'), // numbersign
        0x24 => Some('∃'), // existential (sometimes mapped here)
        0x25 => Some('%'), // percent
        0x26 => Some('&'), // ampersand
        0x27 => Some('∋'), // suchthat
        0x28 => Some('('), // parenleft
        0x29 => Some(')'), // parenright
        0x2A => Some('∗'), // asteriskmath
        0x2B => Some('+'), // plus
        0x2C => Some(','), // comma
        0x2D => Some('−'), // minus
        0x2E => Some('.'), // period
        0x2F => Some('/'), // slash

        // Digits 0-9 (0x30-0x39) map to themselves
        0x30..=0x39 => Some(code as char),

        0x3A => Some(':'), // colon
        0x3B => Some(';'), // semicolon
        0x3C => Some('<'), // less
        0x3D => Some('='), // equal
        0x3E => Some('>'), // greater
        0x3F => Some('?'), // question

        0x40 => Some('≅'), // congruent

        // Brackets and arrows
        0x5B => Some('['), // bracketleft
        0x5C => Some('∴'), // therefore
        0x5D => Some(']'), // bracketright
        0x5E => Some('⊥'), // perpendicular
        0x5F => Some('_'), // underscore

        0x7B => Some('{'), // braceleft
        0x7C => Some('|'), // bar
        0x7D => Some('}'), // braceright
        0x7E => Some('∼'), // similar

        // Math operators previously missing from the Adobe Symbol set (Annex D.5).
        0xA3 => Some('\u{2264}'), // ≤ lessequal    (octal 243)
        0xA5 => Some('\u{221E}'), // ∞ infinity     (octal 245)
        0xB3 => Some('\u{2265}'), // ≥ greaterequal (octal 263)

        _ => None,
    }
}

/// Look up a character in the Adobe ZapfDingbats font encoding.
///
/// This function implements a subset of the ZapfDingbats font encoding table
/// as defined in PDF Specification Appendix D.5 (ISO 32000-1:2008, page 998).
///
/// ZapfDingbats font is used for ornamental symbols, arrows, and decorative characters.
///
/// # Arguments
///
/// * `code` - The character code (0-255)
///
/// # Returns
///
/// The corresponding Unicode character, or None if not in the encoding.
///
/// # References
///
/// - PDF 32000-1:2008, Appendix D.5 - ZapfDingbats Encoding
pub(super) fn zapf_dingbats_encoding_lookup(code: u8) -> Option<char> {
    match code {
        0x20 => Some(' '), // space
        0x21 => Some('✁'), // scissors
        0x22 => Some('✂'), // scissors (filled)
        0x23 => Some('✃'), // scissors (outline)
        0x24 => Some('✄'), // scissors (small)
        0x25 => Some('☎'), // telephone
        0x26 => Some('✆'), // telephone (filled)
        0x27 => Some('✇'), // tape drive
        0x28 => Some('✈'), // airplane
        0x29 => Some('✉'), // envelope
        0x2A => Some('☛'), // hand pointing right
        0x2B => Some('☞'), // hand pointing right (filled)
        0x2C => Some('✌'), // victory hand
        0x2D => Some('✍'), // writing hand
        0x2E => Some('✎'), // pencil
        0x2F => Some('✏'), // pencil (filled)

        0x30 => Some('✐'), // pen nib
        0x31 => Some('✑'), // pen nib (filled)
        0x32 => Some('✒'), // pen nib (outline)
        0x33 => Some('✓'), // checkmark
        0x34 => Some('✔'), // checkmark (bold)
        0x35 => Some('✕'), // multiplication X
        0x36 => Some('✖'), // multiplication X (heavy)
        0x37 => Some('✗'), // ballot X
        0x38 => Some('✘'), // ballot X (heavy)
        0x39 => Some('✙'), // outlined Greek cross
        0x3A => Some('✚'), // heavy Greek cross
        0x3B => Some('✛'), // open center cross
        0x3C => Some('✜'), // heavy open center cross
        0x3D => Some('✝'), // Latin cross
        0x3E => Some('✞'), // Latin cross (shadowed)
        0x3F => Some('✟'), // Latin cross (outline)

        // Common symbols
        0x40 => Some('✠'), // Maltese cross
        0x41 => Some('✡'), // Star of David
        0x42 => Some('✢'), // four teardrop-spoked asterisk
        0x43 => Some('✣'), // four balloon-spoked asterisk
        0x44 => Some('✤'), // heavy four balloon-spoked asterisk
        0x45 => Some('✥'), // four club-spoked asterisk
        0x46 => Some('✦'), // black four pointed star
        0x47 => Some('✧'), // white four pointed star
        0x48 => Some('★'), // black star
        0x49 => Some('✩'), // outlined black star
        0x4A => Some('✪'), // circled white star
        0x4B => Some('✫'), // circled black star
        0x4C => Some('✬'), // shadowed white star
        0x4D => Some('✭'), // heavy asterisk
        0x4E => Some('✮'), // eight spoke asterisk
        0x4F => Some('✯'), // eight pointed black star

        // More ornaments
        0x50 => Some('✰'), // eight pointed pinwheel star
        0x51 => Some('✱'), // heavy eight pointed pinwheel star
        0x52 => Some('✲'), // eight pointed star
        0x53 => Some('✳'), // eight pointed star (outlined)
        0x54 => Some('✴'), // eight pointed star (heavy)
        0x55 => Some('✵'), // six pointed black star
        0x56 => Some('✶'), // six pointed star
        0x57 => Some('✷'), // eight pointed star (black)
        0x58 => Some('✸'), // heavy eight pointed star
        0x59 => Some('✹'), // twelve pointed black star
        0x5A => Some('✺'), // sixteen pointed star
        0x5B => Some('✻'), // teardrop-spoked asterisk
        0x5C => Some('✼'), // open center teardrop-spoked asterisk
        0x5D => Some('✽'), // heavy teardrop-spoked asterisk
        0x5E => Some('✾'), // six petalled black and white florette
        0x5F => Some('✿'), // black florette

        // Geometric shapes
        0x60 => Some('❀'), // white florette
        0x61 => Some('❁'), // eight petalled outlined black florette
        0x62 => Some('❂'), // circled open center eight pointed star
        0x63 => Some('❃'), // heavy teardrop-spoked pinwheel asterisk
        0x64 => Some('❄'), // snowflake
        0x65 => Some('❅'), // tight trifoliate snowflake
        0x66 => Some('❆'), // heavy chevron snowflake
        0x67 => Some('❇'), // sparkle
        0x68 => Some('❈'), // heavy sparkle
        0x69 => Some('❉'), // balloon-spoked asterisk
        0x6A => Some('❊'), // eight teardrop-spoked propeller asterisk
        0x6B => Some('❋'), // heavy eight teardrop-spoked propeller asterisk

        // Shapes, with the names that Adobe gives to their glyphs.
        0x6C => Some('●'),                                            // a71
        0x6D => Some('❍'),                                            // a72
        0x6E => Some('■'),                                            // a73
        0x6F..=0x72 => char::from_u32(0x274F + (code as u32 - 0x6F)), // ❏ ❒  a74 a203 a75 a204
        0x73 => Some('▲'),                                            // a76
        0x74 => Some('▼'),                                            // a77
        0x75 => Some('◆'),                                            // a78
        0x76 => Some('❖'),                                            // a79
        0x77 => Some('◗'),                                            // a81
        0x78..=0x7E => char::from_u32(0x2758 + (code as u32 - 0x78)), // ❘ ❞  a82 … a100

        // Brackets, then ornaments and the suits of cards.
        0x80..=0x8D => char::from_u32(0x2768 + (code as u32 - 0x80)), // ❨ ❵  a89 … a96
        0xA1..=0xA7 => char::from_u32(0x2761 + (code as u32 - 0xA1)), // ❡ ❧  a101 … a108
        0xA8 => Some('♣'),                                            // a112
        0xA9 => Some('♦'),                                            // a111
        0xAA => Some('♥'),                                            // a110
        0xAB => Some('♠'),                                            // a109

        // Circled digits (Annex D.6, octal 254–323), previously dropped. Codes
        // are the spec's octal CODE in hex; each range is contiguous in Unicode.
        0xAC..=0xB5 => char::from_u32(0x2460 + (code as u32 - 0xAC)), // ① ⑩  a120 a129
        0xB6..=0xBF => char::from_u32(0x2776 + (code as u32 - 0xB6)), // ❶ ❿  a130 a139
        0xC0..=0xC9 => char::from_u32(0x2780 + (code as u32 - 0xC0)), // ➀ ➉  a140 a149
        0xCA..=0xD3 => char::from_u32(0x278A + (code as u32 - 0xCA)), // ➊ ➓  a150 a159

        // Arrows (Annex D.6, octal 324–376): four singletons, then two runs.
        0xD4 => Some('\u{2794}'), // ➔ a160  heavy wide-headed rightwards arrow
        0xD5 => Some('\u{2192}'), // → a161  rightwards arrow
        0xD6 => Some('\u{2194}'), // ↔ a163  left right arrow
        0xD7 => Some('\u{2195}'), // ↕ a164  up down arrow
        0xD8..=0xEF => char::from_u32(0x2798 + (code as u32 - 0xD8)), // ➘ ➯  a196…a182
        0xF1..=0xFE => char::from_u32(0x27B1 + (code as u32 - 0xF1)), // ➱ ➾  a201…a191

        _ => None,
    }
}

/// Look up a character in PDFDocEncoding.
///
/// PDFDocEncoding is a superset of ISO Latin-1 used as the default encoding
/// for PDF text strings and metadata (bookmarks, annotations, document info).
///
/// Codes 0-127 are identical to ASCII.
/// Codes 128-159 have special mappings (different from ISO Latin-1).
/// Codes 160-255 are identical to ISO Latin-1.
///
/// # PDF Spec Reference
///
/// ISO 32000-1:2008, Appendix D.2, Table D.2, page 994
///
/// # Arguments
///
/// * `code` - The byte code to look up (0-255)
///
/// # Returns
///
/// The Unicode character for this code, or None for undefined codes
pub fn pdfdoc_encoding_lookup(code: u8) -> Option<char> {
    match code {
        // ASCII range (0-127)
        0x00..=0x7F => Some(code as char),

        // PDFDocEncoding special range (128-159)
        0x80 => Some('•'),        // bullet
        0x81 => Some('†'),        // dagger
        0x82 => Some('‡'),        // daggerdbl
        0x83 => Some('…'),        // ellipsis
        0x84 => Some('—'),        // emdash
        0x85 => Some('–'),        // endash
        0x86 => Some('ƒ'),        // florin
        0x87 => Some('⁄'),        // fraction
        0x88 => Some('‹'),        // guilsinglleft
        0x89 => Some('›'),        // guilsinglright
        0x8A => Some('−'),        // minus (different from hyphen!)
        0x8B => Some('‰'),        // perthousand
        0x8C => Some('„'),        // quotedblbase
        0x8D => Some('"'),        // quotedblleft
        0x8E => Some('"'),        // quotedblright
        0x8F => Some('\u{2018}'), // quoteleft (left single quotation mark)
        0x90 => Some('\u{2019}'), // quoteright (right single quotation mark)
        0x91 => Some('‚'),        // quotesinglbase
        0x92 => Some('™'),        // trademark
        0x93 => Some('ﬁ'),        // fi ligature
        0x94 => Some('ﬂ'),        // fl ligature
        0x95 => Some('Ł'),        // Lslash
        0x96 => Some('Œ'),        // OE
        0x97 => Some('Š'),        // Scaron
        0x98 => Some('Ÿ'),        // Ydieresis
        0x99 => Some('Ž'),        // Zcaron
        0x9A => Some('ı'),        // dotlessi
        0x9B => Some('ł'),        // lslash
        0x9C => Some('œ'),        // oe
        0x9D => Some('š'),        // scaron
        0x9E => Some('ž'),        // zcaron
        0x9F => None,             // undefined

        // ISO Latin-1 range (160-255) - direct mapping
        0xA0..=0xFF => Some(code as char),
    }
}

/// Look up a character in a standard PDF encoding.
///
/// This function provides support for standard PDF encodings including
/// PDFDocEncoding, WinAnsiEncoding, StandardEncoding, and MacRomanEncoding.
///
/// # Arguments
///
/// * `encoding` - The encoding name (e.g., "WinAnsiEncoding", "PDFDocEncoding")
/// * `code` - The character code (0-255)
///
/// # Returns
///
/// The Unicode string for this character, or None if not in the encoding.
pub(super) fn standard_encoding_lookup(encoding: &str, code: u8) -> Option<String> {
    match encoding {
        "PDFDocEncoding" => {
            // PDFDocEncoding: superset of ISO Latin-1 with special 128-159 range
            pdfdoc_encoding_lookup(code).map(|c| c.to_string())
        }
        "WinAnsiEncoding" => {
            // ASCII printable range (32-126)
            if (32..=126).contains(&code) {
                return Some((code as char).to_string());
            }

            // WinAnsiEncoding extended range (128-255)
            // Based on Windows-1252 encoding
            let unicode = match code {
                // Annex D.2 assigns the otherwise unused slots above
                // octal 040 to bullet in the PDF WinAnsi encoding.
                0x7F | 0x81 | 0x8D | 0x8F | 0x90 | 0x9D => '•',
                0xAD => '-',        // Annex D.2, second slot for /hyphen
                0x80 => '\u{20AC}', // Euro sign
                0x82 => '\u{201A}', // Single low-9 quotation mark
                0x83 => '\u{0192}', // Latin small letter f with hook
                0x84 => '\u{201E}', // Double low-9 quotation mark
                0x85 => '\u{2026}', // Horizontal ellipsis
                0x86 => '\u{2020}', // Dagger
                0x87 => '\u{2021}', // Double dagger
                0x88 => '\u{02C6}', // Modifier letter circumflex accent
                0x89 => '\u{2030}', // Per mille sign
                0x8A => '\u{0160}', // Latin capital letter S with caron
                0x8B => '\u{2039}', // Single left-pointing angle quotation mark
                0x8C => '\u{0152}', // Latin capital ligature OE
                0x8E => '\u{017D}', // Latin capital letter Z with caron
                0x91 => '\u{2018}', // Left single quotation mark
                0x92 => '\u{2019}', // Right single quotation mark
                0x93 => '\u{201C}', // Left double quotation mark
                0x94 => '\u{201D}', // Right double quotation mark
                0x95 => '\u{2022}', // Bullet
                0x96 => '\u{2013}', // En dash
                0x97 => '\u{2014}', // Em dash
                0x98 => '\u{02DC}', // Small tilde
                0x99 => '\u{2122}', // Trade mark sign
                0x9A => '\u{0161}', // Latin small letter s with caron
                0x9B => '\u{203A}', // Single right-pointing angle quotation mark
                0x9C => '\u{0153}', // Latin small ligature oe
                0x9E => '\u{017E}', // Latin small letter z with caron
                0x9F => '\u{0178}', // Latin capital letter Y with diaeresis
                // 0xA0-0xFF: Direct mapping to Unicode (ISO-8859-1)
                _ if code >= 0xA0 => char::from_u32(code as u32)?,
                _ => return None,
            };
            Some(unicode.to_string())
        }
        "StandardEncoding" => {
            // PostScript StandardEncoding per PDF Spec ISO 32000-1:2008, Annex D, Table D.1
            // NOTE: StandardEncoding differs significantly from ISO-8859-1 in the 0xA0-0xFF range.
            // Using ISO-8859-1 fallback here would produce wrong characters for ligatures,
            // smart quotes, accents, and other typographic characters.
            if (32..=126).contains(&code) {
                // Most codes in 32–126 match ASCII, with one notable exception:
                // 0x27 = "quoteright" → U+2019 (RIGHT SINGLE QUOTATION MARK)
                // All other printable ASCII codes are identity-mapped.
                let ch = match code {
                    0x27 => '\u{2019}', // quoteright
                    _ => code as char,
                };
                Some(ch.to_string())
            } else {
                let unicode = match code {
                    // 0xA0-0xAF
                    0xA1 => '\u{00A1}', // exclamdown
                    0xA2 => '\u{00A2}', // cent
                    0xA3 => '\u{00A3}', // sterling
                    0xA4 => '\u{2044}', // fraction (NOT currency ¤)
                    0xA5 => '\u{00A5}', // yen
                    0xA6 => '\u{0192}', // florin (NOT broken bar)
                    0xA7 => '\u{00A7}', // section
                    0xA8 => '\u{00A4}', // currency (NOT dieresis)
                    0xA9 => '\u{0027}', // quotesingle (NOT copyright)
                    0xAA => '\u{201C}', // quotedblleft (NOT ordfeminine)
                    0xAB => '\u{00AB}', // guillemotleft
                    0xAC => '\u{2039}', // guilsinglleft (NOT not-sign)
                    0xAD => '\u{203A}', // guilsinglright (NOT soft-hyphen)
                    0xAE => '\u{FB01}', // fi ligature (NOT registered)
                    0xAF => '\u{FB02}', // fl ligature (NOT macron)
                    // 0xB0-0xBF
                    0xB1 => '\u{2013}', // endash (NOT plus-minus)
                    0xB2 => '\u{2020}', // dagger (NOT superscript 2)
                    0xB3 => '\u{2021}', // daggerdbl (NOT superscript 3)
                    0xB4 => '\u{00B7}', // periodcentered (NOT acute accent)
                    0xB6 => '\u{00B6}', // paragraph
                    0xB7 => '\u{2022}', // bullet (NOT middle dot)
                    0xB8 => '\u{201A}', // quotesinglbase (NOT cedilla)
                    0xB9 => '\u{201E}', // quotedblbase (NOT superscript 1)
                    0xBA => '\u{201D}', // quotedblright (NOT ordmasculine)
                    0xBB => '\u{00BB}', // guillemotright
                    0xBC => '\u{2026}', // ellipsis (NOT one quarter)
                    0xBD => '\u{2030}', // perthousand (NOT one half)
                    0xBF => '\u{00BF}', // questiondown
                    // 0xC0-0xCF — accent marks and modifiers
                    0xC1 => '\u{0060}', // grave (NOT A-grave)
                    0xC2 => '\u{00B4}', // acute (NOT A-circumflex)
                    0xC3 => '\u{02C6}', // circumflex (NOT A-tilde)
                    0xC4 => '\u{02DC}', // tilde (NOT A-dieresis)
                    0xC5 => '\u{00AF}', // macron (NOT A-ring)
                    0xC6 => '\u{02D8}', // breve (NOT AE)
                    0xC7 => '\u{02D9}', // dotaccent (NOT C-cedilla)
                    0xC8 => '\u{00A8}', // dieresis (NOT E-grave)
                    0xCA => '\u{02DA}', // ring (NOT E-circumflex)
                    0xCB => '\u{00B8}', // cedilla (NOT E-dieresis)
                    0xCD => '\u{02DD}', // hungarumlaut (NOT I-acute)
                    0xCE => '\u{02DB}', // ogonek (NOT I-circumflex)
                    0xCF => '\u{02C7}', // caron (NOT I-dieresis)
                    // 0xD0 — em dash
                    0xD0 => '\u{2014}', // emdash (NOT Eth)
                    // 0xE0-0xEF — uppercase special chars
                    0xE1 => '\u{00C6}', // AE (NOT a-acute)
                    0xE3 => '\u{00AA}', // ordfeminine (NOT a-tilde)
                    0xE8 => '\u{0141}', // Lslash (NOT e-grave)
                    0xE9 => '\u{00D8}', // Oslash (NOT e-acute)
                    0xEA => '\u{0152}', // OE (NOT e-circumflex)
                    0xEB => '\u{00BA}', // ordmasculine (NOT e-dieresis)
                    // 0xF0-0xFF — lowercase special chars
                    0xF1 => '\u{00E6}', // ae (NOT n-tilde)
                    0xF5 => '\u{0131}', // dotlessi (NOT o-tilde)
                    0xF8 => '\u{0142}', // lslash (NOT o-stroke)
                    0xF9 => '\u{00F8}', // oslash (NOT u-grave)
                    0xFA => '\u{0153}', // oe (NOT u-acute)
                    0xFB => '\u{00DF}', // germandbls (NOT u-circumflex)
                    _ => return None,
                };
                Some(unicode.to_string())
            }
        }
        "MacRomanEncoding" => {
            // ASCII range is the same
            if (32..=126).contains(&code) {
                Some((code as char).to_string())
            } else {
                // Complete Mac OS Roman encoding per PDF Spec ISO 32000-1:2008, Annex D, Table D.2
                let unicode = match code {
                    // 0x80-0x9F: Accented letters
                    0x80 => '\u{00C4}', // Adieresis
                    0x81 => '\u{00C5}', // Aring
                    0x82 => '\u{00C7}', // Ccedilla
                    0x83 => '\u{00C9}', // Eacute
                    0x84 => '\u{00D1}', // Ntilde
                    0x85 => '\u{00D6}', // Odieresis
                    0x86 => '\u{00DC}', // Udieresis
                    0x87 => '\u{00E1}', // aacute
                    0x88 => '\u{00E0}', // agrave
                    0x89 => '\u{00E2}', // acircumflex
                    0x8A => '\u{00E4}', // adieresis
                    0x8B => '\u{00E3}', // atilde
                    0x8C => '\u{00E5}', // aring
                    0x8D => '\u{00E7}', // ccedilla
                    0x8E => '\u{00E9}', // eacute
                    0x8F => '\u{00E8}', // egrave
                    0x90 => '\u{00EA}', // ecircumflex
                    0x91 => '\u{00EB}', // edieresis
                    0x92 => '\u{00ED}', // iacute
                    0x93 => '\u{00EC}', // igrave
                    0x94 => '\u{00EE}', // icircumflex
                    0x95 => '\u{00EF}', // idieresis
                    0x96 => '\u{00F1}', // ntilde
                    0x97 => '\u{00F3}', // oacute
                    0x98 => '\u{00F2}', // ograve
                    0x99 => '\u{00F4}', // ocircumflex
                    0x9A => '\u{00F6}', // odieresis
                    0x9B => '\u{00F5}', // otilde
                    0x9C => '\u{00FA}', // uacute
                    0x9D => '\u{00F9}', // ugrave
                    0x9E => '\u{00FB}', // ucircumflex
                    0x9F => '\u{00FC}', // udieresis
                    // 0xA0-0xBF: Symbols and punctuation (NOT Latin-1!)
                    0xA0 => '\u{2020}', // dagger (NOT NBSP)
                    0xA1 => '\u{00B0}', // degree (NOT inverted exclamation)
                    0xA2 => '\u{00A2}', // cent
                    0xA3 => '\u{00A3}', // sterling
                    0xA4 => '\u{00A7}', // section (NOT currency sign)
                    0xA5 => '\u{2022}', // bullet (NOT yen)
                    0xA6 => '\u{00B6}', // paragraph (NOT broken bar)
                    0xA7 => '\u{00DF}', // germandbls (NOT section)
                    0xA8 => '\u{00AE}', // registered (NOT dieresis)
                    0xA9 => '\u{00A9}', // copyright
                    0xAA => '\u{2122}', // trademark (NOT ordfeminine)
                    0xAB => '\u{00B4}', // acute (NOT guillemotleft)
                    0xAC => '\u{00A8}', // dieresis (NOT logical not)
                    0xAD => '\u{2260}', // notequal (NOT soft hyphen)
                    0xAE => '\u{00C6}', // AE (NOT registered)
                    0xAF => '\u{00D8}', // Oslash (NOT macron)
                    0xB0 => '\u{221E}', // infinity (NOT degree)
                    0xB1 => '\u{00B1}', // plusminus
                    0xB2 => '\u{2264}', // lessequal (NOT superscript 2)
                    0xB3 => '\u{2265}', // greaterequal (NOT superscript 3)
                    0xB4 => '\u{00A5}', // yen (NOT acute)
                    0xB5 => '\u{00B5}', // mu
                    0xB6 => '\u{2202}', // partialdiff (NOT paragraph)
                    0xB7 => '\u{2211}', // summation (NOT middle dot)
                    0xB8 => '\u{220F}', // product (NOT cedilla)
                    0xB9 => '\u{03C0}', // pi (NOT superscript 1)
                    0xBA => '\u{222B}', // integral (NOT ordmasculine)
                    0xBB => '\u{00AA}', // ordfeminine (NOT guillemotright)
                    0xBC => '\u{00BA}', // ordmasculine (NOT one quarter)
                    0xBD => '\u{2126}', // Omega (NOT one half)
                    0xBE => '\u{00E6}', // ae (NOT three quarters)
                    0xBF => '\u{00F8}', // oslash (NOT inverted question)
                    // 0xC0-0xCF: More symbols and accented capitals
                    0xC0 => '\u{00BF}', // questiondown
                    0xC1 => '\u{00A1}', // exclamdown
                    0xC2 => '\u{00AC}', // logicalnot
                    0xC3 => '\u{221A}', // radical
                    0xC4 => '\u{0192}', // florin
                    0xC5 => '\u{2248}', // approxequal
                    0xC6 => '\u{2206}', // Delta
                    0xC7 => '\u{00AB}', // guillemotleft
                    0xC8 => '\u{00BB}', // guillemotright
                    0xC9 => '\u{2026}', // ellipsis
                    0xCA => '\u{00A0}', // nonbreakingspace
                    0xCB => '\u{00C0}', // Agrave
                    0xCC => '\u{00C3}', // Atilde
                    0xCD => '\u{00D5}', // Otilde
                    0xCE => '\u{0152}', // OE
                    0xCF => '\u{0153}', // oe
                    // 0xD0-0xDF: Dashes, quotes, ligatures
                    0xD0 => '\u{2013}', // endash
                    0xD1 => '\u{2014}', // emdash
                    0xD2 => '\u{201C}', // quotedblleft
                    0xD3 => '\u{201D}', // quotedblright
                    0xD4 => '\u{2018}', // quoteleft
                    0xD5 => '\u{2019}', // quoteright
                    0xD6 => '\u{00F7}', // divide
                    0xD7 => '\u{25CA}', // lozenge
                    0xD8 => '\u{00FF}', // ydieresis
                    0xD9 => '\u{0178}', // Ydieresis
                    0xDA => '\u{2044}', // fraction
                    0xDB => '\u{20AC}', // Euro
                    0xDC => '\u{2039}', // guilsinglleft
                    0xDD => '\u{203A}', // guilsinglright
                    0xDE => '\u{FB01}', // fi ligature
                    0xDF => '\u{FB02}', // fl ligature
                    // 0xE0-0xEF: More symbols and accented capitals
                    0xE0 => '\u{2021}', // daggerdbl
                    0xE1 => '\u{00B7}', // periodcentered
                    0xE2 => '\u{201A}', // quotesinglbase
                    0xE3 => '\u{201E}', // quotedblbase
                    0xE4 => '\u{2030}', // perthousand
                    0xE5 => '\u{00C2}', // Acircumflex
                    0xE6 => '\u{00CA}', // Ecircumflex
                    0xE7 => '\u{00C1}', // Aacute
                    0xE8 => '\u{00CB}', // Edieresis
                    0xE9 => '\u{00C8}', // Egrave
                    0xEA => '\u{00CD}', // Iacute
                    0xEB => '\u{00CE}', // Icircumflex
                    0xEC => '\u{00CF}', // Idieresis
                    0xED => '\u{00CC}', // Igrave
                    0xEE => '\u{00D3}', // Oacute
                    0xEF => '\u{00D4}', // Ocircumflex
                    // 0xF0-0xFF: More accented and special chars
                    0xF0 => '\u{F8FF}', // Apple logo (private use area)
                    0xF1 => '\u{00D2}', // Ograve
                    0xF2 => '\u{00DA}', // Uacute
                    0xF3 => '\u{00DB}', // Ucircumflex
                    0xF4 => '\u{00D9}', // Ugrave
                    0xF5 => '\u{0131}', // dotlessi
                    0xF6 => '\u{02C6}', // circumflex
                    0xF7 => '\u{02DC}', // tilde
                    0xF8 => '\u{00AF}', // macron
                    0xF9 => '\u{02D8}', // breve
                    0xFA => '\u{02D9}', // dotaccent
                    0xFB => '\u{02DA}', // ring
                    0xFC => '\u{00B8}', // cedilla
                    0xFD => '\u{02DD}', // hungarumlaut
                    0xFE => '\u{02DB}', // ogonek
                    0xFF => '\u{02C7}', // caron
                    _ => return None,
                };
                Some(unicode.to_string())
            }
        }
        _ => None,
    }
}

/// Decode a raw CJK multi-byte character code to Unicode using legacy encodings.
///
/// For Type0 fonts using named CJK CMaps (e.g., "GBK-EUC-H", "GB-EUC-H",
/// "ETen-B5-H", "EUC-H", "KSC-EUC-H"), the 2-byte value read from the content
/// stream is NOT an Adobe CID — it is a raw multi-byte encoding value (GBK,
/// EUC-CN, Big5, EUC-JP, or EUC-KR). Adobe-GB1 CIDs cap at ~30 553, so
/// `lookup_predefined_cmap` always returns None for GBK values ≥ 0xA1A1,
/// the caller falls through to a broken `char::from_u32` path that maps them
/// to Korean Hangul (same code-point range).
///
/// This function catches that case and decodes with encoding_rs so the correct
/// CJK characters come out.
fn decode_cjk_raw_charcode(
    char_code: u32,
    enc_name: &str,
    cid_system_info: &Option<CIDSystemInfo>,
) -> Option<String> {
    let ordering = cid_system_info
        .as_ref()
        .map(|i| i.ordering.as_str())
        .unwrap_or("");

    // CORPUS-3: the bare Adobe predefined CMaps "H"/"V" are (overwhelmingly)
    // Adobe-Japan1-H/V and carry JIS X 0208 codes in GL form (both bytes
    // 0x21–0x7E). encoding_rs decodes EUC-JP (high bit set), so lift GL→EUC by
    // OR-ing 0x8080, then decode. Recovers non-embedded Japanese (noembed-jis7:
    // "あいうえお" was emitted as garbage "CACCCECGCI").
    if (enc_name == "H" || enc_name == "V") && (ordering == "Japan1" || ordering.is_empty()) {
        let hi = (char_code >> 8) & 0xFF;
        let lo = char_code & 0xFF;
        if (0x21..=0x7E).contains(&hi) && (0x21..=0x7E).contains(&lo) {
            let euc = [(hi | 0x80) as u8, (lo | 0x80) as u8];
            let (decoded, _, errors) = encoding_rs::EUC_JP.decode(&euc);
            if !errors {
                let r = decoded.replace('\u{FFFD}', "");
                if !r.is_empty() {
                    return Some(r);
                }
            }
        }
        // ASCII range (single-byte-ish codes 0x20–0x7E) pass through as-is.
        if char_code <= 0x7E {
            if let Some(c) = char::from_u32(char_code) {
                return Some(c.to_string());
            }
        }
    }

    // Determine which legacy encoding applies based on the CMap name and ordering.
    // CMap names that imply raw legacy encoding (not CID-keyed identity):
    let enc: Option<&'static encoding_rs::Encoding> = if enc_name.contains("GBK")
        || enc_name.contains("GB-")
        || enc_name.contains("GBpc")
        || (enc_name.contains("EUC") && (ordering == "GB1" || enc_name.starts_with("GB")))
    {
        Some(encoding_rs::GBK)
    } else if enc_name.contains("B5")
        || enc_name.contains("CNS")
        || (enc_name.contains("EUC") && ordering == "CNS1")
    {
        Some(encoding_rs::BIG5)
    } else if enc_name.contains("EUC") && ordering == "Japan1" {
        Some(encoding_rs::EUC_JP)
    } else if (enc_name.contains("KSC") || enc_name.contains("KSCms")) && ordering == "Korea1" {
        Some(encoding_rs::EUC_KR)
    } else {
        None
    };

    let enc = enc?;

    // Reconstruct the raw bytes from the 2-byte char_code (big-endian)
    let bytes: [u8; 2] = [((char_code >> 8) & 0xFF) as u8, (char_code & 0xFF) as u8];

    let (decoded, _, errors) = enc.decode(&bytes);
    if errors {
        return None;
    }
    // Skip the replacement character U+FFFD (decoding failed)
    let result = decoded.replace('\u{FFFD}', "");
    if result.is_empty() {
        None
    } else {
        Some(result)
    }
}

/// Ascent/descent (as fractions of em) for the 14 standard PDF fonts.
/// Values from Adobe AFM files; used when no FontDescriptor is present.
fn standard_font_metrics(base_font: &str) -> Option<(f32, f32)> {
    // Strip subset prefix (e.g. "ABCDEF+Courier" -> "Courier")
    let name = if let Some(pos) = base_font.find('+') {
        &base_font[pos + 1..]
    } else {
        base_font
    };
    match name {
        "Courier" | "Courier-Bold" | "Courier-Oblique" | "Courier-BoldOblique" => {
            Some((0.629, -0.157))
        }
        "Helvetica" | "Helvetica-Bold" | "Helvetica-Oblique" | "Helvetica-BoldOblique" => {
            Some((0.718, -0.207))
        }
        "Times-Roman" => Some((0.683, -0.217)),
        "Times-Bold" => Some((0.676, -0.205)),
        "Times-Italic" => Some((0.683, -0.205)),
        "Times-BoldItalic" => Some((0.683, -0.205)),
        "Symbol" => Some((1.010, -0.293)),
        "ZapfDingbats" => Some((0.820, -0.143)),
        _ => None,
    }
}

/// The `/FirstChar` of a simple font and its `/Widths`, an entry for each
/// code from there; an entry that is not a number is `None`.
fn listed_widths(
    font_dict: &HashMap<String, Object>,
    doc: &PdfDocument,
) -> (i64, Vec<Option<f32>>) {
    let first = font_dict
        .get("FirstChar")
        .and_then(Object::as_integer)
        .unwrap_or(0);
    let widths = font_dict
        .get("Widths")
        .and_then(|w| match w.as_reference() {
            Some(id) => doc.load_object(id).ok(),
            None => Some(w.clone()),
        })
        .and_then(|w| {
            w.as_array().map(|a| {
                a.iter()
                    .map(|o| {
                        o.as_integer()
                            .map(|i| i as f32)
                            .or_else(|| o.as_real().map(|r| r as f32))
                    })
                    .collect()
            })
        })
        .unwrap_or_default();
    (first, widths)
}
