//! Join painted blocks which are the fields of one table row.
//!
//! The fields of a row with long texts are separate blocks beside each other,
//! aligned at their tops or centred on one line. A field which covers several
//! rows is painted with the first of them, but stands at the middle of all.
//! Newspaper columns share a top as well, so several rows have to agree on
//! their columns.
use super::columns::{self, Band, NEAR, amount, covers};
use super::grow::value;
use super::paint::{Cell, Group, Joint, Row, cell_text};
use std::ops::Range;

/// The most rows below one that are looked at for whether its fields cover them, and the most of these
/// fields.
const MAX_BESIDE: usize = 64;
const MAX_FIELDS: usize = 8;

// Lines which belong together, e.g. of a wrapped label, in either direction.
fn stack<'a: 'b, 'b>(
    pairs: impl Iterator<Item = (&'b Row<'a>, &'b Row<'a>)>,
    paragraphs: bool,
) -> usize {
    let mut pitch = f32::MAX;
    1 + pairs
        .take_while(|(a, b)| {
            let (em, drop) = (b.em(), a.low() - b.top());
            let (p, q) = (&a.cells[0], &b.cells[0]);
            let aligned = (p.x0 - q.x0).abs() < 0.5 * em || (p.x0 + p.x1 - q.x0 - q.x1).abs() < em;
            let wide = if paragraphs && aligned { 2.3 } else { 1.35 };
            let joined = a.cells.len() == 1
                && b.cells.len() == 1
                && drop < 3.3 * em
                && drop < wide * pitch
                && (a.em() - em).abs() < 0.1 * em;
            pitch = pitch.min(drop);
            joined
        })
        .count()
}

// At most as many lines as a field holds, so that work stays linear.
fn tail(rows: &[Row]) -> usize {
    stack(
        rows.windows(2).rev().take(400).map(|w| (&w[0], &w[1])),
        false,
    )
}

// A field can have several paragraphs.
fn head(rows: &[Row]) -> usize {
    stack(rows.windows(2).map(|w| (&w[0], &w[1])), true)
}

// One field per block, or the row which the block already is.
fn fold<'a>(mut rows: Vec<Row<'a>>) -> Vec<Cell<'a>> {
    if rows.len() == 1 {
        return rows.remove(0).cells;
    }
    let lines = rows.into_iter().flat_map(|r| r.cells).flat_map(|c| c.lines);
    vec![Cell::of(lines.collect())]
}

// The next row starts again at the left, below everything in this one.
fn returns(last: &Band, next: &Band) -> bool {
    let drop = last.low - next.top;
    next.x0 < last.x1 - 0.3 * last.em && drop > 0.45 * last.em && drop < 25. * last.em
}

/// Whether a row begins beside fields that reach down from one above it, because they cover both: a
/// field at the middle of its rows, or one of several lines. Their places are free in the lower row,
/// and its own fields stand below others of the upper one. Two lines at the edge, each level with one of
/// the rows, are their names if the second row is as full as the first one and has nothing but values.
pub(super) fn covered(upper: &Row, lower: &Row) -> bool {
    let (em, y) = (upper.em(), lower.top());
    if upper.top() - y < 0.45 * em || upper.low() - y > 0.45 * em || lower.cells.len() < 2 {
        return false;
    }
    let (mut at, mut below) = (0, 0);
    for c in &lower.cells {
        while upper.cells.get(at).is_some_and(|o| o.x1 <= c.x0) {
            at += 1;
        }
        let mut over = upper.cells[at..].iter().take_while(|o| o.x0 < c.x1);
        match (over.next(), over.next()) {
            (None, _) => (),
            (Some(o), None) if o.low() - y > 0.45 * em => below += 1,
            _ => return false,
        }
    }
    if below < 2 {
        return false;
    }
    let level = |c: &Cell, y: f32| c.lines.iter().any(|l| (l.y - y).abs() <= 0.45 * em);
    let tall = |c: &&Cell| level(c, upper.top()) && level(c, y);
    let names: Vec<&Cell> = upper.cells.iter().filter(tall).collect();
    let (left, right) = (lower.cells[0].x0, lower.cells[lower.cells.len() - 1].x1);
    let edge = names.iter().all(|c| c.x1 <= left || right <= c.x0);
    let full = !names.is_empty() && below + names.len() == upper.cells.len();
    let bare = |c: &Cell| {
        let text = cell_text(c);
        amount(&text) || value(&text)
    };
    !(edge && full && lower.cells.iter().all(bare))
}

/// For each row the heights at which its fields stand beside the rows that they cover: rows whose own
/// fields show it, or all up to the one that is as far below a field as its own row is above. None at
/// all if fields do not `join` the rows that they cover.
pub(super) fn beside(rows: &[Row], join: bool) -> Vec<Range<f32>> {
    if !join {
        return vec![0.0..0.0; rows.len()];
    }
    let reach = |(n, upper): (usize, &Row)| {
        let near = 0.45 * upper.em();
        let top = upper.top() - near;
        let below = &rows[n + 1..rows.len().min(n + 1 + MAX_BESIDE)];
        let level = |r: &&Row| r.top() > upper.low() - near;
        let shown = below.iter().take_while(level);
        let shown = shown.take_while(|lower| covered(upper, lower)).last();
        let lower = upper.cells.iter().filter(|c| c.top() < top);
        let centred = lower.take(MAX_FIELDS).filter_map(|c| {
            let foot = c.top() + c.low() - upper.top();
            let free = |r: &&Row| r.cells.iter().all(|o| o.x1 <= c.x0 || c.x1 <= o.x0);
            let mut free = below.iter().take_while(free);
            free.find(|r| (r.low() - foot).abs() <= NEAR * c.em())
        });
        let last = shown.into_iter().chain(centred).map(Row::top);
        last.reduce(f32::min)
            .map_or(top..top, |last| last - near..top)
    };
    rows.iter().enumerate().map(reach).collect()
}

// A line of text as wide as the table ends it.
fn prose(width: f32, next: &Row) -> bool {
    let c = &next.cells[0];
    next.cells.len() == 1 && c.length() > 60 && c.x1 - c.x0 > 0.6 * width
}

// Parallel columns of running text have tall blocks in every place.
fn sound(rows: &[Row]) -> bool {
    let wide = rows.iter().filter(|r| r.cells.len() >= 3);
    let tall = |c: &Cell| c.lines.len() > 12 && c.length() > 25 * c.lines.len();
    let prose = wide.clone().filter(|r| r.cells.iter().all(tall)).count();
    let wide = wide.count();
    wide >= 2 && prose * 2 < wide && columns::holds(rows)
}

// The joined row where a run stops to consist of sound tables.
// A join which cannot be checked any more is doubtful: the checks of a page
// are limited, so that work stays linear.
fn doubtful(rows: &[Row], joins: &[(usize, usize)], checks: &mut usize) -> Option<usize> {
    let mut sound = |rows: &[Row]| {
        *checks += 1;
        *checks <= 64 && sound(rows)
    };
    let (mut at, mut seen) = (0, 0);
    while let Some((from, to)) = columns::band(&rows[at..]) {
        let (from, to) = (at + from, at + to);
        let before = joins.partition_point(|j| j.0 < from);
        let inside = joins.partition_point(|j| j.0 < to);
        if before > seen {
            return Some(seen);
        }
        if inside > before && !sound(&rows[from..to]) {
            let mut last = (before + 1..inside).rev().take(12);
            let good = last.find(|&n| sound(&rows[from..joins[n].0]));
            return Some(good.unwrap_or(before));
        }
        (at, seen) = (to, inside);
    }
    (seen < joins.len()).then_some(seen)
}

// A field at the middle of several rows can end a block by accident, because
// the block reaches into its column. Give it a block of its own.
fn isolate(groups: Vec<Group>) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::with_capacity(groups.len());
    for g in groups {
        if let Some(prev) = out.last_mut()
            && let [.., row, last] = &prev.rows[..]
            && prev.axis == g.axis
            && g.rows[0].top() > last.top() + 0.4 * g.rows[0].em()
            && g.x0 < prev.x1
        {
            let b = Band::of(std::slice::from_ref(last));
            if row.cells.iter().all(|c| c.x1 < b.x0 || b.x1 < c.x0) {
                let last = prev.rows.split_off(prev.rows.len() - 1);
                let axis = prev.axis;
                out.push(Group::of(axis, last));
            }
        }
        out.push(g);
    }
    out
}

/// Whether figures that were painted by themselves went behind the name of a row.
fn whole(row: &Row) -> bool {
    let mut lines = row.cells.iter().flat_map(|cell| &cell.lines);
    lines.any(|line| line.joint == Joint::Behind)
}

/// Merge runs of blocks into tables, and leave all others as they are. Fields that cover rows of the
/// next block join it with their own if `join` is set. Also whether some did.
pub(super) fn rows(groups: Vec<Group>, join: bool) -> (Vec<Group>, bool) {
    let settled = groups.into_iter().map(|mut g| {
        g.rows = columns::settle(g.rows);
        g
    });
    let groups = isolate(settled.collect());
    let mut out: Vec<Group> = Vec::with_capacity(groups.len());
    let (mut at, mut stop, mut tries, mut checks) = (0, groups.len(), 0, 0);
    let mut joined = false;
    while at < groups.len() {
        let axis = groups[at].axis;
        let mut rows: Vec<Row> = Vec::new();
        // Rows which were joined, and the block which completed them.
        let mut joins: Vec<(usize, usize)> = Vec::new();
        let (mut weight, mut over) = (0, false);
        // A field which was painted before the rows it covers.
        let mut label: Option<Vec<Cell>> = None;
        let mut end = at;
        let mut sides = (f32::MAX, f32::MIN);
        while end < stop && groups[end].axis == axis && tries < 16 {
            let mut next = groups[end].rows.clone();
            let m = head(&next);
            let b = Band::of(&next[..m]);
            let n = if rows.is_empty() { 0 } else { tail(&rows) };
            let a = Band::of(&rows[rows.len() - n..]);
            let ahead = || groups[end + 1..].iter().flat_map(|g| &g.rows);
            // A row holds at most 400 fields, as in a group, so that work
            // stays linear.
            let aside = n > 0 && rows[rows.len() - 1].cells.len() <= 400 && b.right_of(&a);
            // A row whose figures went behind its name has all of its own.
            let whole = n > 0 && whole(&rows[rows.len() - 1]) && b.top < a.low - 0.9 * a.em;
            let mut cells = None;
            if let Some(first) = label.take() {
                cells = Some(first);
                weight += 2;
            } else if aside && !whole && covers(&a, &b, ahead()) {
                cells = Some(fold(rows.split_off(rows.len() - n)));
                weight += 2;
            } else if aside && a.level(&b) {
                cells = Some(fold(rows.split_off(rows.len() - n)));
                weight += 1;
            } else if join && rows.last().is_some_and(|last| covered(last, &next[0])) {
                joins.push((rows.len() - 1, end));
                weight += 1;
                over = true;
            } else if n > 0 && (!returns(&a, &b) || prose(sides.1 - sides.0, &next[0])) {
                break;
            } else if m == next.len()
                && end + 1 < stop
                && let Some(g) = groups.get(end + 1)
                && g.axis == axis
            {
                let first = Band::of(&g.rows[..1]);
                if first.right_of(&b) && covers(&first, &b, ahead().skip(1)) {
                    label = Some(fold(std::mem::take(&mut next)));
                }
            }
            if let Some(mut cells) = cells {
                let rest = next.split_off(m);
                cells.extend(fold(next));
                rows.push(Row { cells });
                joins.push((rows.len() - 1, end));
                next = rest;
            }
            rows.append(&mut next);
            sides = (sides.0.min(groups[end].x0), sides.1.max(groups[end].x1));
            end += 1;
        }
        if let Some(n) = doubtful(&rows, &joins, &mut checks) {
            // Try again without this row.
            stop = joins[n].1;
            tries += 1;
            continue;
        }
        if weight < 2 {
            end = end.max(at + 1);
            out.extend(groups[at..end].iter().cloned());
        } else {
            out.push(Group::of(axis, rows));
            joined |= over;
        }
        (at, stop) = (end, groups.len());
    }
    (out, joined)
}

#[cfg(test)]
mod tests {
    use super::super::paint::{pieces_over, tests::run};
    use super::*;

    /// A block that stands as far below a row as above a later one covers the rows between them, and is a
    /// field of the first one. A row whose figures went behind its name has all of its own: those below it
    /// belong to another group of the table.
    #[test]
    fn a_row_with_its_figures_takes_none_from_below() {
        let mut spans = Vec::new();
        for (n, name) in ["Ants", "Bees", "Flies", "Moths", "Wasps"]
            .iter()
            .enumerate()
        {
            let y = 450. - 10. * n as f32;
            for (x, text) in [
                (70., *name),
                (168., "29"),
                (228., "18"),
                (258., "42"),
                (282., "19%"),
            ] {
                spans.push(run(text, x, y, 3.5, spans.len()));
            }
        }
        for (x, y, text) in [
            (70., 392., "Total events"),
            (168., 392., "90"),
            (228., 392., "54"),
            (258., 345., "22"),
            (258., 336., "24"),
            (282., 345., "11%"),
            (282., 336., "12%"),
            (70., 288., "Total"),
            (168., 288., "103"),
            (228., 288., "66"),
        ] {
            spans.push(run(text, x, y, 3.5, spans.len()));
        }
        let pieces = pieces_over(&spans, &[], false).unwrap();
        assert_eq!(pieces.len(), 35);
        let read = |joint: Joint| -> Vec<Vec<String>> {
            let cell = |range: Range<usize>| {
                let mut lines = pieces[range].to_vec();
                lines.iter_mut().for_each(|line| line.joint = joint);
                Cell::of(lines)
            };
            let row = |cells: &[Range<usize>]| Row {
                cells: cells.iter().cloned().map(cell).collect(),
            };
            let one = |at: usize| at..at + 1;
            let studies = (0..5).map(|n| row(&[0, 1, 2, 3, 4].map(|at| one(5 * n + at))));
            let mut table: Vec<Row> = studies.collect();
            table.push(row(&[25, 26, 27].map(one)));
            let blocks = [
                table,
                vec![row(&[28..30, 30..32])],
                vec![row(&[32, 33, 34].map(one))],
            ];
            let groups = blocks.map(|rows| Group::of(0, rows)).into();
            let rows = rows(groups, false).0.into_iter().flat_map(|g| g.rows);
            rows.map(|r| r.cells.iter().map(cell_text).collect())
                .collect()
        };
        let own = ["Total events", "90", "54"];
        assert_eq!(read(Joint::Behind)[5], own);
        assert_eq!(
            read(Joint::Painted)[5],
            ["Total events", "90", "54", "22 24", "11% 12%"]
        );
    }
}
