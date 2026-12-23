// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Text processing and analysis module.
//!
//! This module provides tools for working with extracted text from PDF documents,
//! including word boundary detection per ISO 32000-1:2008 specification.

pub mod bidi;
pub mod cjk_punctuation;
pub mod complex_script_detector;
pub mod emphasis;

pub mod hyphenation;
pub mod ideographs;

pub mod kangxi;
pub mod ligature_processor;
pub mod rtl_columns;
pub mod rtl_detector;
pub mod rtl_line;
pub mod script_detector;
pub mod word_boundary;

pub use hyphenation::HyphenationHandler;

/// Marks that steer a line break, a join or the direction of a line, and show
/// nothing themselves.
pub(crate) fn is_unseen_mark(c: char) -> bool {
    matches!(
        c,
        '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}'
            | '\u{feff}'
    )
}

pub use word_boundary::{BoundaryContext, CharacterInfo, DocumentScript, WordBoundaryDetector};
