// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! CJK Punctuation Detection for Word Boundary Analysis
//!
//! This module provides detection functions for CJK (Chinese, Japanese, Korean) punctuation
//! characters that affect word boundary determination. CJK punctuation includes both fullwidth
//! and halfwidth variants that have different boundary semantics than ASCII punctuation.
//!
//! # Punctuation Categories
//!
//! - **Sentence-ending**: Fullstop, question mark, exclamation - always create boundaries
//! - **Enumeration**: Ideographic comma, semicolon - create boundaries in most contexts
//! - **Brackets**: Parentheses, angle brackets, corner brackets - paired boundaries
//! - **Other**: Ellipsis, middle dot, wave dash - context-dependent
//!
//! # Unicode Ranges
//!
//! - CJK Symbols and Punctuation: U+3000-U+303F
//! - Halfwidth and Fullwidth Forms: U+FF00-U+FFEF

/// Check if a character is sentence-ending punctuation.
///
/// These punctuation marks always create word boundaries and typically end
/// sentences or clauses in CJK text.
///
/// # Punctuation Characters
///
/// - U+3002: IDEOGRAPHIC FULL STOP (。)
/// - U+FF01: FULLWIDTH EXCLAMATION MARK (！)
/// - U+FF1F: FULLWIDTH QUESTION MARK (？)
///
/// # Arguments
///
/// * `code` - Unicode code point to check
///
/// # Returns
///
/// `true` if the character is sentence-ending punctuation
pub fn is_sentence_ending_punctuation(code: u32) -> bool {
    matches!(
        code,
        0x3002  // IDEOGRAPHIC FULL STOP (。)
        | 0xFF01 // FULLWIDTH EXCLAMATION MARK (！)
        | 0xFF1F // FULLWIDTH QUESTION MARK (？)
    )
}

/// Check if a character is enumeration punctuation.
///
/// These punctuation marks separate items in lists or clauses and create
/// boundaries when preceded by significant spacing signals (TJ offset or
/// geometric gap).
///
/// # Punctuation Characters
///
/// - U+3001: IDEOGRAPHIC COMMA (、)
/// - U+FF0C: FULLWIDTH COMMA (，)
/// - U+FF1B: FULLWIDTH SEMICOLON (；)
/// - U+FF1A: FULLWIDTH COLON (：)
///
/// # Arguments
///
/// * `code` - Unicode code point to check
///
/// # Returns
///
/// `true` if the character is enumeration punctuation
pub fn is_enumeration_punctuation(code: u32) -> bool {
    matches!(
        code,
        0x3001  // IDEOGRAPHIC COMMA (、)
        | 0xFF0C // FULLWIDTH COMMA (，)
        | 0xFF1B // FULLWIDTH SEMICOLON (；)
        | 0xFF1A // FULLWIDTH COLON (：)
    )
}

/// Check if a character is bracket/parenthesis punctuation.
///
/// These paired punctuation marks typically enclose content and create
/// boundaries at their opening and closing positions.
///
/// # Punctuation Characters
///
/// - U+3008-U+3011: Various angle and corner brackets
/// - U+3014-U+3015: Tortoise shell brackets
/// - U+FF08-U+FF09: Fullwidth parentheses
/// - U+FF3B-U+FF3D: Fullwidth square brackets
/// - U+FF5B-U+FF5D: Fullwidth curly brackets
///
/// # Arguments
///
/// * `code` - Unicode code point to check
///
/// # Returns
///
/// `true` if the character is bracket punctuation
pub fn is_bracket_punctuation(code: u32) -> bool {
    matches!(
        code,
        0x3008..=0x3011  // Angle and corner brackets
        | 0x3014..=0x3015 // Tortoise shell brackets
        | 0xFF08..=0xFF09 // Fullwidth parentheses (（）)
        | 0xFF3B..=0xFF3D // Fullwidth square brackets (［］)
        | 0xFF5B..=0xFF5D // Fullwidth curly brackets (｛｝)
    )
}

/// Check if a character is other CJK punctuation.
///
/// This includes miscellaneous CJK punctuation that may create boundaries
/// depending on context.
///
/// # Punctuation Characters
///
/// - U+3000: IDEOGRAPHIC SPACE
/// - U+3003: DITTO MARK
/// - U+30FB: KATAKANA MIDDLE DOT
/// - U+FF0E: FULLWIDTH FULL STOP (．)
/// - U+FF5E: FULLWIDTH TILDE (～)
///
/// # Arguments
///
/// * `code` - Unicode code point to check
///
/// # Returns
///
/// `true` if the character is other CJK punctuation
pub fn is_other_cjk_punctuation(code: u32) -> bool {
    matches!(
        code,
        0x3000  // IDEOGRAPHIC SPACE
        | 0x3003 // DITTO MARK
        | 0x30FB // KATAKANA MIDDLE DOT
        | 0xFF0E // FULLWIDTH FULL STOP (．)
        | 0xFF0D // FULLWIDTH HYPHEN-MINUS
        | 0xFF5E // FULLWIDTH TILDE (～)
    )
}

/// Boundary score for punctuation in CJK text.
pub fn get_base_punctuation_score(code: u32) -> f32 {
    if is_sentence_ending_punctuation(code) {
        1.0 // Definite boundary
    } else if is_enumeration_punctuation(code) {
        0.9 // Strong boundary signal
    } else if is_bracket_punctuation(code) {
        0.8 // Paired boundary
    } else if is_other_cjk_punctuation(code) {
        0.7 // Context-dependent
    } else {
        0.0 // Not CJK punctuation
    }
}
