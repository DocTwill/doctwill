// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Text block representation for layout analysis.
//!
//! This module defines structures for representing text elements in a PDF document
//! with their geometric and styling information.

use crate::extractors::text::ArtifactType;
use crate::geometry::{Point, Rect};
use crate::structure::McidScope;

/// A text span (complete string from a Tj/TJ operator).
///
/// This represents text as the PDF specification provides it - complete strings
/// from text showing operators, not individual characters. This is the correct
/// approach per PDF spec ISO 32000-1:2008.
///
/// Extracting complete strings instead of individual characters:
/// - Avoids overlapping character issues
/// - Preserves PDF's text positioning intent
/// - Matches industry best practices
/// - More robust for complex layouts
#[derive(Debug, Clone, serde::Serialize)]

pub struct TextSpan {
    /// The complete text string
    pub text: String,
    /// Bounding box of the entire span in PDF coordinates (points)
    pub bbox: Rect,
    /// Font name/family
    pub font_name: String,
    /// Font size in points
    pub font_size: f32,
    /// Font weight (normal or bold)
    pub font_weight: FontWeight,
    /// Font style: italic or normal
    pub is_italic: bool,
    /// Whether the font is monospaced (from PDF font descriptor FixedPitch flag)
    pub is_monospace: bool,
    /// Text color
    pub color: Color,
    /// Marked Content ID (for Tagged PDFs)
    pub mcid: Option<u32>,
    /// Content-stream scope of [`Self::mcid`] (ISO 32000-1:2008 §14.7.4.3).
    ///
    /// MCIDs are scoped to a single content stream — page, Form
    /// XObject, or Tiling Pattern — not to a page globally. When this
    /// span's `mcid` was emitted inside a Form XObject's content
    /// stream, `mcid_scope` is `Form(<form_ref>)`; inside a Tiling
    /// Pattern, `Pattern(<pattern_ref>)`; otherwise `Page(page_index)`
    /// for the page that owns the top-level content stream the span
    /// came from.
    ///
    /// The struct-tree `/ActualText` applier keys lookups by
    /// `(mcid_scope, mcid)` so two Form XObjects on the same page that
    /// each carry MCID 0 do not collide and overwrite each other's
    /// replacements.
    ///
    /// `None` for spans extracted before page-index attribution
    /// completes (e.g. mid-extraction internal spans) or for synthetic
    /// test fixtures.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub mcid_scope: Option<McidScope>,
    /// Extraction sequence number
    pub sequence: usize,
    /// If true, this span was created by splitting fused words
    pub split_boundary_before: bool,
    /// If true, this span was created by the TJ processor as a space
    pub offset_semantic: bool,
    /// Character spacing (Tc parameter)
    pub char_spacing: f32,
    /// Word spacing (Tw parameter)
    pub word_spacing: f32,
    /// Horizontal scaling (Tz parameter)
    pub horizontal_scaling: f32,
    /// If true, was created by WordBoundaryDetector primary detection.
    pub primary_detected: bool,
    /// Artifact type classification for filtered content (PDF Spec Section 14.8.2.2)
    pub artifact_type: Option<ArtifactType>,
    /// Per-character advance widths in user-space points.
    /// When non-empty and matching text length, to_chars() uses these
    /// for accurate per-glyph bounding boxes instead of uniform division.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub char_widths: Vec<f32>,
    /// Accurate per-glyph baseline x-origins (user-space points), sourced from
    /// the spec-aligned char-level extractor that `extract_chars` uses.
    ///
    /// When non-empty and matching `text.chars().count()`, [`Self::to_chars`]
    /// uses these directly for each glyph's `origin_x` / `bbox.x` instead of
    /// prefix-summing the nominal `char_widths` from `bbox.x`. The nominal
    /// widths omit ISO 32000-1:2008 §9.4.3 TJ-array kerning adjustments and the
    /// full §9.4.4 text-space displacement, so prefix-summing them drifts
    /// cumulatively along a line; these offsets carry the real positions and so
    /// do not drift. Empty (the default) preserves the legacy prefix-sum path
    /// byte-for-byte.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub char_x_offsets: Vec<f32>,
    /// Heading level (1-6) when this span belongs to a document heading.
    /// Populated either from the source PDF's structure tree
    /// (`StructRole::Heading(n)`) or from a font-size-ratio heuristic when
    /// the PDF is untagged. Layout-preserving DOCX export uses this to
    /// emit `<w:pStyle w:val="HeadingN"/>` so the output document
    /// preserves heading semantics for accessibility, navigation, and
    /// outline panes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading_level: Option<u8>,
    /// Display rotation of the run in degrees, from `atan2(b, a)` of the composed
    /// text rendering matrix (`T_m × CTM`, ISO 32000-1 §9.4.4), normalised so a
    /// near-quadrant angle snaps to `0` / `90` / `180` / `-90`. `0.0` for ordinary
    /// horizontal text. Reading order segregates non-zero-rotation runs out of the
    /// horizontal flow so they are ordered as their own blocks rather than
    /// interleaved (the axis-aligned assumptions in the row-band / XY-cut sort do
    /// not hold for rotated text).
    #[serde(skip_serializing_if = "is_zero_f32", default)]
    pub rotation_degrees: f32,
    /// Writing mode under which the glyphs in this span were emitted.
    ///
    /// `0` = horizontal (the overwhelming default), `1` = vertical (tategaki
    /// / lateral CJK). Set from `GraphicsState::text_wmode` when the span
    /// is constructed, so each span carries its own writing-mode metadata
    /// even on mixed-mode pages (e.g. horizontal headings above vertical
    /// body copy). The reading-order sort consults this to advance
    /// downward-then-right-to-left within blocks of vertical spans while
    /// leaving horizontal spans on their existing top-to-bottom,
    /// left-to-right path.
    #[serde(skip_serializing_if = "is_zero_u8", default)]
    pub wmode: u8,
    /// Baseline shift of this run as a ratio of font size (`Ts ÷ font_size`),
    /// from the text-rise text-state parameter (ISO 32000-1 §9.3.7). `Ts > 0`
    /// raises the baseline (superscript), `Ts < 0` lowers it (subscript); `0.0`
    /// for ordinary on-baseline text. Stored as a ratio (rather than raw points)
    /// so it is independent of the text/CTM scale and directly comparable to the
    /// font-size-ratio used by the sub/superscript rejoin. Reading order uses a
    /// non-zero value as the authoritative, untagged-available signal that the
    /// run is an off-baseline super/subscript to be rejoined inline rather than
    /// split onto its own line by the row-band sort.
    #[serde(skip_serializing_if = "is_zero_f32", default)]
    pub text_rise: f32,
    /// The character order within the RTL span has already been resolved.
    /// This holds for glyphs drawn with decreasing x, and for visual-order
    /// runs corrected at extraction while the glyph boundaries were known.
    /// A later reading-order pass may still move the span as a unit.
    #[serde(skip_serializing_if = "is_false", default)]
    pub rtl_draw_logical: bool,
    /// No visual ordering evidence for this run. A word-size TJ offset
    /// can split a logical string into several spans. Preserve their
    /// order as well as the order inside each of them.
    #[serde(skip)]
    pub rtl_keep_order: bool,
    /// The text of a right-to-left run as it is painted, from the left, while
    /// its line has not been put in order: the run alone cannot tell where its
    /// numbers, signs and Latin words belong.
    #[serde(skip)]
    pub rtl_painted: Option<Box<crate::text::rtl_line::Painted>>,
    /// The stretch of a line without a wide gap that this run belongs to, and
    /// how many characters of it are read before this run. Stretches are counted
    /// as the page is read. Only lines with right-to-left letters have them.
    #[serde(skip)]
    pub rtl_place: Option<(u32, u32)>,
    /// Where each character of such a run begins and how wide it is.
    #[serde(skip)]
    pub rtl_glyphs: Option<Box<[(f32, f32)]>>,
    /// Whether the page shows a blank between this run and the one before it on
    /// its line, where the gaps of the whole line had to tell: both runs meet with
    /// a Chinese or Japanese character. [`crate::layout::runs_on`] asks for it.
    #[serde(skip)]
    pub blank_before: Option<bool>,
    /// True when the composed text rendering matrix has a negative
    /// determinant — the run is mirrored, so its glyph-up axis is the writing
    /// axis *reflected*, not rotated (`snap_run_rotation` likewise refuses to
    /// snap these so they are never confused with a clean rotation).
    /// [`Self::page_bbox`] reflects the across-axis for such runs instead of
    /// rotating it. Runtime metadata — deliberately not serialized.
    #[serde(skip)]
    pub mirrored: bool,
    /// Clockwise page `/Rotate` (`0`/`90`/`180`/`270`) already folded into
    /// [`Self::bbox`] by span postprocessing; `0` means `bbox` is raw user
    /// space. On a `/Rotate`d page rotated-content bboxes are rewritten into
    /// the displayed frame while `rotation_degrees` keeps the raw content
    /// angle (it is the marker the reading-order passes select on), so
    /// [`Self::page_bbox`] needs this to reconstruct the run frame without
    /// double-transforming (#806). Runtime metadata — deliberately not
    /// serialized.
    #[serde(skip)]
    pub page_rotation_applied: i32,
    /// True when the span was emitted in an invisible or glyphless OCR
    /// rendering mode (`3 Tr`, `7 Tr`, or a `GlyphLessFont`). Runtime metadata
    /// — deliberately not serialized.
    #[serde(skip)]
    pub is_invisible: bool,
    /// Provenance of this span's Unicode text — which ISO 32000-1 §9.10.2
    /// mapping tier the font offered, as a
    /// [`MappingProvenance`](crate::fonts::MappingProvenance). `None` when the
    /// span was not produced by the extractor (synthetic/test spans). A
    /// [`Fallback`](crate::fonts::MappingProvenance::Fallback) value means the
    /// font carried no mapping resource, so the text is a fabricated glyph-index
    /// echo, not read from the file. Runtime metadata only — deliberately not
    /// serialized (kept out of span JSON so existing output is byte-identical);
    /// bindings surface it through explicit accessors.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub provenance: Option<crate::fonts::MappingProvenance>,
}

/// serde skip helper: omit a `false` flag (the common case) from serialized output.
pub(crate) fn is_false(v: &bool) -> bool {
    !*v
}

/// serde skip helper: omit a `0` writing mode (horizontal, the common case)
/// from serialized output so existing fixtures stay unchanged.
pub(crate) fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

/// serde skip helper: omit a `0.0` rotation (the overwhelming common case) from
/// serialized output so existing fixtures stay unchanged.
pub(crate) fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

impl Default for TextSpan {
    fn default() -> Self {
        Self {
            text: String::new(),
            bbox: Rect::default(),
            font_name: "Helvetica".to_string(),
            font_size: 12.0,
            font_weight: FontWeight::Normal,
            is_italic: false,
            is_monospace: false,
            color: Color::black(),
            mcid: None,
            mcid_scope: None,
            sequence: 0,
            split_boundary_before: false,
            offset_semantic: false,
            char_spacing: 0.0,
            word_spacing: 0.0,
            horizontal_scaling: 100.0,
            primary_detected: false,
            artifact_type: None,
            char_widths: Vec::new(),
            char_x_offsets: Vec::new(),
            heading_level: None,
            rotation_degrees: 0.0,
            wmode: 0,
            text_rise: 0.0,
            rtl_draw_logical: false,
            rtl_keep_order: false,
            rtl_painted: None,
            rtl_place: None,
            rtl_glyphs: None,
            blank_before: None,
            mirrored: false,
            page_rotation_applied: 0,
            is_invisible: false,
            provenance: None,
        }
    }
}

impl TextSpan {
    /// Modified by DocTwill: whether its letters are those of a typewriter, all as wide as each other. Many
    /// a font claims a single width and has none such.
    pub fn typewritten(&self) -> bool {
        let widths = self.text.chars().zip(&self.char_widths);
        let widths = widths.filter(|(c, _)| c.is_alphanumeric()).map(|w| *w.1);
        let (least, most) = widths.fold((f32::MAX, 0f32), |(a, b), w| (a.min(w), b.max(w)));
        self.is_monospace && most - least < 0.05 * self.font_size
    }

    /// Where the run physically sits on the page.
    ///
    /// [`Self::bbox`] carries the run's own extents: `width` is the advance
    /// along the writing axis and `height` the font size, whatever the
    /// rotation. That is the right frame for measuring the text, and it is the
    /// frame every existing consumer already reads, so it is left alone — but
    /// it means a run drawn with `Tm [0 1 -1 0]` reports a wide, short box for
    /// text that is physically tall and narrow.
    ///
    /// This rotates those extents about the run origin into the same frame
    /// `bbox` lives in. At `rotation_degrees == 0` it returns `bbox`
    /// unchanged, so upright pages cannot move; free angles get the
    /// axis-aligned hull of the rotated box. On a `/Rotate`d page, where span
    /// postprocessing already rewrote `bbox` into the displayed frame
    /// ([`Self::page_rotation_applied`]), the hull is built in that displayed
    /// frame rather than re-rotating the already-mapped rect.
    ///
    /// Mirrors [`crate::elements::PathContent::rendered_bbox`]: a derived accessor
    /// rather than a second stored rectangle that could drift out of sync.
    pub fn page_bbox(&self) -> Rect {
        if self.rotation_degrees == 0.0 {
            return self.bbox;
        }
        // Conjugate the run frame by the clockwise page rotation already
        // applied to `bbox`: the run origin's image is a fixed, known corner
        // of the mapped rect; a rotation conjugates to itself, a mirror to
        // `θ - 2·rot`.
        let rot = self.page_rotation_applied.rem_euclid(360);
        let theta = if self.mirrored {
            self.rotation_degrees - 2.0 * rot as f32
        } else {
            self.rotation_degrees
        }
        .to_radians();
        let (sin, cos) = theta.sin_cos();
        // Writing axis and the across-line axis, the same pair the assembler
        // resolves displacements onto (ISO 32000-1 §9.4.4). A mirrored run
        // (negative determinant) carries its across-axis on the clockwise
        // side of the baseline: v is reflected, not rotated.
        let (ux, uy) = (cos, sin);
        let (vx, vy) = if self.mirrored {
            (sin, -cos)
        } else {
            (-sin, cos)
        };
        let b = self.bbox;
        // Image of the run origin under the applied page rotation — the
        // anchor the run frame pivots about in `bbox`'s current frame.
        let (px, py) = match rot {
            90 => (b.x, b.y + b.height),
            180 => (b.x + b.width, b.y + b.height),
            270 => (b.x + b.width, b.y),
            _ => (b.x, b.y),
        };
        let corners = [
            (b.x, b.y),
            (b.x + b.width, b.y),
            (b.x, b.y + b.height),
            (b.x + b.width, b.y + b.height),
        ]
        .map(|(cx, cy)| {
            let (dx, dy) = (cx - px, cy - py);
            (px + dx * ux + dy * vx, py + dx * uy + dy * vy)
        });

        let min_x = corners.iter().map(|c| c.0).fold(f32::INFINITY, f32::min);
        let max_x = corners
            .iter()
            .map(|c| c.0)
            .fold(f32::NEG_INFINITY, f32::max);
        let min_y = corners.iter().map(|c| c.1).fold(f32::INFINITY, f32::min);
        let max_y = corners
            .iter()
            .map(|c| c.1)
            .fold(f32::NEG_INFINITY, f32::max);
        Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
    }

    /// The places of the characters, if the line of this run was put in reading
    /// order as a whole.
    pub(crate) fn glyphs_as_read(&self) -> Option<&[(f32, f32)]> {
        let glyphs = self.rtl_glyphs.as_deref();
        glyphs.filter(|glyphs| glyphs.len() == self.text.chars().count())
    }

    /// Decompose the span into individual characters.
    pub fn to_chars(&self) -> Vec<TextChar> {
        let char_count = self.text.chars().count();
        if char_count == 0 {
            return Vec::new();
        }
        if let Some(glyphs) = self.glyphs_as_read() {
            let letter = |(char, &(x, width)): (char, &(f32, f32))| TextChar {
                char,
                bbox: Rect::new(x, self.bbox.y, width, self.bbox.height),
                font_size: self.font_size,
                origin_x: x,
                origin_y: self.bbox.y,
                rotation_degrees: self.rotation_degrees,
                advance_width: width,
            };
            return self.text.chars().zip(glyphs).map(letter).collect();
        }

        // Preferred path: accurate per-glyph x-origins captured from the
        // spec-aligned char extractor (ISO 32000-1:2008 §9.4.3 / §9.4.4). These
        // carry the real text-space positions, so they do not accumulate the
        // TJ-kerning drift that prefix-summing `char_widths` from `bbox.x`
        // produces. Only taken when the offsets cover every glyph exactly.
        const OFFSET_BBOX_TOLERANCE: f32 = 0.5;
        let offsets_fit_bbox = self.char_x_offsets.iter().all(|&x| {
            x.is_finite()
                && x >= self.bbox.x - OFFSET_BBOX_TOLERANCE
                && x <= self.bbox.x + self.bbox.width + OFFSET_BBOX_TOLERANCE
        });
        if self.char_x_offsets.len() == char_count && offsets_fit_bbox {
            let has_widths = self.char_widths.len() == char_count;
            let offsets = &self.char_x_offsets;
            return self
                .text
                .chars()
                .enumerate()
                .map(|(i, c)| {
                    let char_x = offsets[i];
                    // Width preference: the gap to the next offset, then
                    // nominal `char_widths`, then the remainder of the span
                    // bbox for the final glyph.
                    //
                    // The offsets are measured glyph origins, so the distance
                    // between two of them *is* the first one's advance.
                    // `char_widths` is meant to be the same quantity, and when
                    // the two disagree it is the bookkeeping that has drifted:
                    // on a table-of-contents line containing an em dash the
                    // widths ran two entries out of step with the text, pairing
                    // `C` with a 2.67 pt advance where its own is 5.83 while
                    // its offset was exactly right. Those phantom gaps are what
                    // the word-gap clusterer splits on, and
                    // `Coast Guard, Department` came out as
                    // `C|o|ast G|u|ard, D|e|partm|ent`.
                    //
                    // A non-increasing pair is not an advance — visually-stored
                    // RTL and mirrored runs backtrack — so those fall through to
                    // the nominal width unchanged.
                    //
                    // The distance to the next origin is the first glyph's
                    // advance only while the two glyphs are consecutive on one
                    // run. A `Tm` that repositions inside the text object puts
                    // the next origin an arbitrary distance away, and taking
                    // that as an advance makes the glyph before it as wide as
                    // the jump — which closes the gap the word clusterer splits
                    // on. Two footer words set 40 pt apart came out as one word.
                    //
                    // ISO 32000-1:2008 §9.4.4 makes the advance the glyph's own
                    // displacement, and a glyph's displacement is bounded by its
                    // design width: an em is the widest ordinary advance, and
                    // even a stretched inter-word space on justified text stays
                    // well inside `MAX_ADVANCE_EM`. Beyond it the distance is
                    // not an advance, so the nominal width stands.
                    const MAX_ADVANCE_EM: f32 = 1.5;
                    let advance_ceiling = self.font_size * MAX_ADVANCE_EM;
                    let next_gap = if i + 1 < char_count {
                        let d = offsets[i + 1] - char_x;
                        (d.is_finite() && d > 0.0 && d <= advance_ceiling).then_some(d)
                    } else {
                        None
                    };
                    let w = match (next_gap, has_widths) {
                        (Some(d), _) => d,
                        (None, true) => self.char_widths[i],
                        (None, false) => (self.bbox.x + self.bbox.width - char_x).max(0.0),
                    };
                    TextChar {
                        char: c,
                        bbox: Rect::new(char_x, self.bbox.y, w, self.bbox.height),
                        font_size: self.font_size,
                        origin_x: char_x,
                        origin_y: self.bbox.y,
                        rotation_degrees: self.rotation_degrees,
                        advance_width: w,
                    }
                })
                .collect();
        }

        // Use per-character widths when available and matching text length;
        // otherwise fall back to uniform division (backward compatible).
        if self.char_widths.len() == char_count {
            let mut x = self.bbox.x;
            self.text
                .chars()
                .enumerate()
                .map(|(i, c)| {
                    let w = self.char_widths[i];
                    let char_x = x;
                    x += w;
                    TextChar {
                        char: c,
                        bbox: Rect::new(char_x, self.bbox.y, w, self.bbox.height),
                        font_size: self.font_size,
                        origin_x: char_x,
                        origin_y: self.bbox.y,
                        rotation_degrees: self.rotation_degrees,
                        advance_width: w,
                    }
                })
                .collect()
        } else {
            let char_width = self.bbox.width / (char_count as f32);
            self.text
                .chars()
                .enumerate()
                .map(|(i, c)| TextChar {
                    char: c,
                    bbox: Rect::new(
                        self.bbox.x + (i as f32) * char_width,
                        self.bbox.y,
                        char_width,
                        self.bbox.height,
                    ),
                    font_size: self.font_size,
                    origin_x: self.bbox.x + (i as f32) * char_width,
                    origin_y: self.bbox.y,
                    rotation_degrees: self.rotation_degrees,
                    advance_width: char_width,
                })
                .collect()
        }
    }
}

/// Geometry used for glyph alignment and table detection. Font identity, style
/// and marked-content scope belong to the originating span, once per run.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TextChar {
    pub char: char,
    pub bbox: Rect,
    pub font_size: f32,
    pub origin_x: f32,
    pub origin_y: f32,
    pub rotation_degrees: f32,
    pub advance_width: f32,
}

impl Default for TextChar {
    fn default() -> Self {
        Self {
            char: ' ',
            bbox: Rect::default(),
            font_size: 12.0,
            origin_x: 0.0,
            origin_y: 0.0,
            rotation_degrees: 0.0,
            advance_width: 0.0,
        }
    }
}

/// Font weight classification following PDF spec numeric scale.
///
/// PDF Spec: ISO 32000-1:2008, Table 122 - FontDescriptor
/// Values: 100-900 where 400 = normal, 700 = bold
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, Default)]
#[repr(u16)]
pub enum FontWeight {
    /// Thin (100)
    Thin = 100,
    /// Extra Light (200)
    ExtraLight = 200,
    /// Light (300)
    Light = 300,
    /// Normal (400) - default weight
    #[default]
    Normal = 400,
    /// Medium (500)
    Medium = 500,
    /// Semi Bold (600)
    SemiBold = 600,
    /// Bold (700) - standard bold weight
    Bold = 700,
    /// Extra Bold (800)
    ExtraBold = 800,
    /// Black (900) - heaviest weight
    Black = 900,
}

impl FontWeight {
    /// Check if this weight is considered bold (>= 600).
    ///
    /// Per PDF spec, weights 600+ are semi-bold or bolder.
    pub fn is_bold(&self) -> bool {
        *self as u16 >= 600
    }

    /// The weight of letters that only an outline makes bold, not their font.
    pub(crate) const OUTLINED: Self = Self::ExtraBold;

    /// Create FontWeight from PDF numeric value.
    ///
    /// Rounds to nearest standard weight value.
    pub fn from_pdf_value(value: i32) -> Self {
        match value {
            ..=150 => FontWeight::Thin,
            151..=250 => FontWeight::ExtraLight,
            251..=350 => FontWeight::Light,
            351..=450 => FontWeight::Normal,
            451..=550 => FontWeight::Medium,
            551..=650 => FontWeight::SemiBold,
            651..=750 => FontWeight::Bold,
            751..=850 => FontWeight::ExtraBold,
            851.. => FontWeight::Black,
        }
    }
}

/// RGB color representation.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, Default)]
pub struct Color {
    /// Red channel (0.0 - 1.0)
    pub r: f32,
    /// Green channel (0.0 - 1.0)
    pub g: f32,
    /// Blue channel (0.0 - 1.0)
    pub b: f32,
}

impl Color {
    /// Create a new color.
    pub fn new(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b }
    }

    /// Create a black color.
    pub fn black() -> Self {
        Self::new(0.0, 0.0, 0.0)
    }

    /// Create a white color.
    pub fn white() -> Self {
        Self::new(1.0, 1.0, 1.0)
    }
}

/// Complete text extraction result for a single page.
///
/// Single-call API that provides spans, per-character data, and page dimensions.
/// The `chars` field is derived from spans via `TextSpan::to_chars()`, using
/// font-metric widths when available for accurate per-glyph bounding boxes.
#[derive(Debug, Clone, serde::Serialize)]

pub struct PageText {
    /// Text spans in reading order.
    pub spans: Vec<TextSpan>,
    /// Per-character data derived from spans (uses font metric widths when available).
    pub chars: Vec<TextChar>,
    /// Page width in PDF points.
    pub page_width: f32,
    /// Page height in PDF points.
    pub page_height: f32,
}

/// A text block (word, line, or paragraph).
#[derive(Debug, Clone, serde::Serialize)]

pub struct TextBlock {
    /// Glyph count for weighted font sizes when two words join.
    pub(crate) glyph_count: usize,
    /// Bounding box of the entire block
    pub bbox: Rect,
    /// Text content
    pub text: String,
    /// Average font size
    pub avg_font_size: f32,
    /// Dominant font name
    pub dominant_font: String,
    /// Whether the block contains bold text
    pub is_bold: bool,
    /// Whether the block contains italic text
    pub is_italic: bool,
    /// Marked Content ID (for Tagged PDFs)
    pub mcid: Option<u32>,
    /// Content-stream emission order of the originating span(s) — lets
    /// callers tell "drawn consecutively in the content stream" apart
    /// from "merely spatially close" (e.g. table cells vs. overlays).
    pub sequence: usize,
    /// Rotation of the block's glyph run in degrees, snapped to a quadrant
    /// (`0` / `90` / `180` / `-90`), from the composed text-rendering
    /// matrix (ISO 32000-1:2008 §9.4.4). `90` means the text reads
    /// bottom-to-top on an unrotated page — a landscape table typeset on a
    /// portrait page. Lets consumers transform coordinates into the
    /// reading frame instead of guessing from bbox aspect.
    #[serde(skip_serializing_if = "is_zero_f32", default)]
    pub rotation_degrees: f32,
    /// See the field of that name in [`TextSpan`].
    #[serde(skip)]
    pub(crate) rtl_place: Option<(u32, u32)>,
}

impl TextBlock {
    /// Clusters are formed within one span. Each member inherits the same
    /// style and MCID, so a per-character font census would have one entry.
    pub(crate) fn from_span(span: &TextSpan, chars: &[TextChar]) -> Self {
        debug_assert!(!chars.is_empty());
        // Collect text directly
        let text: String = chars.iter().map(|c| c.char).collect();

        // Compute bounding box as union of all character bboxes
        let bbox = chars
            .iter()
            .map(|c| c.bbox)
            .fold(chars[0].bbox, |acc, r| acc.union(&r));

        let avg_font_size = chars.iter().map(|c| c.font_size).sum::<f32>() / chars.len() as f32;

        Self {
            glyph_count: chars.len(),
            bbox,
            text,
            avg_font_size,
            dominant_font: span.font_name.clone(),
            is_bold: span.font_weight.is_bold(),
            is_italic: span.is_italic,
            mcid: span.mcid,
            sequence: span.sequence,
            rotation_degrees: span.rotation_degrees,
            rtl_place: None,
        }
    }

    /// Whether `other` is read right behind this block, without a blank, if a
    /// line that was put in reading order tells. Of two stretches of one line
    /// only one may have a place, and no word goes on from the one to the other.
    pub(crate) fn goes_on_in(&self, other: &TextBlock) -> Option<bool> {
        let end = |p: (u32, u32)| (p.0, p.1 as usize + self.glyph_count);
        let start = |p: (u32, u32)| (p.0, p.1 as usize);
        (self.rtl_place.is_some() || other.rtl_place.is_some())
            .then(|| self.rtl_place.map(end) == other.rtl_place.map(start))
    }

    /// Append `other`'s glyphs to this block, growing the bbox to their union
    /// and re-deriving the aggregate attributes.
    /// Preserve the count-weighted mean and take the font of the longer
    /// fragment, keeping the first on ties.
    pub(crate) fn absorb(&mut self, other: TextBlock) {
        let self_n = self.glyph_count as f32;
        let other_n = other.glyph_count as f32;
        self.bbox = self.bbox.union(&other.bbox);
        // Both sides can be chars-empty (several call sites build blocks with
        // no chars); a plain weighted mean would divide 0.0 by 0.0 and poison
        // the font size with NaN, which then propagates into every downstream
        // gap threshold.
        if self_n + other_n > 0.0 {
            self.avg_font_size =
                (self.avg_font_size * self_n + other.avg_font_size * other_n) / (self_n + other_n);
        }
        if other_n > self_n {
            self.dominant_font = other.dominant_font;
        }
        self.is_bold |= other.is_bold;
        self.is_italic |= other.is_italic;
        if self.mcid != other.mcid {
            self.mcid = None;
        }
        self.text.push_str(&other.text);
        self.glyph_count += other.glyph_count;
    }

    /// Get the center point of the text block.
    pub fn center(&self) -> Point {
        self.bbox.center()
    }
}

/// A word is a semantic unit of text (alias for TextBlock).
pub type Word = TextBlock;

/// A line of text containing multiple words.
#[derive(Debug, Clone, serde::Serialize)]

pub struct TextLine {
    /// Words in this line
    pub words: Vec<Word>,
    /// Bounding box of the entire line
    pub bbox: Rect,
    /// Complete text content of the line (words joined by spaces)
    pub text: String,
}

impl TextLine {
    /// Create a new TextLine from a list of words.
    ///
    /// # Panics
    ///
    /// Panics if the `words` vector is empty.
    pub fn new(words: Vec<Word>) -> Self {
        assert!(!words.is_empty(), "Cannot create TextLine from empty words");

        // Compute bounding box as union of all word bboxes
        let bbox = words
            .iter()
            .map(|w| w.bbox)
            .fold(words[0].bbox, |acc, r| acc.union(&r));

        // Join word text with spaces
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");

        Self { words, bbox, text }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_inherits_the_run_style_once() {
        let first = TextSpan {
            text: "六百".into(),
            font_name: "Base".into(),
            font_size: 12.0,
            font_weight: FontWeight::Bold,
            char_widths: vec![7.0, 9.0],
            mcid: Some(9),
            sequence: 13,
            ..Default::default()
        };
        let second = TextSpan {
            text: "plus".into(),
            font_name: "Accent".into(),
            font_size: 9.0,
            is_italic: true,
            mcid: Some(11),
            ..Default::default()
        };
        let mut word = Word::from_span(&first, &first.to_chars());
        assert_eq!(word.dominant_font, "Base");
        assert_eq!(word.mcid, first.mcid);
        assert_eq!(word.sequence, 13);
        assert!(word.is_bold && !word.is_italic);
        word.absorb(Word::from_span(&second, &second.to_chars()));
        assert_eq!(word.dominant_font, "Accent");
        assert_eq!(word.mcid, None);
        assert!(word.is_bold && word.is_italic);
        assert_eq!((word.text.as_str(), word.avg_font_size), ("六百plus", 10.0));
        assert!(!std::mem::needs_drop::<TextChar>());
    }

    #[test]
    fn a_word_goes_on_only_in_its_own_stretch_of_the_line() {
        let word = |text: &str, place| {
            let span = TextSpan {
                text: text.into(),
                ..Default::default()
            };
            let mut word = Word::from_span(&span, &span.to_chars());
            word.rtl_place = place;
            word
        };
        let name = word("שנתון", Some((0, 9)));
        for (next, goes_on) in [
            (word("ים", Some((0, 14))), Some(true)),
            (word("חדש", Some((0, 15))), Some(false)),
            (word("ים", Some((1, 14))), Some(false)),
            // The number of the journal, at the other end of the line.
            (word("ISSN", None), Some(false)),
        ] {
            assert_eq!(name.goes_on_in(&next), goes_on);
        }
        // Without a place on either side the gap between the two tells.
        assert_eq!(word("Vol", None).goes_on_in(&word("ume", None)), None);
    }
}
