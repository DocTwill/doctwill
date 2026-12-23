//! The tree orders marked items. Within one item, a column cut before
//! the tree walk can separate the beginning and end of a printed line.

use crate::pipeline::{OrderedTextSpan, ReadingOrderSource, StructRole};

fn ordinary(s: &OrderedTextSpan) -> bool {
    let run = &s.span;
    s.order_info.source == ReadingOrderSource::StructureTree
        && s.actualtext_replacement.is_none()
        && s.link_uri.is_none()
        && s.struct_role.is_none()
        && !s.preformatted
        && run.mcid.is_some()
        && run.mcid_scope.is_some()
        && run.artifact_type.is_none()
        && run.text_rise == 0.0
        && run.bbox.x.is_finite()
        && run.bbox.right().is_finite()
        && run.bbox.y.is_finite()
        && run.bbox.width.is_finite()
        && run.bbox.width > 0.0
        && run.font_size.is_finite()
        && run.font_size > 0.0
}

fn inline(left: &OrderedTextSpan, right: &OrderedTextSpan, justified: bool) -> bool {
    let (a, b) = (&left.span, &right.span);
    let em = a.font_size.min(b.font_size);
    let gap = b.bbox.x - a.bbox.right();
    // The assembler allows a kern or a justified word space within
    // a paragraph. For an isolated pair use only a fixed-pitch space.
    let close =
        (-em / 8.0..=0.6 * em).contains(&gap) || justified && (-0.35 * em..0.8 * em).contains(&gap);
    close
        && b.bbox.x > a.bbox.x
        && (a.font_size - b.font_size).abs() <= em / 8.0
        && (a.bbox.y - b.bbox.y).abs() <= em / 8.0
}

// A changed type size or a baseline shift can mark the end of a word
// set as a subscript or superscript. Never pull a touching run away
// from its host when their vertical extents overlap.
fn attached(left: &OrderedTextSpan, right: &OrderedTextSpan) -> bool {
    let (a, b) = (&left.span, &right.span);
    !a.text.ends_with(char::is_whitespace)
        && !b.text.starts_with(char::is_whitespace)
        && b.bbox.x > a.bbox.x
        && (a.bbox.right() - b.bbox.x).abs() <= a.font_size.min(b.font_size) / 8.0
        && a.bbox.y < b.bbox.y + b.bbox.height
        && b.bbox.y < a.bbox.y + a.bbox.height
}

/// A cut that split one line can also have moved whole lines. Require
/// a single descending stack with overlapping measures. A column
/// restart or a second field on a baseline ends the proof.
fn stack(spans: &[&OrderedTextSpan], group: &[(usize, usize)]) -> bool {
    // Blanks at a line end carry no ink. They can travel with their
    // line, but cannot establish or interrupt its horizontal extent.
    let ink: Vec<_> = group
        .iter()
        .filter(|&&(i, _)| !spans[i].span.text.trim().is_empty())
        .map(|&(i, _)| i)
        .collect();
    let Some(&first) = ink.first() else {
        return false;
    };
    let mut left = spans[first].span.bbox.x;
    let mut previous = None;
    let mut torn = false;
    for pair in ink.windows(2) {
        let (i, j) = (pair[0], pair[1]);
        let (a, b) = (spans[i], spans[j]);
        if inline(a, b, true) {
            torn |= j != i + 1 && inline(a, b, false);
            continue;
        }
        // Compare whole lines, including a short last piece.
        let right = a.span.bbox.right();
        if previous.is_some_and(|(x, end)| right <= x || left >= end) {
            return false;
        }
        // As in the renderer, less than half an em is still the same
        // line. A wider gap on it may be a field or a second column.
        if a.span.bbox.y - b.span.bbox.y < a.span.font_size / 2.0 {
            return false;
        }
        previous = Some((left, right));
        left = b.span.bbox.x;
    }
    let right = spans[ink[ink.len() - 1]].span.bbox.right();
    torn && previous.is_none_or(|(x, end)| right > x && left < end)
}

/// The blanks that say nothing: those without a mark in the middle of a marked item, since a file can
/// write the blanks between the words of a page once more, in a layer that its tags leave out; and
/// between two lines those that the tags call an item, as an empty paragraph of a list is, and those
/// that a line paints before the sign of its item.
pub(super) fn loose_blanks(
    spans: &[&OrderedTextSpan],
    is_sign: impl Fn(usize) -> bool,
) -> Vec<bool> {
    let mut out = vec![false; spans.len()];
    let mut last: Option<usize> = None;
    let words = (0..spans.len()).filter(|&at| !spans[at].span.text.trim().is_empty());
    for at in words.chain([spans.len()]) {
        let from = last.replace(at);
        let (before, after) = (from.map(|from| spans[from]), spans.get(at));
        let block = after.and_then(|s| s.block_id);
        let inside = block.is_some() && before.is_some_and(|s| s.block_id == block);
        let beside = |a: &OrderedTextSpan| {
            after.is_some_and(|b| {
                super::baseline_distance(&a.span, &b.span) < 0.5 * b.span.font_size.max(1.)
            })
        };
        let line = before.is_some_and(beside);
        let from = from.map_or(0, |from| from + 1);
        let sign = !line && from < at && at < spans.len() && is_sign(at);
        for n in from..at {
            let item = !line && has_item_role(spans[n]);
            out[n] = inside && spans[n].block_id.is_none() || item || sign && beside(spans[n]);
        }
    }
    out
}

/// Whether the tags of a document say that a run is in an item of a list.
pub(super) fn has_item_role(run: &OrderedTextSpan) -> bool {
    use StructRole::{ListItem, ListItemBody, ListItemLabel};
    matches!(
        run.struct_role,
        Some(ListItem | ListItemBody | ListItemLabel)
    )
}

/// Whether the tags of a document make one item of a list of two runs.
pub(super) fn in_one_item(a: &OrderedTextSpan, b: &OrderedTextSpan) -> bool {
    has_item_role(a) && has_item_role(b) && a.block_id.is_some() && a.block_id == b.block_id
}

pub(super) fn keep_line_ends(spans: &mut [&OrderedTextSpan]) {
    // A cut must have displaced something within a single mark.
    if !spans.windows(2).any(|w| {
        w[0].span.sequence > w[1].span.sequence
            && w[0].span.mcid == w[1].span.mcid
            && ordinary(w[0])
            && ordinary(w[1])
    }) {
        return;
    }

    // Only move runs within one uninterrupted marked item. MCIDs
    // are local to a page or Form stream (ISO 32000-1, 14.7.4.2).
    let mut pagination = std::collections::HashSet::new();
    let mut paint = Vec::with_capacity(spans.len());
    let mut start = 0;
    for (i, s) in spans.iter().enumerate() {
        let run = &s.span;
        if run.wmode != 0
            || run.rotation_degrees != 0.0
            || run.mirrored
            || crate::text::bidi::looks_rtl(&run.text)
        {
            return;
        }
        // If pagination and body share an identifier, that mark gives
        // no paragraph boundary. Do not override the page-level reading.
        if matches!(
            run.artifact_type,
            Some(crate::extractors::text::ArtifactType::Pagination(_))
        ) {
            pagination.insert((&run.mcid_scope, run.mcid));
        }
        if i != 0 {
            let prev = spans[i - 1];
            if run.mcid != prev.span.mcid
                || run.mcid_scope != prev.span.mcid_scope
                || !ordinary(s)
                || !ordinary(prev)
            {
                start = i;
            }
        }
        paint.push((i, start));
    }

    let valid = |i: usize| {
        let run = &spans[i].span;
        !pagination.contains(&(&run.mcid_scope, run.mcid))
    };

    // Group consecutive, physically adjoining pieces under the first
    // piece's slot. All other pieces retain their relative order.
    paint.sort_unstable_by_key(|&(i, _)| spans[i].span.sequence);
    if paint
        .windows(2)
        .any(|w| spans[w[0].0].span.sequence == spans[w[1].0].span.sequence)
    {
        return;
    }
    let mut slot: Vec<_> = (0..spans.len()).collect();
    let mut torn = false;
    for group in paint.chunk_by(|a, b| a.1 == b.1) {
        if group.len() < 2 || !valid(group[0].0) {
            continue;
        }
        // Isolated signs outnumber longer runs in notation. A shared
        // tag and adjacency alone do not show how to read those marks.
        let mut signs = 0usize;
        let mut words = 0usize;
        for &(i, _) in group {
            let mut chars = spans[i].span.text.trim().chars();
            match (chars.next(), chars.next()) {
                (_, Some(_)) => words += 1,
                (Some(_), None) => signs += 1,
                _ => (),
            }
        }
        if signs > words {
            continue;
        }
        let start = group.iter().fold(group[0].0, |lo, &(i, _)| lo.min(i));
        let end = start + group.len();
        // The item must be contiguous in both readings. An interrupted
        // sequence cannot prove the order of the intervening lines.
        if group.iter().all(|&(i, _)| i < end) && stack(spans, group) {
            slot[start..end].fill(start);
            torn = true;
            continue;
        }
        // A shorter, strongly supported pair may have further words
        // on its baseline. Include the rest of the printed line so
        // reattaching one word does not leave its neighbours behind.
        for line in group.chunk_by(|&(i, _), &(j, _)| {
            !spans[i].span.text.trim().is_empty()
                && !spans[j].span.text.trim().is_empty()
                && (inline(spans[i], spans[j], true) || attached(spans[i], spans[j]))
        }) {
            let first = line[0].0;
            if line.iter().any(|&(i, _)| i < first) {
                continue;
            }
            if line
                .windows(2)
                .any(|w| w[1].0 != w[0].0 + 1 && inline(spans[w[0].0], spans[w[1].0], false))
            {
                for &(i, _) in line {
                    slot[i] = first;
                }
                torn = true;
            }
        }
    }
    if !torn {
        return;
    }
    // Stable sort retains the proved sequence within each chain. Use
    // the inverse permutation to veto breaking an existing inline pair.
    paint.sort_by_key(|&(i, _)| slot[i]);
    for (pos, &(i, _)) in paint.iter().enumerate() {
        slot[i] = pos;
    }
    if spans.windows(2).enumerate().any(|(i, pair)| {
        slot[i] + 1 != slot[i + 1]
            && !pair[0].span.text.trim().is_empty()
            && !pair[1].span.text.trim().is_empty()
            && (inline(pair[0], pair[1], false) || attached(pair[0], pair[1]))
    }) {
        return;
    }
    let original = spans.to_vec();
    for (dest, (i, _)) in spans.iter_mut().zip(paint) {
        *dest = original[i];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;
    use crate::layout::{FontWeight, TextSpan};
    use crate::pipeline::converters::{MarkdownOutputConverter, OutputConverter};
    use crate::pipeline::ReadingOrderInfo;
    use crate::structure::McidScope;

    fn run(sequence: usize, x: f32, y: f32) -> OrderedTextSpan {
        OrderedTextSpan::with_info(
            TextSpan {
                text: "word".into(),
                bbox: Rect::new(x, y, 20.0, 10.0),
                font_size: 10.0,
                mcid: Some(0),
                mcid_scope: Some(McidScope::Page(0)),
                sequence,
                ..Default::default()
            },
            sequence,
            ReadingOrderInfo::structure_tree(),
        )
    }

    /// The Markdown of runs: a place, words and the marked item that holds them. Two stars begin bold words.
    fn listed(runs: &[(f32, f32, &str, Option<u32>)]) -> String {
        let runs: Vec<_> = (runs.iter().enumerate())
            .map(|(n, &(x, y, words, item))| {
                let mut run = run(n, x, y);
                let bold = words.strip_prefix("**");
                run.span.font_weight = bold.map_or(FontWeight::Normal, |_| FontWeight::Bold);
                run.span.text = bold.unwrap_or(words).into();
                run.span.bbox.width = 5.0 * run.span.text.len() as f32;
                run.block_id = item;
                run.struct_role = item.map(|_| StructRole::ListItemBody);
                run
            })
            .collect();
        let mut config = crate::pipeline::TextPipelineConfig::default();
        config.output.detect_headings = true;
        let converter = MarkdownOutputConverter::new();
        converter.convert(&runs, &config).unwrap()
    }

    #[test]
    fn the_sign_of_an_item_waits_for_the_words_beside_it() {
        // The words have no mark, or stand far from the sign of the item, which is a blank here.
        for (sign, x, own) in [("•", 28., false), ("•", 48., true), (" ", 28., true)] {
            let mut runs = Vec::new();
            for (n, words) in ["Flour from the mill", "Butter and honey"]
                .iter()
                .enumerate()
            {
                let (y, item) = (100. - 14. * n as f32, Some(n as u32 + 1));
                runs.push((10., y, sign, item));
                runs.push((16., y, " ", item));
                runs.push((x, y, *words, item.filter(|_| own)));
            }
            let text = listed(&runs).replace("\n\n", "\n");
            assert_eq!(
                text.trim(),
                "- Flour from the mill\n- Butter and honey",
                "{sign:?} {x}"
            );
        }
    }

    #[test]
    fn blanks_that_the_tags_call_an_item_are_none() {
        let runs = [
            (10., 100., "•", Some(1)),
            (20., 100., "Flour from the mill", Some(1)),
            (10., 86., " ", Some(2)),
            (10., 72., "  ", Some(3)),
            (10., 30., "They are counted each month.", None),
            (10., 16., " ", Some(4)),
        ];
        let text = "- Flour from the mill\n\nThey are counted each month.";
        assert_eq!(listed(&runs).trim(), text);
    }

    #[test]
    fn a_line_without_a_sign_goes_on_with_the_item_that_the_tags_make_of_both() {
        // The lines of the page stand two lines apart, those of one item too. The first one is shorter
        // than the last, so it does not show by its place that the next one goes on with it.
        let one =
            "- Flour from the mill and from the shop\n- Butter and honey of the farm beside it";
        let two =
            "- Flour from the mill\n- and from the shop\n- Butter and honey of the farm beside it";
        for (item, expected) in [(Some(1), one), (Some(3), two)] {
            let runs = [
                (10., 100., "•", Some(1)),
                (20., 100., "Flour from the mill", Some(1)),
                (20., 76., "and from the shop", item),
                (10., 52., "•", Some(2)),
                (20., 52., "Butter and honey of the farm beside it", Some(2)),
            ];
            let text = listed(&runs).replace("\n\n", "\n");
            assert_eq!(text.trim(), expected);
        }
    }

    #[test]
    fn a_bold_line_is_in_the_item_that_the_tags_make_of_it_and_the_line_above() {
        // The entries of a bibliography end with the name of a catalogue.
        let runs = [
            (10., 100., "1.", Some(1)),
            (25., 100., "Flour from the mill. Rye 2018;12(9).", Some(1)),
            (25., 86., "**Search the shop", Some(1)),
            (10., 72., "2.", Some(2)),
            (25., 72., "Butter and honey of the farm beside it.", Some(2)),
        ];
        let expected = "1. Flour from the mill. Rye 2018;12(9). **Search the shop**\n\
                        2. Butter and honey of the farm beside it.";
        assert_eq!(listed(&runs).replace("\n\n", "\n").trim(), expected);
    }

    #[test]
    fn the_line_stays_within_one_mark_and_never_crosses_a_replacement() {
        let runs = [run(1, 10., 40.), run(3, 10., 25.), run(2, 30., 40.)];
        let order = |items: &[OrderedTextSpan; 3]| {
            let mut refs = items.each_ref();
            keep_line_ends(&mut refs);
            refs.map(|s| s.span.sequence)
        };
        assert_eq!(order(&runs), [1, 2, 3]);
        let mut other = runs.clone();
        other[2].span.mcid_scope = Some(McidScope::Form(crate::object::ObjectRef::new(7, 0)));
        assert_eq!(order(&other), [1, 3, 2]);
        let mut replaced = runs.clone();
        replaced[1].actualtext_replacement = Some("a replacement".into());
        assert_eq!(order(&replaced), [1, 3, 2]);
        let mut ambiguous = runs;
        ambiguous[2].span.sequence = 1;
        assert_eq!(order(&ambiguous), [1, 3, 1]);
    }

    #[test]
    fn a_new_pair_must_not_break_a_previous_one() {
        let runs = [run(1, 10., 40.), run(3, 30., 40.), run(2, 30., 40.)];
        let mut refs = runs.each_ref();
        keep_line_ends(&mut refs);
        assert_eq!(refs.map(|s| s.span.sequence), [1, 3, 2]);
    }

    #[test]
    fn signs_in_a_diagram_are_not_a_paragraph() {
        let mut marks = [run(1, 10., 40.), run(3, 10., 25.), run(2, 30., 40.)];
        for (s, label) in marks.iter_mut().zip(["A", "B", "C"]) {
            s.span.text = label.into();
        }
        let mut refs = marks.each_ref();
        keep_line_ends(&mut refs);
        assert_eq!(refs.map(|s| s.span.sequence), [1, 3, 2]);
    }

    #[test]
    fn keep_a_touching_subscript_with_its_base() {
        let mut sub = run(3, 50., 37.);
        sub.span.font_size = 6.;
        sub.span.bbox.height = 6.;
        let runs = [run(1, 10., 40.), run(4, 10., 25.), run(2, 30., 40.), sub];
        let mut refs = runs.each_ref();
        keep_line_ends(&mut refs);
        assert_eq!(refs.map(|s| s.span.sequence), [1, 2, 3, 4]);
    }
}
