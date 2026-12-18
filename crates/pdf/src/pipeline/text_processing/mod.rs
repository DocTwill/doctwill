// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Text processing utilities for the extraction pipeline.
//!
//! This module provides various text post-processing operations that improve
//! extraction quality by normalizing whitespace, detecting citations, and
//! enhancing encoding fallback chains.

pub mod whitespace;

pub use whitespace::WhitespaceNormalizer;
