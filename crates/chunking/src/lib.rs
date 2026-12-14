//! Character-budgeted spans of rendered text. Each chunk can be located in the original document.
use doctwill_core::{Document, Error, Result, Source};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Chunk<'a> {
    pub index: usize,
    pub block_index: usize,
    pub start: usize,
    pub end: usize,
    pub text: &'a str,
    pub source: &'a Source,
    pub heading: Option<&'a str>,
}

pub fn chunks(doc: &Document, max_chars: usize) -> Result<Vec<Chunk<'_>>> {
    if max_chars == 0 {
        return Err(Error::Option("max_chars must be positive".into()));
    }
    let mut heading = None;
    let mut chunks = Vec::new();
    for (block_index, block) in doc.blocks.iter().enumerate() {
        let mut text = doc
            .block_text(block)
            .ok_or_else(|| Error::Invalid("invalid block offsets".into()))?;
        if block.level.is_some() {
            heading = Some(text);
        }
        let mut start = block.start;
        while !text.is_empty() {
            let boundary = text
                .char_indices()
                .nth(max_chars)
                .map_or(text.len(), |(index, _)| index);
            let (part, rest) = text.split_at(boundary);
            chunks.push(Chunk {
                index: chunks.len(),
                block_index,
                start,
                end: start + boundary,
                text: part,
                source: &block.source,
                heading,
            });
            start += boundary;
            text = rest;
        }
    }
    Ok(chunks)
}
