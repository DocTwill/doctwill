// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Text processing and analysis module.
//!
//! This module provides tools for working with extracted text from PDF documents,
//! including word boundary detection per ISO 32000-1:2008 specification.

pub mod bidi;
pub mod cjk_punctuation;
pub mod complex_script_detector;

pub mod hyphenation;

pub mod kangxi;
pub mod ligature_processor;
pub mod rtl_detector;
pub mod rtl_line;
pub mod script_detector;
pub mod word_boundary;

pub use hyphenation::HyphenationHandler;

pub use word_boundary::{BoundaryContext, CharacterInfo, DocumentScript, WordBoundaryDetector};
