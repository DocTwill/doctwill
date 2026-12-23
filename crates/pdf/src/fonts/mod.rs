// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Font handling and encoding.
//!
//! This module provides font dictionary parsing, encoding handling,
//! and ToUnicode CMap parsing for accurate text extraction.
mod adobe_glyph_list;
mod blank;
mod box_glyphs;
mod cff_glyph;

pub mod cff_ascii;
pub mod cff_encoding;
pub mod character_mapper;
mod cid_encoding;
/// CID to Unicode mappings for predefined Adobe CJK character collections.
pub mod cid_mappings;
pub mod cmap;

pub mod font_dict; // Private module - only used internally by font_dict

mod character_order;
mod cyrillic_run;
mod far_glyphs;
mod figure_proof;
/// Process-level cross-document font cache for batch processing.
pub mod global_cache;
mod glyph_forms;
mod glyph_likeness;
mod glyph_order;
pub(crate) mod ink;
pub(crate) mod known_texts;
mod letter_codes;
mod letter_pictures;
mod letter_size;
mod listed_orders;
pub(crate) mod lost_font;
pub(crate) mod old_codes;
mod outline_edges;
mod page_font;
/// Adobe predefined CIDFont base-name registry for substitution when the PDF
/// references one of the Adobe-Japan1 / Adobe-GB1 / Adobe-CNS1 / Adobe-Korea1
/// faces (Ryumin-Light, GothicBBB-Medium, STSong-Light, …) without embedding
/// glyph outlines. ISO 32000-2 §9.7.5.2 mandates support for these collections.
pub mod predefined_cidfont;
mod program_names;
pub mod provenance;
mod shown_glyphs;
mod strokes;
pub mod symbol_fonts;
mod tex;
pub(crate) mod torn_text;
/// TrueType font CMap parsing for glyph-to-character mapping.
pub mod truetype_cmap;

/// Type 1 font encoding parser for extracting built-in encoding from FontFile data.
pub mod type1_encoding;
/// The one glyph decoder shared by extraction and rendering.
pub(crate) mod unicode_decode;
pub(crate) mod weight;

pub use cmap::{parse_tounicode_cmap, CMap, LazyCMap};

pub(crate) use outline_edges::Allowance;

pub use font_dict::{CIDSystemInfo, CIDToGIDMap, Encoding, FontInfo, VerticalMetrics};
pub(crate) use page_font::{listed, of_state};
pub use page_font::{FontList, FontSet, PageFont};

pub use provenance::MappingProvenance;
pub use truetype_cmap::TrueTypeCMap;
