// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Text and content extraction from PDF documents.
//!
//! Provides high-performance extraction of text, images, paths, and layout analysis.

pub mod ccitt_bilevel;
mod cells;
pub mod forms;
pub mod gap_statistics;
pub mod geometric_spacing;

pub mod images;

pub(crate) mod loose_accents;
pub mod paths;
pub mod pattern_detector;
mod placed;
pub mod raised;
pub(crate) mod scopes;

#[cfg(test)]
mod form_fonts;
pub mod text;
mod unnamed;
pub mod warnings;

pub use gap_statistics::{
    analyze_document_gaps, calculate_statistics, determine_adaptive_threshold, extract_gaps,
    AdaptiveThresholdConfig, AdaptiveThresholdResult, GapStatistics,
};
pub use geometric_spacing::{should_insert_space, SpaceInsertion, SpacingConfig};

pub use images::{
    expand_inline_image_dict, extract_image_from_xobject, ColorSpace, ImageData, PdfImage,
    PixelFormat,
};

pub use paths::{FillRule, PathExtractor};
pub use pattern_detector::{PatternDetector, PatternPreservationConfig};

pub use text::{SpanMergingConfig, TextExtractionConfig, TextExtractor};
pub use warnings::{Warning, WarningCategory, WarningSink};
