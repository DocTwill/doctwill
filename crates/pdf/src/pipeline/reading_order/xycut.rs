// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! XY-Cut recursive spatial partitioning for multi-column text layout.
//!
//! This module implements the XY-Cut algorithm per PDF Spec Section 9.4 for
//! recursive geometric analysis without semantic heuristics. Uses projection
//! profiles to detect column boundaries in complex layouts.
//!
//! Per ISO 32000-1:2008:
//! - Section 9.4: Text Objects and coordinates
//! - Section 14.7: Logical Structure (prefers structure tree when available)
//!
//! # Algorithm Overview
//!
//! 1. Compute horizontal projection (white space density across X)
//! 2. Find valleys (gaps) where density < threshold
//! 3. Split region at widest valley (vertical line)
//! 4. Recursively partition left and right sub-regions
//! 5. Alternate to vertical projection if no horizontal valleys found
//! 6. Base case: Sort spans top-to-bottom, left-to-right
//!
//! # Performance
//!
//! Typical newspaper page: ~100 spans, < 5ms processing time
//! Recursive depth: O(log n) for balanced columns

use super::cut::{self, Cut};
use super::{ReadingOrderContext, ReadingOrderStrategy};
use crate::error::Result;
use crate::geometry::Rect;
use crate::layout::TextSpan;
use crate::pipeline::{OrderedTextSpan, ReadingOrderInfo};
use crate::utils::within;
use doctwill_core::letters::Letter;
use std::collections::{HashMap, HashSet};

/// Maximum density-array length for XY-cut projection profiles.
///
/// A normal PDF page is at most a few thousand points wide/tall. This limit of
/// 100 000 bins is generous (≈ 33× a 3000-point A0 page) while being small
/// enough to never cause an allocation problem. Spans whose bounding-box span
/// exceeds this limit are the result of a degenerate CTM; returning `None` from
/// the projection safely skips the split instead of attempting a multi-terabyte
/// allocation that would abort the process via `handle_alloc_error`.
const MAX_PROJECTION_SIZE: usize = 100_000;

/// Coarse classification of a region for the #534 multi-column-prose
/// fix. Used to gate the tight-gutter cut: tight cuts are only accepted on
/// regions that *positively* identify as prose, so the same XY-cut recursion
/// no longer corrupts table cells (the lesson — see lines 73–101).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RegionKind {
    /// Tall stack of wide lines OR tall stack of half-column lines with
    /// substantial content per line. Safe to apply tight-gutter cuts.
    Prose,
    /// Short cells in a grid (mean characters per line < 8). Tight cuts
    /// here corrupt cell ordering — the canonical google_doc population
    /// table that reverted v0.3.53's two attempts is the prototype.
    Table,
    /// Anything else — too few lines, mixed shapes, decorative regions.
    /// Default to the behaviour (no tight cut).
    Mixed,
}

/// Contiguous run of bold-or-larger-font spans spanning ≥ 2 visual lines
/// that the XY-cut splitter must treat as an atomic block. Built by
/// `find_heading_runs` (v0.3.55 #543) BEFORE recursive partitioning,
/// then substituted into the partition input as a single wide synthetic
/// span so cluster-detection / valley-finding can't drive a vertical
/// cut THROUGH a wrapped heading.
///
/// After partition completes, `expand_blocks` projects the synthetic
/// placeholder back into its constituent original spans, preserving
/// each span's per-glyph metadata for downstream consumers
/// (markdown converter heading-level inference, layout-preserving
/// DOCX export, etc.).
#[derive(Debug, Clone)]
struct HeadingRun {
    /// Indices into the original `&[TextSpan]` slice, in reading order
    /// (top-to-bottom, left-to-right within a line).
    span_indices: Vec<usize>,
    /// Union of the constituent spans' bboxes. Substituted for each
    /// individual bbox during partition so the heading appears as one
    /// wide bbox.
    combined_bbox: Rect,
}

/// The runs of a page with what every level of the division asks of each.
struct Runs<'a> {
    spans: &'a [TextSpan],
    known: Vec<Known>,
}

struct Known {
    /// The line that the run stands on: its lower edge in whole points.
    line: i32,
    /// Its characters without the blanks and the accents that stand behind their letters.
    letters: usize,
    /// Where so many letters end. The box of a run can reach further, over
    /// blanks at its end or with widths that are too large.
    core_right: f32,
}

impl<'a> Runs<'a> {
    fn of(spans: &'a [TextSpan]) -> Self {
        let known = spans.iter().map(|s| {
            let own = |c: &char| !c.is_whitespace() && !cut::over_letter(*c);
            let letters = s.text.chars().filter(own).count();
            // 0.45em per char is a reasonable average across common PDF
            // fonts (Helvetica/Times/Arial at body size) and narrower
            // than the 0.5em advance used for monospace.
            let approx_char_width = (s.font_size * 0.45).max(2.5);
            Known {
                line: s.bbox.top().round() as i32,
                letters,
                core_right: s.bbox.left() + letters.max(1) as f32 * approx_char_width,
            }
        });
        Self {
            spans,
            known: known.collect(),
        }
    }
}

impl std::ops::Deref for Runs<'_> {
    type Target = [TextSpan];

    fn deref(&self) -> &[TextSpan] {
        self.spans
    }
}

/// A run on its line.
#[derive(Clone, Copy)]
struct Placed {
    left: f32,
    right: f32,
    core_right: f32,
    letters: usize,
}

/// The lines of a region, from the lowest up. Each level of the division judges
/// its region by them several times.
struct Lines {
    x_min: f32,
    width: f32,
    /// The runs of one line after the other, in the order of the region.
    runs: Vec<Placed>,
    /// The same, each line from left to right.
    sorted: Vec<Placed>,
    /// Where each line ends in both.
    ends: Vec<usize>,
}

impl Lines {
    fn of(all_spans: &Runs, indices: &[usize]) -> Self {
        let (mut x_min, mut x_max) = (f32::MAX, f32::MIN);
        let mut runs: Vec<(i32, Placed)> = Vec::with_capacity(indices.len());
        for &i in indices {
            let (bbox, known) = (&all_spans[i].bbox, &all_spans.known[i]);
            let (left, right) = (bbox.left(), bbox.right());
            x_min = x_min.min(left);
            x_max = x_max.max(right);
            let placed = Placed {
                left,
                right,
                core_right: known.core_right,
                letters: known.letters,
            };
            runs.push((known.line, placed));
        }
        runs.sort_by_key(|run| run.0);
        let (mut ends, mut at) = (Vec::new(), 0);
        for line in runs.chunk_by(|a, b| a.0 == b.0) {
            at += line.len();
            ends.push(at);
        }
        let runs: Vec<Placed> = runs.into_iter().map(|run| run.1).collect();
        let mut lines = Self {
            x_min,
            width: x_max - x_min,
            sorted: runs.clone(),
            runs,
            ends,
        };
        let mut start = 0;
        for &end in &lines.ends {
            lines.sorted[start..end].sort_by(|a, b| crate::utils::safe_float_cmp(a.left, b.left));
            start = end;
        }
        lines
    }

    fn len(&self) -> usize {
        self.ends.len()
    }

    /// The runs of each line, in the order of the region.
    fn drawn(&self) -> impl Iterator<Item = &[Placed]> {
        Self::parts(&self.runs, &self.ends)
    }

    /// The runs of each line from left to right.
    fn sorted(&self) -> impl Iterator<Item = &[Placed]> {
        Self::parts(&self.sorted, &self.ends)
    }

    fn parts<'a>(runs: &'a [Placed], ends: &'a [usize]) -> impl Iterator<Item = &'a [Placed]> {
        ends.iter().scan(0, move |start, &end| {
            let from = std::mem::replace(start, end);
            Some(&runs[from..end])
        })
    }
}

/// The mean of `density` over each point and `half` points on either side, fewer
/// at the ends.
///
/// Each sum takes its terms in their order, so it is the same to the last bit as
/// if one were made after the other. But all of them grow together, and the
/// processor adds several at once.
fn smooth(density: &[f32], half: usize, smoothed: &mut Vec<f32>) {
    let (n, window) = (density.len(), 2 * half + 1);
    let mean = |i: usize| {
        let near = &density[i.saturating_sub(half)..(i + half + 1).min(n)];
        near.iter().sum::<f32>() / near.len() as f32
    };
    smoothed.clear();
    if n < window {
        smoothed.extend((0..n).map(mean));
        return;
    }
    smoothed.extend((0..half).map(mean));
    smoothed.extend_from_slice(&density[..=n - window]);
    for k in 1..window {
        for (sum, term) in smoothed[half..].iter_mut().zip(&density[k..]) {
            *sum += term;
        }
    }
    for sum in &mut smoothed[half..] {
        *sum /= window as f32;
    }
    smoothed.extend((n - half..n).map(mean));
}

/// Union of the bboxes of `spans[indices]`. Empty index list yields a
/// zero-sized rect at the origin (never built in practice — guarded by
/// the caller).
fn union_bboxes(spans: &[TextSpan], indices: &[usize]) -> Rect {
    let mut x_min = f32::MAX;
    let mut y_min = f32::MAX;
    let mut x_max = f32::MIN;
    let mut y_max = f32::MIN;
    for &i in indices {
        let b = spans[i].bbox;
        x_min = x_min.min(b.left());
        x_max = x_max.max(b.right());
        y_min = y_min.min(b.top());
        y_max = y_max.max(b.bottom());
    }
    if x_min == f32::MAX {
        return Rect::default();
    }
    Rect::from_points(x_min, y_min, x_max, y_max)
}

/// XY-Cut recursive spatial partitioning strategy.
///
/// Detects columns using projection profiles and white space analysis.
/// Suitable for newspapers, academic papers, and multi-column layouts.
pub struct XYCutStrategy {
    /// Minimum number of spans in a region before attempting split (default: 5).
    /// Prevents excessive recursion on small regions.
    pub min_spans_for_split: usize,

    /// Valley threshold as fraction of peak projection density (default: 0.3).
    /// Lower values detect narrower gutters, higher values only detect wide gaps.
    pub valley_threshold: f32,

    /// Minimum valley width in points (default: 15.0).
    /// Prevents detecting single-character gaps as column boundaries.
    pub min_valley_width: f32,

    /// Enable horizontal partitioning first, fallback to vertical (default: true).
    ///
    /// Per PDF Spec ISO 32000-1:2008 §14.8.4 (Logical Structure reading order),
    /// column detection is the primary purpose of XY-Cut — horizontal-first
    /// (vertical cut line) splits columns before rows, matching Western
    /// top-down-left-to-right reading order in multi-column documents.
    /// Callers with row-dominant layouts can override via
    /// `with_prefer_horizontal(false)`.
    pub prefer_horizontal: bool,
}

/// Cap on `partition_indexed` recursion depth. Real layouts nest only a few
/// splits deep; this bound only fires on the singleton-peel pathology (many
/// distinct-Y header/footer strips) where unbounded depth is O(n² log n). Set
/// high enough that no real document reaches it.
const MAX_PARTITION_DEPTH: u32 = 64;

impl Default for XYCutStrategy {
    fn default() -> Self {
        Self {
            min_spans_for_split: 5,
            valley_threshold: 0.3,
            // 15pt. Issue #7 (multi-column prose interleaving on
            // issue_07_orphaned_fragments.pdf) was attempted TWICE and
            // REVERTED both times — the 70-PDF sweep caught data
            // corruption in google_doc_document.pdf's population table
            // ("273.879.7501" -> "1273.879.750") each time:
            //
            //   Attempt 1 — lower min_valley_width 15 -> 12 so the tight
            //   ~12pt two-column gutter is detected. Also split the
            //   table's ~12pt inter-cell gaps -> reordered digits.
            //
            //   Attempt 2 — a structural find_two_column_prose_split
            //   (exactly-two recurring left-edge clusters, wide columns,
            //   clean gutter) tried before the single-column check. It
            //   never fired on issue_07's WHOLE page (three left-edge
            //   clusters: full-width intro/footer @60 + left @82 + right
            //   @312, because is_single_column blocks band separation
            //   first), yet it DID fire on a 2-column sub-region of the
            //   google_doc table and reordered cells.
            //
            // Root cause: the same XY-Cut machinery orders both
            // prose-columns and table-cells. Any sensitivity increase
            // that catches issue_07's tight 2-column prose also splits
            // table cells and corrupts data. A correct #7 fix needs a
            // real table-vs-prose classifier (column cells are short
            // values; prose columns are tall stacks of wide lines) AND
            // recursive band-separation of full-width header/footer rows
            // before column detection — a substantial XY-Cut redesign,
            // validated against the full CI corpus, not a local tweak.
            min_valley_width: 15.0,
            prefer_horizontal: true,
        }
    }
}

impl XYCutStrategy {
    /// Create a new XY-Cut strategy with default parameters.
    pub fn new() -> Self {
        Self::default()
    }

    /// Detect contiguous large-font runs that span ≥ 2 lines with
    /// matching X-extent (i.e. wrapped subsection headings).
    ///
    /// Per the fix-543 plan §A.2: two adjacent spans (in reading
    /// order) are considered to belong to the same heading run when
    /// ALL of the following hold:
    ///
    /// 1. Both are heading-like (font_size > median × 1.15).
    /// 2. Same font_size (within 0.5 pt epsilon).
    /// 3. Next span's left edge is within `[prev.left, prev.left + 6pt]`
    ///    (wrapped heading lines often re-indent by up to ~6pt).
    /// 4. Next span sits ≤ 1.5 × line-height below the previous span
    ///    (a single-line gap; double-line gaps are paragraph breaks).
    ///
    /// The weight of the letters says nothing here: a page has the same
    /// order in bold and in regular letters. Bold lines below each other
    /// are often no title but labels, a menu or the cells of a table.
    fn find_heading_runs(&self, spans: &[TextSpan]) -> Vec<HeadingRun> {
        if spans.len() < 2 {
            return Vec::new();
        }

        let mut sizes: Vec<f32> = spans
            .iter()
            .map(|s| s.font_size)
            .filter(|&sz| sz > 0.0)
            .collect();
        if sizes.is_empty() {
            return Vec::new();
        }
        sizes.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        let heading_size_floor = sizes[sizes.len() / 2] * 1.15;
        let is_heading_like = |s: &TextSpan| -> bool { s.font_size > heading_size_floor };

        // Sort indices by reading order (top of page first; Rect::top()
        // is the SMALLER Y of the normalized rect — see comment at
        // line ~885 — so larger Y = higher on page in PDF coords;
        // we want DESCENDING Y here).
        let mut order: Vec<usize> = (0..spans.len()).collect();
        order.sort_by(|&a, &b| {
            let y_cmp = crate::utils::safe_float_cmp(spans[b].bbox.top(), spans[a].bbox.top());
            if y_cmp != std::cmp::Ordering::Equal {
                return y_cmp;
            }
            crate::utils::safe_float_cmp(spans[a].bbox.left(), spans[b].bbox.left())
        });

        // Cluster reading-order-adjacent heading-like spans into runs.
        // The same line may carry multiple spans (one per Tj
        // segment); we collapse runs across lines, not within a line.
        let indent_tolerance = 6.0_f32;
        let font_eps = 0.5_f32;
        let mut runs: Vec<Vec<usize>> = Vec::new();
        let mut current: Vec<usize> = Vec::new();

        for &idx in &order {
            let span = &spans[idx];
            if !is_heading_like(span) {
                if !current.is_empty() {
                    runs.push(std::mem::take(&mut current));
                }
                continue;
            }

            if current.is_empty() {
                current.push(idx);
                continue;
            }

            let last_idx = *current.last().unwrap();
            let last = &spans[last_idx];

            // (2) same font size.
            let size_ok = (span.font_size - last.font_size).abs() <= font_eps;

            // Same-line: top within 1 pt of last's top — fold without
            // applying indent/leading checks (both spans belong to the
            // SAME wrapped-heading line, e.g. two Tj segments).
            let same_line = (span.bbox.top() - last.bbox.top()).abs() <= 1.0;

            if size_ok && same_line {
                current.push(idx);
                continue;
            }

            // Different line: enforce indent (3) + leading (4).
            // line_height = max of the two spans' bbox heights, plus a
            // floor of font_size to handle ascender-only / descender-only
            // glyphs with collapsed bboxes.
            let line_h = last
                .bbox
                .height
                .max(span.bbox.height)
                .max(last.font_size)
                .max(1.0);
            let leading_tolerance = line_h * 1.5;

            // PDF coords: y grows up, so the wrapped line sits at a
            // SMALLER bbox.top than the previous line. The gap between
            // last's bottom and span's top should fit inside the leading
            // tolerance.
            let last_bottom = last.bbox.top(); // smaller-Y edge in PDF coords (see find_vertical_split comment)
            let span_top = span.bbox.top();
            let vertical_gap = (last_bottom - span_top).abs();

            let indent_ok = span.bbox.left() >= last.bbox.left() - indent_tolerance
                && span.bbox.left() <= last.bbox.left() + indent_tolerance;
            let leading_ok = vertical_gap <= leading_tolerance;

            if size_ok && indent_ok && leading_ok {
                current.push(idx);
            } else {
                runs.push(std::mem::take(&mut current));
                current.push(idx);
            }
        }
        if !current.is_empty() {
            runs.push(current);
        }

        // A run becomes a HeadingRun only when it spans ≥ 2 distinct
        // lines. Single-line spans (inline emphasis, lone short
        // headings) don't need locking — XY-cut handles them correctly
        // already, and locking them would be a no-op for the splitter
        // but adds overhead.
        runs.into_iter()
            .filter_map(|span_indices| {
                if span_indices.len() < 2 {
                    return None;
                }
                let mut distinct_lines = std::collections::BTreeSet::new();
                for &i in &span_indices {
                    distinct_lines.insert(spans[i].bbox.top().round() as i32);
                }
                if distinct_lines.len() < 2 {
                    return None;
                }
                Some(HeadingRun {
                    combined_bbox: union_bboxes(spans, &span_indices),
                    span_indices,
                })
            })
            .collect()
    }

    /// Build a synthetic span list where each detected `HeadingRun`
    /// collapses to ONE wide synthetic span carrying the union bbox.
    /// Non-heading spans pass through unchanged.
    ///
    /// Returns:
    /// - `synthetic`: the input to `partition_indexed`.
    /// - `synthetic_origin[k]`: indices of ORIGINAL spans backing
    ///   synthetic span `k`. Length 1 for pass-throughs, ≥ 2 for
    ///   heading-run placeholders. Used by `expand_blocks` to project
    ///   partition output back into original-span space.
    fn synthesize_for_partition(
        &self,
        spans: &[TextSpan],
        runs: &[HeadingRun],
    ) -> (Vec<TextSpan>, Vec<Vec<usize>>) {
        // Mark each original span with the heading-run it belongs to
        // (or None for pass-through).
        let mut in_run: Vec<Option<usize>> = vec![None; spans.len()];
        for (r_idx, run) in runs.iter().enumerate() {
            for &i in &run.span_indices {
                in_run[i] = Some(r_idx);
            }
        }

        let mut synthetic: Vec<TextSpan> = Vec::with_capacity(spans.len());
        let mut origins: Vec<Vec<usize>> = Vec::with_capacity(spans.len());
        let mut emitted_run = vec![false; runs.len()];

        for (i, span) in spans.iter().enumerate() {
            match in_run[i] {
                None => {
                    synthetic.push(span.clone());
                    origins.push(vec![i]);
                }
                Some(r_idx) if !emitted_run[r_idx] => {
                    // Emit the run as a synthetic placeholder at the
                    // position of its first-encountered span.
                    let run = &runs[r_idx];
                    let mut placeholder = span.clone();
                    placeholder.bbox = run.combined_bbox;
                    // Concatenate the run's text with single spaces so
                    // is_single_column_region's core-width estimate is
                    // proportional to the actual heading length, not the
                    // single first-line fragment.
                    let mut combined_text = String::new();
                    for (k, &si) in run.span_indices.iter().enumerate() {
                        if k > 0 {
                            combined_text.push(' ');
                        }
                        combined_text.push_str(&spans[si].text);
                    }
                    placeholder.text = combined_text;
                    synthetic.push(placeholder);
                    origins.push(run.span_indices.clone());
                    emitted_run[r_idx] = true;
                }
                Some(_) => { /* already emitted — skip later spans of the run */ }
            }
        }

        (synthetic, origins)
    }

    /// Index-based recursive partitioning — returns groups of indices into the input span slice.
    ///
    /// Avoids cloning TextSpan at every recursive split level. Spans are only
    /// read through shared reference; indices are partitioned instead.
    fn partition_indexed(&self, all_spans: &[TextSpan], indices: &[usize]) -> Vec<Vec<usize>> {
        self.partition_indexed_depth(&Runs::of(all_spans), indices, 0)
    }

    /// Depth-bounded recursive partition. `find_vertical_split_indexed` permits
    /// singleton peels, so without a cap a page with many distinct-Y
    /// header/footer strips can recurse O(n) deep (O(n² log n) work);
    /// `MAX_PARTITION_DEPTH` bounds it.
    fn partition_indexed_depth(
        &self,
        all_spans: &Runs,
        indices: &[usize],
        depth: u32,
    ) -> Vec<Vec<usize>> {
        if indices.is_empty() {
            return Vec::new();
        }

        // Base case: small region, don't split further via the recursive
        // partitioner. Below `min_spans_for_split`, the statistical
        // prose/table classifiers (`classify_region_kind`,
        // `detect_two_column_prose`, `detect_narrow_gutter_prose`) all have
        // their own internal minimum-span floors (6/8/24) far above this
        // one and unconditionally decline to classify — so a flat
        // "impose Y-then-X row-major order" was applied even to a genuine
        // sparse 2-column page (#979: a 2-column, 2-row prose page —
        // 4 spans — read back row-major/interleaved instead of
        // column-major).
        //
        // A geometric gutter check alone can't distinguish "sparse 2-column
        // prose" from "a 2x2 row-major table" at this scale either — both
        // produce an identical clean-gutter signature, and the table-row
        // guard inside `find_horizontal_split_indexed` needs >=3 rows to
        // reach confidence, so it's a no-op at 2 rows. Rather than commit
        // to a (left, right) column grouping we can't justify being
        // correct, fall back to the page's own content-stream emission
        // order when a clean gutter exists at all (PDFium parity, per the
        // reporter's own cross-tool probe: PDFium performs no prose/table
        // decision here either, it just follows stream order). This
        // relies on the empirical tendency of table generators to emit
        // cells row-major and column-generators to emit column-major, in
        // the absence of any other geometric signal being decidable at
        // this scale. Falls back to the flat Y-then-X sort when no clean
        // gutter is found at all (ordinary short single-column snippets).
        if indices.len() < self.min_spans_for_split {
            if self
                .find_horizontal_split_indexed(all_spans, indices)
                .is_some()
            {
                let mut stream_order: Vec<usize> = indices.to_vec();
                stream_order.sort_by_key(|&i| all_spans[i].sequence);
                return vec![stream_order];
            }
            return vec![self.sort_indices(all_spans, indices)];
        }

        // Depth cap: bail to a flat sort rather than recurse unbounded.
        if depth >= MAX_PARTITION_DEPTH {
            return vec![self.sort_indices(all_spans, indices)];
        }

        // (#534): two-column-prose probe BEFORE the
        // single-column short-circuit. Tight gutters (~10-15pt) that
        // sit below `min_valley_width` defeat the standard projection-
        // valley detector, and the wide+dense heuristic inside
        // `is_single_column_region` mis-classifies the body as one
        // column because each line's bbox spans the narrow gutter.
        // The probe positively identifies the 2-column-prose shape
        // (gutter-radius left-edge clusters + ≥6 narrow lines +
        // classify_region_kind == Prose) and only fires when ALL of
        // those signals agree. Critically, the Prose gate prevents
        // the false positive that reverted v0.3.53's attempts on a
        // 2-column sub-region of the google_doc population table
        // (mean_chars < 8 → Table → bail).
        //
        // **Band-separation first**: when the probe would fire AND a
        // clean vertical band-separation (top header / body / bottom
        // footer) is available, peel the band off BEFORE the column
        // cut. Without this step, full-width header / footer rows
        // get absorbed into one of the two column halves and end up
        // mid-page in reading order — the failure mode on the
        // 1256-page French Bible from #536 where the chapter-header
        // band and page-number footer were full-width and span the
        // gutter. The signal for "band": a vertical split whose
        // smaller side has ≤ 25 % of the region's spans (a tight
        // band relative to the body it sits next to).
        // Two-column-prose detector based on line-start clustering.
        // When it fires, peel any wide Y-band first (title / authors
        // / abstract / footer often span the gutter) before the
        // column cut, so they don't get fragmented across columns.
        // Each peeled band is re-classified inside the recursive
        // call.
        //
        // Classify once and pass to both prose detectors below; each gated on
        // `classify_region_kind == Prose` and re-ran the same line clustering.
        let lines = Lines::of(all_spans, indices);
        let region_kind = self.classify_region_kind(&lines);
        let cuts = cut::Lines::of(all_spans, indices);
        let mut parts = None;
        let mut between = |x: f32| match cuts.judge(x) {
            Cut::Between(x) => Some(x),
            Cut::Through => None,
            Cut::InParts(found) => {
                parts.get_or_insert(found);
                None
            }
        };
        let two = self.detect_two_column_prose(&lines, region_kind);
        if let Some(gutter_x) = two.and_then(&mut between) {
            // Lines of small letters are no bump in the white here, or columns that stand clear beside each other
            // are cut into blocks.
            if let Some((above, below)) = self.find_vertical_split_indexed(all_spans, indices, 0) {
                log::debug!(
                    "XY-cut: peeling Y-band before column cut, above={} below={}",
                    above.len(),
                    below.len()
                );
                let mut result = self.partition_indexed_depth(all_spans, &above, depth + 1);
                result.extend(self.partition_indexed_depth(all_spans, &below, depth + 1));
                return result;
            }
            if let Some(result) =
                self.split_two_column_with_bands(all_spans, indices, gutter_x, depth)
            {
                return result;
            }
            if let Some(parts) = cuts.parted(gutter_x) {
                return self.partition_each(all_spans, &parts, depth);
            }
            let (left, right): (Vec<usize>, Vec<usize>) = indices
                .iter()
                .copied()
                .partition(|&i| all_spans[i].bbox.left() < gutter_x);
            if !left.is_empty() && !right.is_empty() {
                log::debug!(
                    "XY-cut: two-column-prose detected, gutter_x={:.1}, left={} right={}",
                    gutter_x,
                    left.len(),
                    right.len()
                );
                let mut result = self.partition_indexed_depth(all_spans, &left, depth + 1);
                result.extend(self.partition_indexed_depth(all_spans, &right, depth + 1));
                return result;
            }
        }

        // Narrow-gutter prose detector — second pass for layouts
        // where the line-start cluster shape is masked by outlier
        // singletons (title / caption / equation rows scattering
        // extra clusters that block the primary detector). Separate
        // full-width / centered band rows that cross or bridge the
        // gutter before cutting columns at `gutter_x` so titles,
        // authors, affiliations, emails, and footers stay intact in
        // their vertical band (§14.8.3) while body columns stay
        // unbisected by mid-body paragraph gaps.
        let narrow = self
            .detect_narrow_gutter_prose(&lines, region_kind)
            .or_else(|| Self::first_gutter_of_prose(all_spans, indices, region_kind))
            .and_then(&mut between);
        if let Some(parts) = parts {
            return self.partition_each(all_spans, &parts, depth);
        }
        if let Some(gutter_x) = narrow {
            if let Some(result) =
                self.split_two_column_with_bands(all_spans, indices, gutter_x, depth)
            {
                return result;
            }
            if let Some(parts) = cuts.parted(gutter_x) {
                return self.partition_each(all_spans, &parts, depth);
            }
            let (left, right): (Vec<usize>, Vec<usize>) = indices
                .iter()
                .copied()
                .partition(|&i| all_spans[i].bbox.left() < gutter_x);
            if !left.is_empty() && !right.is_empty() {
                log::debug!(
                    "XY-cut: narrow-gutter prose detected, gutter_x={:.1}, left={} right={}",
                    gutter_x,
                    left.len(),
                    right.len()
                );
                let mut result = self.partition_indexed_depth(all_spans, &left, depth + 1);
                result.extend(self.partition_indexed_depth(all_spans, &right, depth + 1));
                return result;
            }
        }

        // Detect single-column body text up-front and skip all spatial
        // splits. Real body text has density dips (indented code, short
        // last-lines, paragraph breaks) that would otherwise trigger
        // spurious horizontal (column) or vertical (row) splits,
        // scrambling reading order. The subsequent sort-by-Y already
        // handles row order within a column.
        if self.is_single_column_region(&lines) {
            return vec![self.sort_indices(all_spans, indices)];
        }

        let try_h = || -> Option<Vec<Vec<usize>>> {
            let (split_x, _, _) = self.find_horizontal_split_with_x(all_spans, indices)?;
            let split_x = match cuts.judge(split_x) {
                Cut::Between(x) => x,
                Cut::Through => return None,
                Cut::InParts(parts) => return Some(self.partition_each(all_spans, &parts, depth)),
            };
            if depth == 0 && region_kind == RegionKind::Prose {
                if let Some(banded) =
                    self.split_two_column_with_bands(all_spans, indices, split_x, depth)
                {
                    return Some(banded);
                }
            }
            if let Some(parts) = cuts.parted(split_x) {
                return Some(self.partition_each(all_spans, &parts, depth));
            }
            let (a, b): (Vec<usize>, Vec<usize>) = indices
                .iter()
                .copied()
                .partition(|&i| all_spans[i].bbox.left() < split_x);
            let mut result = self.partition_indexed_depth(all_spans, &a, depth + 1);
            result.extend(self.partition_indexed_depth(all_spans, &b, depth + 1));
            Some(result)
        };
        let try_v = || -> Option<Vec<Vec<usize>>> {
            let (a, b) = self.find_vertical_split_indexed(all_spans, indices, self.bump())?;
            let mut result = self.partition_indexed_depth(all_spans, &a, depth + 1);
            result.extend(self.partition_indexed_depth(all_spans, &b, depth + 1));
            Some(result)
        };

        if self.prefer_horizontal {
            if let Some(result) = try_h().or_else(try_v) {
                return result;
            }
        } else if let Some(result) = try_v().or_else(try_h) {
            return result;
        }

        // No split found, return as single group
        vec![self.sort_indices(all_spans, indices)]
    }

    /// The groups of parts that stand below or beside each other, one part after the other.
    fn partition_each(
        &self,
        all_spans: &Runs,
        parts: &[Vec<usize>],
        depth: u32,
    ) -> Vec<Vec<usize>> {
        let groups = |part: &Vec<usize>| self.partition_indexed_depth(all_spans, part, depth + 1);
        parts.iter().flat_map(groups).collect()
    }

    /// Separate full-width / centered band rows (titles, authors, affiliations,
    /// emails, mid-body headings, footers) from two-column body blocks around
    /// `gutter_x` per ISO 32000-1 §14.8.3.
    ///
    /// Returns `None` when no visual row crosses or word-bridges `gutter_x` (so
    /// pure two-column regions fall through to the caller's plain `(left, right)`
    /// split unchanged) or when separating bands would leave no genuine
    /// two-column block.
    fn split_two_column_with_bands(
        &self,
        all_spans: &Runs,
        indices: &[usize],
        gutter_x: f32,
        depth: u32,
    ) -> Option<Vec<Vec<usize>>> {
        if indices.len() < 4 {
            return None;
        }
        let mut x_min = f32::MAX;
        let mut x_max = f32::MIN;
        for &idx in indices {
            x_min = x_min.min(all_spans[idx].bbox.left());
            x_max = x_max.max(all_spans[idx].bbox.right());
        }
        let region_w = x_max - x_min;
        if region_w < 100.0 {
            return None;
        }
        // Only apply two-column band separation around a roughly centered
        // two-column gutter (excludes 3-column 1/3 cuts and narrow sidebars).
        let gutter_frac = (gutter_x - x_min) / region_w;
        if !(0.40..=0.60).contains(&gutter_frac) {
            return None;
        }
        let ink_left = |s: &TextSpan| -> f32 {
            let all = s.text.chars().count();
            let trimmed = s.text.trim_start().chars().count();
            if all == 0 || trimmed == 0 {
                return s.bbox.right();
            }
            let lead = all - trimmed;
            if lead == 0 {
                return s.bbox.left();
            }
            if s.char_x_offsets.len() == all {
                within(s.char_x_offsets[lead], s.bbox.left(), s.bbox.right())
            } else {
                s.bbox.left() + s.bbox.width * (lead as f32 / all as f32)
            }
        };
        let ink_right = |s: &TextSpan| -> f32 {
            let all = s.text.chars().count();
            let trimmed = s.text.trim_end().chars().count();
            if all == 0 || trimmed == 0 {
                return s.bbox.left();
            }
            let raw_right = if trimmed == all {
                s.bbox.right()
            } else if s.char_x_offsets.len() == all && s.char_widths.len() == all {
                let end = s.char_x_offsets[trimmed - 1] + s.char_widths[trimmed - 1];
                within(end, s.bbox.left(), s.bbox.right())
            } else {
                s.bbox.left() + s.bbox.width * (trimmed as f32 / all as f32)
            };
            // Cap against inflated advance widths so a left-column line cannot
            // falsely reach across a narrow gutter into the right column.
            let max_ink = s.bbox.left() + trimmed as f32 * (s.font_size * 0.70).max(3.5);
            raw_right.min(max_ink)
        };

        let mut sorted: Vec<usize> = indices.to_vec();
        sorted.sort_by(|&a, &b| {
            crate::utils::safe_float_cmp(all_spans[b].bbox.y, all_spans[a].bbox.y).then_with(|| {
                crate::utils::safe_float_cmp(all_spans[a].bbox.left(), all_spans[b].bbox.left())
            })
        });

        // Group into visual rows. Allow a smaller raised/lowered superscript or
        // subscript (e.g. author affiliation marks) that vertically overlaps the
        // row to stay on its host row without merging equal-size adjacent lines.
        // With each row the runs of its text, from left to right: their ends and size.
        let mut rows: Vec<(Vec<usize>, Vec<(f32, f32, f32)>)> = Vec::new();
        let mut i = 0;
        while i < sorted.len() {
            let anchor = &all_spans[sorted[i]];
            let mut y0 = anchor.bbox.y;
            let mut h0 = anchor.bbox.height.abs().max(anchor.font_size).max(1.0);
            let mut y1 = y0 + h0;
            let mut row_fs = anchor.font_size.max(1.0);
            let mut row = vec![sorted[i]];
            i += 1;
            while i < sorted.len() {
                let s = &all_spans[sorted[i]];
                let dy = (s.bbox.y - y0).abs();
                let sh = s.bbox.height.abs().max(s.font_size).max(1.0);
                let sy0 = s.bbox.y;
                let sy1 = sy0 + sh;
                let overlap = y1.min(sy1) - y0.max(sy0);
                let small_script = s.font_size < row_fs * 0.85 || row_fs < s.font_size * 0.85;
                let same_row = dy <= 3.0
                    || (small_script
                        && dy <= 0.55 * row_fs.max(s.font_size)
                        && overlap >= 0.45 * h0.min(sh));
                if !same_row {
                    break;
                }
                if s.font_size > row_fs {
                    y0 = sy0;
                    h0 = sh;
                    y1 = sy1;
                    row_fs = s.font_size;
                }
                row.push(sorted[i]);
                i += 1;
            }
            row.sort_by(|&a, &b| {
                crate::utils::safe_float_cmp(all_spans[a].bbox.left(), all_spans[b].bbox.left())
            });
            let non_blank: Vec<usize> = row
                .iter()
                .copied()
                .filter(|&idx| !all_spans[idx].text.trim().is_empty())
                .collect();
            let mut runs: Vec<(f32, f32, f32)> = Vec::new();
            for &idx in &non_blank {
                let s = &all_spans[idx];
                let (sl, sr) = (ink_left(s), ink_right(s));
                match runs.last_mut() {
                    Some(run) if sl - run.1 <= 0.50 * run.2.min(s.font_size).clamp(6.0, 18.0) => {
                        run.1 = run.1.max(sr);
                        run.2 = run.2.max(s.font_size);
                    }
                    _ => runs.push((sl, sr, s.font_size)),
                }
            }
            rows.push((row, runs));
        }

        // Require a genuine multi-row body (>= 12 rows) and ensure rows with text
        // over the gutter remain a minority (< 1/3) of the region (guards against
        // single-column pages, short math/form sub-regions, and 3-column pages
        // whose middle column crosses `gutter_x` on most rows).
        let crosses = |run: &(f32, f32, f32)| run.0 < gutter_x - 8.0 && run.1 > gutter_x + 8.0;
        let crossing = rows.iter().filter(|row| row.1.iter().any(crosses)).count();
        if rows.len() < 12 || crossing == 0 || crossing * 3 >= rows.len() {
            return None;
        }

        // The rows around one, more than a page of small print has: the time for a
        // page grows with its rows, not with their square.
        const NEAR: usize = 250;
        let near = |k: usize| k.saturating_sub(NEAR)..(k + NEAR).min(rows.len());

        // Several runs are one line where the other rows fill the gaps between them:
        // these are wide spaces between words. A gap that many rows have stands
        // between columns, of which the middle one of three crosses the gutter too.
        // So does one between letters of two sizes that goes on in the next row: a
        // quotation stands between the lines of the columns.
        let one_line = |k: usize| {
            rows[k].1.windows(2).all(|pair| {
                let x = (pair[0].1 + pair[1].0) / 2.0;
                let open = |row: &(Vec<usize>, Vec<(f32, f32, f32)>)| {
                    let next = row.1.partition_point(|run| run.1 <= x);
                    match row.1.get(next) {
                        Some(run) if run.0 < x => Some(false),
                        Some(_) if next > 0 => Some(true),
                        _ => None,
                    }
                };
                let rows_near = || rows[near(k)].iter().map(open);
                let count = |is: bool| rows_near().filter(|&gap| gap == Some(is)).count();
                let (size, other) = (pair[0].2, pair[1].2);
                let goes_on = || {
                    rows[near(k).start..k].iter().rev().find_map(open) == Some(true)
                        || rows[k + 1..near(k).end].iter().find_map(open) == Some(true)
                };
                count(true) * 5 <= count(false)
                    && ((size - other).abs() <= 0.1 * size.max(other) || !goes_on())
            })
        };
        // The ends of the text of each row that is one line across the gutter.
        let across: Vec<Option<(f32, f32)>> = (0..rows.len())
            .map(|k| {
                let runs = &rows[k].1;
                let line = runs.iter().any(crosses) && one_line(k);
                line.then(|| (runs[0].0, runs[runs.len() - 1].1))
            })
            .collect();

        // Such a line is a band only where the columns stop for it. A quotation
        // in large letters between two columns, or a headline above some of
        // several, has text beside it. Cutting there would read each column in
        // slices.
        let extent = |s: &TextSpan| (s.bbox.y, s.bbox.y + s.bbox.height.abs().max(1.0));
        let shown = |&&i: &&usize| !all_spans[i].text.trim().is_empty();
        let beside = |k: usize| {
            let Some((left, right)) = across[k] else {
                return false;
            };
            let line = rows[k].0.iter().filter(shown).map(|&i| &all_spans[i]);
            let line = line.filter(|s| ink_right(s) > left && ink_left(s) < right);
            let (lo, hi) = line.fold((f32::MAX, f32::MIN), |(lo, hi), s| {
                (lo.min(extent(s).0), hi.max(extent(s).1))
            });
            let columns = near(k).filter(|&j| across[j].is_none());
            let mut texts = columns.flat_map(|j| rows[j].0.iter().filter(shown));
            texts.any(|&i| {
                let s = &all_spans[i];
                let (from, to) = extent(s);
                hi.min(to) - lo.max(from) >= 0.25 * (hi - lo).min(to - from)
                    && (ink_right(s) <= left || ink_left(s) >= right)
            })
        };
        let bands: Vec<bool> = (0..rows.len())
            .map(|k| across[k].is_some() && !beside(k))
            .collect();
        let rows: Vec<_> = rows.into_iter().map(|row| row.0).zip(bands).collect();
        if !rows.iter().any(|row| row.1) {
            return None;
        }
        let mut col_left = 0usize;
        let mut col_right = 0usize;
        for (r, is_band) in &rows {
            if !is_band {
                for &idx in r {
                    if all_spans[idx].bbox.left() < gutter_x {
                        col_left += 1;
                    } else {
                        col_right += 1;
                    }
                }
            }
        }
        let col_total = col_left + col_right;
        if col_total == 0 || col_left * 4 < col_total || col_right * 4 < col_total {
            return None;
        }

        let mut result: Vec<Vec<usize>> = Vec::new();
        let mut band_buf: Vec<usize> = Vec::new();
        let mut col_buf: Vec<usize> = Vec::new();

        let flush_cols = |col_buf: &mut Vec<usize>, result: &mut Vec<Vec<usize>>| {
            if col_buf.is_empty() {
                return;
            }
            let (left, right): (Vec<usize>, Vec<usize>) = std::mem::take(col_buf)
                .into_iter()
                .partition(|&idx| all_spans[idx].bbox.left() < gutter_x);
            if !left.is_empty() {
                result.extend(self.partition_indexed_depth(all_spans, &left, depth + 1));
            }
            if !right.is_empty() {
                result.extend(self.partition_indexed_depth(all_spans, &right, depth + 1));
            }
        };

        for (mut row, is_band) in rows {
            if is_band {
                flush_cols(&mut col_buf, &mut result);
                band_buf.append(&mut row);
            } else {
                if !band_buf.is_empty() {
                    result.push(std::mem::take(&mut band_buf));
                }
                col_buf.append(&mut row);
            }
        }
        if !band_buf.is_empty() {
            result.push(band_buf);
        }
        flush_cols(&mut col_buf, &mut result);
        Some(result)
    }

    /// Classifier verdict for a region — used to gate the tight-gutter
    /// column-split path (#534) so the same XY-cut recursion no longer
    /// corrupts table cells (the lesson).
    ///
    /// See the inline post-mortem at lines 73–101: two prior attempts at
    /// the multi-column-prose fix were reverted by the 70-PDF sweep when
    /// they accidentally fired on a 2-column sub-region of a real table
    /// and reordered digits. The fix has to *positively identify prose*
    /// before allowing the tight cut — not merely *fail to identify
    /// table*. This classifier is that positive identification.
    fn classify_region_kind(&self, lines: &Lines) -> RegionKind {
        // Cheap shape check first.
        if lines.runs.len() < 6 {
            return RegionKind::Mixed;
        }

        let region_width = lines.width;
        if region_width <= 10.0 {
            return RegionKind::Mixed;
        }

        let line_count = lines.len();
        if line_count < 6 {
            // Too few lines to be a substantial prose body. Headings,
            // captions, single paragraphs all land here — leave them to
            // the default XY-cut behaviour.
            return RegionKind::Mixed;
        }

        // Per-line statistics: average char count and the count of
        // "narrow" lines whose extent < 0.6 × region_width (a column-half
        // line) and "wide" lines whose extent ≥ 0.6 × region_width (a
        // body-text or table-row line). Table cells are narrow; tables
        // have many such narrow lines but with very short content.
        let mut total_chars = 0usize;
        let mut narrow_lines = 0usize;
        let mut wide_lines = 0usize;
        for line in lines.drawn() {
            let left = line.iter().fold(f32::MAX, |left, run| left.min(run.left));
            let right = line
                .iter()
                .fold(f32::MIN, |right, run| right.max(run.right));
            total_chars += line.iter().map(|run| run.letters).sum::<usize>();
            let extent = (right - left).max(0.0);
            if extent < region_width * 0.6 {
                narrow_lines += 1;
            } else {
                wide_lines += 1;
            }
        }
        let mean_chars = total_chars as f32 / line_count as f32;

        // PROSE: tall stack of wide lines OR tall stack of half-column
        // lines with substantial content per line.
        //   - mean_chars > 20: real prose, not table cells
        //   - line_count ≥ 6: substantial column
        //   - either:
        //     * majority of lines are wide (single-column body), OR
        //     * majority of lines are narrow with mean_chars > 20
        //       (two half-column lines with prose content)
        let mostly_wide = wide_lines * 2 > line_count;
        let mostly_narrow = narrow_lines * 2 > line_count;
        if mean_chars > 20.0 && (mostly_wide || mostly_narrow) {
            return RegionKind::Prose;
        }

        // SHORT-LINE PROSE (#536 short-verse two-column bodies): the
        // `mean_chars > 20` guard above deliberately rejected short-verse
        // two-column bodies (Bible / lexicon editions — a verse fragment
        // per column-line is often < 20 non-whitespace chars) along with
        // short-cell tables. The guard was doing two jobs at once. Here we
        // re-admit ONLY the short-line case that carries a *strong central
        // gutter corridor* a short-cell table cannot fake: a single
        // persistent vertical gutter near the region centre, present on a
        // high fraction of lines, with balanced left/right char mass and
        // ≤ 2 left-edge clusters. A label+data table fails this on
        // concentration/coverage (its gaps scatter across cell
        // boundaries), centre (the dominant gap sits off-centre),
        // char-balance (the label column is tiny), or left-edge clusters
        // (≥ 3 columns). The long-line accept path above is byte-unchanged.
        if mean_chars <= 20.0 && self.short_line_central_corridor_prose(lines) {
            return RegionKind::Prose;
        }

        // TABLE: lots of narrow lines, short content per line (mean_chars
        // < 8). The google_doc_document.pdf population table —
        // the canonical regression that reverted attempts 1 & 2 — sits
        // squarely here (digit-only cells, ≤ 7 chars each).
        if mean_chars < 8.0 {
            return RegionKind::Table;
        }

        // Anything in between (e.g. captions with headings, mixed
        // figure-and-text bands) → don't risk the tight cut.
        RegionKind::Mixed
    }

    /// Short-line two-column-prose admission (#536, v0.3.58 Part 1a).
    ///
    /// Called from `classify_region_kind` ONLY for the short-line case
    /// (`mean_chars <= 20`) that the long-line prose guard rejects. A
    /// short-verse two-column body (verse-per-line bibles/lexicons) has
    /// short lines yet a strong, table-independent central gutter; a
    /// short-cell numeric table has short lines and NO such corridor.
    ///
    /// Returns `true` only when ALL of the following hold — each one a
    /// length-independent discriminator a short-cell label+data table
    /// cannot satisfy:
    ///   - a single persistent vertical gutter exists: per-line largest
    ///     within-line gap clusters at one X (10 pt radius) covering
    ///     **≥ 70 %** of gap-bearing lines (concentration) and present on
    ///     **≥ 60 %** of all lines (coverage) — a table's dominant gap
    ///     scatters across cell boundaries and appears on a minority of
    ///     rows;
    ///   - that gutter sits near the region centre: offset ∈
    ///     **[0.30, 0.70]·region_width** — a label+data table's dominant
    ///     gap sits off-centre;
    ///   - **left/right char balance:** non-whitespace char mass on each
    ///     side of the gutter is **≥ 35 %** of the total — a label column
    ///     is lopsided (one side is tiny numeric labels);
    ///   - **≤ 2 left-edge clusters** left of the gutter (30 pt radius) —
    ///     a real two-column body starts each column at one X; an
    ///     N-column table has ≥ 3 left-edge clusters (the fix-534
    ///     `left_edge_clusters >= 3 → Mixed` rule).
    fn short_line_central_corridor_prose(&self, lines: &Lines) -> bool {
        let (x_min, region_width) = (lines.x_min, lines.width);
        let total_lines = lines.len();
        if region_width <= 0.0 || total_lines == 0 {
            return false;
        }

        // Per-line: largest within-line gap and its midpoint X. A gap of
        // ≥ 6 pt suppresses ordinary 2–5 pt word spacing.
        const MIN_GAP_PT: f32 = 6.0;
        let mut gap_positions: Vec<f32> = Vec::new();
        for sorted in lines.sorted() {
            let mut largest_gap = 0.0_f32;
            let mut largest_mid = 0.0_f32;
            for w in sorted.windows(2) {
                let gap = w[1].left - w[0].right;
                if gap > largest_gap {
                    largest_gap = gap;
                    largest_mid = (w[0].right + w[1].left) * 0.5;
                }
            }
            if largest_gap >= MIN_GAP_PT {
                gap_positions.push(largest_mid);
            }
        }
        if gap_positions.is_empty() {
            return false;
        }

        // Cluster gap positions (10 pt radius) → dominant corridor.
        const CLUSTER_RADIUS_PT: f32 = 10.0;
        let mut sorted_gaps = gap_positions.clone();
        sorted_gaps.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        let (best_size, best_center) = densest(&sorted_gaps, CLUSTER_RADIUS_PT);
        if best_size == 0 {
            return false;
        }

        // Concentration ≥ 70 % of gap-bearing lines at one X.
        if best_size * 10 < gap_positions.len() * 7 {
            return false;
        }
        // Coverage ≥ 60 % of ALL lines carry the corridor.
        if best_size * 10 < total_lines * 6 {
            return false;
        }
        // Centre: gutter offset ∈ [0.30, 0.70]·region_width.
        let gutter_offset = best_center - x_min;
        if gutter_offset < region_width * 0.30 || gutter_offset > region_width * 0.70 {
            return false;
        }

        // Left/right non-whitespace char balance about the corridor:
        // each side ≥ 35 % of total. A label-column table is lopsided.
        let mut left_chars = 0usize;
        let mut right_chars = 0usize;
        for run in &lines.runs {
            let mid = (run.left + run.right) * 0.5;
            if mid < best_center {
                left_chars += run.letters;
            } else {
                right_chars += run.letters;
            }
        }
        let total_chars = left_chars + right_chars;
        if total_chars == 0 {
            return false;
        }
        if (left_chars as f32) < total_chars as f32 * 0.35
            || (right_chars as f32) < total_chars as f32 * 0.35
        {
            return false;
        }

        // ≤ 2 left-edge clusters left of the corridor (30 pt radius). A
        // real two-column body starts its left column at one X (one
        // cluster, maybe two counting a paragraph indent); an N-column
        // table left of the corridor has several cell-start X's → ≥ 3
        // clusters. Cluster EVERY span left-edge that lies left of the
        // corridor (not just each line's minimum) so multi-column cell
        // starts are not collapsed into one cluster.
        const LEFT_CLUSTER_RADIUS_PT: f32 = 30.0;
        let mut clusters: Vec<(f32, usize)> = Vec::new();
        for l in lines.runs.iter().map(|run| run.left) {
            if l >= best_center {
                continue;
            }
            if let Some(c) = clusters
                .iter_mut()
                .find(|(c, _)| (*c - l).abs() <= LEFT_CLUSTER_RADIUS_PT)
            {
                let count = c.1 as f32;
                c.0 = (c.0 * count + l) / (count + 1.0);
                c.1 += 1;
            } else {
                clusters.push((l, 1));
            }
        }
        // Drop singleton/noise clusters (< 2 lines) before counting, so a
        // lone outlier left-edge doesn't inflate the count.
        let dominant_left_clusters = clusters.iter().filter(|(_, n)| *n >= 2).count();
        if dominant_left_clusters >= 3 {
            return false;
        }

        true
    }

    /// Two-column-prose probe (#534) — does this region look like two
    /// side-by-side columns of prose with a tight gutter (~10-15pt)?
    ///
    /// Called from `is_single_column_region` when the wide+dense
    /// heuristic would otherwise short-circuit the region as
    /// single-column. Distinguishing signal: most lines fit inside
    /// **one** half of the region width (column-half lines), and the
    /// left edges cluster into exactly **two** groups separated by
    /// approximately half the region width.
    ///
    /// Gated on `classify_region_kind == Prose` so the same machinery
    /// doesn't fire on a 2-column sub-region of a table (the v0.3.53
    /// failure mode).
    ///
    /// Returns `Some(gutter_x)` when a 2-column prose layout is
    /// detected — the caller treats that as a non-single-column verdict
    /// and lets `find_horizontal_split_indexed` cut at the gutter.
    fn detect_two_column_prose(&self, lines: &Lines, region_kind: RegionKind) -> Option<f32> {
        // Positive identification of prose — required by the
        // classifier to avoid the google_doc 2-col table
        // sub-region false positive.
        if region_kind != RegionKind::Prose {
            return None;
        }
        // Cheap shape check first.
        if lines.runs.len() < 8 {
            return None;
        }

        let region_width = lines.width;
        if region_width < 200.0 {
            // Real two-column bodies span at least ~200pt (the
            // narrowest two-column layout in the corpus is ~250pt for a
            // letter-page body inside ~250pt margins).
            return None;
        }

        // The lines keep PER-SPAN
        // (left, right) data so we can detect within-line gaps —
        // the canonical multi-column interleave on issue_07 puts
        // a left-col span (left=82) and a right-col span (left=312)
        // on the same Y baseline. The whole-line bbox.right -
        // bbox.left = 358 pt looks "wide" (358 > 0.6 × 500 = 300)
        // even though each side is a narrow column half.
        if lines.len() < 6 {
            return None;
        }

        // For each line, find the largest gap between adjacent spans.
        // A line is treated as multiple "half-lines" if a gap ≥ 10 pt
        // splits it; each side of the gap contributes its leftmost-x
        // to `narrow_lefts`. This is the lesson: the row-by-
        // row interleave shape on issue_07 spans the gutter as bbox
        // but has a clear gap within each line.
        let narrow_threshold = region_width * 0.6;
        let intra_line_gap_threshold = 10.0_f32;
        let mut narrow_lefts: Vec<f32> = Vec::new();
        // Count "narrow" lines for the majority check — a line with
        // a within-line gap contributes 1 to this count regardless of
        // how many half-lines it produces, so the majority threshold
        // stays comparable to single-column reasoning.
        let mut narrow_line_count = 0usize;
        for sorted in lines.sorted() {
            // Detect largest within-line gap.
            let mut largest_gap = 0.0_f32;
            let mut split_idx: Option<usize> = None;
            for (i, w) in sorted.windows(2).enumerate() {
                let gap = w[1].left - w[0].right;
                if gap > largest_gap {
                    largest_gap = gap;
                    split_idx = Some(i);
                }
            }
            let line_left = sorted.first().map(|run| run.left).unwrap_or(0.0);
            let line_right = sorted.last().map(|run| run.right).unwrap_or(0.0);
            let line_extent = (line_right - line_left).max(0.0);

            if let Some(si) = split_idx {
                if largest_gap >= intra_line_gap_threshold {
                    // Within-line gap detected — treat each side as
                    // its own narrow half-line.
                    narrow_lefts.push(line_left);
                    // The right-side starts at sorted[si + 1].left
                    if let Some(right_side) = sorted.get(si + 1) {
                        narrow_lefts.push(right_side.left);
                    }
                    narrow_line_count += 1;
                    continue;
                }
            }

            if line_extent < narrow_threshold {
                narrow_lefts.push(line_left);
                narrow_line_count += 1;
            }
        }
        // Majority of lines must be narrow — otherwise this isn't a
        // 2-column body, it's a single-column body with a few short
        // last-lines.
        if narrow_line_count * 2 < lines.len() {
            return None;
        }

        // Cluster the narrow left-edges. Two clusters separated by
        // approximately half the region width = 2-column prose.
        let cluster_radius = 30.0_f32;
        let mut clusters: Vec<(f32, usize)> = Vec::new();
        for &x in &narrow_lefts {
            if let Some(c) = clusters
                .iter_mut()
                .find(|(c, _)| (*c - x).abs() <= cluster_radius)
            {
                // Running mean
                let count = c.1 as f32;
                c.0 = (c.0 * count + x) / (count + 1.0);
                c.1 += 1;
            } else {
                clusters.push((x, 1));
            }
        }

        // Want exactly 2 substantial clusters separated by ~half-width.
        // ≥ 3 clusters = either a table or a band-mixed region — bail.
        if clusters.len() != 2 {
            return None;
        }
        // Sort by x.
        clusters.sort_by(|a, b| crate::utils::safe_float_cmp(a.0, b.0));
        let (c1_x, c1_n) = clusters[0];
        let (c2_x, c2_n) = clusters[1];

        // Each cluster needs substantial coverage — ≥ 3 lines, or 20 %
        // of the line count, whichever is larger. Reject lopsided
        // shapes (header + body-paragraph).
        let min_cluster = 3usize.max(narrow_lefts.len() / 5);
        if c1_n < min_cluster || c2_n < min_cluster {
            return None;
        }

        // Gap between cluster centres ≥ 30 % of region width (the
        // gutter + right-column left-margin). For a tight gutter of
        // ~12pt with two ~250pt columns the gap is ~250pt out of 512pt
        // → ~49 %, well above the floor.
        let gap = c2_x - c1_x;
        if gap < region_width * 0.30 {
            return None;
        }

        // Gutter midpoint as the cut. The cluster centres are the left
        // edges of the two columns; the gutter sits between the right
        // edge of column 1 and the left edge of column 2. We don't
        // track right edges per cluster, so approximate the gutter
        // centre as halfway between the two cluster centres — that's
        // close enough; the actual partition uses `bbox.left()` per
        // span so individual spans land cleanly on either side.
        let gutter_x = (c1_x + c2_x) * 0.5;
        Some(gutter_x)
    }

    /// Second-pass 2-column-prose detector for the narrow-gutter case
    /// that `detect_two_column_prose` (the line-start-cluster detector)
    /// misses.
    ///
    /// Two-column papers that emit body text at character-cluster
    /// granularity (each glyph its own span) confuse the line-start
    /// detector: titles, captions, and equation labels contribute
    /// outlier singleton clusters in addition to the two body
    /// columns, so the `clusters.len() != 2` gate rejects. Their
    /// gutters are also often narrower than `min_valley_width` so
    /// the primary projection-valley path in
    /// `find_horizontal_split_indexed` rejects as well.
    ///
    /// Distinguishing signal that works regardless of outlier rows:
    /// the **largest within-line gap** on each body line lives at
    /// roughly the same X coordinate (the gutter) across a strong
    /// majority of lines. Cluster those gap positions; if one cluster
    /// covers ≥ 60 % of the body lines AND the region classifies as
    /// `Prose`, the page is two-column prose and the cluster centre
    /// is the gutter X.
    ///
    /// Returns the gutter X coordinate (an actual gap position, not
    /// a midpoint estimate) when the pattern is detected.
    ///
    /// The Prose-classifier gate keeps tables out: table rows have
    /// their largest gap at variable X across rows (different cell
    /// widths), so the gap-position cluster never dominates.
    fn detect_narrow_gutter_prose(&self, lines: &Lines, region_kind: RegionKind) -> Option<f32> {
        // Prose gate — same safety as `detect_two_column_prose`.
        // Tables with narrow cell gaps fail the classifier
        // (`mean_chars < 8` → `Table`), preventing the gap-cluster
        // signal from misfiring on tabular content. Short-verse
        // two-column bodies (#536) now also pass this gate: although
        // their `mean_chars <= 20`, `classify_region_kind`'s short-line
        // central-corridor admission arm returns `Prose` for them, so a
        // routed short-verse body is cut here rather than re-collapsed.
        if region_kind != RegionKind::Prose {
            return None;
        }
        let region_width = lines.width;
        if lines.runs.len() < 24 || region_width < 200.0 || lines.len() < 12 {
            return None;
        }

        // For each line, find the largest within-line gap (≥ 6 pt
        // suppresses ordinary word-spacing of 2–5 pt). Record the gap's
        // midpoint X.
        const MIN_GAP_PT: f32 = 6.0;
        let mut gap_positions: Vec<f32> = Vec::new();
        for sorted in lines.sorted() {
            let mut largest_gap = 0.0_f32;
            let mut largest_mid = 0.0_f32;
            for w in sorted.windows(2) {
                let gap = w[1].left - w[0].right;
                if gap > largest_gap {
                    largest_gap = gap;
                    largest_mid = (w[0].right + w[1].left) * 0.5;
                }
            }
            if largest_gap >= MIN_GAP_PT {
                gap_positions.push(largest_mid);
            }
        }

        // Need at least 12 gap-bearing lines to cluster — fewer is
        // statistical noise.
        if gap_positions.len() < 12 {
            return None;
        }

        // Cluster the gap positions with a 10 pt radius (tight; the
        // gutter is at one specific X with minor line-to-line drift).
        // Sliding-window two-pointer scan over the sorted positions —
        // both `left` and `right` only advance forward, so total
        // work is O(n) instead of the previous O(n²) pivot scan
        // (thesis-style PDFs with hundreds of gap-bearing rows pay
        // visibly in that nested loop).
        const CLUSTER_RADIUS_PT: f32 = 10.0;
        let mut sorted_gaps = gap_positions.clone();
        sorted_gaps.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        // Prefix sums let us read window-sum in O(1) given (left, right).
        let mut prefix: Vec<f32> = Vec::with_capacity(sorted_gaps.len() + 1);
        prefix.push(0.0);
        for &x in &sorted_gaps {
            prefix.push(prefix.last().unwrap() + x);
        }
        let mut best_size = 0usize;
        let mut best_center = 0.0_f32;
        let mut left = 0usize;
        let mut right = 0usize;
        for &pivot in &sorted_gaps {
            while left < sorted_gaps.len() && sorted_gaps[left] < pivot - CLUSTER_RADIUS_PT {
                left += 1;
            }
            while right < sorted_gaps.len() && sorted_gaps[right] <= pivot + CLUSTER_RADIUS_PT {
                right += 1;
            }
            let count = right - left;
            let sum = prefix[right] - prefix[left];
            if count > best_size {
                best_size = count;
                best_center = sum / count as f32;
            }
        }

        // Concentration: ≥ 70 % of gap-bearing lines cluster at the
        // same X. Distinguishes 2-col prose (one gutter) from
        // tables (gaps at several cell boundaries, lower
        // concentration).
        if best_size * 10 < gap_positions.len() * 7 {
            return None;
        }
        if best_size < 12 {
            return None;
        }
        if best_size * 5 < lines.len() {
            return None;
        }

        // Sanity: the gutter must lie comfortably inside the region.
        let gutter_offset = best_center - lines.x_min;
        if gutter_offset < region_width * 0.2 || gutter_offset > region_width * 0.8 {
            return None;
        }

        Some(best_center)
    }

    /// The first gutter of prose whose columns stand close together, where the
    /// detectors above find none: of three columns the widest gap of a line lies
    /// now in one gutter and now in the next, and lines that start further in or
    /// at other heights hide the two edges of two. Here a gutter is a place where
    /// lines start, one after the other, behind lines that end before it, and
    /// which hardly a line crosses. All of them are prose: the cells of a table
    /// hold fewer letters.
    fn first_gutter_of_prose(
        all_spans: &[TextSpan],
        indices: &[usize],
        region_kind: RegionKind,
    ) -> Option<f32> {
        /// Letters of a line in a narrow column, and lines that show an edge.
        const LETTERS: usize = 15;
        const LINES: usize = 8;
        /// How far before the gutter the lines of ragged text may end.
        const RAGGED_PT: f32 = 60.0;
        if indices.len() < 2 * LINES || region_kind != RegionKind::Prose {
            return None;
        }
        struct Run {
            left: f32,
            right: f32,
            letters: usize,
        }
        let mut shown: Vec<&TextSpan> = indices.iter().map(|&i| &all_spans[i]).collect();
        shown.retain(|s| !s.text.trim().is_empty());
        shown.sort_by(|a, b| crate::utils::safe_float_cmp(b.bbox.y, a.bbox.y));
        // Without the blanks at its end, which reach into the gutter.
        let right = |s: &TextSpan| {
            let (all, ink) = (s.text.chars().count(), s.text.trim_end().chars().count());
            s.bbox.left() + s.bbox.width * ink as f32 / all.max(1) as f32
        };
        let mut runs: Vec<Run> = Vec::new();
        for row in shown.chunk_by(|a, b| (a.bbox.y - b.bbox.y).abs() <= 1.5) {
            let mut row = row.to_vec();
            row.sort_by(|a, b| crate::utils::safe_float_cmp(a.bbox.x, b.bbox.x));
            let start = runs.len();
            for s in row {
                let letters = s.text.chars().filter(|c| c.is_letter()).count();
                match runs[start..].last_mut() {
                    Some(run) if s.bbox.left() - run.right < (0.6 * s.font_size).max(4.0) => {
                        run.right = run.right.max(right(s));
                        run.letters += letters;
                    }
                    _ => runs.push(Run {
                        left: s.bbox.left(),
                        right: right(s),
                        letters,
                    }),
                }
            }
        }
        let prose = || runs.iter().filter(|run| run.letters >= LETTERS);
        let mut lefts: Vec<f32> = prose().map(|run| run.left).collect();
        lefts.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
        let edges = lefts.chunk_by(|a, b| b - a <= 1.5);
        let gutter = edges.filter(|edge| edge.len() >= LINES).find(|edge| {
            let x = edge[0];
            let before = prose().filter(|run| run.right < x && run.right > x - RAGGED_PT);
            let over = runs
                .iter()
                .filter(|run| run.left < x - 8.0 && run.right >= x);
            let lines = edge.len().min(before.count());
            lines >= LINES && over.count() * 4 <= lines
        });
        gutter.map(|edge| edge[0] - 2.0)
    }

    /// Heuristic: does the region look like a single column of body text?
    ///
    /// Called **before** horizontal split attempts. When true, the region
    /// is returned as a single sorted group, bypassing both horizontal
    /// (column) and vertical (row) splits. This prevents XY-Cut from
    /// fragmenting body text at density dips caused by indentation or
    /// short last-lines.
    ///
    /// Detection: cluster spans into lines by rounded top-Y, then count
    /// lines that are both **wide** (extent ≥ 60% region width) and
    /// **dense** (covered ratio ≥ 80%). Body-text lines satisfy both.
    /// Aligned multi-column rows look "wide" because their extent spans
    /// the gutter, but fail the density check because the gutter is empty.
    fn is_single_column_region(&self, lines: &Lines) -> bool {
        if lines.runs.len() < 3 {
            return false;
        }
        let region_width = lines.width;
        if region_width <= 10.0 {
            return true;
        }

        // The lines hold both bbox.right and core_right for each span. bbox.right
        // can be over-estimated by extractors (trailing whitespace,
        // stretched advance widths) which makes multi-column lines look
        // like one wide continuous run; core_right (char_count × em) is
        // a conservative fallback used ONLY when adjacent bbox edges
        // overlap (a signal of bbox inflation).
        if lines.len() < 3 {
            return false;
        }

        // A real column gutter recurs at roughly the SAME X position
        // across multiple lines. Sparse title-page layouts (Title /
        // Subtitle / Byline) also have wide inter-word gaps, but their
        // gap positions are scattered — not a gutter. Collect all gap
        // positions (mid-gap X), then check whether a consistent cluster
        // of gap positions appears on ≥30% of lines.
        //
        // Gap uses bbox.right, but if adjacent bboxes OVERLAP (classic
        // signature of extractor-inflated bbox widths), re-check with
        // conservative core_right estimates so column detection is not
        // defeated by trailing whitespace inflation.
        let max_gap = self.min_valley_width;
        let mut gap_positions: Vec<f32> = Vec::new();
        for sorted in lines.sorted() {
            for w in sorted.windows(2) {
                let bbox_gap = w[1].left - w[0].right;
                let (effective_gap, gap_end_left) = if bbox_gap < 0.0 {
                    (w[1].left - w[0].core_right, w[0].core_right)
                } else {
                    (bbox_gap, w[0].right)
                };
                if effective_gap >= max_gap {
                    gap_positions.push((gap_end_left + w[1].left) * 0.5);
                }
            }
        }
        // Centered-block guard: a CENTERED title/subtitle/
        // byline block (each line horizontally centered, varying widths)
        // produces accidental gap clusters that look like a column
        // gutter — but it is NOT columnar, and treating it as columns
        // scrambles reading order ("Quarterly Inventory Review" centered
        // title read as 3 columns → "Quarterly" / "Spring" / ... ).
        //
        // The distinguishing signal: a REAL multi-column layout has the
        // left column starting at a consistent left edge across rows
        // (low variance of per-line leftmost x). Centered text has its
        // leftmost x scattered (each line centered with a different
        // width). Compute the spread of per-line leftmost edges; if it
        // is large relative to the region width, the block is centered,
        // not columnar, so do NOT treat the gap cluster as a gutter.
        // Centered iff the per-line leftmost edges do NOT share a common
        // left margin. A left-aligned layout (single column OR real
        // multi-column) has most rows starting at the same x (the left
        // margin), so the largest cluster of leftmost edges covers a
        // majority of lines. Centered text has each line's leftmost edge
        // scattered (different per line), so no cluster dominates.
        //
        // Using a cluster fraction (not raw spread) is robust to rows
        // that only contain right-column content — those push the spread
        // up but do not change the fact that the left margin still
        // dominates the remaining rows. (Raw spread mis-classified the
        // two-column test where the last row held only a right cell.)
        let looks_centered = {
            let mins: Vec<f32> = lines
                .drawn()
                .map(|line| line.iter().map(|run| run.left).fold(f32::MAX, f32::min))
                .collect();
            if mins.len() < 2 {
                false
            } else {
                let tol = 10.0_f32;
                // Largest count of leftmost-edges within ±tol of any single edge.
                // Sort once + binary-search the window instead of the O(k^2)
                // all-pairs scan; the max count is a multiset property so this is
                // identical to the pairwise version.
                let largest = {
                    let mut sorted = mins.clone();
                    sorted.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
                    sorted
                        .iter()
                        .map(|&a| {
                            let lo = sorted.partition_point(|&x| x < a - tol);
                            let hi = sorted.partition_point(|&x| x <= a + tol);
                            hi - lo
                        })
                        .max()
                        .unwrap_or(0)
                };
                // Centered when no left-margin cluster covers a majority.
                (largest as f32) < (mins.len() as f32) * 0.5
            }
        };

        // A SMALL centered block (title / subtitle / byline — few lines,
        // scattered leftmost edges) is treated as a single column so its
        // lines stay in top-to-bottom order and a centered multi-word
        // title is not split into per-word "columns". Gated
        // to <= 6 lines so it only catches title-page-style blocks: a
        // real multi-column body has many lines and is never classified
        // centered here (its left column starts at a consistent margin,
        // giving a small leftmost-spread anyway).
        if looks_centered && lines.len() <= 6 {
            return true;
        }

        // Cluster gap positions: count, for each observed gap, how many
        // other gaps fall within ±20pt. If any cluster contains gaps
        // from ≥30% of lines, it's a genuine column gutter.
        if !gap_positions.is_empty() && !looks_centered {
            let cluster_radius = 20.0_f32;
            // Require ≥3 gap positions (or 20% of lines, whichever is
            // larger) clustered within ±20pt. 20% accommodates pages
            // where header/footer/title rows dilute the body-line count
            // but a real multi-column body still dominates.
            let min_cluster = (3usize).max(lines.len() / 5);
            // Sort once + binary-search each gap's ±radius window instead of the
            // O(k^2) all-pairs scan. Returns false iff some gap's window holds
            // >= min_cluster gaps — identical to the pairwise version.
            let mut sorted_gaps = gap_positions.clone();
            sorted_gaps.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
            for &pos in &sorted_gaps {
                let lo = sorted_gaps.partition_point(|&p| p < pos - cluster_radius);
                let hi = sorted_gaps.partition_point(|&p| p <= pos + cluster_radius);
                if hi - lo >= min_cluster {
                    return false;
                }
            }
        }

        // With no column gutter found on any line, check that the majority
        // of lines are wide AND densely covered. This catches clean body
        // text where every line covers most of the region width.
        let width_threshold = region_width * 0.6;
        let mut wide_dense_lines = 0usize;
        for sorted in lines.sorted() {
            let extent_left = sorted.first().unwrap().left;
            let extent_right = sorted.iter().map(|run| run.right).fold(f32::MIN, f32::max);
            let extent = extent_right - extent_left;
            if extent < width_threshold {
                continue;
            }
            // Use core_right (char-count estimate) rather than bbox.right
            // for coverage. bbox.right is inflated by tab characters and
            // trailing whitespace — tab-expanded table rows would otherwise
            // score 100% coverage and be misidentified as dense body text.
            let mut covered = 0.0f32;
            let mut last_end = f32::MIN;
            for run in sorted {
                let effective_right = run.core_right.min(extent_right);
                let start = run.left.max(last_end);
                if effective_right > start {
                    covered += effective_right - start;
                    last_end = effective_right;
                }
            }
            if covered >= extent * 0.8 {
                wide_dense_lines += 1;
            }
        }
        wide_dense_lines * 2 >= lines.len()
    }

    /// Find vertical line (X-axis) split using index-based partitioning.
    ///
    /// Rejects lopsided splits where one side contains fewer than ~10% of
    /// the region's spans — those come from single-column pages where
    /// indentation or stray content creates a spurious density dip at
    /// one edge of the projection, not from a real column boundary.
    fn find_horizontal_split_indexed(
        &self,
        all_spans: &Runs,
        indices: &[usize],
    ) -> Option<(Vec<usize>, Vec<usize>)> {
        let (_, left, right) = self.find_horizontal_split_with_x(all_spans, indices)?;
        Some((left, right))
    }

    fn find_horizontal_split_with_x(
        &self,
        all_spans: &Runs,
        indices: &[usize],
    ) -> Option<(f32, Vec<usize>, Vec<usize>)> {
        let profile = self.horizontal_projection_indexed(all_spans, indices)?;

        // The corridor the cut is taken through: the profile's valley where
        // one was found, or a band the width of the valley floor around a
        // trough between two peaks.
        let found = self.find_valley(&profile, self.bump());
        let (split_x, corridor) = if let Some((vs, ve, vw)) = found {
            if vw < self.min_valley_width {
                return None;
            }
            let (lo, hi) = (profile.x_min + vs as f32, profile.x_min + ve as f32);
            ((lo + hi) / 2.0, (lo, hi))
        } else {
            let x = self.find_split_between_peaks(&profile)?;
            let half = self.min_valley_width / 2.0;
            (x, (x - half, x + half))
        };

        // Reject splits where either resulting sub-column would be
        // narrower than ~60 pt (about 6 body-text characters at
        // 10 pt). Without this check, XY-cut recursion sub-splits
        // a single body column into sliver sub-blocks at internal
        // whitespace valleys (paragraph indentation, justified-line
        // trailing gaps, isolated short words), turning what should
        // be a clean column-major emit of a multi-column page into
        // a band-chunked stream. PDF spec §9.4.4 mentions "natural
        // reading order" but does not mandate a
        // minimum column width; this is a descriptive heuristic —
        // a real body column holds at least ~6 characters.
        const MIN_RESULT_WIDTH_PT: f32 = 60.0;
        let mut left_x_min = f32::MAX;
        let mut left_x_max = f32::MIN;
        let mut right_x_min = f32::MAX;
        let mut right_x_max = f32::MIN;
        for &i in indices {
            let l = all_spans[i].bbox.left();
            let r = all_spans[i].bbox.right();
            if l < split_x {
                left_x_min = left_x_min.min(l);
                left_x_max = left_x_max.max(r);
            } else {
                right_x_min = right_x_min.min(l);
                right_x_max = right_x_max.max(r);
            }
        }
        let left_w = left_x_max - left_x_min;
        let right_w = right_x_max - right_x_min;
        if left_w < MIN_RESULT_WIDTH_PT || right_w < MIN_RESULT_WIDTH_PT {
            return None;
        }

        // A span the projection never counted leaves no ink in the density
        // array, so a "valley" can be an artefact of the exclusion rather
        // than a real corridor. `horizontal_projection_indexed` drops every
        // span wider than 55% of the region so that a banner headline does
        // not hide the columns beneath it. That is right — but only when the
        // banner is peeled off first. Cutting straight through a run that
        // physically crosses the corridor splits one printed line between two
        // groups and emits its halves far apart.
        //
        // ISO 32000-1:2008 §9.4.4 computes the glyph displacement along the
        // writing axis and sets the other axis's component to 0, so a
        // horizontal run occupies one unbroken interval in X. If that
        // interval covers the candidate corridor on both sides, the corridor
        // is not empty and there is no column boundary here. Refuse the cut;
        // the recursion falls back to a row split, which is what peels a
        // banner off the columns underneath it.
        //
        // The measurement uses the same core-width estimate as the
        // projection (character count x ~0.45 em, clamped to `bbox.right()`)
        // rather than the raw bbox, because extractor bboxes overreach to the
        // right on trailing whitespace and stretched advances. `STRADDLE_TOL`
        // keeps a one-glyph overhang from counting as a crossing.
        const STRADDLE_TOL: f32 = 10.0;
        let region_width = (left_x_max.max(right_x_max) - left_x_min.min(right_x_min)).max(1.0);
        let crosses: Vec<bool> = indices
            .iter()
            .map(|&i| {
                let s = &all_spans[i];
                let (l, r) = (s.bbox.left(), s.bbox.right());
                // Only spans the projection skipped can hide ink from it.
                if r - l <= region_width * 0.55 {
                    return false;
                }
                let core_right = all_spans.known[i].core_right.min(r);
                l < split_x - STRADDLE_TOL && core_right > split_x + STRADDLE_TOL
            })
            .collect();
        let crossing_count = crosses.iter().filter(|c| **c).count();
        // A crossing run alone is not enough to refuse the cut. A banner
        // headline sitting *above* two real columns crosses every candidate
        // corridor between them, and refusing there costs the column split on
        // ordinary two-column prose — which then reads row-major and glues a
        // hyphenated word to the facing column's continuation.
        //
        // Exactly one benign shape exists: a single banner over two columns
        // that run together down the page. Both halves of that matter.
        //
        // A corridor crossed again and again is not a corridor. A contents
        // page whose every subchapter title spans the measure crossed one
        // candidate 22 times; two columns of prose under one heading crossed
        // theirs once.
        //
        // And a real column runs most of the region's height, so two of them
        // are near-coextensive: the prose page's halves spanned 18..635 and
        // 20..635 of a 617 pt region. The bands this guard exists for do not —
        // a newspaper masthead's side holds a nameplate and a dateline over
        // 28% of the region, and a contents page's page-number column is a
        // short band nested inside the full-measure titles beside it.
        //
        // A single banner is measured as furniture, not as a member of the
        // column its left edge happens to land in. It is bucketed by that
        // edge like everything else, so its own height counted as that
        // column's and stretched the region both sides are scored against —
        // backwards for the one shape this allowance exists for. A banner
        // printed 35 pt above two 112 pt columns of equal height put the left
        // side at 152 pt of a 159 pt region and the right at 112, and the two
        // columns scored 70 % against each other when they are the same
        // height. The columns are what has to be near-coextensive.
        //
        // Only for a single crossing. Where a corridor is crossed again and
        // again the crossing runs ARE the page's content — a contents page's
        // full-measure titles are its column — so those keep their height.
        // A side that is nothing but the banner is not a column either.
        let banner_is_furniture = crossing_count == 1;
        let mut left_lo = f32::MAX;
        let mut left_hi = f32::MIN;
        let mut right_lo = f32::MAX;
        let mut right_hi = f32::MIN;
        let (mut left_n, mut right_n) = (0usize, 0usize);
        // The vertical extent of what each side holds BESIDES the crossing
        // runs, for the test below.
        let mut rows_left = (f32::MAX, f32::MIN);
        let mut rows_right = (f32::MAX, f32::MIN);
        for (&i, &crossing) in indices.iter().zip(crosses.iter()) {
            let b = &all_spans[i].bbox;
            let (lo, hi) = (b.y, b.y + b.height.abs());
            if !crossing {
                let side = if b.left() < split_x {
                    &mut rows_left
                } else {
                    &mut rows_right
                };
                side.0 = side.0.min(lo);
                side.1 = side.1.max(hi);
            }
            if banner_is_furniture && crossing {
                continue;
            }
            if b.left() < split_x {
                left_lo = left_lo.min(lo);
                left_hi = left_hi.max(hi);
                left_n += 1;
            } else {
                right_lo = right_lo.min(lo);
                right_hi = right_hi.max(hi);
                right_n += 1;
            }
        }
        // A corridor is a gutter only where the rows on either side of it
        // leave it empty. The profile's valley is where the density falls
        // under a fraction of the peak, and that is right for finding a
        // gutter beside a dense column — a stray stub or a folio in the
        // gutter must not hide it. But where one side of a region is much
        // denser than the other, a band holding a row or two of ordinary
        // words scores as a valley too, and the valley reaches into the
        // ragged line ends of the column beside it.
        //
        // Measured on the page that exposed it: a paragraph set one run per
        // word (the justifier's word gaps exceed the merge threshold) beneath
        // a letter-spaced listing and above the page's footnotes. The listing
        // and footnote rows made the left mass dense, and everything right of
        // x≈165 fell under the threshold: the valley ran 165..236, seventy
        // points wide, with `is`, `no` and `file` inside it on the
        // paragraph's own rows. Its centre landed in the word gap after `no`,
        // the full lines around it crossed the corridor, the two halves
        // measured 0.79 of the region — a column by the bar below — and the
        // cut was taken: `pro-` was emitted three lines from `ceeds`, and
        // `proceeds` left the page.
        //
        // What tells that corridor from a gutter is the rows. On every row
        // the corridor divides — a row with runs on both sides of it — the
        // corridor held letters: the paragraph's short words on its rows,
        // the listing's spaced glyphs on the rest. On the page's real gutter,
        // measured the same way, two of forty such rows hold letters in the
        // valley (a line end the valley's fringe reaches, a listing fragment)
        // and the rest hold nothing. A title set one run per word across the
        // head of a two-column paper puts words in its gutter on one row;
        // the thirty rows of column beneath it put nothing there. So the cut
        // is refused when the rows the corridor divides hold letters in it
        // on at least half of them, and on at least two. Digits alone do not
        // count: a folio or a verse number centred between two columns is
        // furniture in the gutter, not text across it.
        //
        // ISO 32000-1:2008 §9.4.4 (docs/spec/pdf.md:17396): a horizontal
        // run occupies one unbroken interval on the writing axis, so a run
        // of letters whose interval lies inside the corridor is proof there
        // is text there and no column boundary on that row.
        //
        // A row is divided by the corridor only when both its sides carry
        // letters, and the letters inside the corridor count only when they
        // continue the row's own text — a word space or less after the run
        // to their left. A chart beside a paragraph shares its rows and puts
        // an axis title in the corridor, but that title sits three or four
        // ems from the paragraph's line end; a column of tick numerals is
        // not the other half of a paragraph's lines at all. The paragraph
        // that exposed this has `no` five points after `is` and `file` ten
        // points after `no`: the corridor runs through the middle of a line.
        let band = |y: f32| (y / crate::utils::ROW_BAND_TOLERANCE_PT).round() as i32;
        let span_ink_right = |s: &TextSpan| -> f32 {
            let all = s.text.chars().count();
            let trimmed = s.text.trim_end().chars().count();
            if all == 0 || trimmed == 0 {
                return s.bbox.left();
            }
            let raw_right = if trimmed == all {
                s.bbox.right()
            } else if s.char_x_offsets.len() == all && s.char_widths.len() == all {
                let end = s.char_x_offsets[trimmed - 1] + s.char_widths[trimmed - 1];
                within(end, s.bbox.left(), s.bbox.right())
            } else {
                s.bbox.left() + s.bbox.width * (trimmed as f32 / all as f32)
            };
            let max_ink = s.bbox.left() + trimmed as f32 * (s.font_size * 0.70).max(3.5);
            raw_right.min(max_ink)
        };
        // Per row: (left, ink right, has letters, font size, is_crossing).
        // Include crossing spans so a long left-side prose run (>55% of measure)
        // followed by a short inline code/italic run at the right margin is still
        // recognised as one continuous divided row; standalone banner headings
        // have no right-side span and are skipped by `letters_left && letters_right`.
        let mut rows: std::collections::BTreeMap<i32, Vec<(f32, f32, bool, f32, bool)>> =
            std::collections::BTreeMap::new();
        for (&i, &crossing) in indices.iter().zip(crosses.iter()) {
            let s = &all_spans[i];
            if s.text.trim().is_empty() {
                continue;
            }
            let letters = s.text.chars().any(|c| c.is_letter());
            let ink_right = span_ink_right(s);
            rows.entry(band(s.bbox.y)).or_default().push((
                s.bbox.left(),
                ink_right,
                letters,
                s.font_size,
                crossing,
            ));
        }
        let (mut divided, mut divided_with_text) = (0usize, 0usize);
        let (mut bridged, mut filled) = (0usize, 0usize);
        let (mut left_of_it, mut right_of_it) = (0usize, 0usize);
        for runs in rows.values() {
            let letters_left = runs.iter().any(|r| r.2 && r.0 < split_x);
            let letters_right = runs.iter().any(|r| r.2 && r.0 >= split_x);
            left_of_it += usize::from(letters_left);
            right_of_it += usize::from(letters_right);
            let crossed = runs.iter().any(|r| r.0 < corridor.0 && r.1 > corridor.1);
            if !(letters_left && letters_right) {
                filled += usize::from(crossed);
                continue;
            }
            divided += 1;
            let continues_the_row = runs.iter().any(|r| {
                if r.4 || !r.2 || r.0 < corridor.0 || r.1 > corridor.1 {
                    return false;
                }
                let word_space = 1.5 * r.3;
                runs.iter()
                    .any(|l| !l.4 && l.1 <= r.0 + 0.5 && r.0 - l.1 <= word_space && l.0 < r.0)
            });
            // Single-column lines broken into adjacent spans by inline font
            // switches (italic/bold/monospace code) often span well past the
            // corridor rather than fitting inside it: the rightmost run starting
            // left of `split_x` either crosses `split_x` itself or stops within
            // one ordinary word space (`<= 0.75 em`) of the leftmost right-side
            // run. Real two-column gutters are at least ~1.0 em wide.
            let bridges_split = {
                let left_edge = runs
                    .iter()
                    .filter(|r| r.0 < split_x)
                    .max_by(|a, b| crate::utils::safe_float_cmp(a.1, b.1));
                let right_edge = runs
                    .iter()
                    .filter(|r| r.0 >= split_x)
                    .min_by(|a, b| crate::utils::safe_float_cmp(a.0, b.0));
                if let (Some(l), Some(r)) = (left_edge, right_edge) {
                    let em = l.3.max(r.3).max(1.0);
                    let word_gap = 0.75 * em;
                    l.1 >= split_x - word_gap && (r.0 - l.1) <= word_gap
                } else {
                    false
                }
            };
            divided_with_text += usize::from(continues_the_row);
            bridged += usize::from(continues_the_row || bridges_split);
            filled += usize::from(continues_the_row || bridges_split || crossed);
        }
        // Lines set in several fonts fill the corridor also on most rows of the
        // side that has fewer, and so do the headings over the points of a list. A
        // title or a box over both columns, set in several runs itself, does so on
        // its own few rows, and each column has many more.
        const ROWS_THAT_FILL_A_CORRIDOR: usize = 2;
        let fill = |rows: usize, of: usize| rows >= ROWS_THAT_FILL_A_CORRIDOR && rows * 2 >= of;
        if fill(divided_with_text, divided)
            || (fill(bridged, divided) && fill(filled, left_of_it.min(right_of_it)))
        {
            return None;
        }
        let region_height = (left_hi.max(right_hi) - left_lo.min(right_lo)).max(1.0);
        let shorter_side = (left_hi - left_lo).min(right_hi - right_lo);
        // A band that stops far short of the region is not a column. What
        // counts as "far short" cannot be a fifth, though: columns of running
        // text are only near-coextensive when nothing interrupts them. On a
        // news page a photograph, an advertisement or the end of the story
        // stops one column well above the other, and the two sides are then
        // genuinely uneven — one measured pair ran 749.6 pt against 597.6 pt
        // of a 755.6 pt region, a 0.79 ratio, while a second page's columns
        // sat at the same 0.79. Both are ordinary three-column news pages
        // whose columns this guard refused, taking no cut at all and leaving
        // the columns to be read across the page.
        //
        // The shapes the guard exists to refuse are far shorter than that: a
        // masthead's side, holding only a nameplate and a dateline, covers
        // 28% of the region, and a contents page's page-number column is a
        // short band nested inside the full-measure titles beside it.
        //
        // Nothing observed falls between those and a real column, and the
        // observed columns spread wider than any near-coextensive reading
        // admits — 0.746 and 0.480 on a two-column typescript, 0.79 on two
        // news pages. So the line is what separates a column from a band
        // rather than what separates a column from its neighbour: a column
        // covers at least half the region it is a column of; a run of
        // furniture beside one does not.
        //
        // Excluding the crossing runs from the two sides' extents was tried
        // instead, on the theory that several banners over real columns are
        // still furniture. It moves the run counts and not the extents — the
        // crossing runs are not what reaches furthest on either side — and
        // left every affected page exactly where it was.
        const COLUMN_HEIGHT_FRACTION: f32 = 0.5;
        let sides_are_columns =
            left_n > 0 && right_n > 0 && shorter_side >= region_height * COLUMN_HEIGHT_FRACTION;
        if crossing_count > 0 && !sides_are_columns {
            return None;
        }

        // Partition by span LEFT EDGE (where the glyphs actually start),
        // not bbox.right() and not center. Extractor bboxes overreach to
        // the right (trailing whitespace / stretched advance widths), and
        // for wide single-column body spans the center can also drift
        // past the split. Left edge is anchored to the true glyph start
        // and reliably places each span into its actual column.
        let (left, right): (Vec<usize>, Vec<usize>) = indices
            .iter()
            .partition(|&&i| all_spans[i].bbox.left() < split_x);

        if left.is_empty() || right.is_empty() {
            return None;
        }

        // Real column splits produce balanced partitions. A 95/5 split is
        // almost always from edge dips or stray content, not a column.
        let min_side = (indices.len() / 10).max(2);
        if left.len() < min_side || right.len() < min_side {
            return None;
        }

        // Table-row guard (#7 / PMC8025747). A genuine column gutter is a
        // vertical CORRIDOR: the left column's glyphs END before the gutter
        // and the right column's glyphs BEGIN after it, so the two sides are
        // X-disjoint. A data-table row, by contrast, starts at the left
        // margin but its cells run the FULL width of the region; partitioning
        // such rows by left edge throws the wide rows into `left` while the
        // right-hand cells (their own spans) land in `right`. Taking the cut
        // anyway slices the table's rows into shattered left/right cell groups
        // — the canonical PMC8025747 p2 failure (a prose column stacked above
        // a full-width data table), and the google_doc population-table hazard
        // the post-mortem at lines 73–101 records.
        //
        // Table-row SIGNATURE: SEVERAL left-side rows each span the ENTIRE
        // right column — their glyph content reaches past the right column's
        // far edge (`right_x_max`). A data table has MANY full-width rows (the
        // header and every data row run the whole region width), so when rows
        // are bucketed into `left` by their left edge, multiple of them blanket
        // the whole right column. By contrast:
        //   * a genuine left prose / reference column ENDS before the gutter,
        //     so its lines stop well short of `right_x_max` (never counted);
        //   * a single wide mis-split OCR line (alice) yields at most one or
        //     two straddling spans — never the recurring full-width pattern;
        //   * the single-column google_doc population table short-circuits at
        //     `is_single_column_region` and never reaches here.
        // Requiring ≥ 3 such rows is what isolates the real table from those
        // cases, so the guard is SUBTRACTIVE: it only ever REJECTS a column
        // cut that would shred a table (the recursion then falls back to a row
        // cut and reads the table row-major), never adds or reorders anything.
        //
        // `core_right` (left edge + char count × ~0.5 em, capped at
        // `bbox.right`) is used instead of `bbox.right` alone so
        // trailing-whitespace / advance-width bbox inflation on a real left
        // column's last word is not mistaken for a glyph crossing the gutter.
        // `overlap_tol` (~ one body em) lets a single straddling glyph slip
        // past.
        let mut right_x_max = f32::MIN;
        let mut max_font = 0.0f32;
        for &i in &right {
            right_x_max = right_x_max.max(all_spans[i].bbox.right());
            max_font = max_font.max(all_spans[i].bbox.height.abs());
        }
        let overlap_tol = max_font.max(10.0);
        // A row that blankets the right column is only evidence of a TABLE if
        // the right column has something on that row. A table row does — its
        // right-hand cells are their own spans at the same y. A full-measure
        // BAND does not: a title, heading, abstract or caption spanning the
        // measure is alone on its row, and the spans bucketed into `right` sit
        // above or below it.
        //
        // Without this the guard mistakes ordinary two-column furniture for a
        // table. A journal page's title, authors, abstract, running head and
        // captions all blanket the right column, three of them are enough to
        // refuse the cut, and the body then reads as one leaf spanning the
        // page — every physical row emitted as one line, splicing the columns
        // into each other.
        //
        // A row's other cells need not land in `right` to exist. Where the
        // split falls to the RIGHT of a row's first cell boundary — a contents
        // page's section numbers, a schedule's label column — the row's own
        // stub is bucketed into `left` beside the full-measure run it labels,
        // and the run is the rest of the row. Reading only `right` for company
        // makes the guard blind to exactly the rows it exists to protect: a
        // contents page's `10.3.1` rail was cut away from its titles and the
        // titles re-emitted a column-run later with no numbers on them.
        //
        // So a blanketing run is furniture only when it is ALONE on its row:
        // nothing in `right` shares its band, AND nothing on that band is
        // printed to its left. A title, abstract or caption spanning the
        // measure satisfies both — it is the first and only thing on its row.
        // A labelled row satisfies neither.
        let place = |i: usize| {
            let b = &all_spans[i].bbox;
            let band = (b.y / crate::utils::ROW_BAND_TOLERANCE_PT).round() as i32;
            (band, b.left())
        };
        let full_width: Vec<usize> = left
            .iter()
            .copied()
            .filter(|&i| {
                let s = &all_spans[i];
                // Count EVERY character, not just the non-whitespace ones. An
                // inter-word space consumes an advance exactly as a glyph does,
                // so excluding spaces under-measures justified prose by about a
                // ninth of its width — enough that a full-measure body line
                // reaching the right margin scored short of it and was not
                // counted. Clamping to `bbox.right()` keeps the estimate from
                // over-reaching instead: the result is never wider than the ink
                // actually is, which is what the trailing-whitespace concern
                // above is really about.
                let chars = s.text.chars().count().max(1) as f32;
                let approx_char_width = (s.font_size * 0.45).max(2.5);
                let core_right = (s.bbox.left() + chars * approx_char_width).min(s.bbox.right());
                core_right >= right_x_max - overlap_tol
            })
            .collect();
        // The count has to be read against the side it came from, not on its
        // own: three rows out of a hundred is a heading, a footnote and a
        // caption over two columns of prose, and vetoing there costs those
        // columns their cut and leaves them read across the page.
        //
        // The threshold is bounded on both sides by measurement, and the window
        // is narrow:
        //
        //   3 of 100 left rows (0.03) — a two-column page carrying a heading,
        //     a footnote and a caption. Must NOT veto.
        //   6 of 49 left rows (0.122) — a contents page whose shallower entries
        //     run from title through dot leader to page number, reaching across
        //     the channel the deeper entries' indentation opens. Must veto, or
        //     the page reads as a rail of bare section numbers followed by
        //     titles with no numbers on them.
        //
        // A tenth sits between them. Nothing observed falls in the gap.
        //
        // The count still has to clear 3 in absolute terms, so a short region
        // whose two or three lines happen to be wide cannot veto on a fraction
        // alone.
        const TABLE_ROW_SHARE: f32 = 0.10;
        let table_shaped =
            |rows: usize| rows >= 3 && rows as f32 >= left.len() as f32 * TABLE_ROW_SHARE;
        // Too few runs over both columns are too few with company, too.
        if table_shaped(full_width.len())
            && table_shaped(accompanied(&full_width, &left, &right, place))
        {
            // Several left rows, and a real share of them, each blanket the
            // right column ⇒ this is a table-row slice, not a column gutter.
            // Don't take the column cut; the recursion falls back to a row
            // (horizontal) split and reads the table row-major.
            return None;
        }

        Some((split_x, left, right))
    }

    /// Fallback column split: find the deepest trough between the two
    /// strongest density peaks. Used when the standard valley detection
    /// fails because narrow table-cell spans partially fill the gutter.
    ///
    /// Returns the split X coordinate (absolute, not relative to x_min) if
    /// a genuine trough exists — i.e., the minimum between the peaks is ≤
    /// 50% of the weaker peak density.
    fn find_split_between_peaks(&self, profile: &ProjectionProfile) -> Option<f32> {
        let density = &profile.density;
        let n = density.len();
        if n < 3 {
            return None;
        }

        // Smooth with a small box filter (window = min_valley_width) to
        // average out individual narrow peaks before finding mass centres.
        let smooth_window = (self.min_valley_width as usize).max(3);
        let half = smooth_window / 2;

        // Smooth into a reused thread-local buffer instead of a fresh `Vec` per
        // failed-valley node. Window-mean is unchanged. (Confirmed not a source
        // of the p.692 non-determinism: the buffer is cleared+refilled to exactly
        // `n` each call and never read out of range.)
        thread_local! {
            static SMOOTH_SCRATCH: std::cell::RefCell<Vec<f32>> =
                const { std::cell::RefCell::new(Vec::new()) };
        }
        SMOOTH_SCRATCH.with(|cell| {
            let mut smoothed = cell.borrow_mut();
            smooth(density, half, &mut smoothed);

            // Find the strongest peak in each half. Use `safe_float_cmp` for
            // NaN-safe total ordering — matches the comparator used elsewhere
            // in the reading-order code so `density` sentinel values can't
            // reach a `partial_cmp` that maps them to `Equal`.
            let mid = n / 2;
            let left_peak =
                (0..mid).max_by(|&a, &b| crate::utils::safe_float_cmp(smoothed[a], smoothed[b]))?;
            let right_peak =
                (mid..n).max_by(|&a, &b| crate::utils::safe_float_cmp(smoothed[a], smoothed[b]))?;

            if smoothed[left_peak] == 0.0 || smoothed[right_peak] == 0.0 {
                return None;
            }

            // Find the minimum density in the interior between the two peaks.
            let search_start = left_peak.min(right_peak) + 1;
            let search_end = left_peak.max(right_peak);
            if search_start >= search_end {
                return None;
            }

            let trough_pos = (search_start..search_end)
                .min_by(|&a, &b| crate::utils::safe_float_cmp(smoothed[a], smoothed[b]))?;

            // Only use if trough is a genuine valley: ≤ 50% of the weaker peak.
            let weaker_peak = smoothed[left_peak].min(smoothed[right_peak]);
            if smoothed[trough_pos] > weaker_peak * 0.5 {
                return None;
            }

            // Trough must be at least min_valley_width from both edges.
            if trough_pos < self.min_valley_width as usize
                || trough_pos + self.min_valley_width as usize > n
            {
                return None;
            }

            Some(profile.x_min + trough_pos as f32)
        })
    }

    /// Find horizontal line (Y-axis) split using index-based partitioning.
    ///
    /// Returns `(above, below)` where `above` holds spans whose rectangle
    /// edge is at larger Y (higher on page in PDF coordinates) and must be
    /// processed first in reading order. PDF Spec ISO 32000-1:2008 §8.3.2.3
    /// defines the default user-space coordinate system with origin at the
    /// lower-left corner and Y increasing upward.
    fn find_vertical_split_indexed(
        &self,
        all_spans: &[TextSpan],
        indices: &[usize],
        bridge: usize,
    ) -> Option<(Vec<usize>, Vec<usize>)> {
        let profile = self.vertical_projection_indexed(all_spans, indices)?;
        let (valley_start, valley_end, valley_width) = self.find_valley(&profile, bridge)?;

        if valley_width < self.min_valley_width {
            return None;
        }

        let split_y = profile.y_min + (valley_start + valley_end) as f32 / 2.0;

        // `Rect::top()` returns `self.y`, the SMALLER Y coordinate of the
        // normalized rectangle — the method name follows a screen-coordinate
        // convention (Y grows downward) but PDF user space has Y growing
        // upward, so in PDF terms `bbox.top()` is actually the LOWER edge of
        // the glyph's bounding box. The predicate `bbox.top() >= split_y`
        // therefore classifies a span into `above` only when its *lowest*
        // point is already above the split line, i.e. the entire span sits
        // above the cut. Since `split_y` is the midpoint of a horizontal
        // projection valley (an empty band by construction), spans should
        // not straddle it in practice; any that do (e.g. a tall header
        // glyph whose ascenders dip into the valley) fall into `below`.
        let (above, below): (Vec<usize>, Vec<usize>) = indices
            .iter()
            .partition(|&&i| all_spans[i].bbox.top() >= split_y);

        if above.is_empty() || below.is_empty() {
            return None;
        }

        // Row (vertical) splits legitimately produce singleton top
        // partitions for lone headers/titles, so we accept down to 1
        // span per side. The column (horizontal) split is stricter since
        // single-span columns are almost always spurious.
        let min_side = (indices.len() / 10).max(1);
        if above.len() < min_side || below.len() < min_side {
            return None;
        }

        Some((above, below))
    }

    /// Calculate horizontal projection profile from indexed spans.
    fn horizontal_projection_indexed(
        &self,
        all_spans: &Runs,
        indices: &[usize],
    ) -> Option<ProjectionProfile> {
        if indices.is_empty() {
            return None;
        }

        let mut x_min = f32::MAX;
        let mut x_max = f32::MIN;
        let mut y_min = f32::MAX;
        let mut y_max = f32::MIN;

        for &i in indices {
            let span = &all_spans[i];
            x_min = x_min.min(span.bbox.left());
            x_max = x_max.max(span.bbox.right());
            y_min = y_min.min(span.bbox.top());
            y_max = y_max.max(span.bbox.bottom());
        }

        let width = (x_max - x_min).ceil() as usize;
        if width > MAX_PROJECTION_SIZE {
            log::warn!(
                "XY-cut: horizontal projection width {} exceeds MAX_PROJECTION_SIZE {}, skipping region (degenerate CTM?)",
                width,
                MAX_PROJECTION_SIZE
            );
            return None;
        }
        let mut density = vec![0.0; width];

        // Text extractors frequently over-estimate span bbox widths
        // (trailing whitespace, stretched advance widths). That makes a
        // full-width projection falsely fill the inter-column gutter on
        // multi-column pages. We project each span's TEXT CORE footprint
        // anchored to its LEFT edge (where glyphs actually start), with
        // length proportional to character count. The left edge is
        // reliable; the right edge is not.
        //
        // Additionally, spans whose core width exceeds 55% of the region
        // width are full-width elements (section headers, figure captions,
        // table titles) that span both columns. Including them fills the
        // inter-column gutter in the density array and prevents valley
        // detection. They are excluded from the projection; the column
        // split boundary will still assign them correctly by left edge.
        let region_width = (x_max - x_min).max(1.0);
        for &i in indices {
            let span = &all_spans[i];
            let height = span.bbox.bottom() - span.bbox.top();
            let known = &all_spans.known[i];
            let span_width = span.bbox.right() - span.bbox.left();
            // Skip full-width elements (captions, headers, table rows) whose
            // bbox spans more than 55% of the region — they fill the gutter.
            if span_width > region_width * 0.55 {
                continue;
            }
            // Skip isolated single-character/digit spans (table cell values
            // like 'G', 'T', '1', 'A') that scatter across the full X range
            // and fill the column gutter in the density profile. Body text
            // spans always contain multiple characters.
            if known.letters < 2 {
                continue;
            }
            let core_left = span.bbox.left();
            let core_right = known.core_right.min(span.bbox.right());
            let x_start = (core_left - x_min).max(0.0).ceil() as usize;
            let x_end = (core_right - x_min).ceil() as usize;

            for j in x_start..x_end.min(width) {
                density[j] += height;
            }
        }

        Some(ProjectionProfile {
            density,
            x_min,
            y_min,
        })
    }

    /// Calculate vertical projection profile from indexed spans.
    fn vertical_projection_indexed(
        &self,
        all_spans: &[TextSpan],
        indices: &[usize],
    ) -> Option<ProjectionProfile> {
        if indices.is_empty() {
            return None;
        }

        let mut x_min = f32::MAX;
        let mut x_max = f32::MIN;
        let mut y_min = f32::MAX;
        let mut y_max = f32::MIN;

        for &i in indices {
            let span = &all_spans[i];
            x_min = x_min.min(span.bbox.left());
            x_max = x_max.max(span.bbox.right());
            y_min = y_min.min(span.bbox.top());
            y_max = y_max.max(span.bbox.bottom());
        }

        let height = (y_max - y_min).ceil() as usize;
        if height > MAX_PROJECTION_SIZE {
            log::warn!(
                "XY-cut: vertical projection height {} exceeds MAX_PROJECTION_SIZE {}, skipping region (degenerate CTM?)",
                height,
                MAX_PROJECTION_SIZE
            );
            return None;
        }
        let mut density = vec![0.0; height];

        for &i in indices {
            let span = &all_spans[i];
            let y_start = (span.bbox.top() - y_min).max(0.0).ceil() as usize;
            let y_end = (span.bbox.bottom() - y_min).ceil() as usize;
            let w = span.bbox.right() - span.bbox.left();

            for j in y_start..y_end.min(height) {
                density[j] += w;
            }
        }

        Some(ProjectionProfile {
            density,
            x_min,
            y_min,
        })
    }

    /// The largest bump that splits no valley (half the smallest one): a callout box or a small figure in the gutter
    /// between two columns.
    fn bump(&self) -> usize {
        (self.min_valley_width / 2.0).ceil() as usize
    }

    /// Find the widest valley (white space gap) in projection profile.
    ///
    /// Only considers INTERIOR valleys — gaps sandwiched between two
    /// non-empty regions. Leading/trailing empty bands (margin space
    /// outside the actual content extent) are ignored; they represent
    /// page margins, not column gutters, and picking them would produce
    /// meaningless splits.
    ///
    /// Two valleys with no more than `bridge` between them are one.
    fn find_valley(
        &self,
        profile: &ProjectionProfile,
        bridge: usize,
    ) -> Option<(usize, usize, f32)> {
        if profile.density.is_empty() {
            return None;
        }

        // Find peak density
        let peak = profile.density.iter().copied().fold(0.0, f32::max);

        if peak == 0.0 {
            return None;
        }

        // Find the content extent (first and last non-empty positions).
        // Valleys outside this extent are leading/trailing margins.
        let first_nonzero = profile.density.iter().position(|&d| d > 0.0)?;
        let last_nonzero = profile.density.iter().rposition(|&d| d > 0.0)?;

        // Find valleys (regions below threshold)
        let threshold = peak * self.valley_threshold;
        let mut valleys = Vec::new();
        let mut in_valley = false;
        let mut valley_start = 0;

        for (i, &density) in profile.density.iter().enumerate() {
            if density < threshold {
                if !in_valley {
                    valley_start = i;
                    in_valley = true;
                }
            } else if in_valley {
                valleys.push((valley_start, i));
                in_valley = false;
            }
        }

        if in_valley {
            valleys.push((valley_start, profile.density.len()));
        }

        let interior: Vec<(usize, usize)> = valleys
            .into_iter()
            .filter(|&(start, end)| start > first_nonzero && end <= last_nonzero + 1)
            .collect();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(interior.len());
        for seg in interior {
            if let Some(last) = merged.last_mut() {
                if seg.0 <= last.1 + bridge {
                    last.1 = last.1.max(seg.1);
                    continue;
                }
            }
            merged.push(seg);
        }
        merged
            .into_iter()
            .map(|(start, end)| (start, end, (end - start) as f32))
            .max_by(|a, b| crate::utils::safe_float_cmp(a.2, b.2))
    }

    /// Sort indices in reading order (top-to-bottom, left-to-right).
    ///
    /// The row key is the baseline, banded, rather than `bbox.top()` compared
    /// for exact equality. Two things were wrong with the old key. Exact
    /// equality is not a row test at all — any sub-point difference put two
    /// glyphs of one line into different "rows", so the `x` tiebreak never
    /// ran and the order degenerated to a pure descending sort; on an OCR text
    /// layer, whose per-word baselines jitter by a couple of points, that
    /// emitted whole lines backwards. And `top()` is the wrong edge: it moves
    /// with the font size, so on a line mixing a 2 pt punctuation span with an
    /// 8 pt word the tops differ by more than the line spacing while the
    /// baselines agree to a fraction of a point. ISO 32000-1:2008 §9.4.4 puts
    /// the glyph displacement along the writing axis, which makes the baseline
    /// — not the ascender — what identifies a line.
    ///
    /// `row_aware_span_cmp` is the same comparator the single-column geometric
    /// path already uses, and its `i32` band key keeps the ordering a valid
    /// total order.
    fn sort_indices(&self, all_spans: &[TextSpan], indices: &[usize]) -> Vec<usize> {
        let row_baseline = crate::utils::snap_baselines_to_rows(all_spans, indices);
        // Sort positions within `indices`, because `row_baseline` is parallel
        // to `indices` rather than to `all_spans`.
        let mut order: Vec<usize> = (0..indices.len()).collect();
        order.sort_by(|&a, &b| {
            // Band and x from the row key; the last word goes to the baseline
            // the page draws. Two spans sharing a row key compare equal on any
            // tiebreak taken from that key, which would leave their order to
            // the sequence they arrived in.
            crate::utils::row_band_then_x_axis(
                all_spans[indices[a]].rotation_degrees,
                row_baseline[a],
                all_spans[indices[a]].bbox.left(),
                all_spans[indices[b]].rotation_degrees,
                row_baseline[b],
                all_spans[indices[b]].bbox.left(),
            )
            .then_with(|| {
                crate::utils::safe_float_cmp(
                    all_spans[indices[b]].bbox.y,
                    all_spans[indices[a]].bbox.y,
                )
            })
        });
        order.into_iter().map(|k| indices[k]).collect()
    }
}

/// Internal projection profile representation.
struct ProjectionProfile {
    /// Density values (height or width accumulated per bin)
    density: Vec<f32>,

    /// Origin coordinates
    x_min: f32,
    y_min: f32,
}

impl ReadingOrderStrategy for XYCutStrategy {
    fn apply(
        &self,
        mut spans: Vec<TextSpan>,
        context: &ReadingOrderContext,
    ) -> Result<Vec<OrderedTextSpan>> {
        // Modified by DocTwill: what was typed above or below all words of the page itself is in
        // none of its columns. Each part is cut on its own.
        let [above, below] = crate::extractors::forms::take_outside(&mut spans);
        let mut ordered = Vec::with_capacity(above.len() + spans.len() + below.len());
        let mut first = 0;
        for part in [above, spans, below] {
            if part.is_empty() {
                continue;
            }
            let make = || self.groups_of(&part);
            let groups = match &context.divided {
                Some(last) => last.groups(context.page_number, &part, make),
                None => make(),
            };
            // Moves spans out by index (no extra clone)
            let mut slots: Vec<Option<TextSpan>> = part.into_iter().map(Some).collect();
            for (group_idx, group) in groups.iter().enumerate() {
                for &i in group {
                    if let Some(span) = slots[i].take() {
                        let (order, info) = (ordered.len(), ReadingOrderInfo::xycut());
                        let span = OrderedTextSpan::with_info(span, order, info);
                        ordered.push(span.with_group(first + group_idx));
                    }
                }
            }
            first += groups.len();
        }
        Ok(ordered)
    }

    fn name(&self) -> &'static str {
        "XYCutStrategy"
    }
}

impl XYCutStrategy {
    /// The groups of a region in reading order.
    fn groups_of(&self, spans: &[TextSpan]) -> Vec<Vec<usize>> {
        // (#543): detect multi-line heading runs and route the
        // partition through synthetic-span space so the splitter treats
        // each wrapped heading as a single atomic block. When no
        // headings are found we use the original index-only path that
        // avoids span clones during recursion.
        let mut heading_runs = self.find_heading_runs(spans);
        // Modified by DocTwill: no column begins between a label and its field.
        let labelled = crate::extractors::forms::with_labels(spans);
        if !labelled.is_empty() {
            let taken = heading_runs.iter().flat_map(|run| &run.span_indices);
            let taken: HashSet<usize> = taken.copied().collect();
            let free = |run: &Vec<usize>| !run.iter().any(|i| taken.contains(i));
            heading_runs.extend(
                labelled
                    .into_iter()
                    .filter(free)
                    .map(|span_indices| HeadingRun {
                        combined_bbox: union_bboxes(spans, &span_indices),
                        span_indices,
                    }),
            );
        }

        if heading_runs.is_empty() {
            let indices: Vec<usize> = (0..spans.len()).collect();
            self.partition_indexed(spans, &indices)
        } else {
            let (synthetic, synthetic_origin) = self.synthesize_for_partition(spans, &heading_runs);
            let synth_indices: Vec<usize> = (0..synthetic.len()).collect();
            let synth_groups = self.partition_indexed(&synthetic, &synth_indices);
            // Project synthetic-space groups back to ORIGINAL-span
            // indices (so the move-out below works on the input Vec).
            synth_groups
                .into_iter()
                .map(|group| {
                    let mut out = Vec::with_capacity(group.len());
                    for synth_idx in group {
                        out.extend(synthetic_origin[synth_idx].iter().copied());
                    }
                    out
                })
                .collect()
        }
    }
}

/// How many of these runs of the left side of a cut have company on their row: a run of the right side, or one of
/// the left side that begins before them. `place` gives the row of a run and where it begins.
fn accompanied(
    runs: &[usize],
    left: &[usize],
    right: &[usize],
    place: impl Fn(usize) -> (i32, f32),
) -> usize {
    let beside: HashSet<i32> = right.iter().map(|&i| place(i).0).collect();
    let mut starts: HashMap<i32, f32> = HashMap::new();
    for &i in left {
        let (row, x) = place(i);
        let first = starts.entry(row).or_insert(x);
        *first = first.min(x);
    }
    let company = |&&i: &&usize| {
        let (row, x) = place(i);
        beside.contains(&row) || starts.get(&row).is_some_and(|&first| first < x)
    };
    runs.iter().filter(company).count()
}

/// How many of these sorted places lie around one of them, for the first one that has the most, and the
/// middle of those.
fn densest(places: &[f32], radius: f32) -> (usize, f32) {
    let (mut most, mut centre) = (0, 0.0_f32);
    for &pivot in places {
        let (low, high) = (pivot - radius, pivot + radius);
        let from = places.partition_point(|x| *x < low);
        let near = &places[from..places.partition_point(|x| *x <= high).max(from)];
        if near.len() > most {
            most = near.len();
            centre = near.iter().fold(0.0_f32, |sum, x| sum + x) / near.len() as f32;
        }
    }
    (most, centre)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    #[test]
    fn the_densest_place_is_the_one_that_a_look_at_all_pairs_finds() {
        let mut state = 3_u64;
        let mut below = |n: u64| {
            state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        for _ in 0..2000 {
            let (n, wide) = (below(60), 1 + below(4000));
            let mut places: Vec<f32> = (0..n).map(|_| below(wide) as f32 * 0.37 - 50.0).collect();
            places.sort_by(|a, b| crate::utils::safe_float_cmp(*a, *b));
            let (mut most, mut centre) = (0, 0.0_f32);
            for &pivot in &places {
                let (mut count, mut sum) = (0, 0.0_f32);
                for &x in &places {
                    if x >= pivot - 10.0 && x <= pivot + 10.0 {
                        count += 1;
                        sum += x;
                    }
                }
                if count > most {
                    (most, centre) = (count, sum / count as f32);
                }
            }
            let found = densest(&places, 10.0);
            assert_eq!((found.0, found.1.to_bits()), (most, centre.to_bits()));
        }
    }

    #[test]
    fn the_runs_with_company_are_those_that_a_look_at_all_pairs_finds() {
        let mut state = 5_u64;
        let mut below = |n: u64| {
            state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        for _ in 0..2000 {
            let (n, rows) = (below(40), 1 + below(60));
            let places: Vec<(i32, f32)> = (0..n)
                .map(|_| (below(rows) as i32 - 9, below(12) as f32 * 7.5))
                .collect();
            let place = |i: usize| places[i];
            let (left, right): (Vec<usize>, Vec<usize>) =
                (0..places.len()).partition(|&i| places[i].1 < 45.0);
            let wide: Vec<usize> = left.iter().copied().filter(|_| below(3) > 0).collect();
            let company = |i: &&usize| {
                let (row, x) = places[**i];
                let before = |j: &usize| places[*j].0 == row && places[*j].1 < x;
                right.iter().any(|&j| places[j].0 == row) || left.iter().any(before)
            };
            let all_pairs = wide.iter().filter(company).count();
            assert_eq!(accompanied(&wide, &left, &right, place), all_pairs);
        }
    }

    fn span(text: &str, x: f32, y: f32, w: f32, fs: f32, seq: usize) -> TextSpan {
        TextSpan {
            text: text.to_string(),
            bbox: Rect::new(x, y, w, fs),
            font_size: fs,
            sequence: seq,
            ..TextSpan::default()
        }
    }

    /// The names of lines, each its first word, in the order in which they are
    /// read; a name that follows itself is told once.
    fn told(spans: Vec<TextSpan>) -> Vec<String> {
        let ordered = XYCutStrategy::default()
            .apply(spans, &ReadingOrderContext::new())
            .unwrap();
        let first = |s: &OrderedTextSpan| s.span.text.split(' ').next().map(str::to_owned);
        let mut names: Vec<String> = ordered.iter().filter_map(first).collect();
        names.dedup();
        names
    }

    #[test]
    fn a_region_has_its_lines_from_the_lowest_up_each_in_both_orders() {
        let spans = [
            span("the end", 90.0, 700.2, 40.0, 10.0, 0),
            span("lower", 30.0, 650.0, 200.0, 10.0, 1),
            span("the start", 20.0, 699.8, 50.0, 10.0, 2),
            span("not asked for", 0.0, 675.0, 900.0, 10.0, 3),
        ];
        let runs = Runs::of(&spans);
        let lines = Lines::of(&runs, &[0, 1, 2]);
        assert_eq!((lines.len(), lines.x_min, lines.width), (2, 20.0, 210.0));
        let lefts = |line: &[Placed]| line.iter().map(|run| run.left).collect::<Vec<_>>();
        assert_eq!(
            lines.drawn().map(lefts).collect::<Vec<_>>(),
            [vec![30.0], vec![90.0, 20.0]]
        );
        assert_eq!(
            lines.sorted().map(lefts).collect::<Vec<_>>(),
            [vec![30.0], vec![20.0, 90.0]]
        );
        // Without the blank the end has six letters, of 0.45 times the size each.
        let end = lines.sorted().last().unwrap()[1];
        assert_eq!((end.letters, end.core_right), (6, 90.0 + 6.0 * 4.5));
    }

    #[test]
    fn a_letter_with_its_accent_is_one_letter() {
        let run = |text: &str| TextSpan {
            text: text.into(),
            font_size: 10.0,
            ..Default::default()
        };
        let runs = [
            run("K"),
            run("K\u{303}"),
            run("x\u{20d7}"),
            run("\u{915}\u{93e}"),
        ];
        let letters: Vec<usize> = Runs::of(&runs)
            .known
            .iter()
            .map(|run| run.letters)
            .collect();
        // The sign of a vowel in Hindi has a place of its own.
        assert_eq!(letters, [1, 1, 1, 2]);
    }

    #[test]
    fn sums_that_grow_together_have_the_bits_of_sums_one_after_the_other() {
        for n in [1_usize, 2, 14, 15, 16, 40, 613] {
            // Terms of very different size: the order of the additions shows.
            let term = |i: usize| ((i * 7919 % 1009) as f32 * 0.1).exp2() % 1e6;
            let density: Vec<f32> = (0..n).map(term).collect();
            let mut smoothed = vec![1.0; 3];
            smooth(&density, 7, &mut smoothed);
            let one_by_one = (0..n).map(|i| {
                let near = &density[i.saturating_sub(7)..(i + 8).min(n)];
                let mut sum = 0.0_f32;
                near.iter().for_each(|term| sum += term);
                (sum / near.len() as f32).to_bits()
            });
            let bits: Vec<u32> = smoothed.iter().map(|mean| mean.to_bits()).collect();
            assert_eq!(bits, one_by_one.collect::<Vec<_>>(), "{n} points");
        }
    }

    #[test]
    fn a_title_in_several_fonts_does_not_join_the_columns_below_it() {
        // Boxes of a public form. The second run of each title line starts in the
        // corridor between the columns, and hardly another line has text on both
        // sides of it, since the columns stand at heights of their own.
        let boxes = [
            ("title", 55, 36.0, 591.9, 290.7),
            ("title", 44, 327.5, 591.9, 251.8),
            ("title", 68, 152.4, 547.2, 358.3),
            ("title", 14, 510.8, 547.2, 68.5),
            ("east", 51, 324.0, 464.7, 254.9),
            ("west", 14, 36.0, 463.0, 71.0),
            ("west", 33, 36.0, 242.2, 163.0),
            ("east", 48, 342.1, 225.5, 236.9),
            ("west", 45, 36.0, 219.3, 254.9),
            ("east", 35, 401.6, 211.7, 177.4),
            ("west", 50, 36.0, 205.5, 254.9),
            ("east", 11, 521.4, 184.1, 57.7),
            ("west", 47, 36.0, 177.9, 254.9),
            ("east", 18, 342.1, 170.3, 83.3),
            ("west", 8, 36.0, 164.1, 41.5),
        ];
        let spans = boxes.iter().zip(0..);
        let spans = spans.map(|(&(name, letters, x, y, width), seq)| {
            let line = format!(
                "{name} of a line that goes on in the next one, below it or right beside it"
            );
            let size = if name == "title" { 13.0 } else { 12.0 };
            span(&line[..letters], x, y, width, size, seq)
        });
        assert_eq!(told(spans.collect()), ["title", "west", "east"]);
    }

    #[test]
    fn three_columns_with_little_space_between_them_are_read_one_by_one() {
        // Each column stands a little lower than the one before it, so that no
        // two of them share a line, and the space between them is narrower than a
        // valley of the page has to be.
        let mut spans = Vec::new();
        for row in 0..30 {
            for (column, name) in ["one", "two", "three"].iter().enumerate() {
                let text = format!("{name} line of a story that goes on below");
                let x = 48.0 + 175.3 * column as f32;
                let y = 700.0 - 10.6 * row as f32 - 1.8 * column as f32;
                spans.push(span(&text, x, y, 169.3, 9.0, spans.len()));
            }
        }
        assert_eq!(told(spans), ["one", "two", "three"]);
    }

    #[test]
    fn columns_of_small_letters_are_not_cut_into_blocks() {
        // The lines are lower than a box that the white of a gutter goes around.
        let mut spans = Vec::new();
        for (name, x) in [("west", 313.0), ("east", 440.0)] {
            for row in 0..40 {
                let y = 700.0 - 11.0 * row as f32;
                let text = format!("{name} line of a story that goes on");
                spans.push(span(&text, x, y, 109.0, 7.0, spans.len()));
            }
        }
        assert_eq!(told(spans), ["west", "east"]);
    }

    #[test]
    fn a_title_with_wide_spaces_between_its_words_stands_between_the_columns() {
        let mut spans = Vec::new();
        for (part, rows) in [("above", 0..14), ("below", 15..29)] {
            for row in rows {
                let y = 700.0 - 12.0 * row as f32;
                for (side, x) in [("west", 48.0), ("east", 310.0)] {
                    let text = format!("{side}-{part} line of a story that goes on");
                    spans.push(span(&text, x, y, 240.0, 10.0, spans.len()));
                }
            }
        }
        let y = 700.0 - 12.0 * 14.0;
        spans.push(span("title with wide", 48.0, y, 80.0, 10.0, 90));
        spans.push(span(
            "title spaces between all of its words",
            140.0,
            y,
            340.0,
            10.0,
            91,
        ));
        let order = [
            "west-above",
            "east-above",
            "title",
            "west-below",
            "east-below",
        ];
        assert_eq!(told(spans), order);
    }

    #[test]
    fn single_column_prose_with_inline_code_and_listing_is_not_column_split() {
        // A single-column technical page: full-measure prose lines broken into
        // adjacent spans by inline monospace identifiers (gap 3-5 pt = 0.25-0.40 em),
        // above a left-aligned code listing (narrower than 60% of measure) and a
        // bottom discussion paragraph. XY-Cut must NOT slice the prose lines at a
        // spurious mid-page projection trough and shove their right halves to the end.
        let mut spans = Vec::new();
        let mut seq = 0;
        let mut push = |text: &str, x: f32, y: f32, w: f32, fs: f32| {
            spans.push(span(text, x, y, w, fs, seq));
            seq += 1;
        };
        // Running header with right-aligned page number
        push("A.2. STRUCTURAL PATTERNS", 113.0, 735.0, 172.0, 12.0);
        push("105", 484.0, 735.0, 18.0, 12.0);
        // Top prose paragraph with inline code font switches (3-5 pt gaps)
        push("Part.", 113.0, 703.0, 32.0, 12.0);
        push("CheckFunctionality", 154.0, 703.0, 129.0, 12.0);
        push("overrides the embedded", 288.0, 703.0, 135.0, 12.0);
        push("DefaultCom-", 428.0, 703.0, 76.0, 12.0);
        push("positePart.CheckFunctionality.", 113.0, 685.0, 211.0, 12.0);
        push("CheckFunctionality", 328.0, 685.0, 129.0, 12.0);
        push("prints a", 461.0, 685.0, 41.0, 12.0);
        push(
            "message on the console and then calls",
            113.0,
            667.0,
            202.0,
            12.0,
        );
        push("CheckFunctionality", 318.0, 667.0, 129.0, 12.0);
        push("of the em-", 450.0, 667.0, 54.0, 12.0);
        push(
            "bedded type. The implementation of",
            113.0,
            649.0,
            191.0,
            12.0,
        );
        push("Engine", 307.0, 649.0, 43.0, 12.0);
        push("and Tire are similar to Car,", 353.0, 649.0, 150.0, 12.0);
        push("but omitted for brevity.", 113.0, 631.0, 123.0, 12.0);
        // Dense left-aligned code listing (creates strong left density peak)
        for i in 0..18 {
            let y = 590.0 - i as f32 * 14.0;
            push("engine.Add(NewPiston())", 113.0, y, 115.0, 8.0);
        }
        // Bottom paragraph with inline code word at the right margin
        push("Discussion", 113.0, 190.0, 60.0, 12.0);
        push(
            "Like in Java, interfaces can be extended in Go too. This is",
            185.0,
            190.0,
            317.0,
            12.0,
        );
        push(
            "done by one interface embedding another interface. Interfaces can embed",
            113.0,
            172.0,
            389.0,
            12.0,
        );
        push(
            "multiple interfaces. In the example above the interface",
            113.0,
            154.0,
            293.0,
            12.0,
        );
        push("CompositePart", 409.0, 154.0, 93.0, 12.0);

        let strat = XYCutStrategy::default();
        let ordered = strat.apply(spans, &ReadingOrderContext::new()).unwrap();
        let texts: Vec<&str> = ordered.iter().map(|s| s.span.text.as_str()).collect();
        let pos_check = texts
            .iter()
            .position(|&t| t == "CheckFunctionality")
            .unwrap();
        let pos_overrides = texts
            .iter()
            .position(|&t| t == "overrides the embedded")
            .unwrap();
        let pos_default = texts.iter().position(|&t| t == "DefaultCom-").unwrap();
        let pos_posite = texts
            .iter()
            .position(|&t| t == "positePart.CheckFunctionality.")
            .unwrap();
        assert_eq!(
            pos_overrides,
            pos_check + 1,
            "line 1 was column-split: {texts:?}"
        );
        assert_eq!(
            pos_default,
            pos_overrides + 1,
            "line 1 was column-split: {texts:?}"
        );
        assert_eq!(
            pos_posite,
            pos_default + 1,
            "line 2 did not follow line 1: {texts:?}"
        );
    }
}
