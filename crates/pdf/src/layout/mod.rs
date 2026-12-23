// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Layout analysis algorithms for PDF documents.
//!
//! This module provides algorithms for analyzing document layout:
//! - DBSCAN clustering (characters → words → lines)
//! - Reading order determination
//! - Font clustering and normalization
//! - Bounded text extraction (v0.3.1)

pub mod area_filter;
pub mod clustering;
pub mod font_stats;

pub mod region_classifier;
pub(crate) mod slanted;
pub mod text_block;

// Phase 2: Core architectural components

// Re-export main types
pub use area_filter::{LayoutObjectSpatial, RectFilterMode, SpatialCollectionFiltering};
pub use font_stats::PageFontStats;

pub use region_classifier::{classify_region, RegionClass};
pub(crate) use slanted::STAMP;
pub use slanted::{is_slanted, slanted_lines, turned_lines, TurnedLine};
pub use text_block::{Color, FontWeight, PageText, TextBlock, TextChar, TextLine, TextSpan, Word};

pub use crate::text::ideographs::{begins, had_room, line_runs_on, runs_on};
