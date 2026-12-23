// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
// SPDX-License-Identifier: MIT OR Apache-2.0
//! DocTwill's PDF reader. See the crate README for provenance and scope.

#![allow(
    clippy::type_complexity,
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::enum_variant_names,
    clippy::wrong_self_convention,
    clippy::explicit_counter_loop,
    clippy::doc_overindented_list_items,
    clippy::should_implement_trait,
    clippy::redundant_guards,
    clippy::regex_creation_in_loops,
    clippy::manual_find,
    clippy::match_like_matches_macro,
    clippy::collapsible_match,
    clippy::manual_checked_ops
)]

// A weak stub redirecting to plain memcmp satisfies the reference on older glibc;
// glibc 2.35's own definition wins when available. global_asm! works with both
// GNU ld and lld, unlike --defsym which lld rejects for PLT-resolved symbols.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
core::arch::global_asm!(
    ".weak __memcmpeq",
    ".type __memcmpeq, @function",
    "__memcmpeq:",
    "jmp memcmp@PLT",
);

pub mod annotation_types;
pub mod annotations;
mod cache;
mod color;

pub mod content;
pub mod converters;
mod crypto;
pub mod decoders;
mod document;
pub mod elements;
pub mod encryption;
mod error;
pub mod extractors;
pub mod fonts;
pub mod formulas;
mod functions;
pub mod geometry;
pub mod layout;
mod lexer;
pub mod object;
mod objstm;
pub mod optional_content;
mod outline;
mod parser;

pub mod pipeline;
pub mod rendering;
mod replacement;
pub mod structure;
mod text;
mod unseen;
pub mod xref;
mod xref_reconstruction;
pub use cache::{NumberMap, QuickMap, QuickSet};
pub use document::{BandRuns, PdfDocument, Traces, TurnedLines};
pub use error::{Error, Result};
pub use fonts::global_cache::set_global_font_cache_capacity;
pub use outline::Bookmark;
pub use text::emphasis;
pub use text::rtl_columns::reads_from_right;
pub use unseen::{ShownForm, ShownPage, TOLD_FONT};

pub(crate) mod utils {
    //! Internal utility functions for the library.

    use std::cmp::Ordering;

    /// Safely truncate a string to at most `max_bytes` from the start
    /// without splitting a multi-byte UTF-8 character.
    ///
    /// Returns the full string if it is shorter than `max_bytes`.
    /// When truncation lands inside a multi-byte character, the boundary
    /// is rounded **down** to the nearest char boundary (floor).
    #[inline]
    pub fn safe_prefix(s: &str, max_bytes: usize) -> &str {
        if s.len() <= max_bytes {
            return s;
        }
        let mut end = max_bytes;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        &s[..end]
    }

    /// Safely take the last `max_bytes` of a string without splitting
    /// a multi-byte UTF-8 character.
    ///
    /// Returns the full string if it is shorter than `max_bytes`.
    /// When the computed start offset lands inside a multi-byte character,
    /// the boundary is rounded **up** to the nearest char boundary (ceil).
    #[inline]
    pub fn safe_suffix(s: &str, max_bytes: usize) -> &str {
        if s.len() <= max_bytes {
            return s;
        }
        let start = s.len() - max_bytes;
        let mut safe_start = start;
        while safe_start < s.len() && !s.is_char_boundary(safe_start) {
            safe_start += 1;
        }
        &s[safe_start..]
    }

    /// Y-band tolerance used by `row_aware_span_cmp`.
    ///
    /// Two spans whose top-Y differs by less than this amount are treated
    /// as lying on the same row. Chosen to absorb typographic baseline
    /// jitter for 10-12pt body text and glyph-cluster offsets in CJK
    /// fonts without merging adjacent 14pt-leading lines.
    pub const ROW_BAND_TOLERANCE_PT: f32 = 3.0;

    /// Row-aware reading-order comparator for spans.
    ///
    /// Sorts primarily by "row band" (top-Y quantized to
    /// `ROW_BAND_TOLERANCE_PT`, larger Y first per PDF Spec ISO 32000-1:2008
    /// §8.3.2.3) and secondarily by X (left-to-right within a row). This
    /// keeps tabular layouts where cells in the same logical row have
    /// slightly different Y values (font-metric jitter, superscripts, CJK
    /// glyph centering) from being interleaved by a strict Y sort.
    ///
    /// Uses `i32` band keys so the ordering is a valid total order —
    /// comparing raw Y values with tolerance is non-transitive and would
    /// break `sort_by`.
    #[inline]
    /// Row band descending, then `x` ascending. No baseline tiebreak.
    ///
    /// Callers that sort on a *synthetic* key — one derived from a span's
    /// position rather than read from it — want this rather than
    /// `row_aware_span_cmp`, because a baseline tiebreak applied to a made-up
    /// value decides an order from bookkeeping instead of from the page.
    pub fn row_band_then_x(a_y: f32, a_x: f32, b_y: f32, b_x: f32) -> Ordering {
        // Non-finite Y (NaN/±Inf) cannot be quantized into an i32 band —
        // `as i32` saturates, collapsing distinct non-finite values into
        // the same band and reordering them unpredictably against finite
        // spans. Fall back to `safe_float_cmp` so non-finite values follow
        // the same NaN-last / total-order policy used everywhere else.
        if !a_y.is_finite() || !b_y.is_finite() {
            return safe_float_cmp(b_y, a_y).then_with(|| safe_float_cmp(a_x, b_x));
        }
        let band_a = (a_y / ROW_BAND_TOLERANCE_PT).round() as i32;
        let band_b = (b_y / ROW_BAND_TOLERANCE_PT).round() as i32;
        // Larger Y = higher on page → descending band order.
        band_b.cmp(&band_a).then_with(|| safe_float_cmp(a_x, b_x))
    }

    /// Reading order for two spans: row band descending, then `x` ascending,
    /// then the baseline descending.
    ///
    /// Without the third key, two spans sharing a band and an `x` compare
    /// `Equal` and `sort_by`'s stability settles them — which is the XY-cut
    /// leaf's incoming order, not reading order. Two OCR words from different
    /// columns drawn at the same x, 0.15 pt apart, came out as
    /// `who con- who lodge. was waiting`, a fragment injected mid-sentence.
    ///
    /// `(band desc, x asc, y desc)` is a lexicographic composition of total
    /// orders and changes nothing wherever `x` differs.
    ///
    /// The baseline key is only meaningful when `a_y`/`b_y` are baselines the
    /// page actually draws. A caller passing a synthetic key must use
    /// `row_band_then_x` and apply its own tiebreak on the real geometry:
    /// feeding a promoted label's `anchor + 1.0` in here let a bookkeeping
    /// offset outrank a real baseline and put a wrapped table cell's
    /// continuation line ahead of the line it continues.
    pub fn row_aware_span_cmp(a_y: f32, a_x: f32, b_y: f32, b_x: f32) -> Ordering {
        row_band_then_x(a_y, a_x, b_y, b_x).then_with(|| safe_float_cmp(b_y, a_y))
    }

    /// Writing-axis quadrant, then row band, then `x`, with no baseline
    /// tiebreak.
    ///
    /// Row banding compares baselines along page-y and orders within a band
    /// along page-x. Both only mean something for runs that share a writing
    /// axis. ISO 32000-1:2008 §9.4.4: "Both the glyph's shape and its
    /// displacement (horizontal or vertical) shall be interpreted in text
    /// space", so a run at 90° to the body advances along a different page
    /// axis — its `bbox.width` is an extent the body's x arithmetic cannot
    /// compare against.
    ///
    /// Without this, a rotated marginal stamp whose baseline happened to fall
    /// inside a body line's 3 pt band sorted to the front of that band on x
    /// (its origin is near the page edge) and was emitted *inside* the
    /// sentence, with no separator because the gap test computed
    /// `72 − (32 + 343.30)` between two perpendicular runs.
    ///
    /// Quadrants rather than raw angles, so jitter around a right angle does
    /// not split a group. Pages whose content is *dominantly* rotated are
    /// rewritten into their reading frame upstream, which zeroes
    /// `rotation_degrees`; there this key is constant and changes nothing. It
    /// separates only a minority run that disagrees with its neighbours.
    ///
    /// For callers ordering on a row key rather than on each span's own
    /// baseline. Giving two spans the same row key is the point of such a key,
    /// but it also makes them compare equal on any tiebreak read from that key,
    /// which silently hands the order back to whatever sequence the spans
    /// arrived in — a space-only run drawn 0.2 pt under a heading then came out
    /// ahead of the heading and broke it in two. Pair this with a tiebreak on
    /// the baseline the page actually draws.
    pub fn row_band_then_x_axis(
        a_rot: f32,
        a_y: f32,
        a_x: f32,
        b_rot: f32,
        b_y: f32,
        b_x: f32,
    ) -> Ordering {
        quadrant_key(a_rot)
            .cmp(&quadrant_key(b_rot))
            .then_with(|| row_band_then_x(a_y, a_x, b_y, b_x))
    }

    /// Writing-axis bucket for a run's rotation: 0/90/180/270, or a distinct
    /// bucket for anything that is not within half a degree of a right angle.
    #[inline]
    fn quadrant_key(rot: f32) -> i32 {
        if !rot.is_finite() {
            return i32::MAX;
        }
        let norm = rot.rem_euclid(360.0);
        for (q, angle) in [(0, 0.0), (1, 90.0), (2, 180.0), (3, 270.0)] {
            if (norm - angle).abs() <= 0.5 || (norm - (angle + 360.0)).abs() <= 0.5 {
                return q;
            }
        }
        // Off-axis runs get their own bucket, ordered by angle so the result
        // stays a total order.
        4 + (norm as i32)
    }

    /// Dominant text-matrix rotation of a page's spans, if any.
    ///
    /// Returns the snapped rotation (`90` / `180` / `-90`) shared by at
    /// least half of the page's non-whitespace spans, or `None` when the
    /// page is predominantly upright (or empty). The half-or-more majority
    /// mirrors the existing vertical-CJK (tategaki) vote: at most one
    /// rotation group can dominate, and a marginal stamp or figure label
    /// can never hijack the page frame. Rotations are grouped with the same
    /// 0.5° tolerance `order_rotated_blocks` uses, so free-angle (skewed)
    /// text never forms a quadrant group.
    pub(crate) fn dominant_rotation(spans: &[crate::layout::TextSpan]) -> Option<f32> {
        let mut groups: Vec<(f32, usize)> = Vec::new();
        let mut total = 0usize;
        for s in spans {
            if s.text.trim().is_empty() {
                continue;
            }
            total += 1;
            if s.rotation_degrees == 0.0 {
                continue;
            }
            match groups
                .iter_mut()
                .find(|(k, _)| (*k - s.rotation_degrees).abs() < 0.5)
            {
                Some(g) => g.1 += 1,
                None => groups.push((s.rotation_degrees, 1)),
            }
        }
        groups
            .into_iter()
            .max_by_key(|&(_, n)| n)
            .filter(|&(_, n)| n * 2 >= total && total > 0)
            .map(|(deg, _)| deg)
    }

    /// Sort spans into tategaki (vertical-writing) reading order:
    /// right-to-left across columns, top-to-bottom within each column (PDF
    /// user-space Y increases upward, so top-first means Y descending).
    ///
    /// Columns are found by single-linkage clustering of X-centers: order
    /// the centers right-to-left, then start a new column whenever the gap
    /// to the previous center exceeds `tol` (the median span width —
    /// tategaki CJK body text is functionally monospaced, so this
    /// approximates the column pitch: wide enough to keep one column
    /// together, narrow enough to separate the next).
    ///
    /// Comparing raw X-centers against a `|a - b| <= tol` tolerance
    /// *inside* a sort comparator is not transitive — a chain of spans
    /// each within `tol` of its neighbor can span far more than `tol`
    /// overall, so "same column" isn't an equivalence relation and
    /// `sort_by` can panic with "does not correctly implement a total
    /// order". Clustering into columns first and sorting by `(column, Y)`
    /// avoids this: every comparison is between two discrete, precomputed
    /// keys, which is transitive by construction. It's also more accurate
    /// than quantizing each X-center into a fixed-size band independently
    /// (e.g. `round(x / tol)`) — banding can split two spans that are only
    /// a couple points apart into different buckets if they straddle a
    /// bucket boundary, even though they're well within `tol` of each
    /// other; single-linkage clustering only looks at the gap between
    /// neighbors, so it has no such boundary effect.
    pub fn sort_vertical_tategaki<T>(
        items: Vec<T>,
        get_bbox: impl Fn(&T) -> &crate::geometry::Rect,
    ) -> Vec<T> {
        if items.len() < 2 {
            return items;
        }

        let mut widths: Vec<f32> = items.iter().map(|it| get_bbox(it).width.max(1.0)).collect();
        widths.sort_by(|a, b| safe_float_cmp(*a, *b));
        let tol = widths[widths.len() / 2].max(1.0);

        let centers: Vec<f32> = items
            .iter()
            .map(|it| {
                let b = get_bbox(it);
                b.x + b.width * 0.5
            })
            .collect();
        let ys: Vec<f32> = items.iter().map(|it| get_bbox(it).y).collect();

        // Right-to-left pass assigning column ids. Stable sort keeps ties
        // in input order, so clustering is deterministic.
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by(|&a, &b| safe_float_cmp(centers[b], centers[a]));

        let mut column = vec![0u32; items.len()];
        let mut current = 0u32;
        let mut prev = centers[order[0]];
        for &idx in &order[1..] {
            let center = centers[idx];
            // A NaN gap (either end non-finite) never chains, so a
            // non-finite center always starts its own column.
            let gap = prev - center;
            if gap.is_nan() || gap > tol {
                current += 1;
            }
            column[idx] = current;
            prev = center;
        }

        // Column ascending (columns were numbered right-to-left above),
        // then top-to-bottom within a column. Both keys are total orders.
        order.sort_by(|&a, &b| {
            column[a]
                .cmp(&column[b])
                .then_with(|| safe_float_cmp(ys[b], ys[a]))
        });

        let mut slots: Vec<Option<T>> = items.into_iter().map(Some).collect();
        order
            .into_iter()
            .map(|i| slots[i].take().expect("each index appears once"))
            .collect()
    }

    /// Safely compare two floating point numbers, handling NaN cases.
    ///
    /// NaN values are treated as equal to each other and greater than all other values.
    /// This ensures that sorting operations never panic due to NaN comparisons.
    #[inline]
    pub fn safe_float_cmp(a: f32, b: f32) -> Ordering {
        match (a.is_nan(), b.is_nan()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater, // NaN > all numbers
            (false, true) => Ordering::Less,    // all numbers < NaN
            (false, false) => {
                // Both are normal numbers, safe to unwrap
                a.partial_cmp(&b).unwrap()
            }
        }
    }

    /// Keep `value` between two bounds that a file gives, in either order.
    ///
    /// A run whose letters follow each other from right to left has a box of
    /// negative width, and `f32::clamp` panics on bounds that are swapped or
    /// not a number.
    #[inline]
    pub fn within(value: f32, a: f32, b: f32) -> f32 {
        value.max(a.min(b)).min(a.max(b))
    }

    /// Sort `items` into row-band reading order, computing each element's band
    /// key once instead of re-quantizing on every `row_aware_span_cmp`
    /// comparison.
    ///
    /// When all `y`/`x` are finite this is a cached-key stable sort with the
    /// same order as `sort_by(row_aware_span_cmp)` (band descending, then `x`
    /// ascending — `f32::total_cmp` equals `safe_float_cmp` for finite values,
    /// and both are stable on ties). Otherwise it falls back to the comparator
    /// so the NaN/±∞ policy is unchanged.
    pub fn sort_by_row_band<T>(
        items: &mut [T],
        get_y: impl Fn(&T) -> f32,
        get_x: impl Fn(&T) -> f32,
    ) {
        let all_finite = items
            .iter()
            .all(|it| get_y(it).is_finite() && get_x(it).is_finite());
        if !all_finite {
            items.sort_by(|a, b| row_aware_span_cmp(get_y(a), get_x(a), get_y(b), get_x(b)));
            return;
        }
        // Cached-key stable sort. `total_cmp` matches `safe_float_cmp` for the
        // finite values we gated on above.
        items.sort_by_cached_key(|it| {
            let band = (get_y(it) / ROW_BAND_TOLERANCE_PT).round() as i32;
            // Reverse band → larger Y (higher on page) first, matching the
            // comparator's `band_b.cmp(&band_a)`.
            (
                std::cmp::Reverse(band),
                F32Ord(get_x(it)),
                std::cmp::Reverse(F32Ord(get_y(it))),
            )
        });
    }

    #[cfg(test)]
    thread_local! {
        static ROW_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Give every span the baseline of the row it is printed on, so a row-band
    /// comparator sees one row per printed line.
    ///
    /// Quantizing each baseline onto a fixed grid decides row membership by
    /// which side of an arbitrary boundary a baseline lands on, and that is
    /// wrong wherever a row mixes font sizes. A timetable sets its times at
    /// 5 pt and its band names at 8 pt on the same rows; the name's baseline
    /// sits 3.3 pt below its own time's and only 2.0 pt above the next one's,
    /// so the name bands with the row *below* the one it is printed on.
    ///
    /// Neither edge of the box settles it alone. Producers align mixed sizes
    /// sometimes on the baseline and sometimes on the cap top — this very page
    /// does both — so two runs are taken to be aligned when *either* their
    /// baselines or their tops agree, whichever agrees better. ISO 32000-1:2008
    /// §9.4.4 computes the glyph displacement along the writing axis and sets
    /// the component for the other axis to 0: a horizontal run does not move
    /// vertically as it is painted, so both edges are fixed by the font and
    /// either may be the one the producer aligned on.
    ///
    /// The page's dominant text size defines the row grid. Rows are seeded
    /// from spans at that size, in descending baseline order; every remaining
    /// span then joins the row it aligns with *best*, rather than the first
    /// row within tolerance — a name centred between two rows is close to
    /// both, and only the better match is the row it is printed on. A span
    /// that aligns with no row seeds one of its own.
    ///
    /// Rows are formed per writing-axis quadrant, so a rotated run never joins
    /// a horizontal row.
    pub fn snap_baselines_to_rows(
        all_spans: &[crate::layout::TextSpan],
        indices: &[usize],
    ) -> Vec<f32> {
        snapped(all_spans, indices, 32)
    }

    /// The same with the number of members of a row that are kept together. See `blocks` below.
    fn snapped(all_spans: &[crate::layout::TextSpan], indices: &[usize], block: usize) -> Vec<f32> {
        // Baseline and top of a span. A degenerate box falls back to the font
        // size so it still gets a row rather than becoming one.
        let edges = |i: usize| -> (f32, f32) {
            let b = &all_spans[i].bbox;
            let h = if b.height.is_finite() && b.height > 0.0 {
                b.height
            } else {
                all_spans[i].font_size.max(1.0)
            };
            (b.y, b.y + h)
        };
        let quadrant = |i: usize| -> i32 {
            let r = all_spans[i].rotation_degrees;
            if !r.is_finite() || r == 0.0 {
                return 0;
            }
            (r / 90.0).round().rem_euclid(4.0) as i32
        };
        // How far apart two runs are, taking the better-agreeing edge — but
        // only between runs of comparable height.
        //
        // Reading the better-agreeing edge is what lets a superscript, a drop
        // capital or a run whose box carries a descender join the line it
        // belongs to: at similar heights, agreement on either edge implies
        // agreement on the other. That implication fails once one run is much
        // taller than the other. A 19 pt centred title spanning three lines of
        // an 8 pt stamp beside it had a top edge 0.4 pt from the stamp's first
        // line and a baseline 11 pt away, so the better-agreeing edge put the
        // title *inside* the stamp's opening phrase and pushed the phrase's
        // second half onto the following line: `Prescribed by Treasury` /
        // title / `Department Treasury Dept. Cir. 1076`.
        //
        // Sharing a row means sharing a baseline. Above twice the height the
        // top edge stops being evidence of that and only the baseline counts.
        const COMPARABLE_HEIGHT_RATIO: f32 = 2.0;
        let distance = |a: usize, b: usize| -> f32 {
            let (a_base, a_top) = edges(a);
            let (b_base, b_top) = edges(b);
            let by_baseline = (a_base - b_base).abs();
            let (short, tall) = {
                let (ha, hb) = (a_top - a_base, b_top - b_base);
                (ha.min(hb), ha.max(hb))
            };
            if short > 0.0 && tall > short * COMPARABLE_HEIGHT_RATIO {
                return by_baseline;
            }
            by_baseline.min((a_top - b_top).abs())
        };

        let mut snapped: Vec<f32> = indices.iter().map(|&i| all_spans[i].bbox.y).collect();
        if indices.is_empty() {
            return snapped;
        }

        // The dominant text size, to 0.5 pt. Seeding rows from one size keeps
        // the grid regular; mixing every size in would let a run centred
        // between two rows define a row of its own between them.
        let half_points = |fs: f32| (fs * 2.0).round() as i32;
        let mut tally: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
        // Most runs have the size of the run before them.
        let same = |a: &usize, b: &usize| all_spans[*a].font_size == all_spans[*b].font_size;
        for alike in indices.chunk_by(same) {
            let fs = all_spans[alike[0]].font_size;
            if fs.is_finite() && fs > 0.0 {
                *tally.entry(half_points(fs)).or_insert(0) += alike.len();
            }
        }
        let modal = tally
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
            .map(|(k, _)| k);

        // Positions within `indices`, topmost baseline first, so a row is
        // always seeded by its upper edge.
        let mut order: Vec<usize> = (0..indices.len()).collect();
        order.sort_by(|&a, &b| {
            safe_float_cmp(all_spans[indices[b]].bbox.y, all_spans[indices[a]].bbox.y)
        });

        // Two runs cannot share a line and also share the space on it.
        //
        // Row membership is decided from vertical evidence alone, which is
        // right for runs printed side by side and wrong for runs printed on
        // top of each other. A page footer stamped over an earlier footer sits
        // within a fraction of a point of it — 0.145 pt between the cap tops of
        // a 7 pt and a 9 pt run — so every vertical test accepts the pair, the
        // row is then ordered by left edge, and the two footers come back
        // shuffled into one another: `The Molecular Probes The Molecular
        // Probes(R) Handbook: (TM) Handbook: A Guide to ...`.
        //
        // Horizontal extent settles it, and nothing else does. ISO 32000-1:2008
        // §9.4.4 advances the text position along the writing axis by each
        // glyph's displacement, so a run occupies one unbroken interval on that
        // axis; two runs whose intervals overlap substantially cannot both be
        // reading matter on one line, and one is drawn over the other.
        //
        // Substantially, because extractor boxes overreach to the right on
        // trailing whitespace and stretched advances, and adjacent runs on a
        // real line touch or overlap slightly through kerning. The bar is a
        // quarter of the shorter run and at least two points; the stamped
        // footers above overlap by 69.7 pt, which is 95% of the shorter one.
        const MIN_OVERLAP_PT: f32 = 2.0;
        const OVERLAP_FRACTION: f32 = 0.25;
        let x_extent = |i: usize| -> (f32, f32) {
            let b = &all_spans[i].bbox;
            let w = if b.width.is_finite() && b.width > 0.0 {
                b.width
            } else {
                0.0
            };
            (b.x, b.x + w)
        };
        let occupies_the_same_space = |i: usize, j: usize| -> bool {
            #[cfg(test)]
            ROW_PROBES.with(|n| n.set(n.get() + 1));
            let ((li, ri), (lj, rj)) = (x_extent(i), x_extent(j));
            if !(li.is_finite() && ri.is_finite() && lj.is_finite() && rj.is_finite()) {
                return false;
            }
            let overlap = ri.min(rj) - li.max(lj);
            if overlap <= 0.0 {
                return false;
            }
            let shorter = (ri - li).min(rj - lj).max(0.0);
            overlap > MIN_OVERLAP_PT.max(shorter * OVERLAP_FRACTION)
                && !all_spans[j].text.trim().is_empty()
        };
        // Whether a run can occupy the space of another one at all.
        //
        // A blank run competes for no reading space. Producers emit
        // space-only runs freely, and one drawn a fraction of a point under
        // a heading at the same left edge belongs to that heading's row —
        // separating it there would undo the rule that keeps a two-line
        // section title whole. And no overlap is wider than the narrower run.
        let takes_space = |i: usize| {
            let (left, right) = x_extent(i);
            right - left > MIN_OVERLAP_PT && !all_spans[i].text.trim().is_empty()
        };

        // A row is remembered by the span that seeded it, and by everything
        // assigned to it — a candidate has to clear the space of every member,
        // not just the seed's, because the run it collides with may have joined
        // the row later.
        let mut rows: Vec<usize> = Vec::new();
        let mut members: Vec<Vec<usize>> = Vec::new();
        // The ends of each block of members, once a row is long: a run asks only the
        // blocks near it. A line can have as many runs as letters, each of which
        // reaches a little into the next.
        let mut blocks: Vec<Vec<(f32, f32)>> = Vec::new();
        // Wide rows of individually placed glyphs usually grow outwards.
        // Outside the row's full horizontal extent no member can overlap,
        // whichever way the producer paints the line. Modified by DocTwill:
        // words touch or overlap slightly, so a run may reach into the extent by
        // as much as it may into a member.
        let mut bounds: Vec<(f32, f32)> = Vec::new();
        let mut row_of: Vec<Option<usize>> = vec![None; indices.len()];
        // Each pass appends seeds in descending baseline order. Search
        // those two sorted runs separately: inserting every lower baseline
        // at the front of a shared index would move the entire prefix.
        //
        // `distance` is the smaller of the baseline gap and the top-edge gap,
        // and a top-edge gap differs from the baseline gap by at most the two
        // runs' heights, so `d <= ROW_BAND_TOLERANCE_PT` implies
        // `|baseline_i - baseline_seed| <= ROW_BAND_TOLERANCE_PT + h_i + h_max`.
        // Every row that could win is inside that window; the ones outside it
        // could only lose, and a loss and an absence take the same branch.
        let baseline = |&seed: &usize| {
            #[cfg(test)]
            ROW_PROBES.with(|n| n.set(n.get() + 1));
            all_spans[seed].bbox.y
        };
        let h_max = indices
            .iter()
            .map(|&i| {
                let (b, t) = edges(i);
                (t - b).abs()
            })
            .filter(|h| h.is_finite())
            .fold(0.0f32, f32::max);
        let is_modal =
            |i: usize| -> bool { modal.is_some_and(|m| half_points(all_spans[i].font_size) == m) };

        // Two passes over the same order: the dominant size lays down the
        // grid, then everything else attaches to it.
        for modal_pass in [true, false] {
            let split = rows.len();
            for &pos in &order {
                let i = indices[pos];
                if row_of[pos].is_some() || is_modal(i) != modal_pass {
                    continue;
                }
                if !all_spans[i].bbox.y.is_finite() {
                    continue;
                }
                let q = quadrant(i);
                let (base_i, top_i) = edges(i);
                let window = ROW_BAND_TOLERANCE_PT + (top_i - base_i).abs() + h_max;
                let (lo_b, hi_b) = (base_i - window, base_i + window);
                let window = |start: usize, seeds: &[usize]| {
                    let from = seeds.partition_point(|s| baseline(s) > hi_b);
                    let to = seeds.partition_point(|s| baseline(s) >= lo_b);
                    start + from..start + to
                };
                // Both windows are in seed order, so keep the first tie.
                // An exact match ends the search, even on overprinted text.
                let mut best = None;
                for r in window(0, &rows[..split]).chain(window(split, &rows[split..])) {
                    #[cfg(test)]
                    ROW_PROBES.with(|n| n.set(n.get() + 1));
                    let seed = rows[r];
                    if quadrant(seed) != q {
                        continue;
                    }
                    let d = distance(i, seed);
                    if best.is_none_or(|(prev, _, _)| safe_float_cmp(d, prev).is_lt()) {
                        best = Some((d, r, seed));
                        if d == 0.0 {
                            break;
                        }
                    }
                }
                // The space test is applied to the row that wins on distance,
                // not to every row that might have. Scanning each candidate's
                // members for every span is quadratic in the spans on a page
                // and doubled the time to convert a 725-page book; a run is
                // only ever placed on its nearest row, so that is the only one
                // whose space it can be competing for. A run vetoed there opens
                // a row of its own, which is what it needs.
                let (left, right) = x_extent(i);
                let free = |r: usize| {
                    let apart = |ends: &(f32, f32)| {
                        ends.1 - left <= MIN_OVERLAP_PT || right - ends.0 <= MIN_OVERLAP_PT
                    };
                    let clear = |all: &[usize]| !all.iter().any(|&m| occupies_the_same_space(i, m));
                    apart(&bounds[r])
                        || !takes_space(i)
                        || match blocks[r].is_empty() {
                            true => clear(&members[r]),
                            false => (members[r].chunks(block).zip(&blocks[r]))
                                .all(|(block, ends)| apart(ends) || clear(block)),
                        }
                };
                match best {
                    Some((d, r, seed)) if d <= ROW_BAND_TOLERANCE_PT && free(r) => {
                        row_of[pos] = Some(seed);
                        members[r].push(i);
                        let n = members[r].len();
                        let wider = |ends: (f32, f32), m: usize| match takes_space(m) {
                            true => (ends.0.min(x_extent(m).0), ends.1.max(x_extent(m).1)),
                            false => ends,
                        };
                        let none = (f32::MAX, f32::MIN);
                        if n == 2 * block {
                            let ends = |all: &[usize]| all.iter().fold(none, |e, &m| wider(e, m));
                            blocks[r] = members[r].chunks(block).map(ends).collect();
                        } else if n > 2 * block && (n - 1).is_multiple_of(block) {
                            blocks[r].push(wider(none, i));
                        } else if let Some(ends) = blocks[r].last_mut() {
                            *ends = wider(*ends, i);
                        }
                        bounds[r].0 = bounds[r].0.min(left);
                        bounds[r].1 = bounds[r].1.max(right);
                    }
                    _ => {
                        rows.push(i);
                        members.push(vec![i]);
                        blocks.push(Vec::new());
                        bounds.push((left, right));
                        row_of[pos] = Some(i);
                    }
                }
            }
        }

        for (pos, seed) in row_of.iter().enumerate() {
            if let Some(seed) = seed {
                snapped[pos] = all_spans[*seed].bbox.y;
            }
        }
        snapped
    }

    /// Total-order wrapper over `f32` for use as a sort key. For finite values
    /// `total_cmp` is identical to `safe_float_cmp` / `partial_cmp`.
    #[derive(Clone, Copy, PartialEq)]
    struct F32Ord(f32);
    impl Eq for F32Ord {}
    impl PartialOrd for F32Ord {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for F32Ord {
        fn cmp(&self, other: &Self) -> Ordering {
            self.0.total_cmp(&other.0)
        }
    }

    #[cfg(test)]
    mod row_tests {
        use super::{snap_baselines_to_rows, snapped, ROW_PROBES};
        use crate::{geometry::Rect, layout::TextSpan};

        fn span(x: f32, y: f32, size: f32) -> TextSpan {
            TextSpan {
                text: "A".to_string(),
                bbox: Rect::new(x, y, 8.0, 10.0),
                font_size: size,
                ..TextSpan::default()
            }
        }

        #[test]
        fn modal_rows_win_ties_and_overprinting_still_seeds_a_row() {
            let spans = [
                span(72.0, 100.0, 12.0),
                span(72.0, 106.0, 8.0),
                span(88.0, 103.0, 8.0),
                span(72.0, 101.0, 12.0),
                span(72.0, 80.0, 12.0),
            ];
            // 103 is nearest the overprinted 101. Moving that seed to
            // another quadrant leaves a tie between the two passes.
            let indices = [2, 1, 0, 3, 4];
            assert_eq!(
                snap_baselines_to_rows(&spans, &indices),
                [101.0, 106.0, 100.0, 101.0, 80.0]
            );
            let mut other = spans;
            other[3].rotation_degrees = 90.0;
            assert_eq!(
                snap_baselines_to_rows(&other, &indices),
                [100.0, 106.0, 100.0, 101.0, 80.0]
            );
        }

        #[test]
        fn long_rows_are_the_same_in_blocks_and_without() {
            let mut state = 5_u64;
            let mut below = |n: u64| {
                state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
                (state >> 33) % n
            };
            let mut rows = [0; 2];
            for round in 0..60 {
                let n = 40 + below(500);
                let order = below(3);
                let spans: Vec<_> = (0..n)
                    .map(|i| {
                        // From the left, from the right or anywhere, with a little of the next one.
                        let at = [i, n - i, below(n)][order as usize] as f32 * 6.0;
                        let mut run =
                            span(at + below(5) as f32, 100.0 + below(6) as f32 * 0.4, 12.0);
                        run.bbox.width = [1.5, 5.0, 7.5, 9.0, 40.0][below(5) as usize];
                        match below(40) {
                            0 => run.text = "  ".into(),
                            1 => run.bbox.width = f32::NAN,
                            2 if round % 5 == 0 => run.bbox.x = f32::NAN,
                            3 => run.bbox.width = 900.0,
                            _ => {}
                        }
                        run
                    })
                    .collect();
                let indices: Vec<_> = (0..spans.len()).collect();
                let whole = snapped(&spans, &indices, usize::MAX / 4);
                for block in [1, 2, 3, 32] {
                    let bits = |ys: &[f32]| ys.iter().map(|y| y.to_bits()).collect::<Vec<_>>();
                    let same = bits(&snapped(&spans, &indices, block)) == bits(&whole);
                    assert!(same, "round {round}, blocks of {block}");
                }
                for y in whole {
                    rows[usize::from(y == spans[0].bbox.y)] += 1;
                }
            }
            assert!(rows.iter().all(|n| *n > 1000), "{rows:?}");
        }

        #[test]
        fn wide_rows_check_interior_collisions_but_not_disjoint_extensions() {
            // Words that touch overlap by half a point.
            for step in [-10., 10., -7.5, 7.5] {
                let mut spans: Vec<_> = (0..4096)
                    .map(|i| span(i as f32 * step, 100., 12.))
                    .collect();
                let mut space = span(512. * step, 99., 12.);
                space.text = " ".into();
                spans.push(space);
                spans.push(span(512. * step, 98., 12.));
                let indices: Vec<_> = (0..spans.len()).collect();
                ROW_PROBES.with(|count| count.set(0));
                let ys = snap_baselines_to_rows(&spans, &indices);
                assert_eq!(&ys[4096..], &[100., 98.]);
                ROW_PROBES.with(|count| assert!(count.get() < 10 * spans.len()));
            }
        }

        #[test]
        fn tall_pages_search_only_nearby_seeds_in_each_pass() {
            fn probes(n: usize) -> usize {
                let spans: Vec<_> = (0..n)
                    .map(|i| span(72.0, i as f32 * 16.0, if i % 3 == 0 { 8.0 } else { 12.0 }))
                    .collect();
                let indices: Vec<_> = (0..n).collect();
                ROW_PROBES.with(|count| count.set(0));
                let ys = snap_baselines_to_rows(&spans, &indices);
                assert!(ys.iter().zip(spans).all(|(&y, s)| y == s.bbox.y));
                ROW_PROBES.with(|count| count.get())
            }
            let small = probes(1024);
            let large = probes(8192);
            assert!(small > 1024 && large < 12 * small, "{small} -> {large}");
        }
    }
}
