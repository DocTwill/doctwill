// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Group glyphs into words using their positions and the median glyph width.

use crate::layout::text_block::TextChar;

/// The word break threshold is 30% of the upper median glyph width.
/// A page box gives no bound on the number of glyphs. Keep one sample
/// per actual glyph and avoid a density grid spanning the page.
pub(crate) fn word_gap(chars: &[TextChar]) -> f32 {
    let mut widths: Vec<_> = chars.iter().map(|c| c.bbox.width).collect();
    let mid = widths.len() / 2;
    widths.select_nth_unstable_by(mid, |a, b| crate::utils::safe_float_cmp(*a, *b));
    widths[mid] * 0.3
}

/// Test whether the line and glyph sorts would both be identity.
/// All glyphs must share the same baseline and have positive text size.
/// Order by center comes first, then order by left edge within clusters.
pub(crate) fn ordered_line(chars: &[TextChar]) -> bool {
    let Some(first) = chars.first() else {
        return false;
    };
    let y = first.bbox.center().y;
    let mut left = f32::NEG_INFINITY;
    let mut center = f32::NEG_INFINITY;
    y.is_finite()
        && chars.iter().all(|ch| {
            let c = ch.bbox.center();
            let ordered = ch.font_size > 0.0 && c.y == y && c.x >= center && ch.bbox.x >= left;
            center = c.x;
            left = ch.bbox.x;
            ordered
        })
}

/// For an already ordered line a word ends at a space or a large gap.
/// Return ranges in the original slice, keeping the original glyph
/// positions available for deciding which boundaries may be joined.
pub(crate) fn word_ranges(
    chars: &[TextChar],
    gap: f32,
) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < chars.len() && chars[at].char.is_whitespace() {
            at += 1;
        }
        if at == chars.len() {
            return None;
        }
        let start = at;
        at += 1;
        while at < chars.len()
            && !chars[at].char.is_whitespace()
            && (chars[at].bbox.left() - chars[at - 1].bbox.right()).max(0.) <= gap
        {
            at += 1;
        }
        Some(start..at)
    })
}

/// Cluster a line that needs reordering by center or by left edge.
pub fn cluster_chars_into_words(chars: &[TextChar], epsilon: f32) -> Vec<Vec<usize>> {
    if chars.is_empty() {
        return vec![];
    }

    if chars.len() == 1 {
        return vec![vec![0]];
    }

    // Optimized spatial clustering using sort-based approach: O(n log n)
    // Instead of O(n²) brute-force DBSCAN, sort characters by Y then X,
    // and scan linearly to find connected components.

    // Create indices sorted by Y (line grouping), then X (reading order)
    let mut indices: Vec<usize> = (0..chars.len()).collect();
    indices.sort_by(|&a, &b| {
        let y_cmp =
            crate::utils::safe_float_cmp(chars[b].bbox.center().y, chars[a].bbox.center().y);
        if y_cmp != std::cmp::Ordering::Equal {
            return y_cmp;
        }
        crate::utils::safe_float_cmp(chars[a].bbox.center().x, chars[b].bbox.center().x)
    });

    // Group into lines first (chars within font_size * 0.5 vertically)
    let mut lines: Vec<Vec<usize>> = vec![];
    let mut current_line: Vec<usize> = vec![indices[0]];
    let mut line_y = chars[indices[0]].bbox.center().y;

    for &idx in &indices[1..] {
        let y = chars[idx].bbox.center().y;
        let font_half = chars[idx].font_size * 0.5;
        if (y - line_y).abs() < font_half.max(chars[current_line[0]].font_size * 0.5) {
            current_line.push(idx);
        } else {
            lines.push(std::mem::take(&mut current_line));
            current_line.push(idx);
            line_y = y;
        }
    }
    if !current_line.is_empty() {
        lines.push(current_line);
    }

    // Within each line, cluster by X-proximity (gap <= epsilon)
    let mut clusters: Vec<Vec<usize>> = vec![];

    for line in &lines {
        // Line is already sorted by X from the initial sort
        let mut cluster = vec![line[0]];

        for &idx in &line[1..] {
            let prev_idx = *cluster.last().unwrap();
            let prev_right = chars[prev_idx].bbox.right();
            let curr_left = chars[idx].bbox.left();
            let x_gap = (curr_left - prev_right).max(0.0);

            if x_gap <= epsilon {
                cluster.push(idx);
            } else {
                // Sort cluster by X position (left-to-right)
                cluster.sort_by(|&a, &b| {
                    crate::utils::safe_float_cmp(chars[a].bbox.x, chars[b].bbox.x)
                });
                clusters.push(std::mem::take(&mut cluster));
                cluster.push(idx);
            }
        }

        // Don't forget the last cluster
        cluster.sort_by(|&a, &b| crate::utils::safe_float_cmp(chars[a].bbox.x, chars[b].bbox.x));
        clusters.push(cluster);
    }

    clusters
}

#[test]
fn ordered_word_ranges_match_sorted_clusters() {
    use crate::geometry::Rect;
    let mut chars: Vec<_> = "  A B\u{2002}CDE  "
        .chars()
        .enumerate()
        .map(|(i, c)| TextChar {
            char: c,
            bbox: Rect::new(i as f32 * 3.0, 1., 2., 10.),
            ..Default::default()
        })
        .collect();
    assert!(ordered_line(&chars));
    for gap in [-1., 0., 1., 8., f32::NAN] {
        let expected: Vec<_> = cluster_chars_into_words(&chars, gap)
            .into_iter()
            .flat_map(|cluster| {
                cluster
                    .split(|i| chars[*i].char.is_whitespace())
                    .filter(|w| !w.is_empty())
                    .map(|w| w.to_vec())
                    .collect::<Vec<_>>()
            })
            .collect();
        let found: Vec<_> = word_ranges(&chars, gap)
            .map(|range| range.collect::<Vec<_>>())
            .collect();
        assert_eq!(found, expected);
    }
    chars[4].bbox.width = 29.;
    assert!(!ordered_line(&chars));
    chars[4].bbox.width = 2.;
    chars[1].bbox.y += 0.1;
    assert!(!ordered_line(&chars));
}
