//! Separate bands before interpreting the gaps in them as table columns.
//! A grid is one object, wherever its first cell was painted. A band without
//! a gutter or independent prose on both sides keeps its original reading.
use super::{Piece, runs_on};
use doctwill_pdf::geometry::Rect;

type Block<'a> = (Option<usize>, Vec<Piece<'a>>);

/// The object that occupies a vertical interval, measured up from the foot.
struct Item<'a, 'b> {
    top: f32,
    base: f32,
    index: usize,
    line: Option<&'b Piece<'a>>,
}

impl Item<'_, '_> {
    fn beside(&self, other: &Self) -> bool {
        // A blank line between the two baselines ends a run of text. A grid
        // owns its entire interval, including whitespace inside its cells.
        // A larger heading (e.g. a card title) commonly carries up to 1.5 em
        // bottom margin before its body paragraph.
        let (Some(a), Some(b)) = (self.line, other.line) else {
            return false;
        };
        let space = if a.em > b.em * 1.05 { a.em * 1.5 } else { a.em };
        self.base - other.top <= space
    }
}

/// A pair of baselines alone cannot establish repeated leading. Require
/// independent prose on each side, so the labels beside a column of
/// descriptions stay with it.
fn prose(lines: &[&Piece], gutter: f32, paired: bool) -> bool {
    if lines.len() < 3 {
        return false;
    }
    let headed = lines[0].em > lines[1].em * 1.05;
    let right = lines.iter().map(|p| p.x1).fold(f32::MIN, f32::max);
    let mut joins = 0;
    let mut body_joins = 0;
    for (idx, pair) in lines.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        // Each column must be a single stack, never adjacent fields. A
        // blank line on one side can separate a table's wrapped records.
        // A larger card heading above its body paragraph may carry a slightly
        // wider bottom margin than ordinary body leading.
        let max_step = if idx == 0 && headed {
            (a.em * 2.5).max(a.em + b.em)
        } else {
            a.em + b.em
        };
        if a.y <= b.y || a.y - b.y > max_step || a.x0 >= b.x1 || b.x0 >= a.x1 {
            return false;
        }
        let wraps = usize::from(runs_on(a, b, right));
        joins += wraps;
        if idx >= 1 {
            body_joins += wraps;
        }
    }
    if joins * 2 > lines.len() - 1 {
        return true;
    }
    if headed && body_joins * 2 > lines.len() - 2 {
        return true;
    }
    if paired {
        return false;
    }
    // Without wrapping, require complete sentences that occupy more room
    // than the empty corridor. Short paired entries also end in stops.
    lines.iter().all(|p| {
        let value = p.text();
        let value = value.trim_end_matches(['"', '”', '’', ')', ']', '」', '）']);
        p.x1 - p.x0 > gutter
            && value.ends_with(['.', '!', '?', '。', '！', '？'])
            && value
                .split_whitespace()
                .filter(|w| w.contains(char::is_alphabetic))
                .nth(1)
                .is_some()
    })
}

/// Vertical whitespace shared by the full height of a band. Work on
/// references until every column agrees, leaving the original order intact
/// on failure. The intervals are disjoint by construction.
fn columns(items: &[Item]) -> Option<Vec<Vec<usize>>> {
    if items.len() < 6 {
        return None;
    }
    let mut sorted: Vec<_> = items.iter().map(|i| (i.index, i.line.unwrap())).collect();
    sorted.sort_by(|a, b| a.1.x0.total_cmp(&b.1.x0));
    let mut right = sorted[0].1.x1;
    let mut cuts = Vec::new();
    let mut gutter = 0f32;
    for (i, (_, p)) in sorted.iter().enumerate().skip(1) {
        // A column gap leaves room for a full em of the following type.
        if p.x0 - right >= p.em {
            cuts.push(i);
            gutter = gutter.max(p.x0 - right);
        }
        right = right.max(p.x1);
    }
    if cuts.is_empty() {
        return None;
    }
    let (mut top, mut low) = (f32::MAX, f32::MIN);
    let (mut high, mut foot) = (f32::MIN, f32::MAX);
    let mut start = 0;
    let mut plan = Vec::new();
    let mut lanes = Vec::new();
    for end in cuts.into_iter().chain([sorted.len()]) {
        let lane = &mut sorted[start..end];
        lane.sort_by(|a, b| b.1.y.total_cmp(&a.1.y));
        let first = lane.first()?.1;
        let last = lane.last()?.1;
        top = top.min(first.y + first.em);
        high = high.max(first.y + first.em);
        low = low.max(last.y);
        foot = foot.min(last.y);
        start = end;
        plan.push(lane.iter().map(|(i, _)| *i).collect());
        lanes.push(lane.iter().map(|(_, p)| *p).collect::<Vec<_>>());
    }
    // A note or side heading may wrap like prose. Only read whole
    // columns when they run side by side for most of the band.
    if (top - low) * 2. <= high - foot {
        return None;
    }
    // Complete sentences on matching baselines can be paired fields.
    // Only wrapping on both sides justifies reading these as columns.
    let pairs = matches!(&lanes[..], [a, b] if a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| (x.y - y.y).abs() <= 0.2 * x.em.max(y.em)));
    lanes
        .iter()
        .all(|lane| prose(lane, gutter, pairs))
        .then_some(plan)
}

pub(super) fn split(blocks: &mut Vec<Block>, areas: &[Rect]) {
    let mut items = Vec::new();
    for (index, line) in blocks.iter().flat_map(|b| &b.1).enumerate() {
        if !line.level() {
            return;
        }
        items.push(Item {
            top: line.y + line.em,
            base: line.y,
            index,
            line: Some(line),
        });
    }
    let count = items.len();
    if count < 6 {
        return;
    }
    for (index, rect) in areas.iter().enumerate() {
        items.push(Item {
            top: rect.y + rect.height,
            base: rect.y,
            index,
            line: None,
        });
    }
    items.sort_by(|a, b| b.top.total_cmp(&a.top));
    let mut plan = Vec::new();
    let mut found = false;
    let mut floor = f32::MAX;
    for band in items.chunk_by(Item::beside) {
        // Text beside a grid needs cuts on both axes. Decline an ambiguous
        // case before moving any piece.
        if floor < band[0].top {
            return;
        }
        floor = band.iter().map(|i| i.base).fold(f32::MAX, f32::min);
        if band[0].line.is_none() {
            plan.push((Some(band[0].index), Vec::new()));
            continue;
        }
        // A larger heading above the text may span the gutter even where
        // the title and body have no empty line between them.
        let mut body = band;
        if let [first, second, ..] = band
            && first.base > second.top
            && first.top - first.base > second.top - second.base
        {
            plan.push((None, vec![first.index]));
            body = &band[1..];
        }
        if let Some(cols) = columns(body) {
            found = true;
            plan.extend(cols.into_iter().map(|col| (None, col)));
        } else {
            // Do not cut an unknown multi-row alignment in the middle of its
            // rows merely because a different part of the page contains prose.
            // A single horizontal row (such as a two-sided running header or
            // footer like `URL` + `1/1`) has no rows to split and stays intact.
            let single_row = body.iter().map(|i| i.top).fold(f32::MAX, f32::min)
                > body.iter().map(|i| i.base).fold(f32::MIN, f32::max);
            if !single_row && body.windows(2).any(|w| w[0].base < w[1].top) {
                return;
            }
            let mut rest: Vec<_> = body.iter().map(|i| i.index).collect();
            rest.sort_unstable();
            plan.push((None, rest));
        }
    }
    if !found {
        return;
    }
    // The plan partitions all outside pieces and visits every grid once.
    let mut pieces: Vec<_> = blocks.drain(..).flat_map(|b| b.1).map(Some).collect();
    for (grid, ids) in plan {
        let lines = ids.into_iter().map(|i| pieces[i].take().unwrap()).collect();
        blocks.push((grid, lines));
    }
}
