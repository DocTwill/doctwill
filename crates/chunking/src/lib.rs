//! Character-budgeted spans of rendered text. Each chunk can be located in the original document.
use doctwill_core::{Document, Error, Format, Kind, Result, Source, scripts};
use serde::Serialize;
use std::collections::HashSet;
mod grid;
mod index;
mod sheets;
mod table;
mod titles;
#[doc(hidden)]
#[cfg(feature = "tokens")]
pub mod tokens;
#[doc(hidden)]
pub use index::table_values;
pub use index::{index_rows, index_text, plain_index_rows, plain_index_text};
pub use table::{Piece, Room, Style, pieces as table_pieces, titled_pieces};
pub use titles::{Pair, Titles};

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
    /// What to show and cite: the text of the file, without the escapes that only Markdown needs.
    pub text: String,
    /// What to embed. The heading path and the same passage without its layout marks,
    /// within the same limit.
    pub index_text: String,
    pub document: String,
    pub block_ids: Vec<String>,
    pub sources: Vec<&'a Source>,
    pub headings: Vec<&'a str>,
    #[serde(skip)]
    boundary: usize,
    #[serde(skip)]
    parts: index::Parts,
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
        // A Word header stands where its section begins and a footer where it
        // ends, in the flow of the body, as those of a PDF page stand on its page.
        (
            Source::Element { .. } | Source::Header { .. } | Source::Footer { .. },
            Source::Element { .. } | Source::Header { .. } | Source::Footer { .. },
        )
        | (Source::Lines { .. }, Source::Lines { .. })
        | (Source::Row { .. }, Source::Row { .. }) => true,
        _ => a == b,
    }
}

/// Where a drawing holds a text or a table.
fn place(source: &Source) -> Option<String> {
    let Source::Cad {
        layout,
        layer,
        block,
        ..
    } = source
    else {
        return None;
    };
    Some(match block {
        Some(block) => format!("{layout} / {layer} / {block}"),
        None => format!("{layout} / {layer}"),
    })
}

/// The title of a heading block.
fn heading(doc: &Document, index: usize) -> &str {
    let text = match doc.unescaped.get(&index) {
        Some(text) => text,
        None => doc.block_text(&doc.blocks[index]).unwrap_or_default(),
    };
    text.trim_start_matches('#').trim()
}

/// The end of the last word or line in the second half of `text[..end]`, with the blank or the mark
/// behind it. The mark of a cell is `<br>`, which is not cut in two.
fn word_end(text: &str, end: usize) -> Option<usize> {
    let word = text[..end].rfind([' ', '\n']).map(|at| at + 1);
    let line = text[..text.floor_char_boundary(end + 3)].rfind("<br>");
    let line = line.map(|at| if at + 4 <= end { at + 4 } else { at });
    word.max(line).filter(|at| *at > end / 2 + 1)
}

/// Where to cut a text that has formulas between dollar signs: before the one that would be cut in two.
/// An amount opens none: a blank stands before the next dollar sign, or a digit behind it.
fn before_formula(text: &str, cut: usize) -> usize {
    let mut at = 0;
    while let Some(start) = text[at..cut].find('$').map(|found| at + found) {
        let sign = if text[start..].starts_with("$$") {
            "$$"
        } else {
            "$"
        };
        let inner = &text[start + sign.len()..];
        let length = inner.find(sign).filter(|length| {
            let (formula, rest) = (&inner[..*length], &inner[length + sign.len()..]);
            let edges =
                formula.starts_with(char::is_whitespace) || formula.ends_with(char::is_whitespace);
            sign == "$$"
                || !(edges
                    || formula.contains('\n')
                    || rest.starts_with(|c: char| c.is_ascii_digit()))
        });
        let Some(length) = length else {
            at = start + sign.len();
            if at >= cut {
                break;
            }
            continue;
        };
        at = start + length + 2 * sign.len();
        if at > cut {
            return if start > 0 { start } else { cut };
        }
        if at == cut {
            break;
        }
    }
    cut
}

pub fn passages(
    doc: &Document,
    max_chars: usize,
    context_chars: usize,
    window: usize,
) -> Result<Vec<Passage<'_>>> {
    make_passages(doc, max_chars, context_chars, window, None)
}

/// A single reading does not repeat the CAD location in the text and in its citation.
/// Nor does it need the two additional copies for indexing and wider context.
#[doc(hidden)]
#[cfg(feature = "tokens")]
pub fn for_reading(doc: &Document, max_chars: usize) -> Result<Vec<Passage<'_>>> {
    let counter = std::cell::RefCell::new(tokens::Counter::default());
    make_passages(
        doc,
        max_chars,
        max_chars,
        0,
        Some(&|s| counter.borrow_mut().tokens(s)),
    )
}

fn make_passages<'a>(
    doc: &'a Document,
    max_chars: usize,
    context_chars: usize,
    window: usize,
    measure: Option<&dyn Fn(&str) -> usize>,
) -> Result<Vec<Passage<'a>>> {
    let indexed = measure.is_none();
    if max_chars == 0 || context_chars < max_chars {
        return Err(Error::Option(
            "expected 0 < max_chars <= context_chars".into(),
        ));
    }
    // The lines of a text file are the author's own Markdown. Any other passage is plain text.
    let written = match doc.metadata.format {
        Format::Md | Format::Txt => index::Written::Markdown,
        _ => index::Written::Plain,
    };
    // Whether the text has formulas as LaTeX.
    let latex = doc.metadata.fields.contains_key("math");
    let mut result: Vec<Passage> = Vec::new();
    let mut headings: Vec<(u8, &str)> = vec![];
    let mut boundary = 0usize;
    let mut used = 0;
    let id = |block: usize| format!("{}:b{}", doc.metadata.sha256, block + 1);
    let mut tables = doc
        .tables
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.single_block_grid(doc))
        .peekable();
    let aside = doc.aside();
    let titles = Titles::read(doc);
    // A table can claim its title only when the first piece is made.
    // Keep it separate from earlier prose so the title can then be
    // withdrawn without losing the prose. Leave index boundaries alone.
    let mut starts = HashSet::new();
    if !indexed {
        starts.extend((0..doc.tables.len()).filter_map(|at| titles.of(at).first().copied()));
    }
    let mut below: HashSet<usize> = HashSet::new();
    let mut next = 0;
    // Where the block before stands, of those that a passage shows.
    let mut before: Option<&Source> = None;
    while let Some(block) = doc.blocks.get(next) {
        let i = next;
        next += 1;
        if aside.contains(&i) {
            continue;
        }
        let plain = doc
            .plain_text(i)
            .ok_or_else(|| Error::Invalid("invalid block offsets".into()))?;
        // The sign of a picture that nobody described.
        if block.kind == Kind::Image && plain.is_empty() {
            continue;
        }
        if before.is_some_and(|before| !same_area(before, &block.source)) {
            boundary += 1;
            headings.clear();
        }
        if !indexed && starts.contains(&i) {
            boundary += 1;
        }
        before = Some(&block.source);
        while tables
            .next_if(|(_, t)| t.start_block < i || t.end_block <= t.start_block)
            .is_some()
        {}
        if let Some((at, table)) = tables.next_if(|(_, t)| t.start_block == i) {
            let room = Room {
                size: max_chars,
                measure: measure.unwrap_or(&|text| text.chars().count()),
                bytes: true,
            };
            let style = Style {
                caption: titles.of(at),
                inside: titles.inside(at),
                sheet: titles.sheet(at),
                // Use the same column grouping as the ingestion reader. A
                // wide sparse table otherwise repeats empty columns on every row.
                rule: !indexed,
                lines: !indexed,
                unit: if indexed { 0 } else { 384 },
                ..Style::default()
            };
            let pieces = titled_pieces(doc, at, &room, style)?;
            next = table.end_block;
            before = doc.blocks.get(next - 1).map(|last| &last.source);
            // A table without text divides nothing, and its title stays in the text.
            let Some(first) = pieces.first() else {
                continue;
            };
            // What the first piece shows from above the table needs no passage of its own then, and
            // a title below the table none later.
            let beside = first.blocks.iter().copied();
            let beside: Vec<_> = beside.filter(|block| !(i..next).contains(block)).collect();
            let shown: Vec<_> = beside.iter().map(|&block| id(block)).collect();
            while (result.last())
                .is_some_and(|last| last.block_ids.iter().all(|block| shown.contains(block)))
            {
                result.pop();
            }
            below.extend(beside.into_iter().filter(|&block| block > i));
            boundary += 1;
            let mut area = 0;
            for piece in pieces {
                area = piece.area;
                let mut parts = index::Parts::default();
                parts.push(Some(piece.index), 0..piece.text.len());
                result.push(Passage {
                    index: result.len(),
                    text: piece.text,
                    index_text: String::new(),
                    document: String::new(),
                    block_ids: piece.blocks.iter().map(|&block| id(block)).collect(),
                    sources: (piece.blocks.iter().map(|&b| &doc.blocks[b].source)).collect(),
                    headings: headings.iter().map(|h| h.1).collect(),
                    boundary: boundary + area,
                    parts,
                });
            }
            boundary += area + 1;
            if area > 0 {
                headings.clear();
            }
            continue;
        }
        if below.contains(&i) {
            continue;
        }
        // Native drawing records have a structured body. The short reader
        // turns each into text, so do not cut the record inside a coordinate.
        if !indexed && block.kind == Kind::Record && matches!(block.source, Source::Cad { .. }) {
            result.push(Passage {
                index: result.len(),
                text: plain.into_owned(),
                index_text: String::new(),
                document: String::new(),
                block_ids: vec![id(i)],
                sources: vec![&block.source],
                headings: Vec::new(),
                boundary,
                parts: index::Parts::default(),
            });
            boundary += 1;
            continue;
        }
        if let Some(level) = block.level {
            boundary += 1;
            while headings.last().is_some_and(|(n, _)| *n >= level) {
                headings.pop();
            }
            headings.push((level, heading(doc, i)));
        }
        let mut text = &*plain;
        let placed;
        if indexed
            && let Some(place) = place(&block.source)
            && place.chars().count() < max_chars / 2
        {
            placed = format!("{place}: {text}");
            text = &placed;
        }
        let size = text.len();
        // Prose is read later, together with its neighbours.
        let read = |piece: &str| match block.kind {
            Kind::Table | Kind::TableHeader | Kind::TableRow => Some(index::plain_rows(piece)),
            Kind::Code => Some(piece.into()),
            // A tag in a record is what the file says, but `²` is a raised 2 there as anywhere else.
            Kind::Record => Some(scripts::typed_signs(piece).into()),
            Kind::Heading if piece.len() == size => {
                Some(index::prose(piece.trim_start_matches('#').trim(), written).into())
            }
            _ => None,
        };
        while !text.is_empty() {
            let width = text.chars().take(max_chars.saturating_add(1)).count();
            if let Some(prev) = result.last_mut()
                && prev.boundary == boundary
                && width < max_chars.saturating_sub(used)
            {
                prev.text.push('\n');
                let start = prev.text.len();
                prev.text.push_str(text);
                prev.parts.push(read(text), start..prev.text.len());
                prev.block_ids.push(id(i));
                prev.sources.push(&block.source);
                used += width + 1;
                break;
            }
            let mut cut = text
                .char_indices()
                .nth(max_chars)
                .map_or(text.len(), |(at, _)| at);
            if cut < text.len() {
                cut = word_end(text, cut).unwrap_or(cut);
                if latex {
                    cut = before_formula(text, cut);
                }
            }
            let (part, rest) = text.split_at(cut);
            let mut parts = index::Parts::default();
            parts.push(read(part), 0..part.len());
            used = part.chars().count();
            result.push(Passage {
                index: result.len(),
                text: part.to_owned(),
                index_text: String::new(),
                document: String::new(),
                block_ids: vec![id(i)],
                sources: vec![&block.source],
                headings: headings.iter().map(|h| h.1).collect(),
                boundary,
                parts,
            });
            text = rest;
        }
    }
    if !indexed {
        return Ok(result);
    }
    for p in &mut result {
        let parts = std::mem::take(&mut p.parts);
        p.index_text = parts.finish(&p.text, &p.headings, max_chars, written);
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
