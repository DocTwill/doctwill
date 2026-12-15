//! Character-budgeted spans of rendered text. Each chunk can be located in the original document.
use doctwill_core::{Document, Error, Result, Source};
use serde::Serialize;
mod grid;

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

/// A retrieval unit. Its text may repeat the table header, but every source
/// reference points to the unchanged block in the original document.
#[derive(Debug, Serialize)]
pub struct Passage<'a> {
    pub index: usize,
    pub text: String,
    pub document: String,
    pub block_ids: Vec<String>,
    pub sources: Vec<&'a Source>,
    pub headings: Vec<&'a str>,
    #[serde(skip)]
    boundary: usize,
}

fn same_area(a: &Source, b: &Source) -> bool {
    match (a, b) {
        (
            Source::Cad {
                insert: Some(i),
                layout: a,
                layer: x,
                ..
            },
            Source::Cad {
                insert: Some(j),
                layout: b,
                layer: y,
                ..
            },
        ) => i == j && a == b && x == y,
        (Source::Sheet { sheet: x, .. }, Source::Sheet { sheet: y, .. }) => x == y,
        (Source::Lines { .. }, Source::Lines { .. })
        | (Source::Element { .. }, Source::Element { .. })
        | (Source::Row { .. }, Source::Row { .. }) => true,
        _ => a == b,
    }
}

pub fn passages(
    doc: &Document,
    max_chars: usize,
    context_chars: usize,
    window: usize,
) -> Result<Vec<Passage<'_>>> {
    if max_chars == 0 || context_chars < max_chars {
        return Err(Error::Option(
            "expected 0 < max_chars <= context_chars".into(),
        ));
    }
    let mut result: Vec<Passage> = Vec::new();
    let mut headings: Vec<(u8, &str)> = vec![];
    let mut boundary = 0usize;
    let mut table_idx = 0;
    let mut used = 0;
    let mut header = String::new();
    let mut grid = grid::Rows::default();
    for (i, block) in doc.blocks.iter().enumerate() {
        let text = doc
            .block_text(block)
            .ok_or_else(|| Error::Invalid("invalid block offsets".into()))?;
        let table = doc.tables.get(table_idx);
        let in_table = table.is_some_and(|t| i >= t.start_block && i < t.end_block);
        if i > 0 && !same_area(&doc.blocks[i - 1].source, &block.source) {
            boundary += 1;
            headings.clear();
        }
        if let Some(level) = block.level {
            boundary += 1;
            while headings.last().is_some_and(|(n, _)| *n >= level) {
                headings.pop();
            }
            headings.push((level, text.trim_start_matches('#').trim()));
        }
        if in_table
            && let Some(t) = table
            && t.start_block == i
        {
            boundary += 1;
            grid = grid::Rows::default();
            header = t
                .headers
                .iter()
                .map(|s| s.replace(['\n', '\r'], " "))
                .collect::<Vec<_>>()
                .join(" | ");
            if header.chars().count() + 2 > max_chars / 2 {
                header.clear();
            }
        }
        let mut text = text;
        let rendered;
        let cad;
        if in_table
            && let Some(t) = table
            && !t.merges.is_empty()
        {
            rendered = grid.render(text, i - t.start_block + 1, max_chars)?;
            if let Some(ref body) = rendered {
                text = body;
                header.clear();
            }
        } else if let Source::Cad {
            layout,
            layer,
            block,
            ..
        } = &block.source
        {
            let prefix = match block {
                Some(b) => format!("{layout} / {layer} / {b}"),
                None => format!("{layout} / {layer}"),
            };
            if prefix.chars().count() < max_chars / 2 {
                cad = format!("{prefix}: {text}");
                text = &cad;
            }
        }
        let id = format!("{}:b{}", doc.metadata.sha256, i + 1);
        while !text.is_empty() {
            let width = text.chars().take(max_chars.saturating_add(1)).count();
            if let Some(prev) = result.last_mut()
                && prev.boundary == boundary
                && width < max_chars.saturating_sub(used)
            {
                prev.text.push('\n');
                prev.text.push_str(text);
                prev.block_ids.push(id.clone());
                prev.sources.push(&block.source);
                used += width + 1;
                break;
            }
            let prefix =
                if in_table && !header.is_empty() && block.kind == doctwill_core::Kind::TableRow {
                    format!("{header}\n")
                } else {
                    String::new()
                };
            let remaining = max_chars - prefix.chars().count();
            let mut cut = text
                .char_indices()
                .nth(remaining)
                .map_or(text.len(), |(at, _)| at);
            if cut < text.len()
                && let Some(pos) = text[..cut].rfind([' ', '\n'])
                && pos > cut / 2
            {
                cut = pos + 1;
            }
            if cut < text.len()
                && in_table
                && let Some(bound) = text[..cut].rfind(" | ")
                && bound >= cut / 3
            {
                cut = bound + 3;
            }
            let (part, rest) = text.split_at(cut);
            let body = prefix + part;
            used = body.chars().count();
            result.push(Passage {
                index: result.len(),
                text: body,
                document: String::new(),
                block_ids: vec![id.clone()],
                sources: vec![&block.source],
                headings: headings.iter().map(|h| h.1).collect(),
                boundary,
            });
            text = rest;
        }
        if in_table && table.is_some_and(|t| i + 1 == t.end_block) {
            table_idx += 1;
            header.clear();
            boundary += 1;
        }
    }
    let sizes: Vec<_> = result.iter().map(|r| r.text.chars().count()).collect();
    for i in 0..result.len() {
        let (mut left, mut right) = (i, i);
        let mut spare = context_chars - sizes[i];
        for _ in 0..window {
            let before = (left, right);
            if left > 0
                && result[left - 1].boundary == result[i].boundary
                && sizes[left - 1] < spare
            {
                left -= 1;
                spare -= sizes[left] + 1;
            }
            if right + 1 < result.len()
                && result[right + 1].boundary == result[i].boundary
                && sizes[right + 1] < spare
            {
                right += 1;
                spare -= sizes[right] + 1;
            }
            if before == (left, right) {
                break;
            }
        }
        result[i].document = result[left..=right]
            .iter()
            .map(|v| v.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
    }
    Ok(result)
}
