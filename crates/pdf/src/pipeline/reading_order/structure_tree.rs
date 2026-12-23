// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Structure tree reading order strategy.
//!
//! Uses PDF Tagged structure tree (ISO 32000-1:2008 Section 14.7) to determine
//! the correct reading order for text spans based on their MCID values.

use crate::error::Result;
use crate::layout::TextSpan;
use crate::pipeline::{OrderedTextSpan, ReadingOrderInfo};
use crate::structure::McidScope;
use std::collections::HashSet;

use super::{ArticleThreadStrategy, ReadingOrderContext, ReadingOrderStrategy, XYCutStrategy};

/// A marked-content id together with the content stream that defines it.
///
/// ISO 32000-1:2008 §14.7.4.2 makes an `/MCID` unique only "within its content
/// stream", so the id alone does not identify a piece of marked content: a
/// page and a Form XObject may each number theirs from 0.
pub(crate) type McidKey = (McidScope, u32);

/// The scope-qualified key for `span`, defaulting to the page's own scope when
/// the span carries none — the convention the rest of the crate uses.
fn span_mcid_key(span: &TextSpan, mcid: u32, page: u32) -> McidKey {
    (
        span.mcid_scope.clone().unwrap_or(McidScope::Page(page)),
        mcid,
    )
}

/// Structure tree-based reading order strategy.
///
/// This is the PDF-spec-compliant approach for Tagged PDFs (ISO 32000-1:2008
/// Section 14.7). It uses the structure tree's pre-order traversal to determine
/// the logical reading order of marked content.
///
/// For spans without MCIDs or when no structure tree is available, it falls
/// back to the XYCutStrategy (recursive spatial partitioning).
pub struct StructureTreeStrategy {
    /// Fallback for spans without MCIDs and for MCID orderings that
    /// fail the column-respecting sanity check.
    fallback: XYCutStrategy,
}

impl StructureTreeStrategy {
    /// Construct a new strategy with a default XY-cut fallback.
    pub fn new() -> Self {
        Self {
            fallback: XYCutStrategy::new(),
        }
    }

    /// Order spans when the structure tree cannot be trusted for this page.
    ///
    /// Prefers article-thread order (`/Threads`, §12.4.3) when the canonical
    /// helper supplied bead rectangles for the page; otherwise uses the
    /// geometric XY-cut fallback. With no bead rects this is exactly the prior
    /// behaviour (fails closed).
    fn fallback_order(
        &self,
        spans: Vec<TextSpan>,
        context: &ReadingOrderContext,
    ) -> Result<Vec<OrderedTextSpan>> {
        if context.bead_rects.as_ref().is_some_and(|b| !b.is_empty()) {
            return ArticleThreadStrategy::new().apply(spans, context);
        }
        self.fallback.apply(spans, context)
    }

    /// Order spans that lack structure tree info, with Fallback source.
    fn untagged_order(
        &self,
        spans: Vec<TextSpan>,
        context: &ReadingOrderContext,
    ) -> Result<Vec<OrderedTextSpan>> {
        if spans.is_empty() {
            return Ok(Vec::new());
        }
        let mut ordered = self.fallback.apply(spans, context)?;
        for run in &mut ordered {
            run.order_info = ReadingOrderInfo::fallback();
            run.group_id.get_or_insert(0);
        }
        Ok(ordered)
    }
}

/// Modified by DocTwill: take the untagged spans above the whole tagged text
/// out of `untagged`. A letterhead, or the title that a program for slides
/// calls a header, has no place in the structure tree, but the page begins
/// with it. Only lines set apart from the untagged ones below them, by more
/// than their height, are taken: a box at the side can begin higher than the
/// text and go on beside it.
fn above(tagged: &[(TextSpan, usize)], untagged: &mut Vec<TextSpan>) -> Vec<TextSpan> {
    let shown = |s: &TextSpan| s.rotation_degrees == 0.0 && !s.text.trim().is_empty();
    let edges = |s: &TextSpan| (s.bbox.y + s.bbox.height, s.bbox.y);
    let spans = tagged.iter().map(|(s, _)| s).filter(|s| shown(s));
    let Some(text) = spans.map(|s| edges(s).0).reduce(f32::max) else {
        return Vec::new();
    };
    let mut lines: Vec<(f32, f32)> = untagged.iter().filter(|s| shown(s)).map(edges).collect();
    lines.sort_by(|a, b| crate::utils::safe_float_cmp(b.0, a.0));
    let (mut lowest, mut limit) = (f32::INFINITY, f32::INFINITY);
    for (i, &(top, bottom)) in lines.iter().enumerate() {
        if bottom < text {
            break;
        }
        lowest = lowest.min(bottom);
        let next = lines.get(i + 1).map_or(f32::NEG_INFINITY, |line| line.0);
        if lowest - next > top - bottom {
            limit = lowest;
        }
    }
    let (head, rest) = std::mem::take(untagged)
        .into_iter()
        .partition(|s| shown(s) && s.bbox.y >= limit);
    *untagged = rest;
    head
}

/// Detect whether applying `mcid_order` to `spans` would produce a
/// horizontal zigzag pattern — a reliable signal that MCIDs were
/// assigned in content-stream order rather than visual reading order
/// on a multi-column page.
///
/// Heuristic:
/// 1. Project span X-centers onto a 1-D histogram to detect 2+ columns
///    (requires a gap wider than the column width estimate).
/// 2. Walk the MCID-ordered sequence of spans and count how many times
///    it crosses between different column clusters.
/// 3. If crossings exceed `2 * (num_columns - 1)` the order is zigzagging
///    (a column-respecting order crosses columns only at bottom-of-one /
///    top-of-next transitions).
///
/// `left_out` names content that does not count.
fn mcid_order_zigzags_columns(
    spans: &[TextSpan],
    mcid_order: &[McidKey],
    left_out: &HashSet<McidKey>,
    page: u32,
) -> bool {
    // Build ordered list of (span_index, x_center) in MCID order
    let mcid_to_idx: crate::QuickMap<McidKey, usize> = spans
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.mcid.map(|m| (span_mcid_key(s, m, page), i)))
        .collect();
    let ordered_x: Vec<f32> = mcid_order
        .iter()
        // Modified by DocTwill: a field stands beside its label by nature.
        .filter(|k| !left_out.contains(k) && k.1 < crate::extractors::forms::FIELD_CONTENT)
        .filter_map(|k| mcid_to_idx.get(k))
        .map(|&i| spans[i].bbox.x + spans[i].bbox.width * 0.5)
        .collect();
    if ordered_x.len() < 10 {
        return false;
    }

    // 1-D k-means-lite: detect if there are 2+ clusters of X positions
    // separated by a meaningful gap.
    let mut xs_sorted: Vec<f32> = ordered_x.clone();
    xs_sorted.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
    let x_min = xs_sorted[0];
    let x_max = xs_sorted[xs_sorted.len() - 1];
    let x_extent = x_max - x_min;
    if x_extent < 50.0 {
        return false; // single column
    }

    // Find the largest gap in sorted X positions
    let mut largest_gap = 0.0_f32;
    let mut largest_gap_at = x_min;
    for w in xs_sorted.windows(2) {
        let gap = w[1] - w[0];
        if gap > largest_gap {
            largest_gap = gap;
            largest_gap_at = (w[0] + w[1]) * 0.5;
        }
    }
    // The gap must be a substantial fraction of the page width to be
    // considered a column gutter (not just inter-word whitespace).
    if largest_gap < x_extent * 0.1 || largest_gap < 30.0 {
        return false;
    }

    // Classify each span as left-column (0) or right-column (1).
    let columns: Vec<u8> = ordered_x
        .iter()
        .map(|&x| if x < largest_gap_at { 0 } else { 1 })
        .collect();

    // Count transitions between columns in the MCID-ordered sequence.
    let crossings = columns.windows(2).filter(|w| w[0] != w[1]).count();
    // For proper column reading order: left-column finished, then a
    // SINGLE crossing to right-column. More than 3 crossings means
    // the order is interleaving columns rather than respecting them.
    crossings > 3
}

/// Order the runs of a paragraph that is one marked-content sequence.
///
/// Its text is shown in the order in which it reads (ISO 32000-1:2008,
/// 14.8.2.3.1). A page that was taken for one with columns hands it over column
/// by column, and each line of the paragraph is cut where a wide blank stood in
/// all of them. The drawing order goes back up the page less often then. Where
/// it does not, each line keeps the order it has. So does content with wider
/// gaps in its lines, such as a table in a single sequence.
fn in_drawing_order(runs: &mut [(TextSpan, usize)]) {
    let em = |span: &TextSpan| span.font_size.max(1.0);
    let climbs = |order: &[usize]| {
        let pairs = order
            .windows(2)
            .map(|pair| (&runs[pair[0]].0, &runs[pair[1]].0));
        pairs
            .filter(|(a, b)| b.bbox.y - a.bbox.y > 0.5 * em(a))
            .count()
    };
    let mut order: Vec<usize> = (0..runs.len()).collect();
    let given = climbs(&order);
    if given == 0 {
        return;
    }
    order.sort_by_key(|&i| runs[i].0.sequence);
    let flows = order.windows(2).all(|pair| {
        let (a, b) = (&runs[pair[0]].0, &runs[pair[1]].0);
        (a.bbox.y - b.bbox.y).abs() > 0.5 * em(a)
            || b.bbox.x - (a.bbox.x + a.bbox.width) < 2.0 * em(a)
    });
    if flows && climbs(&order) < given {
        runs.sort_by_key(|(span, _)| span.sequence);
    }
}

/// Modified by DocTwill: whether a page is drawn row by row, as a table or a list of contents is, and not column by
/// column. Then most of the texts that stand far apart on a line are drawn one directly after the other.
pub(crate) fn drawn_row_by_row(spans: &[TextSpan]) -> bool {
    let em = |span: &TextSpan| span.font_size.max(1.0);
    let shown = |s: &&TextSpan| s.rotation_degrees == 0.0 && !s.text.trim().is_empty();
    let mut drawn: Vec<&TextSpan> = spans.iter().filter(shown).collect();
    drawn.sort_by_key(|span| span.sequence);
    let mut lines: Vec<(usize, &TextSpan)> = drawn.into_iter().enumerate().collect();
    lines.sort_by(|a, b| crate::utils::safe_float_cmp(b.1.bbox.y, a.1.bbox.y));
    let (mut together, mut apart) = (0usize, 0usize);
    for line in lines.chunk_by_mut(|a, b| a.1.bbox.y - b.1.bbox.y < 0.3 * em(a.1)) {
        line.sort_by(|a, b| crate::utils::safe_float_cmp(a.1.bbox.x, b.1.bbox.x));
        for pair in line.windows(2) {
            let ((i, a), (j, b)) = (pair[0], pair[1]);
            if b.bbox.x - a.bbox.right() > 2.0 * em(a).max(em(b)) {
                if j == i + 1 {
                    together += 1;
                } else {
                    apart += 1;
                }
            }
        }
    }
    together > apart
}

/// Modified by DocTwill: whether the eye goes much less far over a page from row to row than in the order of its layout,
/// from the end of each text to the start of the next one. Columns are nearer one by one. A layout that cuts the rows
/// where syllables stand far apart goes further. The spans are `ordered` if they stand as the layout reads them.
pub(crate) fn rows_are_nearer(
    spans: &[TextSpan],
    ordered: bool,
    context: &ReadingOrderContext,
) -> bool {
    let way = |order: &[TextSpan]| -> f64 {
        let steps = order.windows(2).map(|pair| {
            let (a, b) = (&pair[0].bbox, &pair[1].bbox);
            f64::from((b.x - a.right()).hypot(b.y - a.y))
        });
        steps.sum()
    };
    let mut rows: Vec<TextSpan> = spans.iter().filter(is_shown).cloned().collect();
    let layout = if ordered {
        way(&rows)
    } else {
        let Ok(order) = XYCutStrategy::new().apply(rows.clone(), context) else {
            return false;
        };
        way(&order.into_iter().map(|run| run.span).collect::<Vec<_>>())
    };
    rows.sort_by(|a, b| crate::utils::safe_float_cmp(b.bbox.y, a.bbox.y));
    for row in rows.chunk_by_mut(|a, b| a.bbox.y - b.bbox.y < 0.3 * a.font_size.max(1.0)) {
        row.sort_by(|a, b| crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x));
    }
    way(&rows) < 0.8 * layout
}

/// Modified by DocTwill: whether an order of marks goes back up in the columns of a page: two thirds of the letters or
/// more would be read after a text that stands below them. Tags of a chart or a newspaper that jump less than that tell
/// more than the layout.
pub(crate) fn goes_back_up(spans: &[TextSpan], marks: &[McidKey], page: u32) -> bool {
    /// Upright strips of the page. A text lies in all the strips that it touches.
    const STRIPS: usize = 64;
    let places: std::collections::HashMap<&McidKey, usize> =
        marks.iter().enumerate().map(|(i, key)| (key, i)).collect();
    let mut order: Vec<(usize, &TextSpan)> = spans
        .iter()
        .filter(is_shown)
        .filter_map(|s| Some((*places.get(&span_mcid_key(s, s.mcid?, page))?, s)))
        .collect();
    // What one mark holds is read from the top to the bottom.
    order.sort_by(|a, b| {
        let down = crate::utils::safe_float_cmp(b.1.bbox.y, a.1.bbox.y);
        a.0.cmp(&b.0).then(down)
    });
    let left = order.iter().map(|(_, s)| s.bbox.x).fold(f32::MAX, f32::min);
    let ends = order.iter().map(|(_, s)| s.bbox.right());
    let right = ends.fold(f32::MIN, f32::max);
    let strip = |x: f32| {
        let part = (x - left) / (right - left).max(1.0);
        ((part * STRIPS as f32) as usize).min(STRIPS - 1)
    };
    let mut lowest = [f32::MAX; STRIPS];
    let (mut late, mut all) = (0usize, 0usize);
    for (_, span) in order {
        let from = strip(span.bbox.x);
        let strips = &mut lowest[from..=strip(span.bbox.right()).max(from)];
        let above = span.bbox.y - span.font_size.max(1.0);
        let below = strips.iter().filter(|y| **y < above).count();
        let letters = span.text.chars().filter(|c| !c.is_whitespace()).count();
        all += letters;
        late += if 2 * below > strips.len() { letters } else { 0 };
        for y in strips {
            *y = y.min(span.bbox.y);
        }
    }
    all > 0 && 3 * late >= 2 * all
}

fn is_shown(span: &&TextSpan) -> bool {
    span.rotation_degrees == 0.0 && !span.text.trim().is_empty()
}

impl Default for StructureTreeStrategy {
    fn default() -> Self {
        Self::new()
    }
}

impl ReadingOrderStrategy for StructureTreeStrategy {
    fn apply(
        &self,
        spans: Vec<TextSpan>,
        context: &ReadingOrderContext,
    ) -> Result<Vec<OrderedTextSpan>> {
        // If structure tree has suspect content, fall back to geometric ordering
        // Per ISO 32000-1:2008 Section 14.7.1, suspects=true means the structure
        // tree may contain errors or unreliable content.
        if context.suspects {
            log::debug!("Structure tree marked as suspect, falling back to geometric ordering");
            return self.fallback_order(spans, context);
        }

        // If no structure tree or MCID order, fall back (article threads first,
        // then geometric) — see `fallback_order`.
        let mcid_order = match &context.mcid_order {
            Some(order) if !order.is_empty() => order,
            _ => return self.fallback_order(spans, context),
        };

        // Trust-check: if the MCID ordering would zigzag horizontally
        // across a clear two-column layout, the structure tree is
        // untrustworthy for reading order (common in PDFs where the
        // authoring tool assigned MCIDs in content-stream order without
        // respecting column visual order). Fall back to geometric.
        //
        // The cells of a table row and the label of a list item stand beside
        // what follows them by nature, so the order has to zigzag without them
        // too: every table with a wide gap between two columns would make the
        // tags of its page look wrong.
        let zigzags = |left_out: &HashSet<McidKey>| {
            mcid_order_zigzags_columns(&spans, mcid_order, left_out, context.page_number)
        };
        if zigzags(&HashSet::new())
            && (context.goes_across.is_empty() || zigzags(&context.goes_across))
        {
            log::debug!("MCID order zigzags across columns, falling back to geometric ordering");
            return self.fallback_order(spans, context);
        }

        // Create (scope, MCID) -> reading order mapping.
        //
        // The key carries the scope because ISO 32000-1:2008 §14.7.4.2 makes
        // an /MCID unique only "within its content stream": a page and a Form
        // XObject may each number theirs from 0. Keyed on the bare id, a
        // form's MCID 0 collided with the page's and the form's text was
        // ordered into the page's structural slot.
        let mcid_to_order: crate::QuickMap<McidKey, usize> = mcid_order
            .iter()
            .enumerate()
            .map(|(order, key)| (key.clone(), order))
            .collect();

        // The spans' own keys, collected before the loop below consumes them.
        let span_keys: Vec<McidKey> = spans
            .iter()
            .filter_map(|s| s.mcid.map(|m| span_mcid_key(s, m, context.page_number)))
            .collect();

        // A span and the reference that names it can disagree about scope
        // without colliding. §14.7.4.3 lets a marked-content reference name its
        // stream with /Stm; a structure element whose kid is a bare integer
        // carries none and so resolves against the page's own stream — while a
        // producer that draws part of the page through a Form XObject numbers
        // one continuous id space across both. Every such run then failed to
        // find its slot and was demoted to "untagged", which appends it after
        // the whole tagged page: a callout label printed between two paragraphs
        // came out at the end. Match across scopes, but only where the bare id
        // is numbered once on each side — see `unambiguous_mcid_scopes`.
        let drawn_once = crate::structure::unambiguous_mcid_scopes(span_keys.iter());
        let referenced_once = crate::structure::unambiguous_mcid_scopes(mcid_to_order.keys());

        // Separate spans with and without MCIDs
        let mut with_mcid: Vec<(TextSpan, usize)> = Vec::new();
        let mut without_mcid: Vec<TextSpan> = Vec::new();

        for span in spans {
            if let Some(mcid) = span.mcid {
                let key = span_mcid_key(&span, mcid, context.page_number);
                let slot = if drawn_once.contains_key(&mcid) {
                    crate::structure::resolve_mcid_key(&mcid_to_order, &referenced_once, &key)
                        .and_then(|k| mcid_to_order.get(&k).copied())
                } else {
                    mcid_to_order.get(&key).copied()
                };
                if let Some(order) = slot {
                    with_mcid.push((span, order));
                } else {
                    // MCID not in structure tree - treat as untagged
                    without_mcid.push(span);
                }
            } else {
                without_mcid.push(span);
            }
        }

        // Sort spans by their structure tree order
        with_mcid.sort_by_key(|(_, order)| *order);
        with_mcid
            .chunk_by_mut(|a, b| a.1 == b.1)
            .for_each(in_drawing_order);

        // Modified by DocTwill. Build result: the untagged spans above the tagged
        // text, the tagged spans (in structure order), the other untagged spans.
        // The tagged ones are a group of their own, so that a paragraph ends
        // where it meets text that has no tag.
        let head = above(&with_mcid, &mut without_mcid);
        let mut result = self.untagged_order(head, context)?;
        result.extend(with_mcid.into_iter().map(|(span, _)| {
            OrderedTextSpan::with_info(span, 0, ReadingOrderInfo::structure_tree())
                .with_group(usize::MAX)
        }));
        result.extend(self.untagged_order(without_mcid, context)?);
        for (order, run) in result.iter_mut().enumerate() {
            run.reading_order = order;
        }

        Ok(result)
    }

    fn name(&self) -> &'static str {
        "StructureTreeStrategy"
    }
}
