//! Decide in which order the painted blocks of a page are read.
//!
//! Columns of running text follow the paint order, which is the only witness
//! for the next column. Without parallel columns the position decides, as on
//! a form: from top to bottom, and from left to right where blocks share a band.
use super::paint::{Cell, Group, Row};
use doctwill_pdf::{extractors::forms::begins_with_box, geometry::Rect};

pub(super) struct Unit {
    pub rect: Rect,
    pub lines: usize,
    pub chars: usize,
    /// It begins with a box to tick: the words of all its lines are one item.
    pub item: bool,
}

impl Unit {
    /// The block of a group that covers a place.
    pub fn of(g: &Group, rect: Rect) -> Self {
        let cells = || g.rows.iter().flat_map(|r| &r.cells);
        let first = cells().next().and_then(|cell| cell.lines.first());
        Self {
            rect,
            lines: g.rows.len(),
            chars: cells().map(Cell::length).sum(),
            item: first.is_some_and(|line| begins_with_box(line.bits[0].text)),
        }
    }
    fn top(&self) -> f32 {
        self.rect.y + self.rect.height
    }
    fn right(&self) -> f32 {
        self.rect.x + self.rect.width
    }
    fn prose(&self) -> bool {
        self.lines >= 3 && (self.item || self.chars / 25 >= self.lines)
    }
    /// How far two blocks stand beside each other.
    fn beside(&self, other: &Unit) -> f32 {
        if self.right() > other.rect.x + 2. && other.right() > self.rect.x + 2. {
            return 0.;
        }
        self.top().min(other.top()) - self.rect.y.max(other.rect.y)
    }
}

/// Blocks looked at inside another one. More of them are a drawing.
const INSIDE: usize = 64;

/// The printed lines of a block between its lowest baseline and the height that its first line reaches.
struct Block {
    low: f32,
    top: f32,
    lines: usize,
    /// Its place among the blocks of the page.
    at: usize,
}

/// Whether the rows of a block are further ones of a table with others above and below them, which have
/// several fields: they stand as close as the rows of one block do, in type of the same size. A line
/// without letters is a rule.
fn joins((above, rows, below): (&[Row], &[Row], &[Row])) -> bool {
    let next = |a: Option<&Row>, b: Option<&Row>| {
        a.zip(b).is_some_and(|(a, b)| {
            let em = a.em().max(b.em());
            a.low() - b.top() < 4.5 * em && (a.em() - b.em()).abs() < 0.1 * em
        })
    };
    let fields = |row: Option<&Row>| row.is_some_and(|row| row.cells.len() > 1);
    let mut lines = rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.lines);
    fields(above.last())
        && fields(below.first())
        && next(above.last(), rows.first())
        && next(rows.last(), below.first())
        && lines.any(|line| line.text().contains(char::is_alphanumeric))
}

/// Puts blocks that stand in the gaps between the rows of another one between these rows, whenever they
/// were painted. A title and the list far below it can be one block, and the text between the two is
/// painted after them. In a table they are rows of it. Nothing else stands there, and no two of the
/// blocks stand beside each other: `heights` has the baselines of all pieces of the page, the lowest
/// first. A page with columns of running text follows the paint order.
pub(super) fn filled<'a>(groups: Vec<Group<'a>>, heights: &[f32]) -> Vec<Group<'a>> {
    let (mut blocks, mut units) = (Vec::new(), Vec::new());
    for (at, g) in groups.iter().enumerate().filter(|(_, g)| g.axis == 0) {
        let (Some(first), Some(last)) = (g.rows.first(), g.rows.last()) else {
            continue;
        };
        let (low, top) = (last.low(), first.top() + 0.6 * first.em());
        units.push(Unit::of(g, Rect::new(g.x0, low, g.x1 - g.x0, top - low)));
        let cells = g.rows.iter().flat_map(|r| &r.cells);
        let lines = cells.map(|c| c.lines.len()).sum();
        blocks.push(Block {
            low,
            top,
            lines,
            at,
        });
    }
    if parallel(&units) {
        return groups;
    }
    blocks.sort_by(|a, b| a.low.total_cmp(&b.low));
    // The rows of a block that stand above another one, if that one stands in a gap between them.
    let above = |block: &Block, other: &Block| {
        let (g, h) = (&groups[block.at], &groups[other.at]);
        let row = g.rows.partition_point(|r| r.low() >= other.top);
        let down = g.rows.get(row).filter(|_| row > 0)?;
        let clear = other.low >= down.top() + 0.6 * down.em();
        let shared = g.x1.min(h.x1) - g.x0.max(h.x0);
        (clear && shared >= 0.5 * (g.x1 - g.x0).min(h.x1 - h.x0)).then_some(row)
    };
    let mut into: Vec<Vec<(usize, usize)>> = vec![Vec::new(); groups.len()];
    let mut held = vec![false; groups.len()];
    for block in &blocks {
        let within = |y: f32| heights.partition_point(|height| *height < y);
        let others = (within(block.top) - within(block.low)).saturating_sub(block.lines);
        let from = blocks.partition_point(|other| other.low <= block.low);
        let to = blocks.partition_point(|other| other.low < block.top);
        // Lines were found above the rows of this table that are its head.
        let table = groups[block.at].head > 0;
        if others == 0 || table || held[block.at] || to - from > INSIDE {
            continue;
        }
        let inside = &blocks[from..to];
        let beside = inside.windows(2).any(|pair| pair[0].top > pair[1].low);
        if beside || inside.iter().map(|other| other.lines).sum::<usize>() != others {
            continue;
        }
        let rows = inside
            .iter()
            .rev()
            .map(|other| Some((above(block, other)?, other.at)));
        if let Some(rows) = rows.collect::<Option<Vec<_>>>() {
            rows.iter().for_each(|(_, at)| held[*at] = true);
            into[block.at] = rows;
        }
    }
    if !held.contains(&true) {
        return groups;
    }
    let mut groups: Vec<Option<Group>> = groups.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(groups.len());
    for at in (0..groups.len()).filter(|at| !held[*at]) {
        let Some(mut g) = groups[at].take() else {
            continue;
        };
        if into[at].is_empty() {
            out.push(g);
            continue;
        }
        let mut rest = std::mem::take(&mut g.rows).into_iter();
        let (mut rows, mut from) = (Vec::new(), 0);
        for &(row, other) in &into[at] {
            rows.extend(rest.by_ref().take(row - from));
            from = row;
            let Some(late) = groups[other].take() else {
                continue;
            };
            if joins((&rows, &late.rows, rest.as_slice())) {
                rows.extend(late.rows);
                continue;
            }
            if !rows.is_empty() {
                out.push(Group::of(g.axis, std::mem::take(&mut rows)));
            }
            out.push(late);
        }
        rows.extend(rest);
        out.push(Group::of(g.axis, rows));
    }
    out
}

/// How many lines of text stand beside another column of text. A page has few
/// blocks of text, and the first ones say enough of one with more.
pub(super) fn beside(units: &[Unit]) -> usize {
    let columns: Vec<&Unit> = units.iter().filter(|u| u.prose()).take(256).collect();
    let lines = columns.iter().map(|u| {
        let next = columns.iter().map(|v| u.beside(v)).fold(0., f32::max);
        (u.lines as f32 * (next / u.rect.height).min(1.)) as usize
    });
    lines.sum::<usize>() / 2
}

fn parallel(units: &[Unit]) -> bool {
    let prose: Vec<_> = units.iter().filter(|u| u.prose()).take(200).collect();
    prose
        .iter()
        .enumerate()
        .any(|(i, a)| prose[..i].iter().any(|b| a.beside(b) > 24.))
}

// The producer may have painted the page backwards. A step up belongs to the
// next column; only a few blocks, such as captions, are painted later.
fn plausible(units: &[Unit]) -> bool {
    let back = units
        .windows(2)
        .filter(|w| w[1].top() > w[0].top() + 2. && w[1].rect.x <= w[0].right() - 2.)
        .count();
    back <= 3 || back * 4 <= units.len()
}

// Running headers and footers stand alone in their band of the page.
fn margins(units: &[Unit], order: &mut Vec<usize>) {
    for bottom in [false, true] {
        let mut taken = Vec::new();
        while order.len() > 1 && taken.len() < 8 {
            let edge = |i: usize| {
                let u = &units[i];
                if bottom {
                    (u.rect.y, u.top())
                } else {
                    (-u.top(), -u.rect.y)
                }
            };
            let at = (0..order.len())
                .min_by(|&a, &b| edge(order[a]).0.total_cmp(&edge(order[b]).0))
                .unwrap_or(0);
            let i = order[at];
            let alone = order.iter().all(|&j| i == j || edge(j).0 > edge(i).1 - 1.);
            // A caption leads to the block painted next to it.
            let next = if bottom {
                at.checked_sub(1).map(|n| order[n])
            } else {
                order.get(at + 1).copied()
            };
            let near = next.is_some_and(|j| {
                edge(j).0 - edge(i).1 < 24.
                    && units[i].rect.x < units[j].right()
                    && units[j].rect.x < units[i].right()
            });
            let first = at == if bottom { order.len() - 1 } else { 0 };
            if !alone || units[i].lines > 3 || near && !first {
                break;
            }
            taken.push(order.remove(at));
        }
        if bottom {
            order.extend(taken.into_iter().rev());
        } else {
            order.splice(0..0, taken);
        }
    }
}

fn cut(units: &[Unit], mut set: Vec<usize>, depth: usize, out: &mut Vec<usize>) {
    for across in [false, true] {
        if set.len() < 2 || depth > 40 {
            break;
        }
        let range = |i: usize| {
            let u = &units[i];
            if across {
                (u.rect.x, u.right())
            } else {
                (-u.top(), -u.rect.y)
            }
        };
        set.sort_by(|&a, &b| range(a).0.total_cmp(&range(b).0));
        let mut bands: Vec<Vec<usize>> = Vec::new();
        let mut end = f32::MIN;
        for &i in &set {
            let (from, to) = range(i);
            if bands.is_empty() || from > end - 0.5 {
                bands.push(Vec::new());
            }
            bands.last_mut().unwrap().push(i);
            end = end.max(to);
        }
        if bands.len() > 1 {
            for band in bands {
                cut(units, band, depth + 1, out);
            }
            return;
        }
    }
    set.sort_by(|&a, &b| {
        let (a, b) = (&units[a], &units[b]);
        b.top()
            .total_cmp(&a.top())
            .then(a.rect.x.total_cmp(&b.rect.x))
    });
    out.extend(set);
}

/// Indices of the blocks, which are given in paint order.
pub(super) fn order(units: &[Unit]) -> Vec<usize> {
    let mut out: Vec<usize> = (0..units.len()).collect();
    if parallel(units) && plausible(units) {
        margins(units, &mut out);
        return out;
    }
    let mut sorted = Vec::with_capacity(units.len());
    cut(units, out, 0, &mut sorted);
    sorted
}

#[cfg(test)]
mod tests {
    use super::*;

    // A ruled table counts as a block of unlimited height without any prose.
    #[test]
    fn a_ruled_table_is_no_column_of_prose() {
        let unit = |x, y, width, height, lines, chars| Unit {
            rect: Rect {
                x,
                y,
                width,
                height,
            },
            lines,
            chars,
            item: false,
        };
        let units = [
            unit(50., 400., 240., 200., 18, 900),
            unit(310., 400., 240., 200., 18, 900),
            unit(50., 100., 500., 200., usize::MAX, 0),
            unit(50., 620., 500., 20., 1, 40),
        ];
        assert!(units[0].prose());
        assert!(!units[2].prose());
        // Only the title, painted last, moves to the top.
        assert_eq!(order(&units), [3, 0, 1, 2]);
    }

    /// Items with a box of three lines or more are running text, however few letters a line of a narrow
    /// column has. A number that is painted last and stands across both columns puts no line of one
    /// between those of the other.
    #[test]
    fn items_with_a_box_stand_in_columns() {
        let page = |item| {
            let unit = |x: f32, right: f32, low: f32, top: f32, lines, chars| Unit {
                rect: Rect::new(x, low, right - x, top - low),
                lines,
                chars,
                item,
            };
            order(&[
                unit(28., 150., 476., 646., 4, 50),
                unit(28., 159., 433., 491., 4, 59),
                unit(28., 147., 371., 448., 5, 73),
                unit(177., 312., 511., 624., 4, 58),
                unit(177., 310., 383., 524., 3, 60),
                unit(28., 462., 360., 575., 1, 2),
            ])
        };
        assert_eq!(page(true), [0, 1, 2, 3, 4, 5]);
        assert_ne!(page(false), [0, 1, 2, 3, 4, 5]);
    }
}
