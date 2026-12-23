//! PDF content stream parsing and execution.
//!
//! This module handles parsing and processing of PDF content streams,
//! which contain sequences of operators that define page appearance.
//!
//! Phase 4

pub mod graphics_state;
mod inline_image;
pub mod operators;
mod packed_length;
pub mod parser;

pub use crate::lexer::name_text;
pub use graphics_state::{GraphicsState, GraphicsStateStack, Matrix, Saved};
pub use inline_image::{inline_data, InlineData, InlinePictures};
pub use operators::{Operator, TextElement};
pub use parser::parse_and_execute_text_only;
pub use parser::parse_content_stream;
pub use parser::parse_content_stream_images_only;
pub use parser::parse_content_stream_paths_only;
#[allow(deprecated)]
pub use parser::parse_content_stream_text_only;
