//! Read a placed graphic independently of paragraphs and table cells.
//! Preserve each label's position. Order alone cannot tie a legend
//! or a colour to a particular series of values.
use super::{arrange, paint};
use crate::pdf_divided::Divided;
use doctwill_core::{Builder, Error, Kind, Result, Source};
use doctwill_pdf::{geometry::Rect, layout::TextSpan};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

struct Graphic {
    rect: Rect,
    runs: Vec<(String, Rect)>,
}

impl Graphic {
    fn of(spans: &[TextSpan]) -> Option<Self> {
        // The page's line reader already joins fragments on one baseline
        // and scripts with their base. Skip its grid and paragraph inference.
        let mut labels: Vec<(String, Rect)> = if let Some(parts) = paint::pieces(spans) {
            parts
                .iter()
                .filter_map(|p| {
                    let rect = p
                        .bits
                        .iter()
                        .map(|b| b.span.page_bbox())
                        .reduce(|a, b| a.union(&b))?;
                    Some((p.text(), rect))
                })
                .collect()
        } else {
            spans
                .iter()
                .filter(|s| !s.text.trim().is_empty())
                .map(|s| (s.text.trim().to_owned(), s.page_bbox()))
                .collect()
        };
        let rect = labels.iter().map(|l| l.1).reduce(|a, b| a.union(&b))?;
        // Read separate bands, then their columns. The paint order may
        // list all ticks of an axis before the title at the top.
        let units: Vec<_> = labels
            .iter()
            .map(|&(_, rect)| arrange::Unit {
                rect,
                lines: 1,
                chars: 0,
                item: false,
                table: false,
            })
            .collect();
        let runs = arrange::order(&units)
            .into_iter()
            .map(|i| (std::mem::take(&mut labels[i].0), labels[i].1))
            .collect();
        Some(Self { rect, runs })
    }

    fn emit(
        self,
        out: &mut Builder,
        (page, height): (usize, f32),
        boxes: &mut Map<String, Value>,
        figures: &mut Vec<Value>,
    ) -> Result<()> {
        let index = out.doc.blocks.len();
        let mut text = String::new();
        for (value, _) in &self.runs {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(value);
        }
        let start = out.start_block()?;
        out.append(&text)?;
        out.finish_block(start, Kind::Text, Source::Page { page }, None)?;
        boxes.insert(index.to_string(), position(self.rect, height));
        let runs: Vec<_> = self
            .runs
            .into_iter()
            .map(|(value, r)| json!({"text":value,"bbox_pt":position(r,height)}))
            .collect();
        figures.push(json!({"page":page,"block_index":index,"runs":runs}));
        Ok(())
    }
}

fn position(rect: Rect, height: f32) -> Value {
    json!([
        rect.x,
        height - rect.y - rect.height,
        rect.x + rect.width,
        height - rect.y
    ])
}

fn key(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An imported galley may be printed again as ordinary text. Require a
/// complete decoded match with what the page actually emitted, including
/// punctuation and repeated words. A shared tick or title proves nothing.
fn distinct(out: &Builder, first: usize, drawings: &[Vec<TextSpan>]) -> Vec<Graphic> {
    let mut outside = HashSet::new();
    let mut page = String::new();
    for block in &out.doc.blocks[first..] {
        let text = &out.doc.content[block.start..block.end];
        let text = if block.kind == Kind::Heading {
            text.trim_start_matches('#').trim_start()
        } else {
            text
        };
        let text = text
            .strip_prefix("**")
            .and_then(|s| s.strip_suffix("**"))
            .unwrap_or(text);
        let value = key(text);
        if !page.is_empty() {
            page.push(' ');
        }
        page.push_str(&value);
        outside.insert(value);
        outside.extend(text.lines().map(key));
    }
    outside.insert(page);
    drawings
        .iter()
        .filter_map(|spans| Graphic::of(spans))
        .filter(|g| {
            let text = g
                .runs
                .iter()
                .map(|(s, _)| key(s))
                .collect::<Vec<_>>()
                .join(" ");
            !outside.contains(&text)
        })
        .collect()
}

/// Drawings of a page that look for their column. A page with more is a plan
/// or a map, and its labels go by their height alone.
const PLACED: usize = 256;

/// The block before which a drawing stands: the first one below its upper edge
/// in its own column, or the end of the column. A paragraph of the column
/// beside it can begin at any height and says nothing.
fn before(rect: Rect, top: f32, blocks: &[Option<[f32; 3]>]) -> usize {
    let (mut behind, mut below) = (None, None);
    for (i, block) in blocks.iter().enumerate() {
        let Some([left, y, right]) = *block else {
            continue;
        };
        let shared = right.min(rect.x + rect.width) - left.max(rect.x);
        let own = shared > 0.5 * (right - left).min(rect.width);
        if top >= y {
            behind = if own { Some(i + 1) } else { behind };
        } else if own {
            return i;
        } else {
            below = below.or(Some(i));
        }
    }
    behind.or(below).unwrap_or(blocks.len())
}

/// Merge the blocks in one pass. Keep the existing order and byte separators
/// of the body, including table rows, page markers and repaired captions.
pub(super) fn insert(
    out: &mut Builder,
    drawings: &[Vec<TextSpan>],
    first: usize,
    place: (usize, f32),
    boxes: &mut Map<String, Value>,
    figures: &mut Vec<Value>,
    words: &mut Divided,
) -> Result<()> {
    let mut graphics = distinct(out, first, drawings);
    if graphics.is_empty() {
        return Ok(());
    }
    // Charge the drawings while the original blocks are still present.
    // Repositioning a table cannot make room in the block budget.
    if graphics.len() > out.limits.max_blocks.saturating_sub(out.doc.blocks.len()) {
        return Err(Error::Limit("max_blocks", out.limits.max_blocks));
    }
    let height = place.1;
    let top = |g: &Graphic| height - g.rect.y - g.rect.height;
    graphics.sort_by(|a, b| {
        top(a)
            .total_cmp(&top(b))
            .then(a.rect.x.total_cmp(&b.rect.x))
    });
    let blocks = out.doc.blocks.split_off(first);
    let positions: Vec<_> = (first..first + blocks.len())
        .map(|i| boxes.remove(&i.to_string()))
        .collect();
    let places: Vec<_> = (positions.iter())
        .map(|bbox| {
            let at = |i: usize| Some(bbox.as_ref()?[i].as_f64()? as f32);
            Some([at(0)?, at(1)?, at(2)?])
        })
        .collect();
    let (many, mut next) = (graphics.len() > PLACED, 0);
    let mut graphics: Vec<_> = (graphics.into_iter())
        .map(|g| {
            if !many {
                return (before(g.rect, top(&g), &places), g);
            }
            while next < places.len() && places[next].is_none_or(|[_, y, _]| top(&g) >= y) {
                next += 1;
            }
            (next, g)
        })
        .collect();
    graphics.sort_by_key(|&(at, _)| at);
    let mut graphics = graphics.into_iter().peekable();
    if !blocks.is_empty() {
        let base = blocks[0].start;
        let text = out.doc.content.split_off(base);
        let mut indices = Vec::with_capacity(blocks.len());
        let mut end = 0;
        for (i, (mut block, position)) in blocks.into_iter().zip(positions).enumerate() {
            out.append(&text[end..block.start - base])?;
            while let Some((_, g)) = graphics.next_if(|&(at, _)| at <= i) {
                g.emit(out, place, boxes, figures)?;
                out.append("\n\n")?;
            }
            end = block.end - base;
            let body = &text[block.start - base..end];
            let index = out.doc.blocks.len();
            indices.push(index);
            if let Some(bbox) = position {
                boxes.insert(index.to_string(), bbox);
            }
            block.start = out.doc.content.len();
            out.append(body)?;
            block.end = out.doc.content.len();
            out.doc.blocks.push(block);
        }
        out.append(&text[end..])?;
        for table in out
            .doc
            .tables
            .iter_mut()
            .rev()
            .take_while(|t| t.start_block >= first)
        {
            table.start_block = indices[table.start_block - first];
            table.end_block = indices[table.end_block - first - 1] + 1;
        }
        words.reindex(first, &indices);
    }
    for (_, graphic) in graphics {
        if !out.doc.content.is_empty() {
            out.append("\n\n")?;
        }
        graphic.emit(out, place, boxes, figures)?;
    }
    Ok(())
}
