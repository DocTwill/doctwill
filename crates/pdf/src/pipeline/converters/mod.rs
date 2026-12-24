// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Output converters for the text extraction pipeline.
//!
//! This module provides the OutputConverter trait and implementations for
//! converting ordered text spans to various output formats.
//!
//! # Available Converters
//!
//! - [`MarkdownOutputConverter`]: Convert to Markdown format
//! - [`HtmlOutputConverter`]: Convert to HTML format
//! - [`PlainTextConverter`]: Convert to plain text
mod contents;
mod lists;
mod markdown;
mod marks;
mod paragraphs;
mod programs;
mod register;
mod sections;
mod tagged;

pub use contents::{
    brief, entry, leaders, leading, led, listed, number, parted, unled, values, written,
};
pub use doctwill_core::titles::{caption, caption_number};
pub use lists::unmarked;
pub use markdown::MarkdownOutputConverter;
pub use marks::{adorned, list_sign, may_mark, speaks, tick_box};
pub use paragraphs::{mostly_caseless, Run, Text, Turn};
pub(crate) use programs::Fonts as ProgramFonts;
pub use sections::{
    clause, clauses, counts_on, depth, heads_nothing, law, no_title, numbered_title, Items, Look,
    ARTICLE,
};

use crate::error::Result;
use crate::layout::TextSpan;
use crate::pipeline::{OrderedTextSpan, TextPipelineConfig};
use crate::structure::table_extractor::Table;
use crate::text::ideographs::runs_on;
use doctwill_core::parts;
use std::collections::HashSet;

/// Whether `text` is a lone bullet glyph (the whole span is the marker).
pub(crate) fn is_bullet_span(text: &str) -> bool {
    let t = text.trim();
    let mut chars = t.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if c == '\x7f' || list_sign(c))
}

/// Whether `text` begins with a bullet glyph (inline bullet + body).
pub(crate) fn starts_with_bullet(text: &str) -> bool {
    text.trim_start()
        .chars()
        .next()
        .is_some_and(|c| c == '\x7f' || list_sign(c))
}

/// Parse an ordered-list marker (`1.`, `a)`, `iv.`) at the start of `text`,
/// returning the numeric position when it is numeric. `Some(_)` means "this
/// text starts a numbered/lettered list item".
///
/// When `in_list_role` is false (untagged prose), requires a trailing space and
/// excludes parenthesized forms like `(605) ...` or `(2) above` so phone area
/// codes and wrapped cross-references do not split paragraphs. When
/// `in_list_role` is true (inside a tagged `<LI>` / `<Lbl>`), also accepts
/// standalone markers (`"1."`, `"(a)"`) and parenthesized prefixes (`"(a) ..."`).
fn parse_ordered_list_marker(text: &str, in_list_role: bool) -> Option<u32> {
    let t = text.trim_start();
    let t = if in_list_role { t.trim_end() } else { t };
    let bytes = t.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let has_open_paren = in_list_role && bytes[0] == b'(';
    let inner = if has_open_paren { &bytes[1..] } else { bytes };
    if inner.is_empty() {
        return None;
    }
    let end_ok = |after: Option<u8>| match after {
        Some(b' ') => true,
        None => in_list_role,
        _ => false,
    };
    let mut idx = 0;
    while idx < inner.len() && inner[idx].is_ascii_digit() && idx < 3 {
        idx += 1;
    }
    let numeric_n = if idx > 0 {
        std::str::from_utf8(&inner[..idx])
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
    } else {
        None
    };
    // Single ASCII letter / roman-numeral form (a) / (a) / b. / iv.).
    if idx == 0 && inner.len() >= 2 && inner[0].is_ascii_alphabetic() {
        let mut roman_end = 0;
        while roman_end < inner.len().min(4)
            && matches!(inner[roman_end], b'i' | b'v' | b'x' | b'I' | b'V' | b'X')
        {
            roman_end += 1;
        }
        let close_ok = |punct: u8| {
            if has_open_paren {
                punct == b')'
            } else {
                matches!(punct, b'.' | b')')
            }
        };
        if roman_end >= 1
            && inner.len() > roman_end
            && close_ok(inner[roman_end])
            && end_ok(inner.get(roman_end + 1).copied())
        {
            return Some(1);
        }
        if close_ok(inner[1]) && end_ok(inner.get(2).copied()) {
            return Some(1);
        }
        return None;
    }
    if idx > 0 && inner.len() > idx {
        let punct = inner[idx];
        let close_ok = if has_open_paren {
            punct == b')'
        } else {
            matches!(punct, b'.' | b')')
        };
        if close_ok && end_ok(inner.get(idx + 1).copied()) {
            return numeric_n;
        }
    }
    None
}

/// Parse an ordered-list marker (`1.`, `a)`, `iv.`, `(a)`) at the start of `text`
/// followed by a space.
pub(crate) fn is_ordered_list_marker(text: &str) -> Option<u32> {
    parse_ordered_list_marker(text, false)
}

/// Parse an ordered-list marker that may fill the entire span (e.g. a tagged
/// `<Lbl>` containing `"1."` or `"(a)"` without trailing text).
pub(crate) fn is_standalone_ordered_list_marker(text: &str) -> Option<u32> {
    parse_ordered_list_marker(text, true)
}

/// The base (body) font size used to derive heading levels from font ratios.
///
/// Uses the mode of spans ≥9pt (excluding bullet glyphs / subscripts / footnote
/// markers that would skew it down), capped at 12pt. Shared by the markdown and
/// HTML converters so both agree on heading levels for untagged documents.
pub(crate) fn base_heading_font_size(spans: &[&OrderedTextSpan], detect_headings: bool) -> f32 {
    if !detect_headings {
        return 12.0;
    }
    let mut size_counts: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for s in spans {
        let sz = s.span.font_size;
        if sz < 9.0 {
            continue;
        }
        *size_counts.entry((sz * 2.0).round() as u32).or_insert(0) += 1;
    }
    size_counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(bucket, _)| bucket as f32 / 2.0)
        .unwrap_or(12.0)
        .min(12.0)
}

/// Added by DocTwill: `text` starts with a full stop, a comma or a closing
/// bracket that belongs to the words before it. It is no row of dots, and no
/// part of a name or a number.
pub fn ends_clause(text: &str) -> bool {
    let mut chars = text.chars();
    let sign = chars.next();
    let behind = chars.clone().next();
    matches!(sign, Some('.' | ',' | ')' | ']'))
        && !behind.is_some_and(char::is_alphanumeric)
        && !(sign == Some('.') && chars.find(|c| !c.is_whitespace()) == Some('.'))
}

/// Whether a `/Link` annotation URI is safe to emit as a hyperlink.
///
/// Only well-known navigable schemes are allowed; `javascript:`, `data:`,
/// `vbscript:`, `file:` and any other/unknown scheme are rejected so a
/// malicious PDF cannot inject an active-content link into the HTML/markdown
/// output (XSS). Anchor text is still emitted for rejected URIs — only the
/// link target is dropped.
pub(crate) fn is_safe_link_uri(uri: &str) -> bool {
    let lower = uri.trim_start().to_ascii_lowercase();
    [
        "http://", "https://", "mailto:", "tel:", "ftp://", "ftps://",
    ]
    .iter()
    .any(|scheme| lower.starts_with(scheme))
}

/// Trait for converting ordered text spans to output formats.
///
/// Implementations transform a sequence of ordered text spans into a specific
/// output format (Markdown, HTML, plain text, etc.).
///
/// This trait provides a clean abstraction layer between the PDF extraction
/// pipeline and the output generation, following the PDF spec compliance goal
/// of separating PDF representation from output formatting.
pub trait OutputConverter: Send + Sync {
    /// Convert ordered spans to the target format.
    ///
    /// # Arguments
    ///
    /// * `spans` - Ordered text spans from the reading order strategy
    /// * `config` - Pipeline configuration affecting output formatting
    ///
    /// # Returns
    ///
    /// The formatted output string.
    fn convert(&self, spans: &[OrderedTextSpan], config: &TextPipelineConfig) -> Result<String>;

    /// Convert ordered spans to the target format, with pre-detected tables.
    ///
    /// Table regions are rendered using the converter's table formatting
    /// (markdown tables, HTML tables, or tab-delimited text). Spans that
    /// fall within table bounding boxes are excluded from normal rendering.
    ///
    /// Default implementation ignores tables and falls back to `convert()`.
    fn convert_with_tables(
        &self,
        spans: &[OrderedTextSpan],
        tables: &[Table],
        config: &TextPipelineConfig,
    ) -> Result<String> {
        let _ = tables;
        self.convert(spans, config)
    }

    /// Return the name of this converter for debugging.
    fn name(&self) -> &'static str;

    /// Return the MIME type for the output format.
    fn mime_type(&self) -> &'static str;
}

/// Returns `true` if `c` is a CJK character (Chinese, Japanese, or Korean).
pub(crate) fn is_cjk_char(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{309F}' |   // Hiragana
        '\u{30A0}'..='\u{30FF}' |   // Katakana
        '\u{4E00}'..='\u{9FFF}' |   // CJK Unified Ideographs
        '\u{AC00}'..='\u{D7AF}' |   // Hangul
        '\u{3400}'..='\u{4DBF}' |   // CJK Extension A
        '\u{20000}'..='\u{2A6DF}'   // CJK Extension B
    )
}

/// Returns `true` if `c` is a fullwidth or mathematical operator that is
/// commonly embedded inside CJK text without surrounding spaces.
///
/// These characters have slightly wider advances than typical ASCII characters,
/// which can trigger the gap heuristic and insert a spurious space when they
/// appear between CJK glyphs (e.g. `25000≤Q＜40000`).
fn is_fullwidth_or_math_op(c: char) -> bool {
    matches!(c,
        '\u{FF0B}' |                // ＋
        '\u{FF0D}' |                // －
        '\u{FF1A}' |                // ：
        '\u{FF1B}' |                // ；
        '\u{FF1C}'..='\u{FF1E}' |  // ＜ ＝ ＞
        '\u{2260}' |               // ≠
        '\u{2248}' |               // ≈
        '\u{2264}'..='\u{2265}' |  // ≤ ≥
        '\u{00B5}' |               // µ
        '\u{03BC}' |               // μ
        '\u{00B1}' |               // ±
        '\u{00D7}' |               // ×
        '\u{00F7}'                 // ÷
    )
}

/// Check whether two horizontally adjacent spans have a visible gap between them.
///
/// Returns `true` when the horizontal distance between the end of `prev` and
/// the start of `current` exceeds a small fraction of the font size but is not
/// unreasonably large (which would indicate a column break rather than a word
/// gap).
///
/// CJK scripts do not use spaces between words.  When one side of the boundary
/// is a CJK character and the other side is CJK or a fullwidth/math operator
/// (e.g. `≤`, `＜`, `μ`), no space is inserted even if the geometric gap
/// exceeds the threshold.  This mirrors the CJK-pair suppression in the text
/// extraction path (`document.rs`).
/// True for a character belonging to a right-to-left script.
///
/// Covers Hebrew, Arabic and its supplements and presentation forms, Syriac,
/// Thaana and NKo — the ranges ISO 32000-1:2008 14.8.2.3.3 has in mind when it
/// describes right-to-left show-text runs. Used to keep left-to-right
/// positional reasoning from being applied to a script that advances the other
/// way.
fn is_rtl_char(c: char) -> bool {
    matches!(c as u32,
        0x0590..=0x05FF   // Hebrew
        | 0x0600..=0x06FF // Arabic
        | 0x0700..=0x074F // Syriac
        | 0x0750..=0x077F // Arabic Supplement
        | 0x0780..=0x07BF // Thaana
        | 0x07C0..=0x07FF // NKo
        | 0x08A0..=0x08FF // Arabic Extended-A
        | 0xFB1D..=0xFDFF // Hebrew/Arabic Presentation Forms-A
        | 0xFE70..=0xFEFF // Arabic Presentation Forms-B
    )
}

/// A footnote or citation marker set immediately after a prose word.
///
/// ISO 32000-1:2008 §9.4.4 makes the glyph advance the only thing that moves
/// the text position, so a marker typeset at the base word's advance edge is
/// not separated by geometry at all — `has_horizontal_gap` correctly reports no
/// gap, and the two run together as `phosphorylation55`.
///
/// Gap size cannot settle it, and the measurements are inverted from the
/// intuition: the footnote markers sit at 0.10 em from their word while genuine
/// maths subscripts (`W2`, `CP3`, `H1`) sit at 0.14 em and larger. Any
/// threshold that splits the first fuses on the second.
///
/// What does separate them is the same distinction `merge_sub_superscript_spans`
/// already draws for the text path: a sub/superscript *host* is a symbol, not a
/// prose word. `H`, `x`, `ADP` and `SO` are hosts; `phosphorylation` is not. So
/// this fires only where the base is a word, the marker is a bare numeral, and
/// the run is set smaller in a different font — the shape a reference callout
/// has and a subscript does not.
///
/// Deliberately kept out of `has_horizontal_gap`: that function also serves
/// `render_cell_html` and `cell_plain_text`, and table rendering must not move.
pub(crate) fn is_reference_marker_boundary(prev: &TextSpan, current: &TextSpan) -> bool {
    // Only in the band the gap rule already declines; never override a real gap.
    if (prev.rotation_degrees - current.rotation_degrees).abs() > 0.5
        || has_horizontal_gap(prev, current)
    {
        return false;
    }
    // An italic base is a mathematical expression, not prose.
    if prev.is_italic || current.is_italic {
        return false;
    }
    // The marker is a distinctly smaller run in a different font resource.
    if prev.font_name == current.font_name
        || current.font_size >= prev.font_size * 0.85
        || current.font_size <= 0.0
    {
        return false;
    }
    let em = prev.font_size.max(current.font_size).max(1.0);
    let gap = current.bbox.x - (prev.bbox.x + prev.bbox.width);
    if gap <= 0.5 || gap >= em * 3.0 {
        return false;
    }
    // The base ends in a prose word: three or more letters, ending lowercase.
    // That excludes every sub/superscript host — a lone symbol, an element pair
    // or a trailing acronym.
    let base = prev.text.trim_end();
    let tail: String = base
        .chars()
        .rev()
        .take_while(|c| c.is_alphabetic())
        .collect();
    if tail.chars().count() < 3 || !base.ends_with(|c: char| c.is_ascii_lowercase()) {
        return false;
    }
    // The marker is a bare numeral, optionally a list or range of them.
    let head: String = current
        .text
        .trim_start()
        .chars()
        .take_while(|c| {
            c.is_ascii_digit() || matches!(c, ',' | '-' | '\u{2013}' | '\u{2014}' | '\u{2212}')
        })
        .collect();
    !head.is_empty()
        && head.chars().next().is_some_and(|c| c.is_ascii_digit())
        && head.chars().any(|c| c.is_ascii_digit())
}

/// Whether a run is the raised number of a note and the next one its text: the
/// number is no part of the first word. The letters behind the number of an
/// isotope, as in ¹³C, are fewer.
pub(crate) fn leads_a_note(prev: &TextSpan, current: &TextSpan) -> bool {
    let (em, number) = (current.font_size, prev.text.trim());
    let height = prev.bbox.y - current.bbox.y;
    let letter = |c: &char| c.is_alphabetic() && !is_cjk_char(*c);
    prev.font_size < em * 0.88
        && height > em * 0.1
        && height < em
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
        && current.text.chars().take(3).filter(letter).count() == 3
}

/// Whether a run is the number of a note and the next one its text: that begins beside the number, or
/// up to a wide tab away. The number of a line in the margin is as small, but not raised.
fn numbers_a_note(number: &TextSpan, text: &TextSpan) -> bool {
    let (em, digits) = (text.font_size, number.text.trim());
    let (from, to) = (&number.bbox, &text.bbox);
    // From right to left the text stands at the left of its number.
    let apart = (to.x - from.x - from.width).max(from.x - to.x - to.width);
    (1..=3).contains(&digits.len())
        && digits.bytes().all(|c| c.is_ascii_digit())
        && text.text.contains(char::is_alphabetic)
        && marks::raised(number, text)
        && from.y - to.y < em
        && apart < 3. * em
}

/// True when a run reads as a piece of a sentence rather than a title.
///
/// The heading predicates are built from typography — font size, weight, word
/// count, capitalisation. On a page whose text layer is garbled those signals
/// survive intact while the words themselves stop forming titles, and a body
/// fragment carrying a large font gets promoted. A 1919 broadsheet produced
/// `## Furthermore, one reads in the` and `### palaces league.` that way: both
/// clear every existing test, because the first leads with a capital and is
/// only five words, and the second is two words, below the five-word floor the
/// lowercase-initial rule uses.
///
/// Two shapes settle it without appealing to layout:
///
/// A title does not end on a function word. `in`, `the`, `of` and their kin
/// exist to attach what follows them, so a run ending in one has had its
/// continuation cut away. The check needs three words before it applies, which
/// keeps `About`, `Contact Us` and titles that genuinely end in such a word
/// out of its reach.
///
/// A run that opens lowercase and closes on a full stop is a sentence with its
/// head removed. Headings that legitimately begin lowercase — a product name,
/// a stylised mark — do not also terminate in a period.
///
/// Both tests are English-shaped and both only ever *reject*, so a heading in
/// another language is untouched: its words match no entry in the list, and
/// scripts without case report `is_lowercase() == false`.
pub(crate) fn reads_as_a_sentence_fragment(text: &str) -> bool {
    // Modified by DocTwill: a star at the end is the sign of a note.
    let trimmed = text.trim_end_matches(|c: char| c == '*' || c.is_whitespace());
    let trimmed = trimmed.trim();

    // Opens lowercase, closes on a full stop. Modified by DocTwill: the star of a note can stand
    // behind it.
    let words = trimmed.trim_end_matches(['*', '†', '‡']);
    if words.ends_with('.') {
        if let Some(first) = trimmed.chars().find(|c| c.is_alphabetic()) {
            if first.is_lowercase() {
                return true;
            }
        }
    }

    // Ends on a function word, with enough words for that to mean anything.
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.len() < 3 {
        return false;
    }
    let last: String = words[words.len() - 1]
        .chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(|c| c.to_lowercase())
        .collect();
    // Articles, prepositions, the coordinating conjunctions and the two
    // complementisers. Deliberately no auxiliaries or pronouns: `Let It Be`,
    // `Yes We Can` and `Doctor Who` are titles that end exactly that way.
    matches!(
        last.as_str(),
        "a" | "an"
            | "the"
            | "of"
            | "in"
            | "on"
            | "at"
            | "to"
            | "for"
            | "with"
            | "from"
            | "by"
            | "into"
            | "onto"
            | "upon"
            | "over"
            | "under"
            | "between"
            | "among"
            | "through"
            | "during"
            | "against"
            | "about"
            | "than"
            | "without"
            | "within"
            | "and"
            | "or"
            | "but"
            | "nor"
            | "that"
            | "which"
    )
}

/// True for a character that establishes left-to-right reading on its own.
///
/// Unicode Standard Annex #9 sorts characters into strong, weak and neutral
/// types, and only the strong ones carry a direction. A Latin, Greek, Cyrillic
/// or Han letter is strong; digits and `/`, `%`, `-`, `#` are weak or neutral
/// and take their direction from whatever surrounds them. ISO 32000-1:2008
/// Table 344 defers to that annex by name — a writing mode's
/// inline-progression direction "is subject to local override within the text
/// being laid out, as described in Unicode Standard Annex #9, The
/// Bidirectional Algorithm".
///
/// So a run of digits is evidence of nothing. It reads left-to-right in a Latin
/// paragraph and right-to-left in an Arabic one, and its geometry alone cannot
/// say which.
fn is_strong_ltr_char(c: char) -> bool {
    c.is_alphabetic() && !is_rtl_char(c)
}

/// Perpendicular distance between two spans' baselines in page space.
///
/// For upright horizontal text (`rotation_degrees == 0`), this is simply
/// `|current.bbox.y - prev.bbox.y|`. For rotated runs sharing an angle `θ`
/// (e.g. parallel `±90°` lines at distinct `x` starting at the same `y`), it
/// projects `(dx, dy)` onto the normal `(-sin θ, cos θ)` perpendicular to the
/// writing axis `(cos θ, sin θ)`. Spans on different writing axes
/// (`|Δθ| > 0.5°`) never share a baseline and return `f32::INFINITY`.
pub(crate) fn baseline_distance(prev: &TextSpan, current: &TextSpan) -> f32 {
    if prev.rotation_degrees == 0.0 && current.rotation_degrees == 0.0 {
        return (current.bbox.y - prev.bbox.y).abs();
    }
    if (prev.rotation_degrees - current.rotation_degrees).abs() > 0.5 {
        return f32::INFINITY;
    }
    let (sin, cos) = current.rotation_degrees.to_radians().sin_cos();
    let dx = current.bbox.x - prev.bbox.x;
    let dy = current.bbox.y - prev.bbox.y;
    (-sin * dx + cos * dy).abs()
}

/// Whether two numbers stand on one line and one of them is set twice as large, such as the number of a page
/// beside a telephone number. The cents of a price and an exponent stand higher.
///
/// Modified by DocTwill: this function is new.
fn beside_large_number(prev: &TextSpan, current: &TextSpan) -> bool {
    let small = prev.font_size.min(current.font_size);
    let amount = |text: &str| {
        text.chars().filter(char::is_ascii_digit).count() > 1
            && text
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_whitespace() || ".,".contains(c))
    };
    small > 0.
        && prev.font_size.max(current.font_size) >= 2. * small
        && prev.text.ends_with(|c: char| c.is_ascii_digit())
        && current.text.starts_with(|c: char| c.is_ascii_digit())
        && amount(&prev.text)
        && amount(&current.text)
        && baseline_distance(prev, current) < 0.3 * small
}

/// Whether a whole amount stands in the blanks after a currency sign and
/// before another amount. A backward step alone can join the groups of a
/// number written from the right, and a run can end at a decimal point.
///
/// Modified by DocTwill: this function is new.
fn amount_inside_blanks(prev: &TextSpan, current: &TextSpan, em: f32) -> bool {
    let number = |s: &str| {
        s.len() >= 2
            && s.as_bytes()[0].is_ascii_digit()
            && s.as_bytes()[s.len() - 1].is_ascii_digit()
            && s.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b','))
    };
    let horizontal = |s: &TextSpan| {
        s.rotation_degrees == 0.
            && s.wmode == 0
            && !s.mirrored
            && !s.rtl_draw_logical
            && !s.rtl_keep_order
    };
    if !number(&current.text) || !horizontal(prev) || !horizontal(current) {
        return false;
    }
    let Some((sign, digits)) = prev.text.rsplit_once(char::is_whitespace) else {
        return false;
    };
    if !doctwill_core::is_currency(sign) || !number(digits) {
        return false;
    }
    // Measure the start of the digits from both ends. Spaces can be
    // narrower than digits, and the pen can step back over them.
    let count = prev.text.chars().count();
    if prev.char_widths.len() != count {
        return false;
    }
    let (front, word) = prev.char_widths.split_at(count - digits.len());
    let start = front
        .iter()
        .sum::<f32>()
        .min(prev.bbox.width - word.iter().sum::<f32>());
    let end = current.bbox.x + current.bbox.width;
    current.bbox.x >= prev.bbox.x && end + 0.15 * em < prev.bbox.x + start
}

/// Whether a run begins where the last word of the run before it begins, or earlier. Then it is no
/// part of that word, and the two are painted over each other, as by programs that break the line
/// too late behind a phrase in bold type. Only for scripts whose letters stand side by side.
///
/// Modified by DocTwill: this function is new.
fn begins_over_last_word(prev: &TextSpan, current: &TextSpan) -> bool {
    let of_word =
        |c: &char| c.is_alphanumeric() && matches!(c, '\0'..='\u{58f}' | '\u{1e00}'..='\u{1fff}');
    let is_word = |text: &str| text.chars().filter(of_word).count() > 1;
    let words = prev.text.trim_end();
    let word = words.rsplit(char::is_whitespace).next().unwrap_or(words);
    if !is_word(word) || !is_word(&current.text) {
        return false;
    }
    let before = words.chars().count() - word.chars().count();
    let all = prev.text.chars().count();
    let start = match prev.char_widths.len() == all {
        // From both ends: the pen can go back inside the run, over a blank that fills the line.
        true => {
            let (front, word) = prev.char_widths.split_at(before);
            let end = prev.bbox.width - word.iter().sum::<f32>();
            front.iter().sum::<f32>().min(end)
        }
        false => prev.bbox.width * before as f32 / all as f32,
    };
    let em = prev.font_size.max(current.font_size).max(1.0);
    current.bbox.x - prev.bbox.x <= start + 0.2 * em
}

pub(crate) fn has_horizontal_gap(prev: &TextSpan, current: &TextSpan) -> bool {
    if let (Some(from), Some(to)) = (prev.rtl_place, current.rtl_place) {
        // The run that is read next can stand on either side of this one. Each
        // knows how many letters are read before it: a blank between them can
        // be a run of its own, which is not part of the text.
        return from.0 != to.0 || from.1 as usize + prev.text.chars().count() != to.1 as usize;
    }
    if prev.rtl_place.is_some() != current.rtl_place.is_some() {
        // Only one of them stands in a right-to-left stretch of the line, so a
        // wide gap parts the two, on whichever side.
        return true;
    }
    // Runs on different writing axes are not comparable along page-x at all.
    // ISO 32000-1:2008 9.4.4: a glyph's displacement is interpreted in text
    // space, so a 90-degree run's `bbox.width` is its advance along a
    // physically vertical axis. Subtracting it from a horizontal run's x gave
    // `72 - (32 + 343.30) = -303.30` for a rotated marginal stamp beside a body
    // line, which read as "no gap" and glued the two together.
    if (prev.rotation_degrees - current.rotation_degrees).abs() > 0.5 {
        return true;
    }
    let font_size = prev.font_size.max(current.font_size).max(1.0);
    let (along, gap) = if prev.rotation_degrees.abs() > 0.5 {
        let (sin, cos) = prev.rotation_degrees.to_radians().sin_cos();
        let along = (current.bbox.x - prev.bbox.x) * cos + (current.bbox.y - prev.bbox.y) * sin;
        (along, along - prev.bbox.width)
    } else {
        let along = current.bbox.x - prev.bbox.x;
        (along, along - prev.bbox.width)
    };
    let threshold = font_size * 0.15;
    // Sub-em gaps are inter-glyph kerning — no space needed.  ANY gap
    // larger than that, including gaps >5 em (column boundaries on
    // wide tables — issue 487 pr-138-example.pdf), must result in a
    // space.  The previous `gap < 5 em` upper bound made the caller
    // concatenate without separator for huge gaps, gluing tokens like
    // `3.80%` + `4.41%` into `3.80%4.41%` when the rate-table cells
    // sit ~265 pt apart and the table detector wasn't able to capture
    // them as a real grid.
    // A span that ends before the previous one begins cannot be a
    // continuation of it: the two are separated by a reading discontinuity —
    // a new line, a new column, or a re-ordered run on an OCR text layer
    // whose baselines jitter enough to scramble the row grouping. Treating
    // that as "no gap" concatenated tokens that were never adjacent, so
    // `It is the` came out as `theisIt`. Only a *complete* backward step
    // counts: a small negative gap is glyph overlap (accent composition, an
    // over-wide advance estimate) and must stay unseparated.
    //
    // The premise holds only for a left-to-right run. In Arabic, Hebrew and
    // the other right-to-left scripts a continuation steps *leftward* by
    // definition, so every glyph pair in a right-to-left word satisfies the
    // test and the word is split into single letters. Word-final forms often
    // carry a zero advance here as well, which makes the apparent step even
    // larger. So the rule is scoped to runs with no right-to-left character on
    // either side; a right-to-left run falls back to the plain gap test, which
    // is what separated its words correctly before.
    // A *large* backward jump is a discontinuity even when the two boxes still
    // overlap. Requiring a complete step missed the case where a second
    // overlaid layer, or a run re-ordered on an OCR text layer, starts well to
    // the left of where the previous run ended but stretches past its start:
    // "…Labeling Technologies" ending at 396.07 followed by a run beginning at
    // 205.31 is a gap of −190.76 pt, and the two were concatenated as
    // "TechnologiesA Guide". The bound mirrors the one `extract_text` uses for
    // the same judgement (twenty ems), which is far outside the range of the
    // glyph overlap this rule exists to tolerate.
    let backward_em = prev.font_size.max(current.font_size).max(6.0) * 20.0;
    //
    // Carrying no right-to-left character does not establish that a run is
    // left-to-right, because digits and their separators establish no direction
    // at all. A Persian form's `1403/09/19` is drawn right-to-left like the
    // words around it, but `19`, `/` and `09` hold no strong character of
    // either script, so a guard keyed on right-to-left characters never sees
    // them and the rule split every date, percentage and section number it met:
    // `19 / 09 /1403`, `50 %`, `5 2`.
    //
    // The test needs positive evidence rather than the absence of contrary
    // evidence, so it applies only where some strong left-to-right character is
    // present and no right-to-left one is.
    let steps_backward = if prev.rotation_degrees.abs() > 0.5 {
        along < -font_size * 0.25
            && !prev.text.chars().any(is_rtl_char)
            && !current.text.chars().any(is_rtl_char)
    } else {
        (along + current.bbox.width <= 0.0
            || gap < -backward_em
            || begins_over_last_word(prev, current))
            && !prev.text.chars().any(is_rtl_char)
            && !current.text.chars().any(is_rtl_char)
            && (prev.text.chars().any(is_strong_ltr_char)
                || current.text.chars().any(is_strong_ltr_char))
    };
    let steps_backward = steps_backward
        || beside_large_number(prev, current)
        || gap < -font_size && amount_inside_blanks(prev, current, font_size);
    if gap <= threshold && !steps_backward {
        // Modified by DocTwill: a box to tick is a word of its own, however near its label is.
        let (last, next) = (prev.text.chars().next_back(), current.text.chars().next());
        return crate::extractors::forms::parted_by_box(last, next);
    }

    // Hangul syllables form words separated by spaces. Keep the measured
    // word gap between them, including when a producer uses Td in place
    // of a space glyph. A backward jump alone is no evidence of a space.
    // Other CJK pairs and adjacent math operators keep their usual rule.
    let prev_last = prev.text.chars().next_back();
    let curr_first = current.text.chars().next();
    if let (Some(p), Some(c)) = (prev_last, curr_first) {
        if matches!((p, c), ('\u{AC00}'..='\u{D7A3}', '\u{AC00}'..='\u{D7A3}')) {
            return gap > threshold;
        }
        if let Some(on) = runs_on(prev, current) {
            return !on;
        }
        let p_cjk = is_cjk_char(p);
        let c_cjk = is_cjk_char(c);
        if (p_cjk || is_fullwidth_or_math_op(p)) && (c_cjk || is_fullwidth_or_math_op(c)) {
            // At least one side must actually be CJK (not two pure math ops).
            if p_cjk || c_cjk {
                return false;
            }
        }
    }

    true
}

/// Two spans a table cell renders one after the other need a separator when
/// they are not on the same line, whatever their horizontal relationship.
///
/// The cell renderers asked only `has_horizontal_gap`, which compares x. A
/// cell that stacks its members vertically — a CAD sheet's contour labels, a
/// wrapped sentence — has consecutive spans at nearly the same x and different
/// y, so that test found no gap and ran them together, inventing words the
/// page never draws (`128` above `126` became `128126`). The paragraph path
/// has always inserted a separator between lines; the cell path had no
/// equivalent.
///
/// The 0.5 × font-size threshold is the same line test used throughout.
pub(crate) fn spans_are_stacked(prev: &TextSpan, current: &TextSpan) -> bool {
    let font_size = prev.font_size.max(current.font_size).max(1.0);
    baseline_distance(prev, current) >= font_size * 0.5
}

/// Whether a line of a table cell ends inside a word, at a hyphen. In "left- and
/// right-hand" the hyphen stands for a word that follows.
pub(crate) fn divided(line: &str, next: &str) -> bool {
    let word = next.split(|c: char| !c.is_alphabetic()).next();
    let joint = matches!(
        word,
        Some("and" | "or" | "to" | "und" | "oder" | "bis" | "et" | "ou")
    );
    line.strip_suffix(['-', '\u{2010}', '\u{ad}'])
        .is_some_and(|line| line.ends_with(char::is_alphabetic))
        && next.starts_with(char::is_lowercase)
        && !joint
}

/// The tables of a page, each one gathered once for the question which of them shows a run: the index of
/// the table that is going to render the run as part of a cell.
///
/// `Some(idx)` causes `convert_semantic_mode` (md/html) to skip the span from paragraph flow on the
/// assumption that the table render will emit it.  If the span sits inside the table's *outer* bbox but
/// the spatial column-clustering missed the column it belongs to (a sparse / variable-width score column
/// on wide sailing-results grids — issue 486 / 487), no cell will contain it and the table render drops
/// the content.  Treating that span as "outside the table" lets the paragraph flow pick it up so the text
/// is not lost.
///
/// Modified by DocTwill: a page can have as many cells as runs, so a run is not asked against each cell.
pub(crate) struct Owners<'a>(Vec<Owner<'a>>);

/// Modified by DocTwill: how wide a run is without the wide blanks that it draws. The rows of a printout are one run
/// each, and most of it are the blanks between its columns, which no cell covers. One blank stands between two words.
fn width_of_words(span: &TextSpan) -> f32 {
    let known = span.char_widths.len() == span.text.chars().count();
    let mut widths = span.char_widths.iter().copied();
    let (mut words, mut all) = (0.0, 0.0);
    // The blanks since the last letter: how many, and how wide.
    let (mut blanks, mut wide) = (0, 0.0);
    for c in span.text.chars() {
        let width = widths.next().filter(|_| known).unwrap_or(1.0);
        all += width;
        if c.is_whitespace() {
            blanks += 1;
            wide += width;
            continue;
        }
        let between = blanks == 1 && words > 0.0;
        words += width + if between { wide } else { 0.0 };
        (blanks, wide) = (0, 0.0);
    }
    match all > 0.0 {
        true => span.bbox.width * words / all,
        false => span.bbox.width,
    }
}

struct Owner<'a> {
    table: &'a Table,
    mcids: HashSet<u32>,
    /// Whether a cell has runs of its own, or a place.
    spans: bool,
    placed: bool,
    inks: Inks,
}

impl<'a> Owners<'a> {
    pub(crate) fn of(tables: &'a [Table]) -> Self {
        let owner = |table: &'a Table| {
            let cells = || table.rows.iter().flat_map(|row| &row.cells);
            Owner {
                table,
                mcids: cells().flat_map(|c| c.mcids.iter().copied()).collect(),
                spans: cells().any(|c| !c.spans.is_empty()),
                placed: cells().any(|c| c.bbox.is_some()),
                inks: Inks::of(cells().flat_map(|c| &c.spans)),
            }
        };
        Self(tables.iter().map(owner).collect())
    }

    /// The table that shows a run.
    pub(crate) fn owner(&self, span: &TextSpan) -> Option<usize> {
        let sx = span.bbox.x;
        let sy = span.bbox.y;

        // Two tiers ahead of the geometric fallback, so this predicate answers from
        // what the table ACTUALLY renders rather than re-deriving ownership from a
        // different test over a different span population.
        //
        // The detector claims a span by its **centre**, with a 3 pt snap, over
        // *populated* cells. This function historically claimed by the span's
        // **origin**, with a 2 pt slack, over the *full lattice* — placeholder cells
        // included. Those disagree at the edges: a span whose centre snaps in from
        // outside is rendered by the cell AND emitted in prose (duplication, at the
        // left and bottom edges), while one whose origin lands in an empty lattice
        // square is suppressed from prose and rendered by nobody (loss, at the top
        // and right).
        //
        // `TableCell::spans` is the bridge: it holds the word spans the cell really
        // renders, and a placeholder cell has none. That distinction already exists,
        // so no field and no struct change is needed. Identity matching was tried
        // before and reverted because the detector consumes
        // `extract_table_word_spans` while the converters walk flow spans — two
        // populations whose `sequence` values do not correspond. Geometry against
        // the cell's own spans works where identity cannot.
        //
        // A tier that applies is **decisive** for its table: it answers both ways,
        // so the span it declines is left to prose rather than falling through to a
        // rule that would suppress it and leave it rendered by nobody.
        let mut undecided: Vec<usize> = Vec::new();
        for (i, table) in self.0.iter().enumerate() {
            // Tier 1 — marked content. Exact for tagged PDFs, and the same test
            // `extract_text` applies.
            if !table.mcids.is_empty() {
                if let Some(mcid) = span.mcid {
                    if table.mcids.contains(&mcid) {
                        return Some(i);
                    }
                    continue;
                }
            }

            // Tier 2 — the cell's own ink. Claim the span only where the runs the
            // cell renders actually cover it, on the same line.
            if table.spans {
                let sw = span.bbox.width;
                let band = span.font_size.max(1.0) * 0.5;
                if sw > 0.0 {
                    let covered = table.inks.covered(sx, sx + sw, sy, band);
                    if covered >= sw * 0.5 || covered > 0.0 && covered >= width_of_words(span) * 0.5
                    {
                        return Some(i);
                    }
                }
                continue;
            }

            // Tier 3 — a table whose cells carry neither MCIDs nor spans
            // (MCID-built tables and unit-test fixtures). The legacy geometric rule
            // is all there is.
            undecided.push(i);
        }

        for i in undecided {
            let Owner { table, placed, .. } = &self.0[i];
            let Some(ref bbox) = table.bbox else { continue };
            let tolerance = 2.0;
            let in_outer_bbox = sx >= bbox.x - tolerance
                && sx <= bbox.x + bbox.width + tolerance
                && sy >= bbox.y - tolerance
                && sy <= bbox.y + bbox.height + tolerance;
            if !in_outer_bbox {
                continue;
            }
            // Span is geometrically inside the table — verify a cell will
            // own it.  Walks all rows / cells once; tables that get through
            // is_real_grid are typically small enough (≤30 rows × ≤25 cols)
            // that this is negligible vs. the cost of running the conversion.
            //
            // Special case: a Table with no cell bboxes at all (e.g. when
            // built from MCID-based tagged-PDF extraction, or in unit-test
            // fixtures) carries the rendering responsibility wholesale —
            // there is no per-cell layout to consult.  Fall back to the
            // outer-bbox containment for that case so we don't silently
            // skip the table rendering.
            if !placed {
                return Some(i);
            }
            let span_owned = table.rows.iter().any(|row| {
                row.cells.iter().any(|cell| {
                    let Some(cb) = cell.bbox else { return false };
                    sx >= cb.x - tolerance
                        && sx <= cb.x + cb.width + tolerance
                        && sy >= cb.y - tolerance
                        && sy <= cb.y + cb.height + tolerance
                })
            });
            if span_owned {
                return Some(i);
            }
            // Span sits in the outer bbox but no cell claims it; fall through
            // to paragraph flow so the content is not silently dropped.
        }
        None
    }
}

/// Modified by DocTwill: what the cells of a table show, by line and on a line from left to right.
#[derive(Default)]
struct Inks {
    /// The height, the ends and the turn among the runs of the table.
    all: Vec<Ink>,
    /// How far to the right the runs of a line reach, up to each of them.
    reach: Vec<f32>,
    /// The height of each line and its first run.
    lines: Vec<(f32, usize)>,
    /// Runs without a place that can be compared.
    odd: Vec<Ink>,
}

#[derive(Clone, Copy)]
struct Ink {
    y: f32,
    left: f32,
    right: f32,
    turn: usize,
}

impl Ink {
    /// How much of the way from `left` to `right` it covers, if it stands on the line `y`.
    fn covers(&self, left: f32, right: f32, y: f32, band: f32) -> Option<f32> {
        if (self.y - y).abs() > band {
            return None;
        }
        let (lo, hi) = (left.max(self.left), right.min(self.right));
        (hi > lo).then_some(hi - lo)
    }
}

impl Inks {
    fn of<'a>(spans: impl Iterator<Item = &'a TextSpan>) -> Self {
        let mut inks = Self::default();
        for (turn, span) in spans.enumerate() {
            let (y, left, right) = (span.bbox.y, span.bbox.x, span.bbox.x + span.bbox.width);
            let ink = Ink {
                y,
                left,
                right,
                turn,
            };
            match y.is_finite() && left.is_finite() && right.is_finite() {
                true => inks.all.push(ink),
                false => inks.odd.push(ink),
            }
        }
        (inks.all).sort_unstable_by(|a, b| {
            let line = a.y.total_cmp(&b.y);
            line.then(a.left.total_cmp(&b.left))
                .then(a.turn.cmp(&b.turn))
        });
        for (i, ink) in inks.all.iter().enumerate() {
            let same = (inks.lines.last()).is_some_and(|line| line.0.total_cmp(&ink.y).is_eq());
            if !same {
                inks.lines.push((ink.y, i));
            }
            inks.reach.push(match same {
                true => ink.right.max(inks.reach[i - 1]),
                false => ink.right,
            });
        }
        inks
    }

    /// How much of the way from `left` to `right` on the line `y` the runs cover, each counted for itself.
    fn covered(&self, left: f32, right: f32, y: f32, band: f32) -> f32 {
        let mut found: Vec<(usize, f32)> = Vec::new();
        let mut add = |ink: &Ink| {
            found.extend((ink.covers(left, right, y, band)).map(|width| (ink.turn, width)));
        };
        self.odd.iter().for_each(&mut add);
        if left.is_finite() && right.is_finite() && y.is_finite() && band.is_finite() {
            let far = |line: f32| (line - y).abs() > band;
            let first = (self.lines).partition_point(|line| line.0 < y && far(line.0));
            for (n, &(height, from)) in self.lines.iter().enumerate().skip(first) {
                if height > y && far(height) {
                    break;
                }
                let to = (self.lines.get(n + 1)).map_or(self.all.len(), |next| next.1);
                let to = from + self.all[from..to].partition_point(|ink| ink.left < right);
                let from = from + self.reach[from..to].partition_point(|reach| *reach <= left);
                self.all[from..to].iter().for_each(&mut add);
            }
        } else {
            self.all.iter().for_each(&mut add);
        }
        // A sum of parts depends on their order.
        found.sort_unstable_by_key(|part| part.0);
        found.iter().fold(0.0, |sum, part| sum + part.1)
    }
}

/// Modified by DocTwill: stands before a running head, a running foot or a page
/// number while the text of a page is put together. It is a control character,
/// which shows nothing, so a file that has it in its text loses no word here.
pub(crate) const ASIDE_SENTINEL: char = '\u{1}';

/// Modified by DocTwill: a line that is a note begins with this sign. However short it is, it is no value
/// of the text that ends above it. A number below can still be the end of the note.
pub(crate) const NOTE_SENTINEL: char = '\u{2}';

/// Modified by DocTwill: stands behind a title that has more text on its line, far to the right. No
/// text has this character: it is none of Unicode.
pub(crate) const BESIDE_SENTINEL: char = '\u{fdd7}';

/// Modified by DocTwill: stands for a star of the page that is raised at its word
/// or in a heading while the text of a page is put together. A heading loses its
/// emphasis, but not the mark of its note. No text has this character: it is none
/// of Unicode.
pub(crate) const STAR_SENTINEL: &str = "\u{fdd6}";

/// Modified by DocTwill: a text with another sign for each single star between two letters or digits,
/// "45*10". Such a star is no mark of emphasis.
pub fn inner_stars(text: &str, sign: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut before = None;
    let mut signs = text.chars().peekable();
    while let Some(c) = signs.next() {
        let letters = [before, signs.peek().copied()];
        match c == '*' && letters.iter().all(|c| c.is_some_and(char::is_alphanumeric)) {
            true => out.push_str(sign),
            false => out.push(c),
        }
        before = Some(c);
    }
    out
}

/// Modified by DocTwill: whether a line names and numbers a part of the text and holds nothing else:
/// "5. cikk" is no item of a list, and "1 artikla" no value.
pub(crate) fn names_part(line: &str) -> bool {
    let line = line.trim().trim_matches('*');
    line.len() <= 60
        && parts::part(line).is_some_and(|part| part.title.is_empty() && !parts::vague(part.name))
}

/// Post-process rendered text to merge key-value pairs that were split across
/// lines due to column-based reading order.
///
/// Detects the pattern where a text label (e.g. "Grand Total") appears on one
/// line and its corresponding value (e.g. "$750.00") appears alone on the next
/// line.  When detected, the two lines are merged into one with a separating
/// space (e.g. "Grand Total $750.00").
///
/// A line is considered a "value" if it is short (< 30 chars), starts with a
/// digit, currency symbol, or parenthesized number, and does not look like a
/// sentence continuation.  A line is considered a "label" if it ends with
/// alphabetic text (no trailing punctuation that would indicate a complete
/// sentence).
///
/// Modified by DocTwill: a line that begins with [`ASIDE_SENTINEL`] is neither, and one with
/// [`NOTE_SENTINEL`] is no value. A title is only a label
/// if it ends with [`BESIDE_SENTINEL`]: a date, an address or the first value of a column below it is
/// none of its words.
pub(crate) fn merge_key_value_pairs(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() < 2 {
        return text.to_string();
    }

    // Determine which lines are "value-only" lines that should merge upward.
    // A value line is short and starts with a digit, $, (, -, or similar
    // numeric indicator.
    fn is_value_line(line: &str) -> bool {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.len() > 30 {
            return false;
        }
        // A markdown list item (bullet or ordered marker like "1. Finalize")
        // is never a value — merging it into the line above would glue a list
        // item onto a heading or label. A footnote or prose sentence starting
        // with a number ("1 Footnote body text.") is not a bare value either.
        if is_ordered_list_marker(trimmed).is_some()
            || starts_with_bullet(trimmed)
            || names_part(trimmed)
        {
            return false;
        }
        if trimmed
            .strip_suffix(['.', '!', '?'])
            .is_some_and(|body| body.chars().next_back().is_some_and(char::is_alphabetic))
            && trimmed.split_whitespace().count() >= 3
        {
            return false;
        }
        let mut chars = trimmed.chars();
        let first = chars.next().unwrap();
        match first {
            '0'..='9' | '$' | '€' | '£' | '¥' => true,
            // Parenthesised accounting negatives ("(450.00)", "($12)") start
            // with a digit or currency/sign, never a lettered list "(a) ...".
            '(' => chars
                .next()
                .is_some_and(|c| c.is_ascii_digit() || matches!(c, '$' | '€' | '£' | '¥' | '-')),
            // '-' / '.' indicate a value ("-$42.50", "-50", ".50") unless
            // followed by a space — i.e. a markdown list bullet "- ", which must
            // NOT merge a list item into the line above it (e.g. a heading).
            '-' | '.' => !matches!(chars.next(), Some(' ') | None),
            _ => false,
        }
    }

    // A label line: non-empty, ends with a word character (letter or digit),
    // does not end with sentence-terminal punctuation.  We also reject lines
    // that are themselves value-only (to avoid merging two values).
    fn is_label_line(line: &str) -> bool {
        let line = line.trim();
        let trimmed = line.trim_end_matches(BESIDE_SENTINEL);
        if trimmed.is_empty()
            || trimmed.starts_with(ASIDE_SENTINEL)
            || trimmed.starts_with('#') && trimmed.len() == line.len()
        {
            return false;
        }
        // Must not itself be a value-only line
        // Modified by DocTwill: nor a longer row of numbers, which names nothing.
        let own = line.trim_start_matches(NOTE_SENTINEL);
        if is_value_line(own) || !trimmed.contains(char::is_alphabetic) {
            return false;
        }
        // Last non-whitespace character should be alphanumeric or ')' or ':'
        // (not sentence-ending like '.', '!', '?')
        let last = trimmed.chars().next_back().unwrap();
        last.is_alphanumeric() || last == ')' || last == ':'
    }

    let is_bullet_line = |line: &str| {
        let t = lists::bare(line);
        t.starts_with("- ") || t.starts_with("* ") || starts_with_bullet(t)
    };

    let mut result = String::with_capacity(text.len());
    let mut i = 0;
    while i < lines.len() {
        // Pattern 1: label immediately followed by value (no blank line)
        if i + 1 < lines.len() && is_label_line(lines[i]) && is_value_line(lines[i + 1]) {
            result.push_str(lines[i].trim_end());
            result.push(' ');
            result.push_str(lines[i + 1].trim_start());
            result.push('\n');
            i += 2;
        }
        // Pattern 2: label, blank line, value (paragraph break between them).
        // Never absorb a separate paragraph after a blank line into a bullet item.
        else if i + 2 < lines.len()
            && !is_bullet_line(lines[i])
            && is_label_line(lines[i])
            && lines[i + 1].trim().is_empty()
            && is_value_line(lines[i + 2])
        {
            result.push_str(lines[i].trim_end());
            result.push(' ');
            result.push_str(lines[i + 2].trim_start());
            result.push('\n');
            i += 3;
        } else {
            result.push_str(lines[i]);
            result.push('\n');
            i += 1;
        }
    }

    // Restore the exact trailing-newline count of the original input.
    // `text.lines()` strips all trailing empty lines, so we count them here
    // and re-append them after processing.
    let orig_trailing_newlines = text.chars().rev().take_while(|&c| c == '\n').count();
    // Strip any trailing newlines we added, then re-append the original count.
    while result.ends_with('\n') {
        result.pop();
    }
    for _ in 0..orig_trailing_newlines {
        result.push('\n');
    }

    result
}

#[test]
fn part_amounts_only_with_a_measured_blank_after_a_currency_sign() {
    let run = |x, text: &str| TextSpan {
        text: text.into(),
        bbox: crate::geometry::Rect::new(x, 100., 5. * text.len() as f32, 10.),
        font_size: 10.,
        char_widths: vec![5.; text.len()],
        ..TextSpan::default()
    };
    let mut right = run(30., "$     436");
    let left = run(35., "72");
    assert!(has_horizontal_gap(&right, &left));
    assert!(!has_horizontal_gap(&right, &run(45., "123")));
    assert!(!has_horizontal_gap(&right, &run(35., ",123")));
    assert!(!has_horizontal_gap(&run(30., "$     42."), &left));
    assert!(!has_horizontal_gap(&run(80., "436"), &left));
    right.char_widths.clear();
    assert!(!has_horizontal_gap(&right, &left));
}

#[cfg(test)]
mod owner_tests {
    use super::*;
    use crate::geometry::Rect;
    use crate::structure::table_extractor::{TableCell, TableRow};

    /// The answer as it was found before: each run asks each cell.
    fn asked_of_each_cell(span: &TextSpan, tables: &[Table]) -> Option<usize> {
        let sx = span.bbox.x;
        let sy = span.bbox.y;

        let mut undecided: Vec<usize> = Vec::with_capacity(tables.len());
        for (i, table) in tables.iter().enumerate() {
            let table_has_mcids = table
                .rows
                .iter()
                .any(|r| r.cells.iter().any(|c| !c.mcids.is_empty()));
            if table_has_mcids {
                if let Some(mcid) = span.mcid {
                    if table
                        .rows
                        .iter()
                        .any(|r| r.cells.iter().any(|c| c.mcids.contains(&mcid)))
                    {
                        return Some(i);
                    }
                    continue;
                }
            }

            let table_has_spans = table
                .rows
                .iter()
                .any(|r| r.cells.iter().any(|c| !c.spans.is_empty()));
            if table_has_spans {
                let sw = span.bbox.width;
                let s_end = sx + sw;
                let band = span.font_size.max(1.0) * 0.5;
                let mut covered = 0.0f32;
                for row in &table.rows {
                    for cell in &row.cells {
                        for member in &cell.spans {
                            if (member.bbox.y - sy).abs() > band {
                                continue;
                            }
                            let m_end = member.bbox.x + member.bbox.width;
                            let lo = sx.max(member.bbox.x);
                            let hi = s_end.min(m_end);
                            if hi > lo {
                                covered += hi - lo;
                            }
                        }
                    }
                }
                if sw > 0.0 && covered >= sw * 0.5 {
                    return Some(i);
                }
                continue;
            }

            undecided.push(i);
        }

        for i in undecided {
            let table = &tables[i];
            let Some(ref bbox) = table.bbox else { continue };
            let tolerance = 2.0;
            let in_outer_bbox = sx >= bbox.x - tolerance
                && sx <= bbox.x + bbox.width + tolerance
                && sy >= bbox.y - tolerance
                && sy <= bbox.y + bbox.height + tolerance;
            if !in_outer_bbox {
                continue;
            }
            let has_any_cell_bbox = table
                .rows
                .iter()
                .any(|row| row.cells.iter().any(|c| c.bbox.is_some()));
            if !has_any_cell_bbox {
                return Some(i);
            }
            let span_owned = table.rows.iter().any(|row| {
                row.cells.iter().any(|cell| {
                    let Some(cb) = cell.bbox else { return false };
                    sx >= cb.x - tolerance
                        && sx <= cb.x + cb.width + tolerance
                        && sy >= cb.y - tolerance
                        && sy <= cb.y + cb.height + tolerance
                })
            });
            if span_owned {
                return Some(i);
            }
        }
        None
    }

    #[test]
    fn a_run_has_the_same_table_as_if_each_cell_were_asked() {
        let mut state = 20261223_u64;
        let mut below = |n: u64| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        let mut found = [0; 3];
        for round in 0..3000 {
            let odd = round % 10 == 0;
            let place = |step: f32, below: &mut dyn FnMut(u64) -> u64| match below(60) {
                0 if odd => f32::NAN,
                1 if odd => f32::INFINITY,
                2 => -step,
                _ => below(30) as f32 * step + below(4) as f32 * 0.7,
            };
            let run = |below: &mut dyn FnMut(u64) -> u64| TextSpan {
                bbox: Rect {
                    x: place(7.0, below),
                    y: place(4.0, below),
                    width: place(1.5, below),
                    height: 8.0,
                },
                font_size: [0.0, 6.0, 9.0, 14.0][below(4) as usize],
                ..Default::default()
            };
            let tables: Vec<Table> = (0..below(4))
                .map(|_| {
                    // A table with runs, with marked content, with both or with places only.
                    let (runs, marks, places) = (below(4) > 0, below(3) == 0, below(3) > 0);
                    let mut table = Table::new();
                    for _ in 0..below(6) {
                        let mut row = TableRow::new(false);
                        for _ in 0..below(5) {
                            let mut cell = TableCell::new(String::new(), false);
                            if runs {
                                cell.spans = (0..below(4)).map(|_| run(&mut below)).collect();
                            }
                            if marks {
                                cell.mcids = (0..below(3)).map(|_| below(40) as u32).collect();
                            }
                            cell.bbox = places.then(|| run(&mut below).bbox);
                            row.cells.push(cell);
                        }
                        table.rows.push(row);
                    }
                    table.bbox = (below(4) > 0).then(|| Rect::new(0.0, 0.0, 150.0, 90.0));
                    table
                })
                .collect();
            let owners = Owners::of(&tables);
            for _ in 0..12 {
                let mut span = run(&mut below);
                span.mcid = (below(3) == 0).then(|| below(40) as u32);
                let owner = owners.owner(&span);
                assert_eq!(
                    owner,
                    asked_of_each_cell(&span, &tables),
                    "{span:?} {tables:?}"
                );
                found[owner.map_or(0, |i| 1 + i.min(1))] += 1;
            }
        }
        assert!(found.iter().all(|n| *n > 500), "{found:?}");
    }

    /// The row of a printout is one run whose wide blanks no cell shows. In a line of text every blank counts: a table
    /// that shows less than half of the line does not own it.
    #[test]
    fn a_row_of_a_printout_belongs_to_its_table() {
        let run = |text: &str, at: usize| TextSpan {
            text: text.into(),
            bbox: Rect::new(at as f32 * 5.0, 100.0, text.len() as f32 * 5.0, 8.0),
            font_size: 8.0,
            ..Default::default()
        };
        let owned = |line: &str, words: &[&str]| {
            let mut row = crate::structure::TableRow::new(false);
            for word in words {
                let mut cell = TableCell::new(word.to_string(), false);
                cell.spans = vec![run(word, line.find(word).unwrap())];
                row.cells.push(cell);
            }
            let mut table = Table::new();
            table.rows.push(row);
            Owners::of(&[table]).owner(&run(line, 0)).is_some()
        };
        let row = "UPPER MILL          12           7";
        assert!(owned(row, &["UPPER", "MILL", "12", "7"]));
        assert!(!owned(row, &["MILL"]));
        let line = "one two three four five six";
        assert!(owned(line, &["one", "two", "three", "four"]));
        assert!(!owned(line, &["one", "three", "five"]));
    }

    #[test]
    fn a_note_is_no_value_of_the_text_above_it() {
        let merged = |lines: [&str; 2]| merge_key_value_pairs(&lines.join("\n\n"));
        let text = "and once more in the winter, when";
        assert_eq!(
            merged([text, "49 Ibid, p. 155"]),
            format!("{text} 49 Ibid, p. 155")
        );
        let note = format!("{NOTE_SENTINEL}49 Ibid, p. 155");
        assert_eq!(merged([text, &note]), format!("{text}\n\n{note}"));
        // The number that ends a note stands below it.
        let address = format!("{NOTE_SENTINEL}1 Research Unit, 15 Chaucer Road, Cambridge, CB2");
        assert_eq!(merged([&address, "7EF, UK"]), format!("{address} 7EF, UK"));
    }
}
